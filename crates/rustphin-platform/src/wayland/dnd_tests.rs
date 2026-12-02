//! Drag and drop against an in-process compositor; no desktop or socket path.

#![allow(clippy::unwrap_used)]

use std::{
    os::unix::net::UnixStream,
    path::PathBuf,
    sync::{Arc, Mutex},
    thread::{self, JoinHandle},
    time::Duration,
};

use rustix::event::{PollFd, PollFlags, poll};
use wayland_client::globals::registry_queue_init;
use wayland_server::{
    Client, DataInit, Dispatch, Display, DisplayHandle, GlobalDispatch, New, Resource,
    protocol::{
        wl_compositor::{self, WlCompositor},
        wl_data_device::{self, WlDataDevice},
        wl_data_device_manager::{self, DndAction as Action, WlDataDeviceManager},
        wl_data_offer::{self, WlDataOffer},
        wl_data_source::{self, WlDataSource},
        wl_pointer::{self, WlPointer},
        wl_seat::{self, WlSeat},
        wl_surface::{self, WlSurface},
    },
};

use std::os::unix::ffi::OsStrExt as _;

use super::*;

/// What the client asked the compositor, in order.
#[derive(Debug, Clone, PartialEq)]
enum Seen {
    Accept(Option<String>),
    Actions { offered: u32, preferred: u32 },
    Finish,
    SourceOffers(String),
    SourceActions(u32),
    StartDrag { serial: u32, on_first_surface: bool },
}

#[derive(Default)]
struct Compositor {
    surfaces: Vec<WlSurface>,
    devices: Vec<WlDataDevice>,
    pointers: Vec<WlPointer>,
    sources: Vec<WlDataSource>,
    seen: Arc<Mutex<Vec<Seen>>>,
    /// The bytes the next offer gives when the client asks for them.
    body: Vec<u8>,
}

macro_rules! global {
    ($interface:ty, $version:expr) => {
        impl GlobalDispatch<$interface, ()> for Compositor {
            fn bind(
                state: &mut Self,
                _: &DisplayHandle,
                _: &Client,
                resource: New<$interface>,
                _: &(),
                init: &mut DataInit<'_, Self>,
            ) {
                let bound = init.init(resource, ());
                state.bound(&bound);
            }
        }
    };
}

trait Bound<T> {
    fn bound(&mut self, _: &T) {}
}
impl Bound<WlCompositor> for Compositor {}
impl Bound<WlDataDeviceManager> for Compositor {}
impl Bound<WlSeat> for Compositor {
    fn bound(&mut self, seat: &WlSeat) {
        seat.capabilities(wl_seat::Capability::Pointer);
    }
}
global!(WlCompositor, 4);
global!(WlDataDeviceManager, 3);
global!(WlSeat, 7);

impl Dispatch<WlCompositor, ()> for Compositor {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &WlCompositor,
        request: wl_compositor::Request,
        _: &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        if let wl_compositor::Request::CreateSurface { id } = request {
            state.surfaces.push(init.init(id, ()));
        }
    }
}

impl Dispatch<WlSurface, ()> for Compositor {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &WlSurface,
        _: wl_surface::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }
}

impl Dispatch<WlSeat, ()> for Compositor {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &WlSeat,
        request: wl_seat::Request,
        _: &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        if let wl_seat::Request::GetPointer { id } = request {
            state.pointers.push(init.init(id, ()));
        }
    }
}

impl Dispatch<WlPointer, ()> for Compositor {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &WlPointer,
        _: wl_pointer::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }
}

impl Dispatch<WlDataDeviceManager, ()> for Compositor {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &WlDataDeviceManager,
        request: wl_data_device_manager::Request,
        _: &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        match request {
            wl_data_device_manager::Request::GetDataDevice { id, .. } => {
                state.devices.push(init.init(id, ()));
            }
            wl_data_device_manager::Request::CreateDataSource { id } => {
                state.sources.push(init.init(id, ()));
            }
            _ => {}
        }
    }
}

impl Dispatch<WlDataDevice, ()> for Compositor {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &WlDataDevice,
        request: wl_data_device::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        if let wl_data_device::Request::StartDrag { origin, serial, .. } = request {
            let on_first_surface = state.surfaces.first() == Some(&origin);
            state.seen.lock().unwrap().push(Seen::StartDrag {
                serial,
                on_first_surface,
            });
        }
    }
}

