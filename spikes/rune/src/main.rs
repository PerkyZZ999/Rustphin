//! W-173a spike: Rustphin's details list on Rune (throwaway; RUNE_MIGRATION_PLAN.md).
//!
//! `rune-spike <folder> [--scroll] [--resort] [--close]` opens a translucent,
//! blurred window listing the folder through `rustphin-core`, measures the
//! frame that shows the first entries and a re-sort, glides through the list
//! for a frame-drop benchmark, and logs drag-and-drop with other applications.
//! Measurements go to stderr, prefixed `spike:`.

mod wl;

use std::{
    borrow::Cow,
    cell::Cell,
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

use rune::{
    App, AppSpec, Color, Cx, El, FrameOutcome, GrowthSpec, Phase, ScrollSpec, Spring, TextStyle, Tx, Waker, WindowOptions, col, el,
    row, text,
};
use rustphin_core::{DirectoryModel, ModelEvent, RealFs, Snapshot, SortKey, ViewOptions};

const ROW: f32 = 28.0;
const BG: Color = Color { r: 0.07, g: 0.07, b: 0.08, a: 0.72 };
const TEXT: Color = Color { r: 0.92, g: 0.92, b: 0.94, a: 1.0 };
const FAINT: Color = Color { r: 0.6, g: 0.6, b: 0.65, a: 1.0 };
const SELECTED: Color = Color { r: 0.25, g: 0.41, b: 0.88, a: 0.35 };
const HOVER: Color = Color { r: 1.0, g: 1.0, b: 1.0, a: 0.05 };

struct Args {
    folder: PathBuf,
    scroll: bool,
    resort: bool,
    close: bool,
}
static ARGS: OnceLock<Args> = OnceLock::new();
static DND: OnceLock<wl::Dnd> = OnceLock::new();
static DROPS: OnceLock<flume::Receiver<Vec<String>>> = OnceLock::new();
static STARTED: OnceLock<Instant> = OnceLock::new();
static WAKER: OnceLock<Waker> = OnceLock::new();

fn args() -> &'static Args {
    ARGS.get_or_init(|| {
        let mut folder = PathBuf::from(".");
        let (mut scroll, mut resort, mut close) = (false, false, false);
        for a in std::env::args().skip(1) {
            match a.as_str() {
                "--scroll" => scroll = true,
                "--resort" => resort = true,
                "--close" => close = true,
                s if !s.starts_with("--") => folder = PathBuf::from(s),
                _ => {}
            }
        }
        Args { folder, scroll, resort, close }
    })
}

#[derive(Default)]
struct State {
    model: Option<DirectoryModel>,
    incoming: Option<flume::Receiver<Arc<Snapshot>>>,
    snapshot: Option<Arc<Snapshot>>,
    selected: Option<u32>,
    sort: SortKey,
    descending: bool,
    /// What was asked, when, and from which generation it shows (read by the frame hook).
    asked: Cell<Option<(Instant, &'static str, u64, bool)>>,
    resorted: bool,
    scrolled: bool,
    glide: u32,
    next_glide: f64,
    closed: bool,
    dropped: Vec<String>,
}

fn own_memory_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| s.lines().find(|l| l.starts_with("RssAnon:")).and_then(|l| l.split_whitespace().nth(1)?.parse().ok()))
        .unwrap_or(0)
}

fn human(size: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut v = size as f64;
    let mut u = 0;
    while v >= 1024.0 && u < 4 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 { format!("{size} B") } else { format!("{v:.1} {}", UNITS[u]) }
}

fn setup(s: &mut State, waker: Waker) {
    let Ok((mut model, events)) = DirectoryModel::new(Arc::new(RealFs)) else {
        eprintln!("spike: the model could not start");
        return;
    };
    let (tx, rx) = flume::unbounded();
    let wake = waker.clone();
    std::thread::spawn(move || {
        while let Ok(event) = events.recv() {
            if let ModelEvent::Snapshot(snapshot) = event {
                if tx.send(snapshot).is_err() {
                    break;
                }
                wake();
            }
        }
    });
    let generation = model.open(&args().folder);
    s.asked.set(Some((Instant::now(), "first entries", generation, false)));
    s.model = Some(model);
    s.incoming = Some(rx);
    // Drops arrive on the drag-and-drop thread, which wakes the window.
    let _ = WAKER.set(waker);
}

fn sort_by(s: &mut State, key: SortKey) {
    s.descending = if s.sort == key { !s.descending } else { false };
    s.sort = key;
    if let Some(model) = s.model.as_mut()
        && let Some(generation) =
            model.set_options(ViewOptions { details: true, sort: key, descending: s.descending, ..ViewOptions::default() })
    {
        s.asked.set(Some((Instant::now(), "re-sort shown", generation, true)));
    }
}

