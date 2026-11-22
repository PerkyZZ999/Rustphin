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

use std::{
    io::{self, Read as _, Write as _},
    net::Shutdown,
    os::{fd::AsFd, unix::net::UnixStream},
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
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

/// Drag and drop for one window; dropping it stops listening.
pub struct Dnd {
    shared: Arc<Mutex<Shared>>,
    connection: Connection,
    stop: UnixStream,
    worker: Option<JoinHandle<()>>,
}

/// What the UI thread and the event thread share.
struct Shared {
    manager: WlDataDeviceManager,
    device: WlDataDevice,
    surface: WlSurface,
    queue: QueueHandle<State>,
    /// The serial of the latest button press on this window.
    press: Option<u32>,
    /// What the drag being made offers.
    outgoing: Vec<u8>,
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
        connection.flush().map_err(connection_error)?;
        let shared = Arc::new(Mutex::new(Shared {
            manager,
            device,
            surface: surface.clone(),
            queue: handle,
            press: None,
            outgoing: Vec::new(),
        }));
        let (sender, events) = flume::unbounded();
        let state = State {
            shared: shared.clone(),
            surface,
            sender,
            wake,
            offer: None,
            drag_action: None,
        };
        let (stop, cancelled) = UnixStream::pair().map_err(connection_error)?;
        let worker = thread::Builder::new()
            .name("rustphin-dnd".into())
            .spawn(move || run(queue, state, &cancelled))
            .map_err(connection_error)?;
        Ok((
            Self {
                shared,
                connection,
                stop,
                worker: Some(worker),
            },
            events,
        ))
    }

    /// Drags `paths` out of the window from the button press now held,
    /// offering `actions` (Copy, Move, or both; Wayland has no link action).
    pub fn drag_out(&self, paths: &[PathBuf], actions: &[DropAction]) -> Result<(), DndError> {
        let mut shared = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        let serial = shared.press.ok_or(DndError::NoPress)?;
        shared.outgoing = uri_list(paths).into_bytes();
        let source = shared.manager.create_data_source(&shared.queue, ());
        source.offer(URI_LIST.into());
        if source.version() >= 3 {
            let offered = actions
                .iter()
                .fold(DndAction::empty(), |all, a| all | a.to_wayland());
            source.set_actions(offered);
        }
        shared
            .device
            .start_drag(Some(&source), &shared.surface, None, serial);
        drop(shared);
        self.connection.flush().map_err(connection_error)
    }
}

impl Drop for Dnd {
    fn drop(&mut self) {
        let _ = self.stop.shutdown(Shutdown::Both);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// Dispatches our queue until `cancelled` is shut down, without ever reading
/// the toolkit's queues (libwayland routes each event to its own queue).
fn run(mut queue: EventQueue<State>, mut state: State, cancelled: &UnixStream) {
    loop {
        if queue.dispatch_pending(&mut state).is_err() || queue.flush().is_err() {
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

/// The offer a drag over this window holds, and the action last agreed on.
struct Offer {
    offer: WlDataOffer,
    files: bool,
    action: Option<DropAction>,
    point: (f64, f64),
}

struct State {
    shared: Arc<Mutex<Shared>>,
    surface: WlSurface,
    sender: flume::Sender<DndEvent>,
    wake: Arc<dyn Fn() + Send + Sync>,
    offer: Option<Offer>,
    /// The action the target of our own drag last chose.
    drag_action: Option<DropAction>,
}

impl State {
    fn emit(&self, event: DndEvent) {
        if self.sender.send(event).is_ok() {
            (self.wake)();
        }
    }
}

/// The types and action an offer announces before it enters.
#[derive(Default)]
struct OfferData {
    mimes: Mutex<Vec<String>>,
    action: Mutex<Option<DropAction>>,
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
                if surface != state.surface {
                    offer.destroy();
                    return;
                }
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
                        offer.set_actions(
                            DndAction::Copy | DndAction::Move | DndAction::Ask,
                            DndAction::Copy,
                        );
                    }
                    state.emit(DndEvent::Entered { x, y });
                } else {
                    offer.accept(serial, None);
                }
                state.offer = Some(Offer {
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
                        state.emit(DndEvent::Moved { x, y });
                    }
                }
            }
            wl_data_device::Event::Leave => {
                if let Some(current) = state.offer.take() {
                    current.offer.destroy();
                    if current.files {
                        state.emit(DndEvent::Left);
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
                    state.emit(DndEvent::Left);
                    return;
                };
                current.offer.receive(URI_LIST.into(), writer.as_fd());
                drop(writer);
                let _ = connection.flush();
                // The source writes into the pipe from its own process; read it
                // on a thread so this queue keeps dispatching meanwhile.
                let sender = state.sender.clone();
                let wake = state.wake.clone();
                let flusher = connection.clone();
                let Offer {
                    offer,
                    action,
                    point: (x, y),
                    ..
                } = current;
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
                                action,
                            })
                            .is_ok()
                        {
                            wake();
                        }
                    });
            }
            _ => {}
        }
    }

    event_created_child!(State, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, OfferData::default()),
    ]);
}

impl Dispatch<WlDataSource, ()> for State {
    fn event(
        state: &mut Self,
        source: &WlDataSource,
        event: wl_data_source::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_source::Event::Send { fd, .. } => {
                let bytes = state
                    .shared
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .outgoing
                    .clone();
                let mut file = std::fs::File::from(fd);
                let _ = file.write_all(&bytes);
            }
            wl_data_source::Event::Action {
                dnd_action: WEnum::Value(action),
            } => {
                state.drag_action = DropAction::from_wayland(action);
            }
            wl_data_source::Event::DndFinished => {
                let action = state.drag_action.take();
                source.destroy();
                state.emit(DndEvent::DragFinished { action });
            }
            wl_data_source::Event::Cancelled => {
                state.drag_action = None;
                source.destroy();
                state.emit(DndEvent::DragCancelled);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
#[path = "dnd_tests.rs"]
mod tests;
