//! Compositor blur behind a translucent window.
//!
//! RUNE asks for no blur on Wayland, and the legacy `org_kde_kwin_blur`
//! protocol its winit knows is no longer advertised by current KWin.
//! [`WaylandBlur`] asks for blur through `ext-background-effect-v1` instead,
//! on the toolkit's own Wayland connection (D-010, D-042).

use super::{SurfaceError, WindowSurface};
use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_compositor::WlCompositor, wl_region::WlRegion, wl_registry, wl_surface::WlSurface,
    },
};
use wayland_protocols::ext::background_effect::v1::client::{
    ext_background_effect_manager_v1::{self, ExtBackgroundEffectManagerV1},
    ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1,
};

#[path = "blur_watch.rs"]
mod watch;
pub use watch::BlurWatch;

/// Why a window has no background blur.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BlurError {
    /// Blur was turned off by configuration.
    #[error("background blur is disabled")]
    Disabled,
    /// The window is not a Wayland surface.
    #[error("background blur needs a Wayland window")]
    NotWayland,
    /// The compositor does not advertise usable background blur.
    #[error("the compositor does not currently offer background blur")]
    Unsupported,
    /// The toolkit connection cannot be safely monitored.
    #[error("background blur cannot be monitored on this display connection")]
    Unmonitorable,
    /// The compositor connection failed while asking for blur.
    #[error("asking the compositor for background blur failed: {0}")]
    Connection(String),
}

/// Requests blur of whatever is behind a window.
pub trait BackgroundBlur {
    /// Asks the compositor to blur the area behind the whole of `window`.
    ///
    /// On success the request stays attached to the window's surface. On
    /// failure the caller should draw an opaque background instead.
    fn enable(&self, window: &WindowSurface<'_>) -> Result<(), BlurError>;

    /// Watches the same compositor using an owned connection.
    ///
    /// Callers must stay opaque until support is confirmed and fall back on
    /// errors or channel closure. Dropping the watch stops its worker.
    fn watch(&self, window: &WindowSurface<'_>) -> Result<BlurWatch, BlurError>;
}

/// The fallback: never blurs, so callers use their opaque appearance.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoBlur;

impl BackgroundBlur for NoBlur {
    fn enable(&self, _: &WindowSurface<'_>) -> Result<(), BlurError> {
        Err(BlurError::Disabled)
    }

    fn watch(&self, _: &WindowSurface<'_>) -> Result<BlurWatch, BlurError> {
        Err(BlurError::Disabled)
    }
}

/// Blur through the `ext-background-effect-v1` Wayland protocol.
#[derive(Debug, Clone, Copy, Default)]
pub struct WaylandBlur;

#[derive(Default)]
struct State {
    blur_available: bool,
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
impl Dispatch<ExtBackgroundEffectManagerV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ExtBackgroundEffectManagerV1,
        event: ext_background_effect_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_background_effect_manager_v1::Event::Capabilities { flags } = event {
            state.blur_available =
                u32::from(flags) & ext_background_effect_manager_v1::Capability::Blur.bits() != 0;
        }
    }
}
delegate_noop!(State: ignore ExtBackgroundEffectSurfaceV1);
delegate_noop!(State: ignore WlCompositor);
delegate_noop!(State: ignore WlRegion);

impl BackgroundBlur for WaylandBlur {
    fn enable(&self, window: &WindowSurface<'_>) -> Result<(), BlurError> {
        let (connection, surface) = window.connect().map_err(surface_error)?;
        enable_on(connection, surface)
    }

    fn watch(&self, window: &WindowSurface<'_>) -> Result<BlurWatch, BlurError> {
        watch::start(window.display_ptr())
    }
}

fn surface_error(error: SurfaceError) -> BlurError {
    match error {
        SurfaceError::NotWayland => BlurError::NotWayland,
        SurfaceError::Handle(why) => BlurError::Connection(why),
    }
}

fn enable_on(connection: Connection, surface: WlSurface) -> Result<(), BlurError> {
    let connection_error = |error: &dyn std::fmt::Display| BlurError::Connection(error.to_string());
    let (globals, mut queue) =
        registry_queue_init::<State>(&connection).map_err(|e| connection_error(&e))?;
    let handle = queue.handle();

    let manager: ExtBackgroundEffectManagerV1 = globals
        .bind(&handle, 1..=1, ())
        .map_err(|_| BlurError::Unsupported)?;
    let mut state = State::default();
    queue
        .roundtrip(&mut state)
        .map_err(|e| connection_error(&e))?;
    // Asked also where blur is off for now: KWin applies it once it has it,
    // and an effect can be asked for a surface only once (W-200).
    let compositor: WlCompositor = globals
        .bind(&handle, 1..=4, ())
        .map_err(|e| connection_error(&e))?;

    let effect = manager.get_background_effect(&surface, &handle, ());
    let region = compositor.create_region(&handle, ());
    // The compositor clips the region to the surface, so this covers it at any size.
    region.add(0, 0, i32::MAX, i32::MAX);
    effect.set_blur_region(Some(&region));
    region.destroy();
    queue
        .roundtrip(&mut state)
        .map_err(|e| connection_error(&e))?;

    // The request stays attached while its protocol object exists. These wrappers refer
    // to a display the toolkit owns and may close first, so they are leaked
    // rather than dropped: a few small objects per window, never touched again.
    std::mem::forget((effect, manager, compositor, queue, connection));
    if state.blur_available {
        Ok(())
    } else {
        Err(BlurError::Unsupported)
    }
}

#[cfg(test)]
#[path = "blur_protocol_tests.rs"]
mod protocol_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_that_is_not_wayland_reads_as_no_wayland_blur() {
        assert_eq!(
            surface_error(SurfaceError::NotWayland),
            BlurError::NotWayland
        );
        assert_eq!(
            surface_error(SurfaceError::Handle("gone".into())),
            BlurError::Connection("gone".into())
        );
    }
}
