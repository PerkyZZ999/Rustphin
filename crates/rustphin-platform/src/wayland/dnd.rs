//! Drag and drop of files with other applications, through a `wl_data_device`
//! of Rustphin's own on the toolkit's connection (D-042). RUNE reports no file
//! drags on Wayland and drags nothing out there.
//!
//! [`Dnd::start`] listens on one window's surface: drags that carry
//! `text/uri-list` arrive as [`DndEvent`]s with their points in the surface's
//! own coordinates, and a drop arrives with the paths decoded byte for byte
//! (`uri::paths_from_uri_list`). [`Dnd::drag_out`] starts a drag of paths from
//! the button press the window is handling: it needs the serial of that press,
//! which a `wl_pointer` of our own on the same seat sees.
//!
//! A display has one data device for the process's life, whatever windows
//! come and go (W-206): destroyed on this side, libwayland discards the
//! offers still sent to it, ids and all, and the next offer then breaks the
//! whole connection.

use std::{
    io::{self, Read as _, Write as _},
    net::Shutdown,
    os::{fd::AsFd, unix::net::UnixStream},
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread::{self, JoinHandle},
};

use rustix::event::{PollFd, PollFlags, poll};
use wayland_backend::client::WaylandError;
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop,
    event_created_child,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_data_device::{self, WlDataDevice},
        wl_data_device_manager::{DndAction, WlDataDeviceManager},
        wl_data_offer::{self, WlDataOffer},
        wl_data_source::{self, WlDataSource},
        wl_pointer::{self, WlPointer},
        wl_registry,
        wl_seat::WlSeat,
        wl_surface::WlSurface,
    },
};

use super::{SurfaceError, WindowSurface};
use crate::uri::{paths_from_uri_list, uri_list};

/// The one type Rustphin exchanges by drag and drop.
pub const URI_LIST: &str = "text/uri-list";

/// What a drop does with the files, as the two applications and the user's
/// modifier keys agree on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropAction {
    /// Copy the files.
    Copy,
    /// Move the files.
    Move,
    /// Ask the user (a menu of Copy, Move and Link, as Dolphin's).
    Ask,
}

impl DropAction {
    fn from_wayland(action: DndAction) -> Option<Self> {
        if action.contains(DndAction::Ask) {
            Some(Self::Ask)
        } else if action.contains(DndAction::Move) {
            Some(Self::Move)
        } else if action.contains(DndAction::Copy) {
            Some(Self::Copy)
        } else {
            None
        }
    }

    fn to_wayland(self) -> DndAction {
        match self {
            Self::Copy => DndAction::Copy,
            Self::Move => DndAction::Move,
            Self::Ask => DndAction::Ask,
        }
    }
}

/// A drag over the window, or the end of one this window started.
#[derive(Debug, Clone, PartialEq)]
pub enum DndEvent {
    /// Files are dragged into the window, at a point in surface coordinates.
    Entered {
        /// Horizontal position.
        x: f64,
        /// Vertical position.
        y: f64,
    },
    /// The drag moved over the window.
    Moved {
        /// Horizontal position.
        x: f64,
        /// Vertical position.
        y: f64,
    },
    /// The drag left the window without a drop.
    Left,
    /// Files were dropped.
    Dropped {
        /// Where, in surface coordinates.
        x: f64,
        /// Where, in surface coordinates.
        y: f64,
        /// The dropped files, decoded byte for byte.
        paths: Vec<PathBuf>,
        /// What the drop should do; `None` when the compositor named nothing.
        action: Option<DropAction>,
    },
    /// A drag this window started was dropped and taken by its target.
    DragFinished {
        /// What the target did, when it said.
        action: Option<DropAction>,
    },
    /// A drag this window started was cancelled or refused.
    DragCancelled,
}

