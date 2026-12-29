//! Disk Usage (W-276): a dialog that ranks a folder's entries by the space
//! they have on the disk, as a list or a map, and goes into its folders. It
//! only moves an entry to the trash, through the operation engine (I-06);
//! Show in Folder hands the entry to the pane.
//!
//! A worker measures and ranks (`rustphin_view::disk_usage`); each result
//! replaces the one before.

use std::{
    borrow::Cow,
    cell::Cell,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use rune::{Color, El, Key, KeyEvent, Mods, Tx, col, el, icon, row, text};
use rustphin_core::display_name;
use rustphin_platform::disk_usage::list;
use rustphin_view::{
    disk_usage::{Entry, Progress, Ranking, Tally, Tile, Toward, neighbour, tiles},
    format,
    metrics::{size, space},
    questions::Style,
};

use crate::{app::Ui, icons, widgets, widgets::Squircle};

const KEY: &str = "disk-usage";
const LIST: &str = "disk-usage/list";
/// The key of the map, whose size its areas are laid out in.
pub const MAP: &str = "disk-usage/map";
/// How often a ranking replaces the one shown while folders are measured.
const SHOWN_EVERY: Duration = Duration::from_millis(200);

/// The dialog's state.
pub struct Usage {
    folder: PathBuf,
    /// Ends the measuring; also tells one measuring from another.
    stop: Arc<AtomicBool>,
    outcome: Option<Result<Ranking, String>>,
    /// The selected entry's number, once the user chose one.
    selected: Option<usize>,
    /// The map shows, not the list.
    map: bool,
    /// The map's size, as it was drawn last.
    map_size: Cell<[f32; 2]>,
    /// The folders gone through to this one, outermost first.
    parents: Vec<Level>,
    /// A ranking came while the user has chosen nothing: the list stays at
    /// its top, where the largest entry is, and not at the rows it showed.
    to_top: bool,
    /// Counts the changes of what the list shows.
    version: u64,
    /// The entry on its way to the trash.
    trashing: Option<PathBuf>,
}

struct Level {
    folder: PathBuf,
    /// Its ranking, when it was complete.
    ranking: Option<Ranking>,
    selected: Option<usize>,
}

impl Drop for Usage {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Usage {
    fn ranking(&self) -> Option<&Ranking> {
        self.outcome.as_ref()?.as_ref().ok()
    }

    /// The selected entry's position: the largest until one is chosen.
    fn position(&self) -> usize {
        self.ranking()
            .and_then(|ranking| {
                let id = self.selected?;
                ranking.entries.iter().position(|entry| entry.id == id)
            })
            .unwrap_or(0)
    }

    fn entry(&self) -> Option<&Entry> {
        self.ranking()?.entries.get(self.position())
    }

    fn tiles(&self) -> Vec<Tile> {
        let [width, height] = self.map_size.get();
        self.ranking()
            .map_or_else(Vec::new, |ranking| tiles(ranking, width, height))
    }

    /// How many areas the map draws.
    #[cfg(test)]
    pub fn areas(&self) -> usize {
        self.tiles().len()
    }

    /// Everything has been measured.
    #[cfg(test)]
    pub fn complete(&self) -> bool {
        self.ranking()
            .is_some_and(|ranking| ranking.progress == Progress::Complete)
    }

    /// Shows `outcome` in place of what was shown.
    pub fn show(&mut self, outcome: Result<Ranking, String>) {
        self.outcome = Some(outcome);
        self.to_top = self.selected.is_none();
        self.version += 1;
    }

    fn select(&mut self, position: usize, tx: &mut Tx) {
        let id = self
            .ranking()
            .and_then(|ranking| ranking.entries.get(position))
            .map(|entry| entry.id);
        if id.is_some() {
            self.selected = id;
            self.version += 1;
            tx.scroll_to_y(LIST, position as f32 * size::CONTROL);
        }
    }
}

/// Opens Disk Usage of `folder`.
pub fn open(s: &mut Ui, folder: PathBuf) {
    s.disk_usage = Some(Usage {
        folder,
        stop: Arc::default(),
        outcome: None,
        selected: None,
        map: false,
        map_size: Cell::new([0.0; 2]),
        parents: Vec::new(),
        to_top: false,
        version: 0,
        trashing: None,
    });
    measure(s);
}

/// Measures the dialog's folder from the start, on a worker.
fn measure(s: &mut Ui) {
    let poster = s.poster();
    let Some(usage) = &mut s.disk_usage else {
        return;
    };
    usage.stop.store(true, Ordering::Relaxed);
    let stop = Arc::new(AtomicBool::new(false));
    usage.stop = Arc::clone(&stop);
    usage.outcome = None;
    usage.version += 1;
    let folder = usage.folder.clone();
    let worker = std::thread::Builder::new()
        .name("rustphin-usage".to_owned())
        .spawn(move || {
            let show = |outcome: Result<Ranking, String>| {
                let stop = Arc::clone(&stop);
                poster.post(move |s: &mut Ui| {
                    if let Some(usage) = &mut s.disk_usage
                        && Arc::ptr_eq(&usage.stop, &stop)
                    {
                        usage.show(outcome);
                    }
                })
            };
            let listing = match list(&folder) {
                Ok(listing) => listing,
                Err(error) => {
                    show(Err(error.to_string()));
                    return;
                }
            };
            let mut tally = Tally::new(listing.parts.clone(), listing.unreadable);
            let mut shown = Instant::now();
            show(Ok(tally.ranking(false)));
            listing.measure(&|| stop.load(Ordering::Relaxed), &mut |found| {
                tally.count(found);
                if shown.elapsed() >= SHOWN_EVERY {
                    shown = Instant::now();
                    show(Ok(tally.ranking(false)));
                }
            });
            show(Ok(tally.ranking(true)));
        });
    if let Err(error) = worker {
        eprintln!("rustphin: could not start the disk usage worker: {error}");
        if let Some(usage) = &mut s.disk_usage {
            usage.outcome = Some(Err("Could not start measuring. Try again.".to_owned()));
        }
    }
}

/// Keeps the list at its top as rankings come; true when it scrolled.
pub fn take_scroll(s: &mut Ui, tx: &mut Tx) -> bool {
    let to_top = s
        .disk_usage
        .as_mut()
        .is_some_and(|usage| std::mem::take(&mut usage.to_top));
    if to_top {
        tx.scroll_to_instant(LIST, 0.0, 0.0);
    }
    to_top
}

/// Goes into the selected folder.
fn enter(s: &mut Ui, tx: &mut Tx) {
    let Some(usage) = &mut s.disk_usage else {
        return;
    };
    let Some(entry) = usage.entry().filter(|entry| entry.folder) else {
        return;
    };
    let into = usage.folder.join(os_name(entry));
    let selected = Some(entry.id);
    let ranking = usage
        .outcome
        .take()
        .and_then(Result::ok)
        .filter(|ranking| ranking.progress == Progress::Complete);
    let folder = std::mem::replace(&mut usage.folder, into);
    usage.parents.push(Level {
        folder,
        ranking,
        selected,
    });
    usage.selected = None;
    tx.scroll_to_instant(LIST, 0.0, 0.0);
    // The control pressed may go away with the folder.
    tx.focus_when_shown(KEY, false);
    measure(s);
}

/// Goes back to the folder that this one was entered from.
fn up(s: &mut Ui, tx: &mut Tx) {
    let Some(usage) = &mut s.disk_usage else {
        return;
    };
    let Some(level) = usage.parents.pop() else {
        return;
    };
    usage.folder = level.folder;
    usage.selected = level.selected;
    tx.focus_when_shown(KEY, false);
    match level.ranking {
        Some(ranking) => {
            usage.stop.store(true, Ordering::Relaxed);
            usage.stop = Arc::default();
            usage.outcome = Some(Ok(ranking));
            usage.select(usage.position(), tx);
        }
        // Its numbers are the listing's, which may be another one now.
        None => {
            usage.selected = None;
            measure(s);
        }
    }
}

fn os_name(entry: &Entry) -> &std::ffi::OsStr {
    std::os::unix::ffi::OsStrExt::from_bytes(&entry.name)
}

/// Selects the entry in the active pane, in its folder.
fn show_in_folder(s: &mut Ui, _: &mut Tx) {
    let Some(usage) = &s.disk_usage else {
        return;
    };
    let Some(entry) = usage.entry() else {
        return;
    };
    let (folder, name) = (usage.folder.clone(), entry.name.clone());
    s.disk_usage = None;
    let pane = s.pane_mut();
    let unhidden = name.starts_with(b".") && pane.show_hidden_in(&folder);
    let unfiltered = pane.close_filter();
    if (unhidden || unfiltered) && pane.location_path() == Some(folder.as_path()) {
        // It is not in the listing shown, but in one that comes.
        pane.state_mut().select_when_seen(name, false);
    } else {
        crate::properties::reveal_in(s, folder, name);
    }
}

/// Whether the selected entry can go to the trash now: not while folders are
/// measured, as a later ranking would bring it back.
fn can_trash(usage: &Usage) -> bool {
    usage.trashing.is_none()
        && usage.entry().is_some()
        && usage
            .ranking()
            .is_some_and(|ranking| ranking.progress != Progress::Measuring)
}

/// Moves the selected entry to the trash.
fn trash(s: &mut Ui, _: &mut Tx) {
    let Some(usage) = s.disk_usage.as_mut().filter(|usage| can_trash(usage)) else {
        return;
    };
    let Some(path) = usage.entry().map(|entry| usage.folder.join(os_name(entry))) else {
        return;
    };
    usage.trashing = Some(path.clone());
    let request = rustphin_core::ops::Request::Trash { paths: vec![path] };
    crate::hub::start(request, false);
}

/// An operation ended: an entry that went to the trash leaves the ranking.
pub fn follow_trash(s: &mut Ui) {
    let Some(usage) = &mut s.disk_usage else {
        return;
    };
    let gone = usage
        .trashing
        .take_if(|path| path.symlink_metadata().is_err());
    let Some(path) = gone else {
        // It stayed, or another operation ended first.
        if crate::hub::with(|hub| hub.board.running_count()) == 0 {
            usage.trashing = None;
        }
        return;
    };
    let at = usage.position();
    let name = path.file_name().unwrap_or_default();
    if let Some(Ok(ranking)) = &mut usage.outcome
        && path.parent() == Some(usage.folder.as_path())
    {
        ranking.remove(name.as_encoded_bytes());
        let next = ranking.entries.get(at).or(ranking.entries.last());
        usage.selected = next.map(|entry| entry.id);
    }
    // The folders above are smaller now, so Up measures them again.
    for level in &mut usage.parents {
        level.ranking = None;
    }
    usage.version += 1;
}

fn key(s: &mut Ui, event: &KeyEvent, tx: &mut Tx) -> bool {
    if event.mods != Mods::default() {
        return false;
    }
    match event.key {
        Key::Enter => {
            enter(s, tx);
            return true;
        }
        Key::Backspace => {
            up(s, tx);
            return true;
        }
        Key::Delete => {
            trash(s, tx);
            return true;
        }
        Key::Function(5) => {
            measure(s);
            return true;
        }
        _ => {}
    }
    let Some(usage) = &mut s.disk_usage else {
        return false;
    };
    let at = usage.position();
    let last = usage
        .ranking()
        .map_or(0, |ranking| ranking.entries.len().saturating_sub(1));
    let toward = match event.key {
        Key::Left => Toward::Left,
        Key::Right => Toward::Right,
        Key::Up => Toward::Up,
        Key::Down => Toward::Down,
        Key::Home => {
            usage.select(0, tx);
            return true;
        }
        Key::End => {
            let end = if usage.map {
                usage.tiles().iter().rev().find_map(|tile| tile.entry)
            } else {
                Some(last)
            };
            usage.select(end.unwrap_or(0), tx);
            return true;
        }
        _ => return false,
    };
    let next = match toward {
        toward if usage.map => neighbour(&usage.tiles(), at, toward),
        Toward::Up => at.saturating_sub(1),
        Toward::Down => (at + 1).min(last),
        Toward::Left | Toward::Right => return false,
    };
    usage.select(next, tx);
    true
}

/// The dialog, while it is open, over a window of `window` points; `drawn` is
/// the size that its map had in the last frame.
pub fn view(s: &Ui, window: [f32; 2], drawn: Option<[f32; 2]>) -> Option<El> {
    let usage = s.disk_usage.as_ref()?;
    let t = &s.theme;
    let width = size::USAGE_DIALOG.min(window[0] - 2.0 * space::LG);
    let height = size::USAGE_DIALOG_HEIGHT.min(window[1] - 2.0 * space::LG);
    let path = display_name(usage.folder.as_os_str().as_encoded_bytes()).into_owned();
    let name = usage.folder.file_name().map_or_else(
        || path.clone(),
        |name| display_name(name.as_encoded_bytes()).into_owned(),
    );
    let title = format!("Disk Usage \u{2014} {name}");
    let body = match &usage.outcome {
        None => message(s, "Reading the folder\u{2026}"),
        Some(Err(error)) => message(s, error),
        Some(Ok(ranking)) if ranking.entries.is_empty() => message(s, "This folder is empty."),
        Some(Ok(ranking)) if usage.map => map(s, usage, ranking, drawn.unwrap_or_default()),
        Some(Ok(ranking)) => ranked(s, usage, ranking),
    };
    let header = row()
        .center_y()
        .gap(space::SM)
        .child(icon(&icons::CHART_COLUMN, size::ICON).color(t.accent))
        .child(
            text(title.clone())
                .font(t.heading())
                .color(t.text)
                .truncate_middle()
                .grow(1.0)
                .shrink()
                .role("heading"),
        )
        .child(crate::op_dialogs::segments(
            s,
            "disk-usage/view",
            "Show as",
            &["List", "Map"],
            usize::from(usage.map),
            |s, choice| {
                if let Some(usage) = &mut s.disk_usage {
                    usage.map = choice == 1;
                }
            },
        ));
    let place = row()
        .center_y()
        .gap(space::SM)
        .child(widgets::dialog_button(
            t,
            "disk-usage/up",
            "Up",
            Some(&icons::ARROW_UP),
            Style::Plain,
            !usage.parents.is_empty(),
            up,
        ))
        .child(
            text(path)
                .font(t.data())
                .color(t.text_muted)
                .truncate_middle()
                .grow(1.0)
                .shrink(),
        );
    let content = col()
        .h(height)
        .gap(space::SM)
        .px(space::MD)
        .py(space::MD)
        .child(header)
        .child(place)
        .child(body)
        .children(usage.ranking().map(|ranking| summary(s, usage, ranking)))
        .child(footer(s, usage));
    let card = widgets::dialog_card(t, KEY, width, title, content).on_key(key);
    Some(widgets::on_scrim(
        t,
        "disk-usage/scrim",
        widgets::modal(card).modal(true, |s: &mut Ui| s.disk_usage = None),
    ))
}

/// The selected entry in full, then the total and how complete it is.
fn summary(s: &Ui, usage: &Usage, ranking: &Ranking) -> El {
    let t = &s.theme;
    let chosen = usage.entry().map(|entry| {
        let mut words = format!("{}: {}, {}", entry.shown, entry.size, entry.percent);
        if let Some(note) = &entry.note {
            words.push_str(". ");
            words.push_str(note);
        }
        words
    });
    let rest = ranking.rest.map(|(count, bytes)| {
        format!(
            " {} smaller {} not listed: {}.",
            format::count(count),
            format::plural(count, "entry", "entries"),
            format::size(bytes)
        )
    });
    let status = format!("{}{}", ranking.status, rest.unwrap_or_default());
    col()
        .w_full()
        .children(chosen.map(|words| text(words).font(t.body()).color(t.text).truncate_middle()))
        .child(
            el().key("disk-usage/status")
                .w_full()
                .role("status")
                .label(status.clone())
                .child(text(status).font(t.body()).color(t.text_muted).wrap()),
        )
}

fn footer(s: &Ui, usage: &Usage) -> El {
    let t = &s.theme;
    let measuring = usage.ranking().map_or(usage.outcome.is_none(), |ranking| {
        ranking.progress == Progress::Measuring
    });
    let first = if measuring {
        widgets::dialog_button(
            t,
            "disk-usage/stop",
            "Stop",
            Some(&icons::CIRCLE_STOP),
            Style::Plain,
            true,
            |s: &mut Ui, tx| {
                if let Some(usage) = &s.disk_usage {
                    usage.stop.store(true, Ordering::Relaxed);
                }
                tx.focus_when_shown(KEY, false);
            },
        )
    } else {
        widgets::dialog_button(
            t,
            "disk-usage/again",
            "Measure Again",
            Some(&icons::REFRESH_CW),
            Style::Plain,
            true,
            |s: &mut Ui, tx| {
                measure(s);
                tx.focus_when_shown(KEY, false);
            },
        )
    };
    row()
        .gap(space::SM)
        .center_y()
        .child(first)
        .child(el().grow(1.0))
        .child(widgets::dialog_button(
            t,
            "disk-usage/trash",
            "Move to trash",
            Some(&icons::TRASH),
            Style::Plain,
            can_trash(usage),
            trash,
        ))
        .child(widgets::dialog_button(
            t,
            "disk-usage/show",
            "Show in Folder",
            Some(&icons::FOLDER_OPEN),
            Style::Plain,
            usage.entry().is_some(),
            show_in_folder,
        ))
        .child(widgets::dialog_button(
            t,
            "disk-usage/open",
            "Open",
            Some(&icons::CHART_COLUMN),
            Style::Primary,
            usage.entry().is_some_and(|entry| entry.folder),
            enter,
        ))
        .child(widgets::dialog_button(
            t,
            "disk-usage/close",
            "Close",
            None,
            Style::Plain,
            true,
            |s: &mut Ui, _| s.disk_usage = None,
        ))
}

fn message(s: &Ui, words: &str) -> El {
    el().grow(1.0).min_h(0.0).center().child(
        text(words)
            .font(s.theme.body())
            .color(s.theme.text_muted)
            .wrap(),
    )
}

/// A press selects the entry `id`; a double press goes into its folder.
fn pick(item: El, id: usize) -> El {
    item.on_drag(move |s: &mut Ui, drag, tx| {
        if drag.phase != rune::Phase::Up || drag.cancelled() {
            return;
        }
        let Some(usage) = &mut s.disk_usage else {
            return;
        };
        usage.selected = Some(id);
        usage.version += 1;
        if drag.clicks == 2 {
            enter(s, tx);
        }
    })
}

fn ranked(s: &Ui, usage: &Usage, ranking: &Ranking) -> El {
    let rows = col()
        .key("disk-usage/rows")
        .w_full()
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            ranking.entries.len(),
            size::CONTROL,
            |s: &Ui, index| {
                let key = s
                    .disk_usage
                    .as_ref()
                    .and_then(|usage| usage.ranking()?.entries.get(index))
                    .map(|entry| entry.key.as_str());
                Cow::Borrowed(key.unwrap_or_default())
            },
            entry_row,
        )
        .virtual_rows_version(usage.version);
    col()
        .key(LIST)
        .grow(1.0)
        .min_h(0.0)
        .w_full()
        .role("listbox")
        .label("Entries by space on the disk")
        .scroll(rune::ScrollSpec::default())
        .child(rows)
        .fill(s.theme.panel)
}

fn glyph(entry: &Entry) -> &'static rune::Icon {
    if entry.folder {
        &icons::FOLDER
    } else {
        &icons::FILE
    }
}

