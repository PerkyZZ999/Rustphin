//! Wayland pieces Rune does not offer on Linux, done on Rune's own connection
//! through the window's raw `wl_surface` (throwaway spike, W-173a):
//! background blur (`ext-background-effect-v1`) and drag and drop with other
//! applications (`wl_data_device`).

use std::{
    io::{Read, Write},
    os::fd::AsFd,
    sync::{Arc, Mutex},
};

use wayland_backend::client::{Backend, ObjectId};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_compositor::WlCompositor,
        wl_data_device::{self, WlDataDevice},
        wl_data_device_manager::{DndAction, WlDataDeviceManager},
        wl_data_offer::{self, WlDataOffer},
        wl_data_source::{self, WlDataSource},
        wl_pointer::{self, WlPointer},
        wl_region::WlRegion,
        wl_registry,
        wl_seat::WlSeat,
        wl_surface::WlSurface,
    },
};
use wayland_protocols::ext::background_effect::v1::client::{
    ext_background_effect_manager_v1::{self, ExtBackgroundEffectManagerV1},
    ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1,
};

#[link(name = "wayland-client")]
unsafe extern "C" {
    fn wl_proxy_get_display(proxy: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
}

/// Rune's connection and the window's surface, from the raw surface pointer.
pub fn borrow(surface: *mut std::ffi::c_void) -> Result<(Connection, WlSurface), String> {
    // SAFETY: `surface` is the live `wl_surface` proxy of a Rune window;
    // libwayland returns the display it belongs to.
    let display = unsafe { wl_proxy_get_display(surface) };
    // SAFETY: the display is winit's, alive while the window is; a backend made
    // from a foreign display never closes it.
    let backend = unsafe { Backend::from_foreign_display(display.cast()) };
    let connection = Connection::from_backend(backend);
    // SAFETY: the pointer is the window's live `wl_surface` on that display.
    let id = unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.cast()) }
        .map_err(|e| e.to_string())?;
    let surface = WlSurface::from_id(&connection, id).map_err(|e| e.to_string())?;
    Ok((connection, surface))
}

#[derive(Default)]
struct BlurState {
    available: bool,
}
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for BlurState {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<ExtBackgroundEffectManagerV1, ()> for BlurState {
    fn event(s: &mut Self, _: &ExtBackgroundEffectManagerV1, e: ext_background_effect_manager_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let ext_background_effect_manager_v1::Event::Capabilities { flags } = e {
            s.available = u32::from(flags) & ext_background_effect_manager_v1::Capability::Blur.bits() != 0;
        }
    }
}
delegate_noop!(BlurState: ignore ExtBackgroundEffectSurfaceV1);
delegate_noop!(BlurState: ignore WlCompositor);
delegate_noop!(BlurState: ignore WlRegion);

/// Asks the compositor to blur what is behind the whole surface.
pub fn blur(connection: &Connection, surface: &WlSurface) -> Result<(), String> {
    let (globals, mut queue) = registry_queue_init::<BlurState>(connection).map_err(|e| e.to_string())?;
    let qh = queue.handle();
    let manager: ExtBackgroundEffectManagerV1 =
        globals.bind(&qh, 1..=1, ()).map_err(|_| "no ext-background-effect-v1".to_owned())?;
    let mut state = BlurState::default();
    queue.roundtrip(&mut state).map_err(|e| e.to_string())?;
    if !state.available {
        return Err("the compositor offers no blur now".into());
    }
    let compositor: WlCompositor = globals.bind(&qh, 1..=4, ()).map_err(|e| e.to_string())?;
    let effect = manager.get_background_effect(surface, &qh, ());
    let region = compositor.create_region(&qh, ());
    region.add(0, 0, i32::MAX, i32::MAX);
    effect.set_blur_region(Some(&region));
    region.destroy();
    surface.commit();
    queue.roundtrip(&mut state).map_err(|e| e.to_string())?;
    std::mem::forget((effect, manager, compositor, queue));
    Ok(())
}

/// Drag and drop with other applications.
#[derive(Clone)]
pub struct Dnd {
    inner: Arc<Mutex<DndInner>>,
}

struct DndInner {
    device: Option<WlDataDevice>,
    manager: Option<WlDataDeviceManager>,
    surface: WlSurface,
    qh: QueueHandle<DndState>,
    /// The serial of the latest pointer button press on our surfaces.
    press_serial: Option<u32>,
    /// What a drag we started offers.
    outgoing: Vec<u8>,
    connection: Connection,
}

struct DndState {
    shared: Dnd,
    /// Paths dropped on the window, for the app to read.
    dropped: flume::Sender<Vec<String>>,
    wake: Arc<dyn Fn() + Send + Sync>,
    offer: Option<(WlDataOffer, u32)>,
}

#[derive(Default)]
pub struct OfferMimes(Mutex<Vec<String>>);

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for DndState {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
delegate_noop!(DndState: ignore WlDataDeviceManager);
delegate_noop!(DndState: ignore WlSeat);

impl Dispatch<WlPointer, ()> for DndState {
    fn event(s: &mut Self, _: &WlPointer, e: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_pointer::Event::Button { serial, state: WEnum::Value(wl_pointer::ButtonState::Pressed), .. } = e
            && let Ok(mut inner) = s.shared.inner.lock()
        {
            inner.press_serial = Some(serial);
        }
    }
}

impl Dispatch<WlDataOffer, OfferMimes> for DndState {
    fn event(_: &mut Self, _: &WlDataOffer, e: wl_data_offer::Event, mimes: &OfferMimes, _: &Connection, _: &QueueHandle<Self>) {
        if let wl_data_offer::Event::Offer { mime_type } = e
            && let Ok(mut m) = mimes.0.lock()
        {
            m.push(mime_type);
        }
    }
}

impl Dispatch<WlDataDevice, ()> for DndState {
    fn event(s: &mut Self, _: &WlDataDevice, e: wl_data_device::Event, _: &(), conn: &Connection, _: &QueueHandle<Self>) {
        match e {
            wl_data_device::Event::Enter { serial, id: Some(offer), x, y, .. } => {
                let mimes: Vec<String> = offer.data::<OfferMimes>().and_then(|m| m.0.lock().ok().map(|m| m.clone())).unwrap_or_default();
                eprintln!("spike: drag entered at {x:.0},{y:.0} offering {mimes:?}");
                if mimes.iter().any(|m| m == "text/uri-list") {
                    offer.accept(serial, Some("text/uri-list".into()));
                    if offer.version() >= 3 {
                        offer.set_actions(DndAction::Copy | DndAction::Move, DndAction::Copy);
                    }
                } else {
                    offer.accept(serial, None);
                }
                s.offer = Some((offer, serial));
            }
            wl_data_device::Event::Leave => {
                if let Some((offer, _)) = s.offer.take() {
                    offer.destroy();
                }
            }
            wl_data_device::Event::Drop => {
                let Some((offer, _)) = s.offer.take() else { return };
                let Ok((mut reader, writer)) = std::io::pipe() else { return };
                offer.receive("text/uri-list".into(), writer.as_fd());
                drop(writer);
                let _ = conn.flush();
                let sender = s.dropped.clone();
                let wake = s.wake.clone();
                let finish = offer.clone();
                std::thread::spawn(move || {
                    let mut text = String::new();
                    let _ = reader.read_to_string(&mut text);
                    let paths: Vec<String> = text.lines().filter(|l| !l.starts_with('#') && !l.is_empty()).map(str::to_owned).collect();
                    eprintln!("spike: dropped {} item(s): {paths:?}", paths.len());
                    let _ = sender.send(paths);
                    wake();
                    if finish.version() >= 3 {
                        finish.finish();
                    }
                    finish.destroy();
                });
            }
            _ => {}
        }
    }
    event_created_child!(DndState, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, OfferMimes::default()),
    ]);
}