/// Why drag and drop is unavailable or a drag could not start.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DndError {
    /// The window is not a Wayland surface.
    #[error("drag and drop with other applications needs a Wayland window")]
    NotWayland,
    /// The compositor offers no seat or data device manager.
    #[error("the compositor offers no drag and drop")]
    Unsupported,
    /// No button press has been seen on the window, so no drag can start.
    #[error("a drag needs a button held on the window")]
    NoPress,
    /// The connection failed.
    #[error("drag and drop failed: {0}")]
    Connection(String),
}

fn connection_error(error: impl std::fmt::Display) -> DndError {
    DndError::Connection(error.to_string())
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The displays' data devices. Never emptied: dropping a [`Hub`] would
/// destroy its proxies.
static HUBS: Mutex<Vec<Arc<Hub>>> = Mutex::new(Vec::new());

/// One display's data device, shared by its windows.
struct Hub {
    display: usize,
    connection: Connection,
    shared: Arc<Mutex<Shared>>,
    events: Mutex<Events>,
}

/// Who dispatches the device's events: a thread while a window listens, so
/// that none reads the display as the toolkit closes it at exit.
struct Events {
    next_window: u64,
    idle: Option<(EventQueue<State>, State)>,
    worker: Option<Worker>,
}

struct Worker {
    stop: UnixStream,
    thread: JoinHandle<()>,
    back: flume::Receiver<(EventQueue<State>, State)>,
}

/// Drag and drop for one window; dropping it stops listening.
pub struct Dnd {
    hub: Arc<Hub>,
    window: u64,
    surface: WlSurface,
}

/// What the UI thread and the event thread share.
struct Shared {
    manager: WlDataDeviceManager,
    device: WlDataDevice,
    queue: QueueHandle<State>,
    /// The serial of the latest button press on Rustphin's windows.
    press: Option<u32>,
    windows: Vec<Listener>,
}

/// A window that listens.
struct Listener {
    window: u64,
    surface: WlSurface,
    sender: flume::Sender<DndEvent>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

/// A drag out: the window it left and what it offers.
struct Outgoing {
    window: u64,
    list: Arc<[u8]>,
}

impl Hub {
    /// The hub of `connection`'s display, made by its first window.
    fn of(connection: Connection) -> Result<Arc<Self>, DndError> {
        let display = connection.backend().display_ptr() as usize;
        let mut hubs = locked(&HUBS);
        if let Some(hub) = hubs.iter().find(|hub| hub.display == display) {
            return Ok(hub.clone());
        }
        let (globals, queue) =
            registry_queue_init::<State>(&connection).map_err(connection_error)?;
        let handle = queue.handle();
        let seat: WlSeat = globals
            .bind(&handle, 1..=7, ())
            .map_err(|_| DndError::Unsupported)?;
        let manager: WlDataDeviceManager = globals
            .bind(&handle, 1..=3, ())
            .map_err(|_| DndError::Unsupported)?;
        let device = manager.get_data_device(&seat, &handle, ());
        // A pointer of our own on the seat sees the serials of button presses.
        seat.get_pointer(&handle, ());
        let flushed = connection.flush();
        let shared = Arc::new(Mutex::new(Shared {
            manager,
            device,
            queue: handle,
            press: None,
            windows: Vec::new(),
        }));
        let state = State {
            shared: shared.clone(),
            offer: None,
            drag_action: None,
        };
        let hub = Arc::new(Self {
            display,
            connection,
            shared,
            events: Mutex::new(Events {
                next_window: 0,
                idle: Some((queue, state)),
                worker: None,
            }),
        });
        // Kept also when the flush failed: the device is made.
        hubs.push(hub.clone());
        flushed.map_err(connection_error)?;
        Ok(hub)
    }
}

impl Events {
    fn start(&mut self) -> Result<(), DndError> {
        if self.worker.is_some() {
            return Ok(());
        }
        let (stop, cancelled) = UnixStream::pair().map_err(connection_error)?;
        // Handed over once the thread runs: a spawn that fails drops what
        // it was given, and these are never to be dropped.
        let (give, given) = flume::bounded(1);
        let (give_back, back) = flume::bounded(1);
        let thread = thread::Builder::new()
            .name("rustphin-dnd".into())
            .spawn(move || {
                let Ok((mut queue, mut state)) = given.recv() else {
                    return;
                };
                run(&mut queue, &mut state, &cancelled);
                let _ = give_back.send((queue, state));
            })
            .map_err(connection_error)?;
        if let Some(idle) = self.idle.take() {
            let _ = give.send(idle);
        }
        self.worker = Some(Worker { stop, thread, back });
        Ok(())
    }

    fn stop(&mut self) {
        let Some(worker) = self.worker.take() else {
            return;
        };
        let _ = worker.stop.shutdown(Shutdown::Both);
        let _ = worker.thread.join();
        self.idle = worker.back.try_recv().ok();
    }
}

impl Dnd {
    /// Listens for file drags over `window` and readies drags out of it.
    /// `wake` is called after each event is queued, from another thread.
    pub fn start(
        window: &WindowSurface<'_>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<(Self, flume::Receiver<DndEvent>), DndError> {
        let (connection, surface) = window.connect().map_err(|e| match e {
            SurfaceError::NotWayland => DndError::NotWayland,
            SurfaceError::Handle(why) => DndError::Connection(why),
        })?;
        Self::start_on(connection, surface, wake)
    }

    pub(crate) fn start_on(
        connection: Connection,
        surface: WlSurface,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<(Self, flume::Receiver<DndEvent>), DndError> {
        let hub = Hub::of(connection)?;
        let surface =
            WlSurface::from_id(&hub.connection, surface.id()).map_err(connection_error)?;
        let (sender, received) = flume::unbounded();
        let mut events = locked(&hub.events);
        events.start()?;
        events.next_window += 1;
        let window = events.next_window;
        locked(&hub.shared).windows.push(Listener {
            window,
            surface: surface.clone(),
            sender,
            wake,
        });
        drop(events);
        Ok((
            Self {
                hub,
                window,
                surface,
            },
            received,
        ))
    }

    /// Drags `paths` out of the window from the button press now held,
    /// offering `actions` (Copy, Move, or both; Wayland has no link action).
    pub fn drag_out(&self, paths: &[PathBuf], actions: &[DropAction]) -> Result<(), DndError> {
        let shared = locked(&self.hub.shared);
        let serial = shared.press.ok_or(DndError::NoPress)?;
        let outgoing = Outgoing {
            window: self.window,
            list: uri_list(paths).into_bytes().into(),
        };
        let source = shared.manager.create_data_source(&shared.queue, outgoing);
        source.offer(URI_LIST.into());
        if source.version() >= 3 {
            let offered = actions
                .iter()
                .fold(DndAction::empty(), |all, a| all | a.to_wayland());
            source.set_actions(offered);
        }
        shared
            .device
            .start_drag(Some(&source), &self.surface, None, serial);
        drop(shared);
        self.hub.connection.flush().map_err(connection_error)
    }
}

impl Drop for Dnd {
    fn drop(&mut self) {
        let mut events = locked(&self.hub.events);
        let none_left = {
            let mut shared = locked(&self.hub.shared);
            shared.windows.retain(|w| w.window != self.window);
            shared.windows.is_empty()
        };
        // Outside the lock: the thread takes it while it dispatches.
        if none_left {
            events.stop();
        }
    }
}

/// Dispatches our queue until `cancelled` is shut down, without ever reading
/// the toolkit's queues (libwayland routes each event to its own queue).
fn run(queue: &mut EventQueue<State>, state: &mut State, cancelled: &UnixStream) {
    loop {
        if queue.dispatch_pending(state).is_err() || queue.flush().is_err() {
            return;
        }
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        let connection_fd = guard.connection_fd();
        let mut fds = [
            PollFd::new(&connection_fd, PollFlags::IN),
            PollFd::new(cancelled, PollFlags::IN),
        ];
        if poll(&mut fds, None).is_err() {
            return;
        }
        if !fds[1].revents().is_empty() {
            return;
        }
        if let Err(error) = guard.read()
            && !matches!(&error, WaylandError::Io(e) if e.kind() == io::ErrorKind::WouldBlock)
        {
            return;
        }
    }
}

/// The offer a drag over a window holds, and the action last agreed on.
struct Offer {
    window: u64,
    offer: WlDataOffer,
    files: bool,
    action: Option<DropAction>,
    point: (f64, f64),
}

struct State {
    shared: Arc<Mutex<Shared>>,
    offer: Option<Offer>,
    /// The action the target of our own drag last chose.
    drag_action: Option<DropAction>,
}

impl State {
    /// Where `window`'s events go, while it listens.
    fn listener(&self, window: u64) -> Option<(flume::Sender<DndEvent>, Waker)> {
        locked(&self.shared)
            .windows
            .iter()
            .find(|w| w.window == window)
            .map(|w| (w.sender.clone(), w.wake.clone()))
    }

    fn emit(&self, window: u64, event: DndEvent) {
        if let Some((sender, wake)) = self.listener(window)
            && sender.send(event).is_ok()
        {
            wake();
        }
    }
}

type Waker = Arc<dyn Fn() + Send + Sync>;

/// The types and action an offer announces before it enters.
#[derive(Default)]
struct OfferData {
    mimes: Mutex<Vec<String>>,
    action: Mutex<Option<DropAction>>,
    /// Whether the source offers Move beside Copy and cannot ask.
    cannot_ask: Mutex<bool>,
}

/// The action of a drop, given what its source could offer. A source that
/// offers Copy and Move but not Ask (Qt's, so Dolphin's) makes KWin fall back
/// to Copy when no key is held, the answer it also gives for Ctrl: that Copy
/// is asked about, as the drop of a source that can ask is (W-221a).
fn settled(action: Option<DropAction>, cannot_ask: bool) -> Option<DropAction> {
    match action {
        Some(DropAction::Copy) if cannot_ask => Some(DropAction::Ask),
        other => other,
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
delegate_noop!(State: ignore WlSeat);
delegate_noop!(State: ignore WlDataDeviceManager);

impl Dispatch<WlPointer, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_pointer::Event::Button {
            serial,
            state: WEnum::Value(wl_pointer::ButtonState::Pressed),
            ..
        } = event
        {
            state
                .shared
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .press = Some(serial);
        }
    }
}

impl Dispatch<WlDataOffer, OfferData> for State {
    fn event(
        state: &mut Self,
        offer: &WlDataOffer,
        event: wl_data_offer::Event,
        data: &OfferData,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_offer::Event::Offer { mime_type } => {
                data.mimes
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(mime_type);
            }
            wl_data_offer::Event::SourceActions {
                source_actions: WEnum::Value(source),
            } => {
                *data
                    .cannot_ask
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = source
                    .contains(DndAction::Copy | DndAction::Move)
                    && !source.contains(DndAction::Ask);
            }
            wl_data_offer::Event::Action {
                dnd_action: WEnum::Value(action),
            } => {
                let action = DropAction::from_wayland(action);
                *data.action.lock().unwrap_or_else(PoisonError::into_inner) = action;
                if let Some(current) = state.offer.as_mut()
                    && current.offer == *offer
                {
                    current.action = action;
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlDataDevice, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        connection: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_device::Event::Enter {
                serial,
                surface,
                x,
                y,
                id: Some(offer),
            } => {
                let entered = locked(&state.shared)
                    .windows
                    .iter()
                    .find(|w| w.surface == surface)
                    .map(|w| w.window);
                let Some(window) = entered else {
                    offer.destroy();
                    return;
                };
                let data = offer.data::<OfferData>();
                let files = data.is_some_and(|d| {
                    d.mimes
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .iter()
                        .any(|m| m == URI_LIST)
                });
                let action =
                    data.and_then(|d| *d.action.lock().unwrap_or_else(PoisonError::into_inner));
                if files {
                    offer.accept(serial, Some(URI_LIST.into()));
                    if offer.version() >= 3 {
                        // Ask unless a key says otherwise: KWin then picks
                        // Move for Shift and Copy for Ctrl (W-213).
                        offer.set_actions(
                            DndAction::Copy | DndAction::Move | DndAction::Ask,
                            DndAction::Ask,
                        );
                    }
                    state.emit(window, DndEvent::Entered { x, y });
                } else {
                    offer.accept(serial, None);
                }
                state.offer = Some(Offer {
                    window,
                    offer,
                    files,
                    action,
                    point: (x, y),
                });
            }
            wl_data_device::Event::Motion { x, y, .. } => {
                if let Some(current) = state.offer.as_mut() {
                    current.point = (x, y);
                    if current.files {
                        let window = current.window;
                        state.emit(window, DndEvent::Moved { x, y });
                    }
                }
            }
            wl_data_device::Event::Leave => {
                if let Some(current) = state.offer.take() {
                    current.offer.destroy();
                    if current.files {
                        state.emit(current.window, DndEvent::Left);
                    }
                }
            }
            wl_data_device::Event::Drop => {
                let Some(current) = state.offer.take() else {
                    return;
                };
                if !current.files {
                    current.offer.destroy();
                    return;
                }
                let Ok((mut reader, writer)) = io::pipe() else {
                    current.offer.destroy();
                    state.emit(current.window, DndEvent::Left);
                    return;
                };
                current.offer.receive(URI_LIST.into(), writer.as_fd());
                drop(writer);
                let _ = connection.flush();
                // The source writes into the pipe from its own process; read it
                // on a thread so this queue keeps dispatching meanwhile.
                let Some((sender, wake)) = state.listener(current.window) else {
                    current.offer.destroy();
                    return;
                };
                let flusher = connection.clone();
                let Offer {
                    offer,
                    action,
                    point: (x, y),
                    ..
                } = current;
                let cannot_ask = offer.data::<OfferData>().is_some_and(|data| {
                    *data
                        .cannot_ask
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                });
                let _ = thread::Builder::new()
                    .name("rustphin-drop".into())
                    .spawn(move || {
                        let mut body = Vec::new();
                        let _ = (&mut reader)
                            .take(crate::clipboard::OFFER_LIMIT)
                            .read_to_end(&mut body);
                        if offer.version() >= 3 && action.is_some() {
                            offer.finish();
                        }
                        offer.destroy();
                        let _ = flusher.flush();
                        let paths = paths_from_uri_list(&body);
                        if sender
                            .send(DndEvent::Dropped {
                                x,
                                y,
                                paths,
                                action: settled(action, cannot_ask),
                            })
                            .is_ok()
                        {
                            wake();
                        }
                    });
            }
            // Offered to us with the keyboard; the clipboard is read elsewhere.
            wl_data_device::Event::Selection { id: Some(offer) } => offer.destroy(),
            _ => {}
        }
    }

    event_created_child!(State, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, OfferData::default()),
    ]);
}

impl Dispatch<WlDataSource, Outgoing> for State {
    fn event(
        state: &mut Self,
        source: &WlDataSource,
        event: wl_data_source::Event,
        drag: &Outgoing,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_source::Event::Send { fd, .. } => {
                let mut file = std::fs::File::from(fd);
                let list = Arc::clone(&drag.list);
                // Offload pipe writes so a slow or stalled peer cannot block
                // the Wayland event queue when dragging large file lists.
                let _ = thread::Builder::new()
                    .name("rustphin-dnd-send".into())
                    .spawn(move || {
                        let _ = file.write_all(&list);
                    });
            }
            wl_data_source::Event::Action {
                dnd_action: WEnum::Value(action),
            } => {
                state.drag_action = DropAction::from_wayland(action);
            }
            wl_data_source::Event::DndFinished => {
                let action = state.drag_action.take();
                source.destroy();
                state.emit(drag.window, DndEvent::DragFinished { action });
            }
            wl_data_source::Event::Cancelled => {
                state.drag_action = None;
                source.destroy();
                state.emit(drag.window, DndEvent::DragCancelled);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
#[path = "dnd_tests.rs"]
mod tests;
