//! One browsing pane on RUNE (W-173d): the folder's entries from the core's
//! snapshots as a details list, built only where it shows (`virtual_rows`,
//! keyed by the core's entry id so a row keeps its identity across sorts and
//! live updates). Selection is the core's (`Selection`, by entry id); the
//! wording and decisions are `rustphin_view::pane`'s, as in the Qt pane.

use std::{borrow::Cow, cell::Cell, path::PathBuf, rc::Rc, sync::Arc, time::Instant};

use jiff::tz::TimeZone;
use rune::{
    Color, Cx, El, GrowthSpec, ScrollSpec, TextEdit, Tx, col, el, icon, row, text, text_input,
};
use rustphin_core::{
    DirectoryModel, ModelEvent, NameFilter, RealFs, Selection, Snapshot, SortKey, ViewOptions,
};
use rustphin_platform::thumbnails::{ThumbSize, Thumbnail};
use rustphin_view::{
    folder_views::FolderView,
    format,
    layout::{DEFAULT_ZOOM, Grid, Layout, Rect, Step, ViewMode, ZOOM_LEVELS},
    metrics::{size, space},
    pane::{
        Columns, PreviewPlace, StatusFacts, TypeAhead, entry_opacity, status_parts, total_size,
    },
    pane_state::PaneState,
    thumbs::{Thumbs, has_thumbnail},
};

use crate::{app::Ui, icons, tabs::At, theme::Theme};

/// Each entry id's row key, as text, indexed by id. Made on the model's
/// thread, so the UI thread lends RUNE a key per row without allocating one:
/// RUNE asks for every row's key whenever a listing grows (R-101: no
/// UI-thread task over 16 ms).
type Keys = Arc<Vec<Box<str>>>;

/// `keys` with every entry id of `snapshot` in it.
fn keys_for(keys: &Keys, snapshot: &Snapshot) -> Keys {
    let highest = (0..snapshot.len()).map(|row| snapshot.entry_id(row)).max();
    match highest {
        Some(id) if id as usize >= keys.len() => {
            let mut grown = Vec::with_capacity(id as usize + 1);
            grown.extend(keys.iter().cloned());
            grown.extend((keys.len()..=id as usize).map(|id| id.to_string().into_boxed_str()));
            Arc::new(grown)
        }
        _ => keys.clone(),
    }
}

/// What the status line depends on: the snapshot's generation, its rows,
/// whether it is still loading, and the selection's revision.
type StatusKey = (u64, usize, bool, u64);

/// A pane: the model it asks, the snapshot it shows, and what is selected.
pub struct Pane {
    /// The list's scroll viewport's key, for scroll requests and its
    /// width; unique in the window, so each tab's and side's list keeps its
    /// own scroll.
    list: String,
    /// Keys its other elements apart from other panes'.
    serial: u32,
    model: Option<DirectoryModel>,
    incoming: Option<flume::Receiver<(Arc<Snapshot>, Keys)>>,
    /// The listing shown, the selection in it and what arrives next
    /// (`rustphin_view::pane_state`, as in the Qt pane).
    state: PaneState,
    /// A folder listed in full for the first time since it was entered,
    /// for the recent folders.
    visited: Option<PathBuf>,
    /// The filter bar's field, while it is open (Dolphin's filter bar).
    filter: Option<TextEdit>,
    /// What the filter field edits in the frame it closes in.
    filter_spare: TextEdit,
    keys: Keys,
    type_ahead: TypeAhead,
    options: ViewOptions,
    zone: TimeZone,
    /// The detail columns that fit, as the last view measured them; the rows
    /// built after it read them.
    columns: Cell<Columns>,
    /// The status line for (generation, rows, loading, selection revision):
    /// summing 500,000 sizes on every commit would cost the UI thread more
    /// than a frame (R-101).
    status: std::cell::RefCell<Option<(StatusKey, String)>>,
    /// When the listing on its way was asked for, and its generation.
    asked: Cell<Option<(Instant, u64)>>,
    /// The zoom level, `0..ZOOM_LEVELS`.
    zoom: usize,
    /// Details or icons (compact: W-173d's next step).
    mode: ViewMode,
    /// Entries to a line of the grid (a column in compact), as the last view
    /// measured them.
    lanes: Cell<usize>,
    /// Compact: the column at the left edge, as the scroll last left it (the
    /// scroll handler writes it and wakes the window), and the one the view
    /// was built from.
    compact_seen: Rc<Cell<usize>>,
    compact_first: usize,
    /// Compact: whole columns the viewport shows.
    compact_visible: Cell<usize>,
    /// Wakes the window from the scroll handler.
    wake: Option<rune::Waker>,
    /// The list's scroll offset in points, as the scroll last left it.
    scrolled: Rc<Cell<[f32; 2]>>,
    /// A rubber band being drawn: where it started, in content points, and
    /// the selection a Ctrl band adds to.
    band_start: Option<(f32, f32)>,
    band: Option<Rect>,
    band_kept: Selection,
    /// A band just ended: RUNE runs the press of the same release after the
    /// drag's end, which must not clear what the band selected.
    band_ended: bool,
    /// Pictures' thumbnails, asked for by the cells as they are built.
    pub thumbs: std::cell::RefCell<Thumbs>,
    finished_thumbs: Option<flume::Receiver<Thumbnail>>,
    /// Hidden entries' opacity (Settings, Appearance).
    pub hidden_opacity: f32,
    /// Why the model could not start, said in the status line.
    error: Option<String>,
}

impl Pane {
    /// A pane drawn with the settings' view, hidden-entry opacity and
    /// thumbnails; `serial` keys its elements apart from other panes'.
    pub fn new(serial: u32) -> Self {
        let (hidden_opacity, previews, view) = crate::prefs::with(|store| {
            let settings = store.settings();
            (
                settings.hidden_opacity() as f32 / 100.0,
                settings.previews(),
                store.default_view(),
            )
        });
        let mut pane = Self::bare(serial);
        pane.hidden_opacity = hidden_opacity;
        pane.take_view(view);
        *pane.thumbs.get_mut() = Thumbs::new(previews.limit_bytes(), previews.shown);
        pane
    }