fn entry_row(s: &Ui, index: usize) -> El {
    let Some(usage) = &s.disk_usage else {
        return el();
    };
    let Some(entry) = usage.ranking().and_then(|r| r.entries.get(index)) else {
        return el();
    };
    let t = &s.theme;
    let selected = usage.position() == index;
    let (ink, muted) = if selected {
        (t.on_selection, t.on_selection)
    } else {
        (t.text, t.text_muted)
    };
    let wide = s
        .size_seen
        .get()
        .is_none_or(|[width, _]| width >= size::USAGE_BAR_FROM);
    let bar = wide.then(|| {
        el().w(size::USAGE_BAR)
            .h(size::USAGE)
            .squircle(size::RADIUS)
            .fill(t.track)
            .child(
                el().h_full()
                    .w_frac(entry.share)
                    .squircle(size::RADIUS)
                    .fill(t.activity),
            )
    });
    let figure = |words: &str, width: f32, ink: Color| {
        row()
            .w(width * t.text_scale)
            .justify_end()
            .child(text(words.to_owned()).font(t.data()).color(ink))
    };
    let item = row()
        .h(size::CONTROL)
        .w_full()
        .pr(space::MD)
        .gap(space::SM)
        .center_y()
        .role("option")
        .label(entry.shown.clone())
        .description(format!("{}, {}", entry.size, entry.percent))
        .focus_selected(selected)
        .preserve_focus_on_press(true)
        .fill(if selected {
            t.selection
        } else {
            Color::TRANSPARENT
        })
        .hover(if selected { t.selection_hover } else { t.hover })
        .child(el().w(size::SELECTION_BAR).h_full().fill(if selected {
            t.accent
        } else {
            Color::TRANSPARENT
        }))
        .child(icon(glyph(entry), size::ICON).color(muted))
        .child(
            text(entry.shown.clone())
                .font(t.body())
                .color(ink)
                .truncate_middle()
                .grow(1.0)
                .shrink(),
        )
        .children(bar)
        .child(figure(&entry.percent, size::USAGE_PERCENT, muted))
        .child(figure(&entry.size, size::COLUMN_SIZE, ink));
    pick(item, entry.id)
}

