//! Wayland services the interface toolkit does not offer, done on the
//! toolkit's own connection through a window's raw `wl_surface` (D-010,
//! D-042): blur behind the window ([`blur`]) and drag and drop with other
//! applications ([`dnd`]).
//!
//! RUNE hands out a window's `wl_surface` but not its `wl_display`;
//! [`WindowSurface::of`] recovers the display from the surface through
//! libwayland. Everything here opens event queues of its own on that
//! connection and never touches the toolkit's queues.

use std::{ffi::c_void, ptr::NonNull};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use wayland_backend::client::{Backend, ObjectId};
use wayland_client::{Connection, Proxy, protocol::wl_surface::WlSurface};

pub mod blur;
pub mod dnd;

/// Why a window's Wayland surface could not be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SurfaceError {
    /// The window is not a Wayland surface (X11, or no window).
    #[error("the window is not a Wayland surface")]
    NotWayland,
    /// The toolkit's handle could not be read or did not fit its connection.
    #[error("the window's Wayland surface cannot be used: {0}")]
    Handle(String),
}

/// A window's `wl_surface` and the `wl_display` it belongs to, both owned by
/// the toolkit. It borrows the window handle it came from (`'w`), so it
/// cannot outlive it: use it while the toolkit hands out the handle (RUNE's
/// `App::on_window`, inside `with_raw_handle`) and make a new one for every
/// window the toolkit creates.
#[derive(Debug)]
pub struct WindowSurface<'w> {
    display: NonNull<c_void>,
    surface: NonNull<c_void>,
    window: std::marker::PhantomData<&'w ()>,
}

impl<'w> WindowSurface<'w> {
    /// The Wayland surface behind `window`, for as long as it is borrowed.
    pub fn of(window: &'w dyn HasWindowHandle) -> Result<Self, SurfaceError> {
        let handle = window
            .window_handle()
            .map_err(|e| SurfaceError::Handle(e.to_string()))?;
        let RawWindowHandle::Wayland(raw) = handle.as_raw() else {
            return Err(SurfaceError::NotWayland);
        };
        let surface = raw.surface;
        // SAFETY: `surface` is the live `wl_surface` proxy of the window the
        // handle borrows; libwayland returns the display that proxy belongs to
        // without taking ownership of anything.
        let display = unsafe {
            // Linked or loaded at run time (RUNE's winit loads libwayland), the
            // macro finds the function either way.
            #[allow(unused_imports)]
            use wayland_sys::client::*;
            wayland_sys::ffi_dispatch!(
                wayland_sys::client::wayland_client_handle(),
                wl_proxy_get_display,
                surface.as_ptr().cast()
            )
        };
        let display = NonNull::new(display.cast::<c_void>())
            .ok_or_else(|| SurfaceError::Handle("the surface has no display".into()))?;
        Ok(Self {
            display,
            surface,
            window: std::marker::PhantomData,
        })
    }

    /// The toolkit's `wl_display`, borrowed.
    fn display_ptr(&self) -> NonNull<c_void> {
        self.display
    }

    /// A connection object over the toolkit's display, and the surface as a
    /// proxy on it. The display is never closed by what this returns.
    fn connect(&self) -> Result<(Connection, WlSurface), SurfaceError> {
        // SAFETY: `display` is the toolkit's live `wl_display` (see `of`); a
        // backend made from a foreign display never closes it, and libwayland
        // supports several event queues on one display.
        let backend = unsafe { Backend::from_foreign_display(self.display.as_ptr().cast()) };
        let connection = Connection::from_backend(backend);
        // SAFETY: `surface` is the live `wl_surface` proxy of the window, on the
        // display above.
        let id =
            unsafe { ObjectId::from_ptr(WlSurface::interface(), self.surface.as_ptr().cast()) }
                .map_err(|e| SurfaceError::Handle(e.to_string()))?;
        let surface =
            WlSurface::from_id(&connection, id).map_err(|e| SurfaceError::Handle(e.to_string()))?;
        Ok((connection, surface))
    }
}

#[cfg(test)]
mod tests {
    use raw_window_handle::{HandleError, WindowHandle, XcbWindowHandle};

    use super::*;

    struct X11Window;

    impl HasWindowHandle for X11Window {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            let raw = XcbWindowHandle::new(std::num::NonZeroU32::MIN);
            // SAFETY: the handle is never dereferenced; the test only inspects its variant.
            Ok(unsafe { WindowHandle::borrow_raw(raw.into()) })
        }
    }

    struct NoWindow;

    impl HasWindowHandle for NoWindow {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            Err(HandleError::Unavailable)
        }
    }

    #[test]
    fn a_window_that_is_not_wayland_is_refused() {
        assert_eq!(
            WindowSurface::of(&X11Window).err(),
            Some(SurfaceError::NotWayland)
        );
    }

    #[test]
    fn a_window_without_a_handle_says_why() {
        assert!(matches!(
            WindowSurface::of(&NoWindow),
            Err(SurfaceError::Handle(_))
        ));
    }
}