    fn bare(serial: u32) -> Self {
        Self {
            list: format!("pane/{serial}/list"),
            serial,
            model: None,
            incoming: None,
            state: PaneState::default(),
            visited: None,
            filter: None,
            filter_spare: TextEdit::new(String::new()),
            keys: Keys::default(),
            type_ahead: TypeAhead::default(),
            options: ViewOptions {
                details: true,
                ..ViewOptions::default()
            },
            zone: TimeZone::system(),
            columns: Cell::new(Columns::for_width(f32::MAX)),
            status: std::cell::RefCell::new(None),
            asked: Cell::new(None),
            zoom: DEFAULT_ZOOM,
            mode: ViewMode::Details,
            lanes: Cell::new(1),
            compact_seen: Rc::default(),
            compact_first: 0,
            compact_visible: Cell::new(1),
            wake: None,
            scrolled: Rc::default(),
            band_start: None,
            band: None,
            band_kept: Selection::default(),
            band_ended: false,
            thumbs: std::cell::RefCell::default(),
            finished_thumbs: None,
            hidden_opacity: rustphin_view::colors::HIDDEN_OPACITY,
            error: None,
        }
    }

    /// The list's scroll viewport's key.
    pub fn list_key(&self) -> &str {
        &self.list
    }

    /// The key of its element `part`.
    pub(crate) fn part(&self, part: &str) -> String {
        format!("pane/{}/{part}", self.serial)
    }

    /// Whether [`Pane::start`] ran.
    pub fn started(&self) -> bool {
        self.wake.is_some()
    }

    /// What the pane's tab is called: its folder's name, once it shows.
    pub fn title(&self) -> Option<String> {
        self.location()
            .map(|folder| rustphin_view::workspace::folder_label(&folder))
    }

    /// Starts the pane's model and opens `folder`. `wake` is called from the
    /// model's thread whenever a snapshot is ready.
    pub fn start(&mut self, folder: PathBuf, wake: rune::Waker) {
        self.wake = Some(wake.clone());
        if let Some(results) = self.thumbs.get_mut().start() {
            let (sender, finished) = flume::unbounded();
            let wake = wake.clone();
            let spawned = std::thread::Builder::new()
                .name("rustphin-thumbs".into())
                .spawn(move || {
                    while let Ok(done) = results.recv() {
                        if sender.send(done).is_err() {
                            break;
                        }
                        wake();
                    }
                });
            if spawned.is_ok() {
                self.finished_thumbs = Some(finished);
            }
        }
        match DirectoryModel::new(Arc::new(RealFs)) {
            Ok((mut model, events)) => {
                let (sender, incoming) = flume::unbounded();
                let spawned = std::thread::Builder::new()
                    .name("rustphin-pane".into())
                    .spawn(move || {
                        let mut keys = Keys::default();
                        while let Ok(event) = events.recv() {
                            if let ModelEvent::Snapshot(snapshot) = event {
                                keys = keys_for(&keys, &snapshot);
                                if sender.send((snapshot, keys.clone())).is_err() {
                                    break;
                                }
                                wake();
                            }
                        }
                    });
                if let Err(error) = spawned {
                    self.error = Some(format!("The folder cannot be listed: {error}"));
                    return;
                }
                let _ = model.set_options(self.options);
                self.ask(Some(model.open(folder)));
                self.model = Some(model);
                self.incoming = Some(incoming);
            }
            Err(error) => self.error = Some(format!("The folder cannot be listed: {error}")),
        }
    }

    /// Takes finished thumbnails; true when some arrived and rows must be
    /// drawn again.
    pub fn take_thumbnails(&mut self) -> bool {
        let Some(finished) = &self.finished_thumbs else {
            return false;
        };
        let mut any = false;
        for done in finished.try_iter() {
            self.thumbs.get_mut().remember(done);
            any = true;
        }
        any
    }

    /// Takes the compact column the scroll reached; true when the columns
    /// built must change.
    pub fn take_scroll(&mut self) -> bool {
        let seen = self.compact_seen.get();
        let changed = self.mode == ViewMode::Compact && seen != self.compact_first;
        self.compact_first = seen;
        changed
    }

    /// Takes the newest snapshot; true when the view must change. One
    /// older than the listing last asked for is passed over.
    pub fn take_snapshots(&mut self) -> bool {
        let Some(incoming) = &self.incoming else {
            return false;
        };
        let Some((snapshot, keys)) = incoming.try_iter().last() else {
            return false;
        };
        // Keys only grow: the newest serve every listing.
        self.keys = keys;
        let path = snapshot.path().to_owned();
        let Some(arrival) = self.state.arrive(snapshot, None) else {
            return false;
        };
        if arrival.new_folder {
            // The filter belongs to the folder it was typed in; the model
            // clears it on the way.
            self.filter = None;
            self.thumbs.get_mut().drop_waiting();
            if let Some(view) = crate::prefs::with(|store| store.view_for(&path)) {
                self.take_view(view);
            }
        } else if arrival.reread {
            // The folder was read again: its pictures may have changed.
            self.thumbs.get_mut().forget_folder(&path);
        }
        if arrival.visited {
            self.visited = Some(path);
        }
        true
    }

    /// The folder listed in full for the first time since it was entered,
    /// once, for the recent folders.
    pub fn take_visit(&mut self) -> Option<PathBuf> {
        self.visited.take()
    }

    /// The folder whose entries are shown, if any: the snapshot's, not the
    /// model's, so the title never names a folder before its entries show.
    pub fn location(&self) -> Option<PathBuf> {
        self.state.snapshot().map(|s| s.path().to_owned())
    }

    /// Remembers when the listing of `generation` was asked for; older
    /// listings are passed over from now on.
    fn ask(&mut self, generation: Option<u64>) -> bool {
        if let Some(generation) = generation {
            self.asked.set(Some((Instant::now(), generation)));
            self.state.asked(generation);
        }
        generation.is_some()
    }

    /// When the listing asked for last was asked for, how many rows the
    /// first snapshot answering it shows and whether more are coming; given
    /// once, for the first frame that shows its entries (R-101).
    pub fn answered(&self) -> Option<(Instant, usize, bool)> {
        let (at, generation) = self.asked.get()?;
        let snapshot = self.state.snapshot()?;
        let shows = !snapshot.is_empty() || !snapshot.is_loading();
        if snapshot.generation() < generation || !shows {
            return None;
        }
        self.asked.set(None);
        Some((at, snapshot.len(), snapshot.is_loading()))
    }

    /// The rows of a listing that has finished arriving, if it has.
    pub fn loaded_rows(&self) -> Option<usize> {
        self.state
            .snapshot()
            .filter(|s| !s.is_loading())
            .map(|s| s.len())
    }