impl Dispatch<WlDataSource, ()> for DndState {
    fn event(s: &mut Self, source: &WlDataSource, e: wl_data_source::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            wl_data_source::Event::Send { mime_type, fd } => {
                let bytes = s.shared.inner.lock().map(|i| i.outgoing.clone()).unwrap_or_default();
                let mut file = std::fs::File::from(fd);
                let _ = file.write_all(&bytes);
                eprintln!("spike: sent {} bytes as {mime_type}", bytes.len());
            }
            wl_data_source::Event::DndFinished => {
                eprintln!("spike: drag out finished (dropped and taken)");
                source.destroy();
            }
            wl_data_source::Event::Cancelled => {
                eprintln!("spike: drag out cancelled");
                source.destroy();
            }
            wl_data_source::Event::Action { dnd_action } => eprintln!("spike: drag out action {dnd_action:?}"),
            _ => {}
        }
    }
}

impl Dnd {
    /// Starts listening for drops on `surface` and for pointer presses (their
    /// serials start drags), on a queue of our own dispatched by a thread.
    pub fn start(connection: Connection, surface: WlSurface, wake: Arc<dyn Fn() + Send + Sync>) -> Result<(Dnd, flume::Receiver<Vec<String>>), String> {
        let (globals, mut queue) = registry_queue_init::<DndState>(&connection).map_err(|e| e.to_string())?;
        let qh = queue.handle();
        let seat: WlSeat = globals.bind(&qh, 1..=7, ()).map_err(|e| e.to_string())?;
        let manager: WlDataDeviceManager = globals.bind(&qh, 1..=3, ()).map_err(|e| e.to_string())?;
        let device = manager.get_data_device(&seat, &qh, ());
        let _pointer = seat.get_pointer(&qh, ());
        let dnd = Dnd {
            inner: Arc::new(Mutex::new(DndInner {
                device: Some(device),
                manager: Some(manager),
                surface,
                qh,
                press_serial: None,
                outgoing: Vec::new(),
                connection,
            })),
        };
        let (tx, rx) = flume::unbounded();
        let mut state = DndState { shared: dnd.clone(), dropped: tx, wake, offer: None };
        std::thread::spawn(move || {
            loop {
                if let Err(e) = queue.blocking_dispatch(&mut state) {
                    eprintln!("spike: dnd queue ended: {e}");
                    break;
                }
            }
        });
        Ok((dnd, rx))
    }

    /// Drags `uris` out of the window, from the press now held.
    pub fn drag_out(&self, uris: &[String]) -> Result<(), String> {
        let mut inner = self.inner.lock().map_err(|e| e.to_string())?;
        let serial = inner.press_serial.ok_or("no press serial yet")?;
        let (Some(manager), Some(device)) = (inner.manager.clone(), inner.device.clone()) else {
            return Err("no data device".into());
        };
        let mut list = String::new();
        for uri in uris {
            list.push_str(uri);
            list.push_str("\r\n");
        }
        inner.outgoing = list.into_bytes();
        let source = manager.create_data_source(&inner.qh, ());
        source.offer("text/uri-list".into());
        if source.version() >= 3 {
            source.set_actions(DndAction::Copy | DndAction::Move);
        }
        device.start_drag(Some(&source), &inner.surface, None, serial);
        inner.connection.flush().map_err(|e| e.to_string())?;
        eprintln!("spike: drag out started with serial {serial}");
        Ok(())
    }
}
