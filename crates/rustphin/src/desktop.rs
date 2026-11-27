//! What each RUNE window asks of the Wayland desktop as it is created (D-042):
//! blur behind it with a watch on whether KWin keeps offering it, and drag and
//! drop with other applications, all through `rustphin_platform::wayland`.

use std::{path::PathBuf, sync::Arc};

use rune::{AppHandle, WindowHandle};
use rustphin_platform::wayland::{
    WindowSurface,
    blur::{BackgroundBlur, BlurError, BlurWatch, WaylandBlur},
    dnd::{Dnd, DndEvent},
};

use crate::app::Ui;

/// The desktop services of the window shown, and what they last said.
#[derive(Default)]
pub struct Desktop {
    blur_watch: Option<BlurWatch>,
    blur_changes: Option<flume::Receiver<Result<bool, BlurError>>>,
    dnd: Option<Dnd>,
    dnd_events: Option<flume::Receiver<DndEvent>>,
    /// KWin offers blur behind the window now; until it says so the window
    /// is solid (R-109).
    pub blur_offered: bool,
    /// Where a drag of files is over the window, in window points.
    pub drag_over: Option<(f64, f64)>,
    /// Files dropped on the window, waiting for the window to take them.
    pub dropped: Option<Dropped>,
    /// The folder row or place under a drag of files, outlined.
    pub drop_on: Option<crate::target::Target>,
    /// Where the drag rests, to open the folder under it.
    pub spring: rustphin_view::spring_load::SpringLoad,
}

/// Files dropped on the window.
#[derive(Debug, Clone, PartialEq)]
pub struct Dropped {
    /// Where, in window points.
    pub at: (f32, f32),
    /// The files.
    pub paths: Vec<PathBuf>,
    /// What the drop should do; `None` asks.
    pub action: Option<rustphin_platform::wayland::dnd::DropAction>,
}

/// Services found for a new window, handed to its state.
struct Found {
    blur_watch: Option<BlurWatch>,
    blur_changes: Option<flume::Receiver<Result<bool, BlurError>>>,
    dnd: Option<(Dnd, flume::Receiver<DndEvent>)>,
}

/// Called for every window RUNE creates: asks for blur and starts drag and
/// drop on its surface, then gives them to the window's state.
pub fn on_window(handle: &AppHandle<Ui>, window: &WindowHandle) {
    // The surface is only used while the handle is lent.
    let found = window.with_raw_handle(|raw| match WindowSurface::of(&raw) {
        Ok(surface) => Some(services(handle, &surface)),
        Err(error) => {
            eprintln!("rustphin: {error}; no blur or drag and drop");
            None
        }
    });
    match found {
        Ok(Some(found)) => handle.update(move |s: &mut Ui, _| s.desktop.attach(found)),
        Ok(None) => {}
        Err(error) => eprintln!("rustphin: no window handle ({error})"),
    }
}

/// Asks for blur and starts drag and drop on `surface`.
fn services(handle: &AppHandle<Ui>, surface: &WindowSurface<'_>) -> Found {
    if let Err(error) = WaylandBlur.enable(surface) {
        eprintln!("rustphin: {error}");
    }
    let blur_watch = WaylandBlur
        .watch(surface)
        .map_err(|error| eprintln!("rustphin: {error}"))
        .ok();
    let wake_handle = handle.clone();
    let blur_changes = blur_watch.as_ref().and_then(|watch| {
        let wake_handle = handle.clone();
        waking(watch.changes(), move || wake_handle.wake())
            .map_err(|error| eprintln!("rustphin: blur will not be followed: {error}"))
            .ok()
    });
    let dnd = Dnd::start(surface, Arc::new(move || wake_handle.wake()))
        .map_err(|error| eprintln!("rustphin: {error}"))
        .ok();
    Found {
        blur_watch,
        blur_changes,
        dnd,
    }
}

/// Passes `news` on, waking the window for each: it draws only when woken,
/// so blur coming or going showed at the next input (W-200). Ends with the
/// sender.
fn waking<T: Send + 'static>(
    news: flume::Receiver<T>,
    wake: impl Fn() + Send + 'static,
) -> std::io::Result<flume::Receiver<T>> {
    let (send, woken) = flume::unbounded();
    std::thread::Builder::new()
        .name("rustphin-woken".into())
        .spawn(move || {
            for item in news.iter() {
                if send.send(item).is_err() {
                    break;
                }
                wake();
            }
        })?;
    Ok(woken)
}

impl Desktop {
    fn attach(&mut self, found: Found) {
        self.blur_changes = found.blur_changes;
        self.blur_watch = found.blur_watch;
        if let Some((dnd, events)) = found.dnd {
            self.dnd = Some(dnd);
            self.dnd_events = Some(events);
        }
    }

    /// Takes what the desktop said since the last frame; true when the view
    /// must change.
    pub fn take_events(&mut self) -> bool {
        let mut changed = false;
        if let Some(changes) = &self.blur_changes {
            for change in changes.try_iter() {
                let offered = change.unwrap_or(false);
                changed |= offered != self.blur_offered;
                self.blur_offered = offered;
            }
        }
        if let Some(events) = &self.dnd_events {
            for event in events.try_iter() {
                changed = true;
                match event {
                    DndEvent::Entered { x, y } | DndEvent::Moved { x, y } => {
                        self.drag_over = Some((x, y));
                    }
                    DndEvent::Left => self.drag_over = None,
                    DndEvent::Dropped {
                        x,
                        y,
                        paths,
                        action,
                    } => {
                        self.drag_over = None;
                        self.dropped = Some(Dropped {
                            at: (x as f32, y as f32),
                            paths,
                            action,
                        });
                    }
                    DndEvent::DragFinished { .. } | DndEvent::DragCancelled => {}
                }
            }
        }
        changed
    }

    /// Drags `paths` out of the window from the press held now.
    pub fn drag_out(&self, paths: &[PathBuf]) {
        use rustphin_platform::wayland::dnd::DropAction;
        if let Some(dnd) = &self.dnd
            && let Err(error) = dnd.drag_out(
                paths,
                &[DropAction::Copy, DropAction::Move, DropAction::Ask],
            )
        {
            eprintln!("rustphin: {error}");
        }
    }
}

#[cfg(test)]
mod waking_tests {
    #![allow(clippy::unwrap_used)]

    use std::time::Duration;

    #[test]
    fn news_from_the_desktop_wakes_the_window() {
        let (send, news) = flume::unbounded();
        let (woke, wakes) = flume::unbounded();
        let passed = super::waking(news, move || {
            let _ = woke.send(());
        })
        .unwrap();
        send.send(true).unwrap();
        wakes.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(passed.try_recv(), Ok(true), "there to take once woken");
    }
}