    /// Opens `folder` in the pane.
    pub fn open(&mut self, folder: PathBuf) {
        let generation = self.model.as_mut().map(|model| model.open(folder));
        self.ask(generation);
    }

    /// Goes to the parent folder; false at the root.
    pub fn up(&mut self) -> bool {
        let generation = self.model.as_mut().and_then(DirectoryModel::up);
        self.ask(generation)
    }

    /// Goes back in the pane's history; false when there is nothing back.
    pub fn back(&mut self) -> bool {
        let generation = self.model.as_mut().and_then(DirectoryModel::back);
        self.ask(generation)
    }

    /// Goes forward in the pane's history; false when there is nothing.
    pub fn forward(&mut self) -> bool {
        let generation = self.model.as_mut().and_then(DirectoryModel::forward);
        self.ask(generation)
    }

    /// Reads the folder again.
    pub fn reload(&mut self) -> bool {
        let generation = self.model.as_mut().and_then(DirectoryModel::reload);
        if let Some(generation) = generation {
            self.state.reload_asked(generation);
        }
        self.ask(generation)
    }

    /// The sizes the entries are drawn at, for the zoom level.
    pub fn layout(&self) -> Layout {
        self.mode.layout(self.zoom)
    }

    /// The next view mode, round: icons, compact, details (the View button).
    pub fn next_mode(&mut self) {
        let next = match self.mode {
            ViewMode::Icons => ViewMode::Compact,
            ViewMode::Compact => ViewMode::Details,
            ViewMode::Details => ViewMode::Icons,
        };
        self.set_mode(next);
    }

    /// Shows the entries as `mode` (Ctrl+1, Ctrl+3).
    pub fn set_mode(&mut self, mode: ViewMode) {
        self.mode = mode;
        let options = ViewOptions {
            details: mode == ViewMode::Details,
            ..self.options
        };
        self.set_options(options);
        self.save_view();
    }

    /// The arrangement of the entries now.
    fn grid(&self, len: usize) -> Grid {
        Grid::new(self.layout(), self.mode.flow(), self.lanes.get(), len)
    }

    /// Zooms in (positive), out (negative), or back to the default (zero).
    pub fn zoom_by(&mut self, step: isize) {
        self.zoom = match step {
            0 => DEFAULT_ZOOM,
            _ => self.zoom.saturating_add_signed(step).min(ZOOM_LEVELS - 1),
        };
        self.save_view();
    }

    /// Shows a folder's view: its mode, zoom, order and hidden files.
    pub fn take_view(&mut self, view: FolderView) {
        self.mode = view.mode;
        self.zoom = view.zoom.min(ZOOM_LEVELS - 1);
        let options = ViewOptions {
            details: view.mode == ViewMode::Details,
            ..view.options
        };
        if options != self.options {
            self.set_options(options);
        }
    }

    /// Keeps the view shown: as the folder's own while each folder keeps its
    /// view, else as the default (Settings, Views).
    fn save_view(&self) {
        let view = FolderView {
            mode: self.mode,
            zoom: self.zoom,
            options: self.options,
        };
        let folder = self.location().unwrap_or_default();
        crate::prefs::with(|store| store.save_view(&folder, view));
    }

    /// Sorts by `key`; the same key again turns the order round.
    pub fn sort_by(&mut self, key: SortKey) {
        let descending = self.options.sort == key && !self.options.descending;
        self.set_options(ViewOptions {
            sort: key,
            descending,
            ..self.options
        });
        self.save_view();
    }

    /// Shows or hides hidden files.
    pub fn toggle_hidden(&mut self) {
        let show_hidden = !self.options.show_hidden;
        self.set_options(ViewOptions {
            show_hidden,
            ..self.options
        });
        self.save_view();
    }

    /// Opens the filter bar with the keyboard in its field, or selects what
    /// it holds when it is open (Ctrl+I, "/").
    pub fn show_filter(&mut self, tx: &mut Tx) {
        let field = self
            .filter
            .get_or_insert_with(|| TextEdit::new(String::new()));
        let end = field.text.len();
        field.set_selection(0, end);
        field.focused = true;
        tx.focus(self.part("filter"), false);
    }

    /// Whether the filter bar is open.
    pub fn filter_open(&self) -> bool {
        self.filter.is_some()
    }

    /// Closes the filter bar and shows every entry again.
    pub fn close_filter(&mut self) {
        if self.filter.take().is_some() {
            let generation = self.model.as_mut().and_then(|model| model.set_filter(None));
            self.ask(generation);
        }
    }

    /// Shows only the names holding what the filter field holds.
    fn filter_changed(&mut self) {
        let words = self
            .filter
            .as_ref()
            .map(|field| field.text.clone())
            .unwrap_or_default();
        let generation = self
            .model
            .as_mut()
            .and_then(|model| model.set_filter(NameFilter::new(&words)));
        self.ask(generation);
    }

    fn set_options(&mut self, options: ViewOptions) {
        self.options = options;
        let generation = self
            .model
            .as_mut()
            .and_then(|model| model.set_options(options));
        self.ask(generation);
    }

    /// Opens the focused entry if it is a folder; true when it was.
    pub fn open_focused(&mut self) -> bool {
        let Some(snapshot) = self.state.snapshot().cloned() else {
            return false;
        };
        let Some(row) = self.state.selection().focus_row(&snapshot) else {
            return false;
        };
        if !snapshot.is_container(row) {
            return false;
        }
        self.open(snapshot.entry_path(row));
        true
    }

    /// A press on the entry `id`: select it alone, add or take it away
    /// (Ctrl), or extend to it (Shift), as in Dolphin.
    pub(crate) fn press(&mut self, id: u32, mods: rune::Mods) {
        let Some(snapshot) = self.state.snapshot().cloned() else {
            return;
        };
        let Some(row) = snapshot.row_of_entry(id) else {
            return;
        };
        if mods.shift {
            self.state.selection_mut().extend_to(&snapshot, row);
        } else if mods.ctrl {
            self.state.selection_mut().toggle(&snapshot, row);
        } else {
            self.state.selection_mut().select_only(&snapshot, row);
        }
    }

    /// The entry id of `name`, while it is listed.
    #[cfg(test)]
    pub(crate) fn id_of(&self, name: &str) -> Option<u32> {
        let snapshot = self.state.snapshot()?;
        snapshot
            .row_of(name.as_bytes())
            .map(|row| snapshot.entry_id(row))
    }