impl Dispatch<WlDataSource, ()> for Compositor {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &WlDataSource,
        request: wl_data_source::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        let mut seen = state.seen.lock().unwrap();
        match request {
            wl_data_source::Request::Offer { mime_type } => {
                seen.push(Seen::SourceOffers(mime_type))
            }
            wl_data_source::Request::SetActions { dnd_actions } => {
                seen.push(Seen::SourceActions(
                    dnd_actions.into_result().unwrap().bits(),
                ));
            }
            _ => {}
        }
    }
}

impl Dispatch<WlDataOffer, ()> for Compositor {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &WlDataOffer,
        request: wl_data_offer::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        match request {
            wl_data_offer::Request::Accept { mime_type, .. } => {
                state.seen.lock().unwrap().push(Seen::Accept(mime_type));
            }
            wl_data_offer::Request::SetActions {
                dnd_actions,
                preferred_action,
            } => state.seen.lock().unwrap().push(Seen::Actions {
                offered: dnd_actions.into_result().unwrap().bits(),
                preferred: preferred_action.into_result().unwrap().bits(),
            }),
            wl_data_offer::Request::Receive { fd, .. } => {
                let mut file = std::fs::File::from(fd);
                file.write_all(&state.body).unwrap();
            }
            wl_data_offer::Request::Finish => state.seen.lock().unwrap().push(Seen::Finish),
            _ => {}
        }
    }
}

/// Something the test asks the compositor to do.
type Step = Box<dyn FnOnce(&mut Compositor, &DisplayHandle) + Send>;

