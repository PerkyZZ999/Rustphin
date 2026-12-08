//! The frame log and scroll benchmark of AGENTS.md on RUNE (R-101, D-019,
//! W-073g, W-085; a "preview" line for each quick preview, R-023): with `RUSTPHIN_FRAME_LOG` each opened folder logs a "first
//! entries" line, from asking for the listing to the frame that showed its
//! rows; with `RUSTPHIN_SCROLL_BENCH` the list also scrolls itself once a
//! folder of more than 1,000 entries has loaded, and every 1,200 frames a
//! "scroll benchmark result" line gives `rustphin_view::pane::frame_report`'s
//! verdict. With `RUSTPHIN_MOTION_BENCH` (docs/history/plans.md) the window instead
//! switches the view and the sort order every second on such a folder, each
//! change animated, and a "motion benchmark result" line gives the same
//! verdict. Lines go to stderr, as the Qt app writes them.

use std::{
    cell::{Cell, RefCell},
    time::Instant,
};

use rune::{Runtime, Spring, Tx};
use rustphin_core::SortKey;
use rustphin_view::{
    commands::{Action, PaneCommand},
    layout::ViewMode,
    pane::frame_report,
};

use crate::app::Ui;

/// How many frame intervals one benchmark verdict counts.
const BENCH_FRAMES: usize = 1200;
/// The benchmark's scrolling speed, points a second (a fast wheel).
const BENCH_SPEED: f32 = 3000.;

/// What is measured in one window.
#[derive(Default)]
pub struct Measure {
    /// Log the first entries of each opened folder.
    pub frame_log: bool,
    /// Scroll the list by itself and log the frame verdict.
    pub scroll_bench: bool,
    /// Switch the view and the sort order by itself and log the verdict.
    pub motion_bench: bool,
    glide: Cell<u32>,
    next_glide: Cell<f64>,
    last_frame: Cell<Option<Instant>>,
    intervals: RefCell<Vec<f64>>,
}

impl Measure {
    /// What the environment asks to measure.
    pub fn from_env() -> Self {
        let scroll_bench = std::env::var_os("RUSTPHIN_SCROLL_BENCH").is_some();
        let motion_bench = std::env::var_os("RUSTPHIN_MOTION_BENCH").is_some();
        Self {
            frame_log: scroll_bench
                || motion_bench
                || std::env::var_os("RUSTPHIN_FRAME_LOG").is_some(),
            scroll_bench,
            motion_bench,
            ..Self::default()
        }
    }

    /// Keeps the benchmark's list (the active pane's, keyed `list`) moving: a glide of a second, retargeted
    /// before it ends, so the list never rests.
    /// For the motion benchmark, gives the change the window makes next.
    pub fn poll(
        &self,
        clock: f64,
        loaded_rows: Option<usize>,
        list: &str,
        tx: &mut Tx,
    ) -> Option<Action> {
        if !(self.scroll_bench || self.motion_bench) || clock < self.next_glide.get() {
            return None;
        }
        if !loaded_rows.is_some_and(|rows| rows > 1000) {
            return None;
        }
        let glide = self.glide.get() + 1;
        self.glide.set(glide);
        self.next_glide.set(clock + 1.0);
        tx.wake_after(std::time::Duration::from_secs(1));
        if self.motion_bench {
            return Some(Action::Pane(motion_step(glide)));
        }
        // Both axes: the compact view scrolls sideways, the others down.
        let to = glide as f32 * BENCH_SPEED;
        tx.scroll_to_with(list, to, to, Spring::new(1.2, 0.0));
        None
    }

    /// A frame reached the screen at `at`: counts its interval for the
    /// benchmark.
    fn frame_drawn(&self, at: Instant) {
        if !(self.scroll_bench || self.motion_bench) || self.glide.get() == 0 {
            return;
        }
        // An idle gap (the list at rest between motions) is not a dropped
        // frame: it is left out.
        let last = self.last_frame.replace(Some(at));
        let Some(gap) = last.map(|last| at.duration_since(last).as_secs_f64() * 1e3) else {
            return;
        };
        if gap > 250.0 {
            return;
        }
        let mut intervals = self.intervals.borrow_mut();
        intervals.push(gap);
        if intervals.len() == BENCH_FRAMES {
            eprintln!(
                "rustphin: {} benchmark result: {}",
                if self.motion_bench {
                    "motion"
                } else {
                    "scroll"
                },
                frame_report(&intervals)
            );
            intervals.clear();
        }
    }
}

/// The motion benchmark's change number `step`: the three views and the
/// four sort orders in turn.
fn motion_step(step: u32) -> PaneCommand {
    const STEPS: [PaneCommand; 6] = [
        PaneCommand::Show(ViewMode::Icons),
        PaneCommand::SortBy(SortKey::Size),
        PaneCommand::Show(ViewMode::Compact),
        PaneCommand::SortBy(SortKey::Modified),
        PaneCommand::Show(ViewMode::Details),
        PaneCommand::SortBy(SortKey::Name),
    ];
    STEPS[step as usize % STEPS.len()]
}

/// After a frame reaches the screen: logs the first entries of a listing.
pub fn drawn(rt: &Runtime<Ui>) {
    let s = &rt.state;
    if !s.measure.frame_log {
        return;
    }
    s.measure.frame_drawn(Instant::now());
    if let Some((asked, bytes)) = crate::preview::answered(s) {
        eprintln!(
            "rustphin: preview: {:.1} ms to the frame showing it, {bytes} bytes",
            asked.elapsed().as_secs_f64() * 1e3,
        );
    }
    if let Some((asked, rows, loading)) = s.pane().answered() {
        eprintln!(
            "rustphin: first entries: {:.1} ms to the frame showing {rows} rows{}, own memory {} kB",
            asked.elapsed().as_secs_f64() * 1e3,
            if loading { " (still loading)" } else { "" },
            rustphin_platform::process::own_memory().unwrap_or(0) / 1024,
        );
    }
}