/// The map: an area for each entry, as large as its space.
fn map(s: &Ui, usage: &Usage, ranking: &Ranking, area: [f32; 2]) -> El {
    if ranking.total == 0 {
        return message(s, "Nothing here takes space on the disk.");
    }
    usage.map_size.set(area);
    // None in the map's first frame, which has no size yet.
    let tiles = tiles(ranking, area[0], area[1]);
    let selected = usage.position();
    el().key(MAP)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .role("listbox")
        .label("Map of the space on the disk")
        .children(tiles.iter().map(|tile| {
            let entry = tile.entry.and_then(|at| ranking.entries.get(at));
            area_of(s, tile, entry, tile.entry == Some(selected))
        }))
}

fn area_of(s: &Ui, tile: &Tile, entry: Option<&Entry>, selected: bool) -> El {
    let t = &s.theme;
    // Two points between areas.
    let [x, y, w, h] = tile.rect;
    let (w, h) = ((w - 2.0).max(1.0), (h - 2.0).max(1.0));
    let (name, size_words) = match entry {
        Some(entry) => (
            entry.shown.clone(),
            format!("{}, {}", entry.size, entry.percent),
        ),
        None => ("Smaller entries".to_owned(), String::new()),
    };
    let fill = match entry {
        Some(entry) if entry.folder => t.selection,
        _ => t.panel,
    };
    let line = rustphin_view::metrics::text::LINE * t.text_scale;
    let mut area = col()
        .absolute(x, y)
        .size(w, h)
        .clip_rounded(size::RADIUS_SM)
        .squircle(size::RADIUS_SM)
        .fill(fill)
        .border(1.0, t.border)
        .px(space::XS)
        .py(space::XS)
        .role("option")
        .label(name.clone())
        .description(size_words.clone());
    // Words only where a few characters fit.
    if w >= size::DEVICE_CARD && h >= line + 2.0 * space::XS {
        area = area.child(
            row()
                .w_full()
                .gap(space::XS)
                .center_y()
                .children(
                    entry.map(|entry| icon(glyph(entry), size::ICON_SMALL).color(t.text_muted)),
                )
                .child(
                    text(name.clone())
                        .font(t.body())
                        .color(t.text)
                        .truncate_middle()
                        .grow(1.0)
                        .shrink(),
                ),
        );
        if let Some(entry) = entry
            && h >= 2.0 * line + 2.0 * space::XS
        {
            area = area.child(
                text(entry.size.clone())
                    .font(t.data())
                    .color(t.text)
                    .truncate(),
            );
        }
    }
    let Some(entry) = entry else {
        return area.key("disk-usage/area/rest").help(name);
    };
    if selected {
        area = area.child(
            el().absolute(0.0, 0.0)
                .size(w, h)
                .squircle(size::RADIUS_SM)
                .border(2.0, t.accent)
                .inert(),
        );
    }
    pick(
        area.key(format!("disk-usage/area/{}", entry.key))
            .help(format!("{name}: {size_words}"))
            .focus_selected(selected)
            .preserve_focus_on_press(true)
            .hover(t.selection_hover),
        entry.id,
    )
}