    /// A press on the list's empty space: nothing stays selected or focused
    /// (W-167).
    fn press_empty(&mut self) {
        if !std::mem::take(&mut self.band_ended) {
            self.state.selection_mut().clear();
        }
    }

    /// A drag over the list's empty space draws a rubber band; the entries it
    /// touches are selected, added to the selection with Ctrl, as in the Qt
    /// pane.
    fn band_drag(&mut self, drag: &rune::Drag, mods: rune::Mods) {
        let Some(snapshot) = self.state.snapshot().cloned() else {
            return;
        };
        let [sx, sy] = self.scrolled.get();
        // Content points: how far the list has scrolled, less its padding
        // (sideways in the details and icons views, above in compact).
        let (pad_x, pad_y) = match self.mode {
            ViewMode::Compact => (0.0, space::XS),
            _ => (space::XS, 0.0),
        };
        let at = |x: f32, y: f32| (x + sx - pad_x, y + sy - pad_y);
        match drag.phase {
            rune::Phase::Down => {
                self.band_start = Some(at(drag.x, drag.y));
                self.band_ended = false;
                self.band_kept = if mods.ctrl {
                    self.state.selection().clone()
                } else {
                    Selection::default()
                };
                self.band = None;
            }
            rune::Phase::Move => {
                let Some(start) = self.band_start else { return };
                let band = Rect::between(start, at(drag.x, drag.y));
                let rows = self.grid(snapshot.len()).rows_in(band);
                if mods.ctrl {
                    *self.state.selection_mut() = self.band_kept.clone();
                    self.state
                        .selection_mut()
                        .select_rows(&snapshot, rows, true);
                } else {
                    self.state
                        .selection_mut()
                        .select_rows(&snapshot, rows, false);
                }
                self.band = Some(band);
            }
            rune::Phase::Up => {
                self.band_start = None;
                self.band_ended = self.band.take().is_some();
            }
        }
    }

    /// Moves the keyboard focus by `step`; with `extend`, selects the range
    /// to it (the arrows, Home, End, Page Up and Down, with Shift).
    pub fn step(&mut self, step: Step, extend: bool, tx: &mut Tx) {
        let Some(snapshot) = self.state.snapshot().cloned() else {
            return;
        };
        let focus = self.state.selection().focus_row(&snapshot);
        let target = self.grid(snapshot.len()).step(focus, step);
        self.focus_on(target, extend, tx);
    }

    /// Jumps to the next entry starting with what was typed lately; false
    /// when `typed` is not text to look for.
    pub fn type_ahead(&mut self, typed: &str, tx: &mut Tx) -> bool {
        let Some(snapshot) = self.state.snapshot().cloned() else {
            return false;
        };
        if typed.trim().is_empty() {
            return false;
        }
        let focus = self.state.selection().focus_row(&snapshot);
        let target = self
            .type_ahead
            .find(typed, Instant::now(), &snapshot, focus);
        self.focus_on(target, false, tx);
        true
    }

    /// Selects and reveals `target`, or extends the selection to it.
    fn focus_on(&mut self, target: Option<usize>, extend: bool, tx: &mut Tx) {
        let Some(snapshot) = self.state.snapshot().cloned() else {
            return;
        };
        let Some(row) = target.filter(|_| !snapshot.is_empty()) else {
            return;
        };
        if extend {
            self.state.selection_mut().extend_to(&snapshot, row);
        } else {
            self.state.selection_mut().select_only(&snapshot, row);
        }
        if self.mode == ViewMode::Compact {
            self.reveal_column(row, tx);
        } else if let Some(key) = self.line_key(row) {
            tx.scroll_into_view_in(self.list.clone(), key.to_owned());
        }
    }

    /// Selects every entry (Ctrl+A).
    pub fn select_all(&mut self) {
        if let Some(snapshot) = self.state.snapshot().cloned() {
            self.state.selection_mut().select_all(&snapshot);
        }
    }

    /// Selects exactly the entries that were not (Ctrl+Shift+A).
    pub fn invert_selection(&mut self) {
        if let Some(snapshot) = self.state.snapshot().cloned() {
            self.state.selection_mut().invert(&snapshot);
        }
    }

    /// Selects nothing (Escape).
    pub fn clear_selection(&mut self) {
        self.state.selection_mut().clear();
    }

    /// Folders before files, or mixed with them.
    pub fn toggle_folders_first(&mut self) {
        let folders_first = !self.options.folders_first;
        self.set_options(ViewOptions {
            folders_first,
            ..self.options
        });
        self.save_view();
    }

    /// Compact: scrolls sideways so entry `row`'s column shows.
    fn reveal_column(&self, row: usize, tx: &mut Tx) {
        let layout = self.layout();
        let pitch = layout.cell_width.unwrap_or(1.0);
        let column = row / self.lanes.get().max(1);
        let visible = self.compact_visible.get().max(1);
        let first = self.compact_first;
        if column < first {
            tx.scroll_to_x(self.list.clone(), column as f32 * pitch);
        } else if column + 1 > first + visible {
            tx.scroll_to_x(self.list.clone(), (column + 1 - visible) as f32 * pitch);
        }
    }

    /// The key of the line of the list holding entry `row`: its first entry's.
    fn line_key(&self, row: usize) -> Option<&str> {
        let snapshot = self.state.snapshot()?;
        let first = row - row % self.lanes.get().max(1);
        self.keys
            .get(snapshot.entry_id(first) as usize)
            .map(|key| &**key)
    }

    /// The rows selected, in order.
    pub fn selected_rows(&self) -> Vec<usize> {
        self.state
            .snapshot()
            .map(|snapshot| self.state.selection().rows(snapshot))
            .unwrap_or_default()
    }

    /// Whether the entry at `row` can be entered.
    pub fn is_container(&self, row: usize) -> bool {
        self.state
            .snapshot()
            .is_some_and(|snapshot| snapshot.is_container(row))
    }

    /// A right-click on the entry `id`: it is selected alone unless it is
    /// already in the selection, as in Dolphin.
    fn press_for_menu(&mut self, id: u32) {
        let Some(snapshot) = self.state.snapshot().cloned() else {
            return;
        };
        if let Some(row) = snapshot.row_of_entry(id)
            && !self.state.selection().contains(&snapshot, row)
        {
            self.state.selection_mut().select_only(&snapshot, row);
        }
    }

