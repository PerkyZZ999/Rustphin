//! The frame log and scroll benchmark of AGENTS.md on RUNE (R-101, D-019,
//! W-073g, W-085): with `RUSTPHIN_FRAME_LOG` each opened folder logs a "first
//! entries" line, from asking for the listing to the frame that showed its
//! rows; with `RUSTPHIN_SCROLL_BENCH` the list also scrolls itself once a
//! folder of more than 1,000 entries has loaded, and every 1,200 frames a
//! "scroll benchmark result" line gives `rustphin_view::pane::frame_report`'s
//! verdict. Lines go to stderr, as the Qt app writes them.

use std::{
    cell::{Cell, RefCell},
    time::Instant,
};

use rune::{Runtime, Spring, Tx};
use rustphin_view::pane::frame_report;

use crate::{app::Ui, pane};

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
    glide: Cell<u32>,
    next_glide: Cell<f64>,
    frames: RefCell<Vec<Instant>>,
}

impl Measure {
    /// What the environment asks to measure.
    pub fn from_env() -> Self {
        let scroll_bench = std::env::var_os("RUSTPHIN_SCROLL_BENCH").is_some();
        Self {
            frame_log: scroll_bench || std::env::var_os("RUSTPHIN_FRAME_LOG").is_some(),
            scroll_bench,
            ..Self::default()
        }
    }

    /// Keeps the benchmark's list moving: a glide of a second, retargeted
    /// before it ends, so the list never rests.
    pub fn poll(&self, clock: f64, loaded_rows: Option<usize>, tx: &mut Tx) {
        if !self.scroll_bench || clock < self.next_glide.get() {
            return;
        }
        if loaded_rows.is_some_and(|rows| rows > 1000) {
            let glide = self.glide.get() + 1;
            self.glide.set(glide);
            self.next_glide.set(clock + 1.0);
            tx.scroll_to_with(
                pane::LIST,
                0.0,
                glide as f32 * BENCH_SPEED,
                Spring::new(1.2, 0.0),
            );
            tx.wake_after(std::time::Duration::from_secs(1));
        }
    }

    /// A frame reached the screen at `at`: counts its interval for the
    /// benchmark.
    fn frame_drawn(&self, at: Instant) {
        if !self.scroll_bench || self.glide.get() == 0 {
            return;
        }
        let mut frames = self.frames.borrow_mut();
        // An idle gap is not a dropped frame: count again from here.
        if frames
            .last()
            .is_some_and(|last| at.duration_since(*last).as_millis() > 250)
        {
            frames.clear();
        }
        frames.push(at);
        if frames.len() == BENCH_FRAMES + 1 {
            let intervals: Vec<f64> = frames
                .windows(2)
                .map(|pair| (pair[1] - pair[0]).as_secs_f64() * 1e3)
                .collect();
            eprintln!(
                "rustphin: scroll benchmark result: {}",
                frame_report(&intervals)
            );
            frames.clear();
        }
    }
}

/// After a frame reaches the screen: logs the first entries of a listing.
pub fn drawn(rt: &Runtime<Ui>) {
    let s = &rt.state;
    if !s.measure.frame_log {
        return;
    }
    s.measure.frame_drawn(Instant::now());
    if let Some((asked, rows, loading)) = s.pane.answered() {
        eprintln!(
            "rustphin: first entries: {:.1} ms to the frame showing {rows} rows{}, own memory {} kB",
            asked.elapsed().as_secs_f64() * 1e3,
            if loading { " (still loading)" } else { "" },
            rustphin_platform::process::own_memory().unwrap_or(0) / 1024,
        );
    }
}