struct Server {
    steps: flume::Sender<Option<Step>>,
    wake: UnixStream,
    thread: Option<JoinHandle<()>>,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Server {
    fn start(socket: UnixStream) -> Self {
        let (wake, woken) = UnixStream::pair().unwrap();
        let (steps, incoming) = flume::unbounded::<Option<Step>>();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut state = Compositor {
            seen: seen.clone(),
            ..Compositor::default()
        };
        let thread = thread::spawn(move || {
            let mut display = Display::<Compositor>::new().unwrap();
            let mut handle = display.handle();
            handle.create_global::<Compositor, WlCompositor, _>(4, ());
            handle.create_global::<Compositor, WlSeat, _>(7, ());
            handle.create_global::<Compositor, WlDataDeviceManager, _>(3, ());
            handle.insert_client(socket, Arc::new(())).unwrap();
            loop {
                let mut fds = [
                    PollFd::new(&display, PollFlags::IN),
                    PollFd::new(&woken, PollFlags::IN),
                ];
                poll(&mut fds, None).unwrap();
                if !fds[1].revents().is_empty() {
                    (&woken).read_exact(&mut [0]).unwrap();
                    match incoming.recv().unwrap() {
                        None => break,
                        Some(step) => step(&mut state, &handle),
                    }
                }
                display.dispatch_clients(&mut state).unwrap();
                display.flush_clients().unwrap();
            }
        });
        Self {
            steps,
            wake,
            thread: Some(thread),
            seen,
        }
    }

    fn step(&self, step: impl FnOnce(&mut Compositor, &DisplayHandle) + Send + 'static) {
        self.steps.send(Some(Box::new(step))).unwrap();
        (&self.wake).write_all(&[1]).unwrap();
    }

    /// Waits until the compositor has seen `count` requests.
    fn seen(&self, count: usize) -> Vec<Seen> {
        for _ in 0..500 {
            // Nudge the server so it dispatches what the client sent.
            self.step(|_, _| {});
            let seen = self.seen.lock().unwrap().clone();
            if seen.len() >= count {
                return seen;
            }
            thread::sleep(Duration::from_millis(2));
        }
        self.seen.lock().unwrap().clone()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.steps.send(None);
        let _ = (&self.wake).write_all(&[1]);
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

#[derive(Default)]
struct Window;
wayland_client::delegate_noop!(Window: ignore wayland_client::protocol::wl_compositor::WlCompositor);
wayland_client::delegate_noop!(Window: ignore wayland_client::protocol::wl_surface::WlSurface);
impl wayland_client::Dispatch<wayland_client::protocol::wl_registry::WlRegistry, GlobalListContents>
    for Window
{
    fn event(
        _: &mut Self,
        _: &wayland_client::protocol::wl_registry::WlRegistry,
        _: wayland_client::protocol::wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

/// A connected window: the server, its drag and drop and its events.
fn window(surfaces: usize) -> (Server, Dnd, flume::Receiver<DndEvent>) {
    let (client, server) = UnixStream::pair().unwrap();
    let server = Server::start(server);
    let connection = Connection::from_socket(client).unwrap();
    let (globals, mut queue) = registry_queue_init::<Window>(&connection).unwrap();
    let handle = queue.handle();
    let compositor: wayland_client::protocol::wl_compositor::WlCompositor =
        globals.bind(&handle, 1..=4, ()).unwrap();
    let made: Vec<_> = (0..surfaces)
        .map(|_| compositor.create_surface(&handle, ()))
        .collect();
    queue.roundtrip(&mut Window).unwrap();
    let (dnd, events) = Dnd::start_on(connection, made[0].clone(), Arc::new(|| {})).unwrap();
    // Let the compositor see the data device and pointer.
    server.seen(0);
    (server, dnd, events)
}

fn next(events: &flume::Receiver<DndEvent>) -> DndEvent {
    events.recv_timeout(Duration::from_secs(5)).unwrap()
}

/// Offers a drag of `mimes` entering surface `on` at (10, 20).
fn offer_drag(server: &Server, mimes: &[&str], on: usize, action: Option<Action>) {
    offer_drag_from(server, mimes, on, action.map(|action| (action, action)));
}

/// [`offer_drag`] from a source offering the first actions, of which the
/// compositor chose the second.
fn offer_drag_from(server: &Server, mimes: &[&str], on: usize, actions: Option<(Action, Action)>) {
    let mimes: Vec<String> = mimes.iter().map(|m| (*m).to_owned()).collect();
    server.step(move |state, handle| {
        let device = state.devices[0].clone();
        let client = device.client().unwrap();
        let offer = client
            .create_resource::<WlDataOffer, (), Compositor>(handle, 3, ())
            .unwrap();
        device.data_offer(&offer);
        for mime in &mimes {
            offer.offer(mime.clone());
        }
        if let Some((source, chosen)) = actions {
            offer.source_actions(source);
            offer.action(chosen);
        }
        device.enter(40, &state.surfaces[on], 10.0, 20.0, Some(&offer));
    });
}

#[test]
fn a_file_drag_over_the_window_is_accepted_and_its_drop_gives_the_paths() {
    let (server, _dnd, events) = window(1);
    offer_drag(&server, &["text/plain", URI_LIST], 0, Some(Action::Copy));
    assert_eq!(next(&events), DndEvent::Entered { x: 10.0, y: 20.0 });
    server.step(|state, _| state.devices[0].motion(5, 30.0, 40.0));
    assert_eq!(next(&events), DndEvent::Moved { x: 30.0, y: 40.0 });
    server.step(|state, _| {
        state.body = b"file:///tmp/a%20b.txt\r\nfile:///tmp/%FF\r\n".to_vec();
        state.devices[0].drop();
    });
    assert_eq!(
        next(&events),
        DndEvent::Dropped {
            x: 30.0,
            y: 40.0,
            paths: vec![
                PathBuf::from("/tmp/a b.txt"),
                PathBuf::from(std::ffi::OsStr::from_bytes(b"/tmp/\xff")),
            ],
            action: Some(DropAction::Copy),
        }
    );
    let seen = server.seen(3);
    assert_eq!(seen[0], Seen::Accept(Some(URI_LIST.into())));
    assert_eq!(
        seen[1],
        Seen::Actions {
            offered: (Action::Copy | Action::Move | Action::Ask).bits(),
            preferred: Action::Ask.bits(),
        }
    );
    assert!(
        seen.contains(&Seen::Finish),
        "the drop is finished: {seen:?}"
    );
}

/// W-221a: Dolphin's drags offer Copy and Move but not Ask, so KWin falls
/// back to Copy when no key is held, the same answer as for Ctrl. Such a
/// drop asks, as one from a source that can ask does; Shift's Move and a
/// source that only copies stay as they are.
#[test]
fn a_copy_chosen_for_want_of_asking_is_asked_about() {
    let dropped = |source: Action, chosen: Action| {
        let (server, _dnd, events) = window(1);
        offer_drag_from(&server, &[URI_LIST], 0, Some((source, chosen)));
        next(&events);
        server.step(|state, _| {
            state.body = b"file:///tmp/a\r\n".to_vec();
            state.devices[0].drop();
        });
        match next(&events) {
            DndEvent::Dropped { action, .. } => action,
            other => panic!("{other:?}"),
        }
    };
    let both = Action::Copy | Action::Move;
    assert_eq!(dropped(both, Action::Copy), Some(DropAction::Ask));
    assert_eq!(dropped(both, Action::Move), Some(DropAction::Move));
    assert_eq!(dropped(Action::Copy, Action::Copy), Some(DropAction::Copy));
    assert_eq!(
        dropped(both | Action::Ask, Action::Copy),
        Some(DropAction::Copy),
        "a source that can ask was told Copy by a key"
    );
}

#[test]
fn a_drag_without_files_is_refused_and_not_reported() {
    let (server, _dnd, events) = window(1);
    offer_drag(&server, &["text/plain"], 0, None);
    assert_eq!(server.seen(1), vec![Seen::Accept(None)]);
    server.step(|state, _| state.devices[0].leave());
    server.seen(1);
    assert!(events.recv_timeout(Duration::from_millis(100)).is_err());
}

#[test]
fn a_drag_over_another_window_is_left_to_it() {
    let (server, _dnd, events) = window(2);
    offer_drag(&server, &[URI_LIST], 1, None);
    server.seen(0);
    assert!(events.recv_timeout(Duration::from_millis(100)).is_err());
    assert!(server.seen.lock().unwrap().is_empty());
}

#[test]
fn a_drag_that_leaves_is_reported_as_left() {
    let (server, _dnd, events) = window(1);
    offer_drag(&server, &[URI_LIST], 0, None);
    assert_eq!(next(&events), DndEvent::Entered { x: 10.0, y: 20.0 });
    server.step(|state, _| state.devices[0].leave());
    assert_eq!(next(&events), DndEvent::Left);
}

#[test]
fn a_drag_out_needs_a_press_on_the_window() {
    let (_server, dnd, _events) = window(1);
    assert_eq!(
        dnd.drag_out(&[PathBuf::from("/tmp/a")], &[DropAction::Copy]),
        Err(DndError::NoPress)
    );
}

#[test]
fn a_drag_out_starts_from_the_press_and_gives_the_uri_list() {
    let (server, dnd, events) = window(1);
    server.step(|state, _| {
        state.pointers[0].button(77, 0, 0x110, wl_pointer::ButtonState::Pressed);
    });
    // Wait until the press reached the client.
    let mut started = Err(DndError::NoPress);
    for _ in 0..500 {
        started = dnd.drag_out(
            &[PathBuf::from("/tmp/a b"), PathBuf::from("/tmp/c")],
            &[DropAction::Copy, DropAction::Move, DropAction::Ask],
        );
        if started != Err(DndError::NoPress) {
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(started, Ok(()));
    let seen = server.seen(3);
    assert_eq!(
        seen,
        vec![
            Seen::SourceOffers(URI_LIST.into()),
            Seen::SourceActions((Action::Copy | Action::Move | Action::Ask).bits()),
            Seen::StartDrag {
                serial: 77,
                on_first_surface: true,
            },
        ]
    );
    let (mut reader, writer) = std::io::pipe().unwrap();
    let writer = Arc::new(Mutex::new(Some(writer)));
    server.step(move |state, _| {
        let fd = writer.lock().unwrap().take().unwrap();
        state.sources[0].send(URI_LIST.into(), std::os::fd::OwnedFd::from(fd).as_fd());
        state.sources[0].action(Action::Move);
        state.sources[0].dnd_drop_performed();
        state.sources[0].dnd_finished();
    });
    assert_eq!(
        next(&events),
        DndEvent::DragFinished {
            action: Some(DropAction::Move)
        }
    );
    let mut body = String::new();
    reader.read_to_string(&mut body).unwrap();
    assert_eq!(body, "file:///tmp/a%20b\r\nfile:///tmp/c\r\n");
}

#[test]
fn a_cancelled_drag_out_is_reported() {
    let (server, dnd, events) = window(1);
    server.step(|state, _| {
        state.pointers[0].button(5, 0, 0x110, wl_pointer::ButtonState::Pressed);
    });
    for _ in 0..500 {
        if dnd
            .drag_out(&[PathBuf::from("/tmp/a")], &[DropAction::Copy])
            .is_ok()
        {
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    server.seen(3);
    server.step(|state, _| state.sources[0].cancelled());
    assert_eq!(next(&events), DndEvent::DragCancelled);
}

#[test]
fn actions_read_from_wayland_prefer_asking_then_moving() {
    assert_eq!(
        DropAction::from_wayland(DndAction::Copy | DndAction::Ask),
        Some(DropAction::Ask)
    );
    assert_eq!(
        DropAction::from_wayland(DndAction::Copy | DndAction::Move),
        Some(DropAction::Move)
    );
    assert_eq!(DropAction::from_wayland(DndAction::empty()), None);
}

/// W-206: closing a window destroyed its data device on this side alone.
/// The compositor's next offer to it was then discarded, id and all, and the
/// one after broke the connection: Rustphin exited as its next window opened.
#[test]
fn closing_a_window_leaves_the_connection_able_to_take_offers() {
    let (client, socket) = UnixStream::pair().unwrap();
    let server = Server::start(socket);
    let toolkit = Connection::from_socket(client).unwrap();
    let (globals, mut queue) = registry_queue_init::<Window>(&toolkit).unwrap();
    let handle = queue.handle();
    let compositor: wayland_client::protocol::wl_compositor::WlCompositor =
        globals.bind(&handle, 1..=4, ()).unwrap();
    let mut windows = Vec::new();
    for _ in 0..3 {
        let surface = compositor.create_surface(&handle, ());
        queue.roundtrip(&mut Window).unwrap();
        let window = WindowSurface {
            display: std::ptr::NonNull::new(toolkit.backend().display_ptr().cast()).unwrap(),
            surface: std::ptr::NonNull::new(surface.id().as_ptr().cast()).unwrap(),
            window: std::marker::PhantomData,
        };
        let (dnd, events) = Dnd::start(&window, Arc::new(|| {})).unwrap();
        server.seen(0);
        // As KWin does when a window takes the keyboard: the selection is
        // offered to each data device of the client.
        server.step(|state, handle| {
            for device in &state.devices {
                let offer = device
                    .client()
                    .unwrap()
                    .create_resource::<WlDataOffer, (), Compositor>(handle, 3, ())
                    .unwrap();
                device.data_offer(&offer);
                device.selection(Some(&offer));
            }
        });
        queue.roundtrip(&mut Window).unwrap();
        // Kept to the test's end: only the window's services are dropped.
        windows.push((surface, events));
        drop(dnd);
    }
}

#[test]
fn windows_sharing_the_device_each_get_their_own_drags() {
    let (client, socket) = UnixStream::pair().unwrap();
    let server = Server::start(socket);
    let connection = Connection::from_socket(client).unwrap();
    let (globals, mut queue) = registry_queue_init::<Window>(&connection).unwrap();
    let handle = queue.handle();
    let compositor: wayland_client::protocol::wl_compositor::WlCompositor =
        globals.bind(&handle, 1..=4, ()).unwrap();
    let first = compositor.create_surface(&handle, ());
    let second = compositor.create_surface(&handle, ());
    queue.roundtrip(&mut Window).unwrap();
    let start = |surface: &wayland_client::protocol::wl_surface::WlSurface| {
        Dnd::start_on(connection.clone(), surface.clone(), Arc::new(|| {})).unwrap()
    };
    let (one, one_hears) = start(&first);
    let (two, two_hears) = start(&second);
    server.seen(0);
    offer_drag(&server, &[URI_LIST], 1, None);
    assert_eq!(next(&two_hears), DndEvent::Entered { x: 10.0, y: 20.0 });
    assert!(one_hears.is_empty(), "not the other window's");
    server.step(|state, _| state.devices[0].leave());
    assert_eq!(next(&two_hears), DndEvent::Left);

    // The second closed, then every window, then one opened again.
    drop(two);
    offer_drag(&server, &[URI_LIST], 0, None);
    assert_eq!(next(&one_hears), DndEvent::Entered { x: 10.0, y: 20.0 });
    server.step(|state, _| state.devices[0].leave());
    assert_eq!(next(&one_hears), DndEvent::Left);
    drop(one);
    let (_again, hears) = start(&first);
    offer_drag(&server, &[URI_LIST], 0, None);
    assert_eq!(next(&hears), DndEvent::Entered { x: 10.0, y: 20.0 });
}