    /// The paths of the selected entries.
    pub fn selected_paths(&self) -> Vec<PathBuf> {
        let Some(snapshot) = self.state.snapshot() else {
            return Vec::new();
        };
        self.state
            .selection()
            .rows(snapshot)
            .into_iter()
            .map(|row| snapshot.entry_path(row))
            .collect()
    }

    /// The status line, in `rustphin_view::pane`'s words.
    pub fn status(&self) -> String {
        if let Some(error) = &self.error {
            return error.clone();
        }
        let Some(snapshot) = self.state.snapshot() else {
            return "Opening…".to_owned();
        };
        if snapshot.total() == 0 && !snapshot.is_loading() {
            return "This folder is empty".to_owned();
        }
        let key = (
            snapshot.generation(),
            snapshot.len(),
            snapshot.is_loading(),
            self.state.selection().revision(),
        );
        if let Some((cached, words)) = &*self.status.borrow()
            && *cached == key
        {
            return words.clone();
        }
        let words = self.status_words(snapshot);
        *self.status.borrow_mut() = Some((key, words.clone()));
        words
    }

    fn status_words(&self, snapshot: &Snapshot) -> String {
        let selected = self.state.selection().rows(snapshot);
        let parts = status_parts(&StatusFacts {
            shown: snapshot.len(),
            unfiltered: snapshot.unfiltered_len(),
            total: snapshot.total(),
            selected: selected.len(),
            loading: snapshot.is_loading(),
            shown_size: total_size(snapshot, 0..snapshot.len()),
            selected_size: total_size(snapshot, selected.iter().copied()),
            ..StatusFacts::default()
        });
        match parts.selection {
            Some(selection) => format!("{selection} · {}", parts.total),
            None => parts.total,
        }
    }

    fn headings(&self, t: &Theme, columns: Columns, at: At) -> El {
        let heading = |label: &'static str, key: SortKey, width: Option<f32>| {
            let sorted = self.options.sort == key;
            let arrow = match (sorted, self.options.descending) {
                (false, _) => None,
                (true, false) => Some(&icons::ARROW_UP),
                (true, true) => Some(&icons::ARROW_DOWN),
            };
            let mut cell = row()
                .key(self.part(&format!("sort-{label}")))
                .h_full()
                .px(space::SM)
                .gap(space::XS)
                .center_y()
                .role("columnheader")
                .label(label)
                .focusable(true)
                .hover(t.hover)
                .on_press(move |s: &mut Ui| {
                    s.focus_pane(at);
                    s.tabs.at_mut(at).sort_by(key);
                })
                .child(text(label).font(t.body()).color(if sorted {
                    t.text
                } else {
                    t.text_muted
                }));
            if let Some(arrow) = arrow {
                cell = cell.child(icon(arrow, size::ICON_SMALL).color(t.text_muted));
            }
            match width {
                Some(w) => cell.w(w),
                None => cell.grow(1.0),
            }
        };
        let mut line = row()
            .key(self.part("headings"))
            .w_full()
            .h(size::ROW)
            .px(space::XS)
            .fill(t.chrome)
            .child(heading("Name", SortKey::Name, None));
        if columns.size {
            line = line.child(heading("Size", SortKey::Size, Some(size::COLUMN_SIZE)));
        }
        if columns.modified {
            line = line.child(heading(
                "Modified",
                SortKey::Modified,
                Some(size::COLUMN_MODIFIED),
            ));
        }
        if columns.kind {
            line = line.child(heading("Type", SortKey::Type, Some(size::COLUMN_TYPE)));
        }
        line
    }
}

/// The pane `at`: in a split, its location over it, the one with the
/// keyboard marked; then its list; then its status line, as in the Qt pane.
pub fn view(s: &Ui, cx: &mut Cx<Ui>, at: At) -> El {
    let t = &s.theme;
    let pane = s.tabs.at(at);
    let split = s.tabs.workspace().active().is_split();
    let current = s.tabs.active_at() == at;
    let mut frame = col().w_full().h_full().min_w(0.0).min_h(0.0);
    if split {
        let location = pane
            .location()
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut header = col()
            .key(pane.part("header"))
            .w_full()
            .h(size::PATH_BAR)
            .fill(if current { t.chrome_raised } else { t.chrome })
            .role("heading")
            .label(location.clone())
            .on_press(move |s: &mut Ui| s.focus_pane(at))
            .child(
                row().w_full().grow(1.0).px(space::MD).center_y().child(
                    text(location)
                        .font(t.data())
                        .color(if current { t.text } else { t.text_muted })
                        .truncate_middle(),
                ),
            );
        if current {
            header = header.child(el().w_full().h(size::SELECTION_BAR).fill(t.accent));
        }
        frame = frame.child(header);
    }
    frame = frame.child(list(s, cx, at));
    if let Some(field) = &pane.filter {
        frame = frame.child(filter_bar(s, at, field));
    }
    frame.child(
        row()
            .key(pane.part("status"))
            .w_full()
            .h(size::STATUS)
            .px(space::MD)
            .center_y()
            .fill(t.chrome)
            .role("status")
            .child(
                text(pane.status())
                    .font(t.small_data())
                    .color(t.text_muted)
                    .truncate(),
            ),
    )
}

