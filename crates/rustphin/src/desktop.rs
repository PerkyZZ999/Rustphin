//! What each RUNE window asks of the Wayland desktop as it is created (D-042):
//! blur behind it with a watch on whether KWin keeps offering it, through
//! `rustphin_platform::wayland`. And drag and drop with other applications,
//! which RUNE carries (W-210).

use std::path::PathBuf;

use rune::{
    AppHandle, DragItem, DragOperation, DragOperations, DropFeedback, El, FileDragId, WindowHandle,
};
use rustphin_platform::wayland::{
    WindowSurface,
    blur::{BackgroundBlur, BlurError, BlurWatch, WaylandBlur},
};

use crate::app::Ui;

/// The desktop services of the window shown, and what they last said.
#[derive(Default)]
pub struct Desktop {
    blur_watch: Option<BlurWatch>,
    blur_changes: Option<flume::Receiver<Result<bool, BlurError>>>,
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
    pub action: Option<DragOperation>,
    /// The drag, to tell its source what an asked drop did.
    pub drag: Option<FileDragId>,
}

/// Services found for a new window, handed to its state.
struct Found {
    blur_watch: Option<BlurWatch>,
    blur_changes: Option<flume::Receiver<Result<bool, BlurError>>>,
}

/// Called for every window RUNE creates: asks for blur on its surface, then
/// gives the watch on it to the window's state.
pub fn on_window(handle: &AppHandle<Ui>, window: &WindowHandle) {
    // The surface is only used while the handle is lent.
    let found = window.with_raw_handle(|raw| match WindowSurface::of(&raw) {
        Ok(surface) => Some(services(handle, &surface)),
        Err(error) => {
            eprintln!("rustphin: {error}; no blur");
            None
        }
    });
    match found {
        Ok(Some(found)) => handle.update(move |s: &mut Ui, _| s.desktop.attach(found)),
        Ok(None) => {}
        Err(error) => eprintln!("rustphin: no window handle ({error})"),
    }
}

/// Asks for blur on `surface`.
fn services(handle: &AppHandle<Ui>, surface: &WindowSurface<'_>) -> Found {
    if let Err(error) = WaylandBlur.enable(surface) {
        eprintln!("rustphin: {error}");
    }
    let blur_watch = WaylandBlur
        .watch(surface)
        .map_err(|error| eprintln!("rustphin: {error}"))
        .ok();
    let blur_changes = blur_watch.as_ref().and_then(|watch| {
        let wake_handle = handle.clone();
        waking(watch.changes(), move || wake_handle.wake())
            .map_err(|error| eprintln!("rustphin: blur will not be followed: {error}"))
            .ok()
    });
    Found {
        blur_watch,
        blur_changes,
    }
}

/// `window` as the target of files dragged over it, from another application
/// or from Rustphin itself: a move, a copy, or a question when no key says
/// which (W-213).
pub fn takes_files(window: El) -> El {
    window
        .on_drop_files(|s: &mut Ui, paths, tx| {
            if let Some(point) = tx.drop_point() {
                s.desktop.dropped = Some(Dropped {
                    at: (point.window_x, point.window_y),
                    paths: paths.to_vec(),
                    action: settled(
                        tx.drop_operation(),
                        tx.drag_operations(),
                        tx.drag_mods().ctrl,
                    ),
                    drag: tx.drag_id(),
                });
            }
        })
        .drop_feedback(|_: &Ui, _| {
            DropFeedback::ask()
                .accepts(DragOperations::COPY | DragOperations::MOVE | DragOperations::ASK)
        })
        .on_drop_move(|s: &mut Ui, point, _| {
            s.desktop.drag_over = Some((point.window_x.into(), point.window_y.into()));
        })
        .on_drop_hover(|s: &mut Ui, over, tx| {
            s.desktop.drag_over = tx
                .drop_point()
                .filter(|_| over)
                .map(|point| (point.window_x.into(), point.window_y.into()));
        })
}

/// The action of a drop, given what its source `offered`. A source that
/// offers Copy and Move but not Ask (Qt's, so Dolphin's) makes KWin fall back
/// to Copy when no key is held: that Copy is a question too (W-221a), unless
/// Ctrl asked for it.
fn settled(
    action: Option<DragOperation>,
    offered: DragOperations,
    ctrl: bool,
) -> Option<DragOperation> {
    let cannot_ask = offered.contains(DragOperation::Move) && !offered.contains(DragOperation::Ask);
    action.filter(|&action| action != DragOperation::Copy || ctrl || !cannot_ask)
}

/// What a drag of `paths` out of a window carries; `None` for no files.
pub fn drag_of(s: &Ui, paths: Vec<PathBuf>) -> Option<DragItem> {
    // RUNE's picture of one entry is its row; several need their count.
    let picture = (paths.len() > 1).then(|| picture(s, paths.len())).flatten();
    (!paths.is_empty()).then(|| {
        let item = paths
            .into_iter()
            .fold(DragItem::new(), DragItem::file)
            .allow_move()
            .allow(DragOperation::Ask)
            .within_app();
        match picture {
            Some(picture) => item.image(picture),
            None => item,
        }
    })
}

/// The picture of `count` entries under the pointer (I-21).
fn picture(s: &Ui, count: usize) -> Option<rune::DragImage> {
    use crate::drag_picture::{Colours, SIZE, pixels};
    let srgb = &s.theme.srgb;
    let colours = Colours {
        card: (srgb.raised, srgb.text_disabled),
        badge: (srgb.button_primary, srgb.on_button),
    };
    let (width, height, rgba) = pixels(count, s.scale.get(), &colours);
    let picture = rune::DragImage::rgba(width, height, &rgba)?;
    Some(picture.size(SIZE.0, SIZE.1))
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
        changed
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