fn poll(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    if let Some(rx) = &s.incoming {
        while let Ok(snapshot) = rx.try_recv() {
            s.snapshot = Some(snapshot);
            changed = true;
        }
    }
    if let Some(drops) = DROPS.get() {
        while let Ok(paths) = drops.try_recv() {
            s.dropped = paths;
            changed = true;
        }
    }
    let complete = s.snapshot.as_ref().is_some_and(|x| !x.is_loading() && x.len() > 1000);
    if complete && s.asked.get().is_none() {
        if args().resort && !s.resorted {
            s.resorted = true;
            sort_by(s, SortKey::Size);
            return true;
        }
        if args().scroll && clock >= s.next_glide {
            // Chained glides of 3,000 points a second (a fast wheel), each
            // retargeted mid-flight so the list never rests.
            if !s.scrolled {
                eprintln!("spike: scroll benchmark started");
            }
            s.scrolled = true;
            s.glide += 1;
            tx.scroll_to_with("list", 0.0, s.glide as f32 * 3000.0, Spring::new(1.2, 0.0));
            s.next_glide = clock + 1.0;
            tx.wake_after(Duration::from_millis(1000));
        }
    }
    let loaded = s.snapshot.as_ref().is_some_and(|x| !x.is_loading());
    if loaded && s.asked.get().is_none() {
        if args().close && !s.closed {
            s.closed = true;
            tx.close_window();
            tx.wake_after(Duration::from_secs(3));
        }
    }
    if s.closed {
        eprintln!("spike: window closed; own memory {} kB", own_memory_kb());
    }
    changed
}

fn on_key(s: &mut State, ev: &rune::KeyEvent, _tx: &mut Tx) -> bool {
    if ev.key != rune::Key::Function(5) {
        return false;
    }
    if let Some(model) = s.model.as_mut()
        && let Some(generation) = model.reload()
    {
        s.asked.set(Some((Instant::now(), "reopened in the running window", generation, true)));
    }
    true
}

fn header(label: &'static str, key: SortKey, s: &State) -> El {
    let arrow = if s.sort == key { if s.descending { " ↓" } else { " ↑" } } else { "" };
    el().key(format!("sort-{label}")).role("button").label(format!("Sort by {label}")).focusable(true).px(8.0).py(4.0).radius(2.0)
        .hover(HOVER)
        .on_press(move |s: &mut State| sort_by(s, key))
        .child(text(format!("{label}{arrow}")).font(TextStyle::new(12.0, 600.0)).color(FAINT))
}

fn entry_row(s: &State, i: usize) -> El {
    let Some(snap) = s.snapshot.as_ref() else { return el() };
    let id = snap.entry_id(i);
    let name = String::from_utf8_lossy(snap.name(i)).into_owned();
    let (size, modified) = match snap.metadata(i) {
        Some(_) if snap.is_container(i) => ("—".to_owned(), String::new()),
        Some(m) => (human(m.size), m.modified.to_string()),
        None => ("…".to_owned(), String::new()),
    };
    let selected = s.selected == Some(id);
    let uri = format!("file://{}", snap.entry_path(i).display());
    row().w_full().h(ROW).px(12.0).gap(12.0).center_y().radius(2.0)
        .fill(if selected { SELECTED } else { Color::TRANSPARENT })
        .hover(HOVER).role("row").label(name.clone())
        .on_press(move |s: &mut State| s.selected = Some(id))
        .on_drag(move |_: &mut State, d, _tx| {
            if d.phase == Phase::Move && d.dx.hypot(d.dy) > 8.0 && d.data == 0.0 {
                d.data = 1.0;
                if let Some(dnd) = DND.get()
                    && let Err(e) = dnd.drag_out(std::slice::from_ref(&uri))
                {
                    eprintln!("spike: drag out failed: {e}");
                }
            }
        })
        .child(text(name).font(TextStyle::new(13.0, 400.0)).color(TEXT).truncate_middle().grow(1.0).shrink())
        .child(el().w(96.0).child(text(size).font(TextStyle::new(12.0, 400.0)).color(FAINT)))
        .child(el().w(120.0).child(text(modified).font(TextStyle::new(12.0, 400.0)).color(FAINT)))
}