/// Dolphin's filter bar under the list: only names holding what is typed
/// show; Escape or the close button ends it, Enter or Down hands the
/// keyboard back to the list.
fn filter_bar(s: &Ui, at: At, field: &TextEdit) -> El {
    let t = &s.theme;
    let pane = s.tabs.at(at);
    let input = text_input(field, t.body())
        .key(pane.part("filter"))
        .single_line()
        .grow(1.0)
        .color(t.text)
        .placeholder("Filter by name", t.text_muted)
        .label("Filter")
        .on_edit(move |s: &mut Ui| {
            let pane = s.tabs.at_mut(at);
            match pane.filter.as_mut() {
                Some(field) => field,
                None => &mut pane.filter_spare,
            }
        })
        .on_input_change(move |s: &mut Ui, _| s.tabs.at_mut(at).filter_changed())
        .on_input_key(
            move |s: &mut Ui, key: &rune::KeyEvent, tx: &mut Tx| match key.key {
                rune::Key::Escape => {
                    s.tabs.at_mut(at).close_filter();
                    true
                }
                rune::Key::Enter | rune::Key::Down => {
                    tx.blur();
                    true
                }
                _ => false,
            },
        );
    row()
        .key(pane.part("filter-bar"))
        .w_full()
        .h(size::FILTER_BAR)
        .pl(space::MD)
        .pr(space::XS)
        .gap(space::SM)
        .center_y()
        .fill(t.chrome)
        .child(icon(&icons::FUNNEL, size::ICON).color(t.text_muted))
        .child(
            row()
                .grow(1.0)
                .max_w(size::FILTER_FIELD_MAX)
                .h(size::FILTER_FIELD)
                .px(space::SM)
                .center_y()
                .radius(size::RADIUS)
                .fill(t.content)
                .border(
                    if field.focused { 2.0 } else { 1.0 },
                    if field.focused {
                        t.accent
                    } else {
                        t.border_strong
                    },
                )
                .child(input),
        )
        .child(el().grow(1.0))
        .child(
            el().key(pane.part("filter-close"))
                .size(size::TOOL_BUTTON, size::TOOL_BUTTON)
                .center()
                .radius(size::RADIUS)
                .role("button")
                .label("Close the filter")
                .help("Close the filter (Esc)")
                .hover(t.hover)
                .on_press(move |s: &mut Ui| s.tabs.at_mut(at).close_filter())
                .child(icon(&icons::X, size::ICON).color(t.text_muted)),
        )
}

/// The column headings and the list, built only where it shows.
fn list(s: &Ui, cx: &mut Cx<Ui>, at: At) -> El {
    let pane = s.tabs.at(at);
    let t = &s.theme;
    if pane.mode == ViewMode::Compact {
        let [width, height] = cx
            .layout_size(pane.list_key())
            .unwrap_or([f32::MAX, f32::MAX]);
        return col()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .fill(t.content)
            .child(with_band(s, at, compact(s, at, width, height)));
    }
    let width = cx.layout_size(pane.list_key()).map_or(f32::MAX, |[w, _]| w);
    let columns = Columns::for_width(width);
    pane.columns.set(columns);
    let layout = pane.layout();
    let lanes = match pane.mode {
        ViewMode::Icons => layout.columns((width - 2.0 * space::XS).max(0.0)),
        _ => 1,
    };
    pane.lanes.set(lanes);
    let count = pane.state.snapshot().map_or(0, |s| s.len());
    let lines = count.div_ceil(lanes);
    let generation = pane.state.snapshot().map_or(0, |s| s.generation());
    let build = match pane.mode {
        ViewMode::Icons => icon_line,
        _ => entry_row,
    };
    let rows = col()
        .key(pane.part("rows"))
        .w_full()
        .px(space::XS)
        .growth(GrowthSpec::default())
        .role("list")
        .label("Folder contents")
        .virtual_rows(
            lines,
            layout.row_height,
            move |s: &Ui, line| line_key(s, at, line),
            move |s: &Ui, i| build(s, at, i),
        )
        .virtual_rows_version((generation, pane.zoom, lanes, pane.mode == ViewMode::Icons));
    let mut shown = col().w_full().grow(1.0).min_h(0.0).fill(t.content);
    if pane.mode == ViewMode::Details {
        shown = shown.child(pane.headings(t, columns, at));
    }
    let scrolled = pane.scrolled.clone();
    let list = col()
        .key(pane.list_key())
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .on_scroll_offset(move |at| scrolled.set(at.offset))
        .child(rows);
    shown.child(with_band(s, at, list))
}

/// The compact view: entries down each column, the columns side by side,
/// scrolling sideways. RUNE virtualises vertical lists only, so only the
/// columns in view (and one either side) are built, between spacers as
/// wide as the columns left out.
fn compact(s: &Ui, at: At, width: f32, height: f32) -> El {
    let pane = s.tabs.at(at);
    let layout = pane.layout();
    let pitch = layout.cell_width.unwrap_or(1.0);
    let lanes = layout.rows((height - 2.0 * space::XS).max(0.0));
    pane.lanes.set(lanes);
    let count = pane.state.snapshot().map_or(0, |s| s.len());
    let columns = count.div_ceil(lanes);
    let visible = ((width / pitch).floor() as usize).max(1);
    pane.compact_visible.set(visible);
    let first = pane.compact_first.saturating_sub(1).min(columns);
    let last = (pane.compact_first + visible + 1).min(columns);
    let seen = pane.compact_seen.clone();
    let scrolled = pane.scrolled.clone();
    let wake = pane.wake.clone();
    let strip = row()
        .key(pane.part("columns"))
        .h_full()
        .w(columns as f32 * pitch)
        .py(space::XS)
        .child(el().w(first as f32 * pitch))
        .children((first..last).map(|column| {
            col().key(format!("c{column}")).w(pitch).children(
                (column * lanes..((column + 1) * lanes).min(count)).map(|i| compact_cell(s, at, i)),
            )
        }));
    col()
        .key(pane.list_key())
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .role("list")
        .label("Folder contents")
        .scroll_x()
        .on_scroll_offset(move |at| {
            scrolled.set(at.offset);
            let column = (at.offset[0].max(0.0) / pitch) as usize;
            if seen.get() != column {
                seen.set(column);
                if let Some(wake) = &wake {
                    wake();
                }
            }
        })
        .child(strip)
}

/// The list's scroll viewport with what its empty space does: a press clears
/// the selection, a drag draws a rubber band, drawn over the list.
fn with_band(s: &Ui, at: At, viewport: El) -> El {
    let t = &s.theme;
    let pane = s.tabs.at(at);
    let viewport = viewport
        .on_press(move |s: &mut Ui| {
            s.focus_pane(at);
            s.tabs.at_mut(at).press_empty();
        })
        .on_drag(move |s: &mut Ui, drag, tx: &mut Tx| {
            let mods = tx.mods();
            s.focus_pane(at);
            s.tabs.at_mut(at).band_drag(drag, mods);
        })
        // A right-click beside the entries: the folder's own menu.
        .on_secondary_press(move |s: &mut Ui, p: rune::PointerPress, _| {
            s.focus_pane(at);
            crate::menu::open(s, at, p.x, p.y, false);
        });
    let mut area = col().w_full().grow(1.0).min_h(0.0).child(viewport);
    if let Some(band) = pane.band {
        let [sx, sy] = pane.scrolled.get();
        let (pad_x, pad_y) = match pane.mode {
            ViewMode::Compact => (0.0, space::XS),
            _ => (space::XS, 0.0),
        };
        area = area.child(
            el().key(pane.part("band"))
                .absolute(band.left - sx + pad_x, band.top - sy + pad_y)
                .size(band.right - band.left, band.bottom - band.top)
                .fill(t.accent.alpha(0.15))
                .border(1.0, t.accent)
                .inert(),
        );
    }
    area
}

/// Entry `i` in the compact view: its small icon beside its name.
fn compact_cell(s: &Ui, at: At, i: usize) -> El {
    let t = &s.theme;
    let pane = s.tabs.at(at);
    let Some(snapshot) = pane.state.snapshot() else {
        return el();
    };
    let layout = pane.layout();
    let id = snapshot.entry_id(i);
    let name = String::from_utf8_lossy(snapshot.name(i)).into_owned();
    let selected = pane.state.selection().contains(snapshot, i);
    let focused = pane.state.selection().focus_row(snapshot) == Some(i);
    let fill = match (selected, focused) {
        (true, _) => t.selection,
        (false, true) => t.current,
        (false, false) => Color::TRANSPARENT,
    };
    let opacity = entry_opacity(snapshot.is_hidden(i), false, selected, pane.hidden_opacity);
    let entry = row()
        .key(format!("e{id}"))
        .w(layout.cell_width.unwrap_or(1.0) - space::SM)
        .h(layout.row_height)
        .px(space::SM)
        .gap(space::SM)
        .center_y()
        .radius(size::RADIUS)
        .fill(fill)
        .hover(t.hover)
        .role("listitem")
        .label(name.clone())
        .focus_selected(selected)
        .child(entry_glyph(s, at, i, layout.icon, selected))
        .child(
            text(name)
                .font(rune::TextStyle::new(layout.name_text * t.text_scale, 400.0))
                .color(if selected { t.on_selection } else { t.text })
                .truncate_middle()
                .grow(1.0)
                .shrink(),
        );
    let entry = entry_handlers(entry, at, id);
    if opacity < 1.0 {
        entry.dim(opacity)
    } else {
        entry
    }
}

/// The key of line `line` of the list: its first entry's id.
fn line_key(s: &Ui, at: At, line: usize) -> Cow<'_, str> {
    let pane = s.tabs.at(at);
    let first = line * pane.lanes.get().max(1);
    let key = pane
        .state
        .snapshot()
        .and_then(|snapshot| pane.keys.get(snapshot.entry_id(first) as usize));
    Cow::Borrowed(key.map_or("", |key| &**key))
}

/// What every entry, in any view, does with the pointer: select on a press,
/// drag the selection out, open on a double press.
fn entry_handlers(entry: El, at: At, id: u32) -> El {
    entry
        .on_press_tx(move |s: &mut Ui, tx: &mut Tx| {
            s.focus_pane(at);
            s.tabs.at_mut(at).press(id, tx.mods());
        })
        .on_drag(move |s: &mut Ui, drag, _| {
            // The first move past the threshold hands the drag to the desktop.
            if drag.phase == rune::Phase::Move && drag.data == 0.0 {
                drag.data = 1.0;
                let paths = dragged_paths(s.tabs.at(at), id);
                s.desktop.drag_out(&paths);
            }
        })
        .on_double_press(move |s: &mut Ui| {
            s.focus_pane(at);
            let pane = s.tabs.at_mut(at);
            pane.press(id, rune::Mods::default());
            pane.open_focused();
        })
        .on_secondary_press(move |s: &mut Ui, p: rune::PointerPress, _| {
            s.focus_pane(at);
            s.tabs.at_mut(at).press_for_menu(id);
            crate::menu::open(s, at, p.x, p.y, true);
        })
}

/// An entry's theme icon at `side` points, or the interface's own.
fn entry_glyph(s: &Ui, at: At, i: usize, side: f32, selected: bool) -> El {
    let t = &s.theme;
    let Some(snapshot) = s.tabs.at(at).state.snapshot() else {
        return el();
    };
    let folder = snapshot.is_container(i);
    // A link looks like what it points to, as in Dolphin.
    let typed = snapshot.link_target_name(i).unwrap_or(snapshot.name(i));
    if let Some(picture) = thumbnail(s, at, i, typed, side) {
        return el()
            .size(side, side)
            .pixels_fit(picture.pixels(), rune::SurfaceFit::Fit);
    }
    match s
        .icons
        .as_ref()
        .and_then(|icons| icons.entry(typed, folder, side, s.scale.get()))
    {
        Some(image) => el().size(side, side).pixels(image.pixels()),
        None => icon(if folder { &icons::FOLDER } else { &icons::FILE }, side).color(if selected {
            t.on_selection
        } else {
            t.text_muted
        }),
    }
}

/// Entry `i`'s thumbnail at `side` points, when it may have one and it is
/// made; asking makes it (`Thumbs::get`).
fn thumbnail(s: &Ui, at: At, i: usize, typed: &[u8], side: f32) -> Option<rune::Image> {
    let pane = s.tabs.at(at);
    let snapshot = pane.state.snapshot()?;
    let place = PreviewPlace {
        container: snapshot.is_container(i),
        previews_on: pane.thumbs.borrow().shown(),
        edge: side,
        in_trash: false,
        as_admin: false,
    };
    if !place.may_preview() || !has_thumbnail(crate::types::get()?.mime(typed, false)) {
        return None;
    }
    let size = ThumbSize::for_edge((side * s.scale.get()).round() as u32);
    let png = pane.thumbs.borrow_mut().get(snapshot.entry_path(i), size)?;
    Some(s.icons.as_ref()?.picture(&png, side, s.scale.get()))
}

/// Line `line` of the icons view: its entries side by side.
fn icon_line(s: &Ui, at: At, line: usize) -> El {
    let pane = s.tabs.at(at);
    let Some(snapshot) = pane.state.snapshot() else {
        return el();
    };
    let lanes = pane.lanes.get().max(1);
    let start = line * lanes;
    let end = (start + lanes).min(snapshot.len());
    let layout = pane.layout();
    row()
        .w_full()
        .h(layout.row_height)
        .children((start..end).map(|i| icon_cell(s, at, i)))
}