fn view(s: &State, _: &mut Cx<State>) -> El {
    let count = s.snapshot.as_ref().map_or(0, |x| x.len());
    let generation = s.snapshot.as_ref().map_or(0, |x| x.generation());
    let rows = col().key("rows").w_full().px(6.0).growth(GrowthSpec::default())
        .virtual_rows(count, ROW, |s: &State, i| match s.snapshot.as_ref() {
            Some(x) => Cow::Owned(x.entry_id(i).to_string()),
            None => Cow::Borrowed(""),
        }, entry_row)
        .virtual_rows_version(generation);
    let status = match &s.snapshot {
        Some(x) if x.is_loading() => format!("{count} entries, loading"),
        Some(_) => format!("{count} entries"),
        None => "Opening…".to_owned(),
    };
    let dropped = if s.dropped.is_empty() { String::new() } else { format!(" · dropped: {}", s.dropped.join(", ")) };
    col().w_full().h_full().fill(BG)
        .child(row().w_full().px(12.0).py(6.0).gap(4.0)
            .child(header("Name", SortKey::Name, s)).child(header("Size", SortKey::Size, s)).child(header("Modified", SortKey::Modified, s)))
        .child(col().key("list").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).child(rows))
        .child(row().w_full().px(12.0).py(6.0).child(text(format!("{status}{dropped}")).font(TextStyle::new(12.0, 400.0)).color(FAINT)))
}

fn main() {
    STARTED.get_or_init(Instant::now);
    let _ = args();
    let frames: Arc<Mutex<Vec<Instant>>> = Arc::default();
    let first = Cell::new(false);
    let spec = AppSpec::<State> { setup: Some(setup), poll: Some(poll), on_key: Some(on_key), ..AppSpec::new("Rune spike", (960.0, 720.0), State::default, view) };
    App::new(spec)
        .window_options(WindowOptions { transparent: true, ..Default::default() })
        .keep_running()
        .release_gpu_when_closed()
        .on_window(|w| {
            let raw = w.with_raw_handle(|h| match h.as_raw() {
                rune::raw_window_handle::RawWindowHandle::Wayland(w) => Some(w.surface.as_ptr()),
                _ => None,
            });
            let Ok(Some(surface)) = raw else {
                eprintln!("spike: not a Wayland window");
                return;
            };
            match wl::borrow(surface) {
                Ok((conn, surface)) => {
                    match wl::blur(&conn, &surface) {
                        Ok(()) => eprintln!("spike: blur asked for"),
                        Err(e) => eprintln!("spike: no blur: {e}"),
                    }
                    match wl::Dnd::start(conn, surface, Arc::new(|| if let Some(w) = WAKER.get() { w() })) {
                        Ok((dnd, drops)) => {
                            let _ = DND.set(dnd);
                            let _ = DROPS.set(drops);
                            eprintln!("spike: drag and drop listening");
                        }
                        Err(e) => eprintln!("spike: no drag and drop: {e}"),
                    }
                }
                Err(e) => eprintln!("spike: could not borrow the connection: {e}"),
            }
        })
        .on_frame_encoded({
            let frames = frames.clone();
            move |f| {
                if f.outcome() != FrameOutcome::Drawn {
                    return;
                }
                if !first.replace(true)
                    && let Some(start) = STARTED.get()
                {
                    eprintln!("spike: first frame {:.1} ms after start, own memory {} kB", start.elapsed().as_secs_f64() * 1e3, own_memory_kb());
                }
                if !args().scroll {
                    return;
                }
                let Ok(mut frames) = frames.lock() else { return };
                // An idle gap is not a dropped frame: start counting again.
                if frames.last().is_some_and(|l| (f.at() - *l).as_millis() > 250) {
                    frames.clear();
                }
                frames.push(f.at());
                if frames.len() == 1201 {
                    let mut iv: Vec<f64> = frames.windows(2).map(|p| (p[1] - p[0]).as_secs_f64() * 1e3).collect();
                    let n = iv.len();
                    iv.sort_by(f64::total_cmp);
                    let median = iv[n / 2];
                    let dropped = iv.iter().filter(|&&ms| ms > median * 1.5).count();
                    let pct = dropped as f64 * 100.0 / n as f64;
                    eprintln!("spike: scroll benchmark result: {n} intervals, median {median:.2} ms, p95 {:.2} ms, max {:.2} ms, {dropped} dropped ({pct:.2}%) => {}",
                        iv[n * 95 / 100], iv[n - 1], if pct <= 5.0 { "PASS" } else { "FAIL" });
                    frames.clear();
                }
            }
        })
        .on_frame_drawn(|rt| {
            let s = &rt.state;
            if let (Some((at, what, generation, complete)), Some(snap)) = (s.asked.get(), s.snapshot.as_ref())
                && snap.generation() >= generation
                && !(complete && snap.is_loading())
                && !snap.is_empty()
            {
                s.asked.set(None);
                eprintln!("spike: {what}: {:.1} ms to the frame showing {} rows{}, own memory {} kB",
                    at.elapsed().as_secs_f64() * 1e3, snap.len(), if snap.is_loading() { " (still loading)" } else { "" }, own_memory_kb());
            }
        })
        .run();
}