/// Entry `i` in the icons view: its large icon over its name.
fn icon_cell(s: &Ui, at: At, i: usize) -> El {
    let t = &s.theme;
    let pane = s.tabs.at(at);
    let Some(snapshot) = pane.state.snapshot() else {
        return el();
    };
    let layout = pane.layout();
    let cell = layout.cell_width.unwrap_or(layout.row_height);
    let id = snapshot.entry_id(i);
    let name = String::from_utf8_lossy(snapshot.name(i)).into_owned();
    let selected = pane.state.selection().contains(snapshot, i);
    let focused = pane.state.selection().focus_row(snapshot) == Some(i);
    let fill = match (selected, focused) {
        (true, _) => t.selection,
        (false, true) => t.current,
        (false, false) => Color::TRANSPARENT,
    };
    let opacity = entry_opacity(snapshot.is_hidden(i), false, selected, pane.hidden_opacity);
    let entry = col()
        .key(format!("e{id}"))
        .w(cell - space::SM)
        .h(layout.row_height - space::SM)
        .mx(space::XS)
        .my(space::XS)
        .py(space::SM)
        .gap(space::XS)
        .items_center()
        .radius(size::RADIUS)
        .fill(fill)
        .border(if selected { 1.0 } else { 0.0 }, t.accent)
        .hover(t.hover)
        .role("listitem")
        .label(name.clone())
        .focus_selected(selected)
        .child(entry_glyph(s, at, i, layout.icon, selected))
        .child(
            text(name)
                .font(rune::TextStyle::new(layout.name_text * t.text_scale, 400.0))
                .color(if selected { t.on_selection } else { t.text })
                .align(rune::Align::Center)
                .max_lines(2)
                .w(cell - 2.0 * space::SM),
        );
    let entry = entry_handlers(entry, at, id);
    if opacity < 1.0 {
        entry.dim(opacity)
    } else {
        entry
    }
}

/// The paths a drag from the entry `id` carries: the selection, or the entry
/// alone when nothing is selected.
fn dragged_paths(pane: &Pane, id: u32) -> Vec<PathBuf> {
    let paths = pane.selected_paths();
    if !paths.is_empty() {
        return paths;
    }
    pane.state
        .snapshot()
        .and_then(|s| s.row_of_entry(id).map(|row| s.entry_path(row)))
        .into_iter()
        .collect()
}

fn entry_row(s: &Ui, at: At, i: usize) -> El {
    let t = &s.theme;
    let pane = s.tabs.at(at);
    let Some(snapshot) = pane.state.snapshot() else {
        return el();
    };
    let id = snapshot.entry_id(i);
    // Names are bytes; this lossy text is for drawing only.
    let name = String::from_utf8_lossy(snapshot.name(i)).into_owned();
    let folder = snapshot.is_container(i);
    let selected = pane.state.selection().contains(snapshot, i);
    let focused = pane.state.selection().focus_row(snapshot) == Some(i);
    let ink = if selected { t.on_selection } else { t.text };
    let fill = match (selected, focused) {
        (true, _) => t.selection,
        (false, true) => t.current,
        (false, false) => Color::TRANSPARENT,
    };
    let metadata = snapshot.metadata(i);
    let columns = pane.columns.get();
    let layout = pane.layout();
    let glyph = entry_glyph(s, at, i, layout.icon, selected);
    let opacity = entry_opacity(snapshot.is_hidden(i), false, selected, pane.hidden_opacity);
    let mut line = row()
        .w_full()
        .h(layout.row_height)
        .pr(space::SM)
        .gap(space::SM)
        .center_y()
        .radius(size::RADIUS)
        .fill(fill)
        .hover(t.hover)
        .role("listitem")
        .label(name.clone())
        .focus_selected(selected)
        // A selected entry's 2 px royal-blue edge (DESIGN.md).
        .child(
            el().key("edge")
                .w(size::SELECTION_BAR)
                .h_full()
                .fill(if selected {
                    t.accent
                } else {
                    Color::TRANSPARENT
                }),
        )
        .child(glyph)
        .child(
            text(name)
                .font(rune::TextStyle::new(layout.name_text * t.text_scale, 400.0))
                .color(ink)
                .truncate_middle()
                .grow(1.0)
                .shrink(),
        );
    let data = rune::TextStyle::new(layout.data_text * t.text_scale, 400.0).mono();
    if columns.size {
        let words = format::size_column(folder, metadata.map(|m| m.size));
        line = line.child(
            row()
                .w(size::COLUMN_SIZE)
                .pr(space::SM)
                .justify_end()
                .child(text(words).font(data).color(t.text_muted)),
        );
    }
    if columns.modified {
        let words = metadata
            .map(|m| format::timestamp(m.modified, &pane.zone))
            .unwrap_or_default();
        line = line.child(
            el().w(size::COLUMN_MODIFIED)
                .px(space::SM)
                .child(text(words).font(data).color(t.text_muted).truncate()),
        );
    }
    if columns.kind {
        let typed = snapshot.link_target_name(i).unwrap_or(snapshot.name(i));
        let words = crate::types::get()
            .map(|types| types.description(types.mime(typed, folder)).to_string())
            .unwrap_or_default();
        line = line.child(
            el().w(size::COLUMN_TYPE)
                .px(space::SM)
                // Words, not figures: the body face at the data size.
                .child(
                    text(words)
                        .font(rune::TextStyle::new(layout.data_text * t.text_scale, 400.0))
                        .color(t.text_muted)
                        .truncate(),
                ),
        );
    }
    let line = entry_handlers(line, at, id);
    if opacity < 1.0 {
        line.dim(opacity)
    } else {
        line
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// A complete snapshot of a folder holding `names`.
    fn listed(names: &[&str]) -> (tempfile::TempDir, Arc<Snapshot>) {
        let dir = tempfile::tempdir().unwrap();
        for name in names {
            std::fs::write(dir.path().join(name), "x").unwrap();
        }
        let (mut model, events) = DirectoryModel::new(Arc::new(RealFs)).unwrap();
        model.open(dir.path());
        loop {
            if let Ok(ModelEvent::Snapshot(snapshot)) = events.recv()
                && !snapshot.is_loading()
            {
                return (dir, snapshot);
            }
        }
    }

    #[test]
    fn every_listed_entry_has_its_id_as_key_and_the_table_is_shared_when_nothing_is_new() {
        let (_dir, snapshot) = listed(&["a", "b", "c"]);
        let keys = keys_for(&Keys::default(), &snapshot);
        for row in 0..snapshot.len() {
            let id = snapshot.entry_id(row);
            assert_eq!(&*keys[id as usize], id.to_string());
        }
        let again = keys_for(&keys, &snapshot);
        assert!(Arc::ptr_eq(&keys, &again), "shared, not copied");
    }
}
