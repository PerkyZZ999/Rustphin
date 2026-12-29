//! One browsing pane on RUNE (W-173d): the folder's entries from the core's
//! snapshots as a details list, built only where it shows (`virtual_rows`,
//! keyed by the core's entry id so a row keeps its identity across sorts and
//! live updates). Selection is the core's (`Selection`, by entry id); the
//! wording and decisions are `rustphin_view::pane`'s, as in the Qt pane.

use crate::widgets::Squircle;
use std::{borrow::Cow, cell::Cell, path::PathBuf, rc::Rc, sync::Arc, time::Instant};

use jiff::tz::TimeZone;
use rune::{
    Color, Cx, El, GrowthSpec, ScrollSpec, TextEdit, Tx, col, el, icon, row, text, text_input,
};
use rustphin_core::{
    DirectoryModel, EntryKind, FolderSizer, FolderTotals, LoadError, ModelEvent, NameFilter,
    Selection, Snapshot, SortKey, ViewOptions,
};
use rustphin_platform::tree_size::TreeWalker;
use rustphin_view::{
    columns::{Column, Columns},
    folder_views::FolderView,
    format,
    layout::{DEFAULT_ZOOM, Grid, Layout, Rect, Step, ViewMode, ZOOM_LEVELS},
    metrics::{size, space},
    pane::{
        Failure, PreviewPlace, StatusFacts, TypeAhead, Way, empty_state, entry_opacity,
        status_parts,
    },
    pane_state::PaneState,
    sections::{Laid, Line, RowFacts, Sections},
};

use crate::{app::Ui, icons, pane_thumbs::Thumbs, tabs::At, theme::Theme};

/// Entry id `id` as text: the key of the entry's row. Written on the stack,
/// because RUNE asks for every row's key whenever a listing grows (R-101: no
/// UI-thread task over 16 ms).
fn with_key<R>(id: u32, take: impl FnOnce(&str) -> R) -> R {
    let mut digits = [0_u8; 10];
    let mut at = digits.len();
    let mut left = id;
    loop {
        at -= 1;
        digits[at] = b'0' + (left % 10) as u8;
        left /= 10;
        if left == 0 {
            break;
        }
    }
    take(std::str::from_utf8(&digits[at..]).unwrap_or_default())
}

/// The sections of `snapshot` when it shows in groups (W-240). Made with
/// the snapshot, off the UI thread: it reads every row.
fn sections_for(snapshot: &Snapshot) -> Sections {
    let options = snapshot.options();
    if !options.groups {
        return Sections::default();
    }
    Sections::of(
        (0..snapshot.len()).map(|row| RowFacts {
            name: snapshot.name(row),
            container: snapshot.is_container(row),
            metadata: snapshot.metadata(row),
        }),
        options.sort,
        options.folders_first,
        &TimeZone::system(),
        jiff::Timestamp::now(),
    )
}

/// What reaches the pane from the model's thread, and from the threads that
/// carry a selection over to a re-read listing.
enum Incoming {
    /// A listing, with the sections that Show in groups draws (W-240).
    Listing(Arc<Snapshot>, Arc<Sections>),
    /// The folder shown went away; the model moved to an ancestor.
    Moved { generation: u64, from: PathBuf },
    /// Opening a folder failed; the model stays at it.
    Failed {
        generation: u64,
        path: PathBuf,
        error: LoadError,
    },
    /// Something about the folder shown was found out (it is a trash):
    /// the view changes.
    Learnt,
    /// More of the folders' totals.
    Sizes(Arc<FolderTotals>),
    /// The selection carried over by name to a re-read listing.
    Carried {
        snapshot: Arc<Snapshot>,
        revision: u64,
        selection: Selection,
    },
}

/// What the status line depends on: the snapshot's generation, its rows,
/// whether it is still loading, and the selection's revision.
type StatusKey = (u64, usize, bool, u64, bool, bool);

/// A pane that listed this many entries gives their memory back to the
/// system once it is gone (R-102).
const LARGE_LISTING: usize = 50_000;

/// How long the window has to drop what it showed of a pane that is gone.
const LET_GO: std::time::Duration = std::time::Duration::from_millis(500);

/// How long the status line says a reload happened (W-168).
const RELOADED_FOR: std::time::Duration = std::time::Duration::from_millis(2500);

/// A pane: the model it asks, the snapshot it shows, and what is selected.
pub struct Pane {
    /// The list's scroll viewport's key, for scroll requests and its
    /// width; unique in the window, so each tab's and side's list keeps its
    /// own scroll.
    list: String,
    /// Keys its other elements apart from other panes'.
    serial: u32,
    model: Option<DirectoryModel>,
    incoming: Option<flume::Receiver<Incoming>>,
    /// Where carried selections are sent, to arrive with the model's news.
    carried: Option<flume::Sender<Incoming>>,
    /// The listing shown, the selection in it and what arrives next
    /// (`rustphin_view::pane_state`, as in the Qt pane).
    state: PaneState,
    /// A folder listed in full for the first time since it was entered,
    /// for the recent folders.
    visited: Option<PathBuf>,
    /// The name field over the entry being renamed.
    pub rename: Option<TextEdit>,
    /// What the name field edits in the frame it closes in.
    rename_spare: TextEdit,
    /// An entry just selected for the user (a new folder, a search result):
    /// its row is to be scrolled into view.
    reveal_name: Option<Vec<u8>>,
    /// The folder shown cannot be written to (checked off the UI thread).
    read_only: Arc<Learnt<bool>>,
    /// The trash directory whose contents the folder shown is, if it is
    /// one (found off the UI thread).
    trash_dir: Arc<Learnt<Option<PathBuf>>>,
    /// The filter bar's field, while it is open (Dolphin's filter bar).
    filter: Option<TextEdit>,
    /// What the filter field edits in the frame it closes in.
    filter_spare: TextEdit,
    /// The sections of a snapshot, made with it on the model's thread.
    sections: (std::sync::Weak<Snapshot>, Arc<Sections>),
    /// The sections laid out at the icons to a line last drawn.
    laid: std::cell::RefCell<Laid>,
    type_ahead: TypeAhead,
    options: ViewOptions,
    zone: TimeZone,
    /// The detail columns that fit, as the last view measured them; the rows
    /// built after it read them.
    columns: std::cell::RefCell<Columns>,
    /// The detail columns chosen in Settings, Views.
    chosen: Columns,
    /// Settings has folders' sizes calculated.
    folder_sizes: bool,
    /// The model counts them now: wanted, and neither the trash nor an
    /// administrator's listing (D-046).
    sizing: bool,
    /// The newest folders' totals, and the newest of the listing before.
    totals: Option<Arc<FolderTotals>>,
    totals_before: Option<Arc<FolderTotals>>,
    /// The listing and rows last said to be in view.
    told_in_view: (u64, usize, usize),
    /// The status line for (generation, rows, loading, selection revision):
    /// summing 500,000 sizes on every commit would cost the UI thread more
    /// than a frame (R-101).
    status: std::cell::RefCell<Option<(StatusKey, String)>>,
    /// When the listing on its way was asked for, and its generation.
    asked: Cell<Option<(Instant, u64)>>,
    /// The zoom level, `0..ZOOM_LEVELS`.
    zoom: usize,
    /// Ctrl+wheel travel not yet turned into a zoom step.
    wheel_zoom: f32,
    /// Details or icons (compact: W-173d's next step).
    mode: ViewMode,
    /// Entries to a line of the grid (a column in compact), as the last view
    /// measured them.
    lanes: Cell<usize>,
    /// Compact: whole columns the viewport shows.
    compact_visible: Cell<usize>,
    /// Wakes the window from the scroll handler.
    wake: Option<rune::Waker>,
    /// The list viewport's rect in window points, as the last view laid it
    /// out: where a menu asked for from the keyboard opens.
    list_rect: Cell<[f32; 4]>,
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
    /// Reloads asked by the user: the toolbar's Reload icon turns once for
    /// each (W-168).
    pub(crate) reload_turns: u32,
    /// Why the name typed in the rename field cannot be used, while it is
    /// said beside the field (W-174d).
    pub(crate) rename_problem: Option<String>,
    /// The rename field was just refused: it is kicked aside this frame
    /// and springs back, a shake (W-174d).
    pub(crate) shake: bool,
    /// When a reload the user asked for was listed in full: the status line
    /// says so for a moment (W-168).
    reloaded_at: Option<Instant>,
    /// The folder the list last showed, and whether reaching it went deeper:
    /// which way the next folder's list slides in (W-174c).
    shown: std::cell::RefCell<Option<(PathBuf, bool)>>,
    /// Pictures' thumbnails, asked for by the cells as they are built.
    thumbs: std::cell::RefCell<Thumbs>,
    /// What Git says of the entries (W-288).
    pub git: crate::git_marks::GitMarks,
    /// Hidden entries' opacity (Settings, Appearance).
    pub hidden_opacity: f32,
    /// The default view's epoch this pane last took up.
    view_epoch: u64,
    /// Why the model could not start, said in the status line.
    error: Option<String>,
}

impl Pane {
    /// A pane drawn with the settings' view, hidden-entry opacity and
    /// thumbnails; `serial` keys its elements apart from other panes'.
    pub fn new(serial: u32) -> Self {
        let (chosen, folder_sizes, hidden_opacity, previews, view, epoch) =
            crate::prefs::with(|store| {
                let settings = store.settings();
                (
                    settings.columns(),
                    settings.folder_sizes(),
                    settings.hidden_opacity() as f32 / 100.0,
                    settings.previews(),
                    store.default_view(),
                    store.view_epoch(),
                )
            });
        let mut pane = Self::bare(serial);
        pane.chosen = chosen;
        pane.folder_sizes = folder_sizes;
        pane.hidden_opacity = hidden_opacity;
        pane.view_epoch = epoch;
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
            carried: None,
            state: PaneState::default(),
            visited: None,
            filter: None,
            filter_spare: TextEdit::new(String::new()),
            rename: None,
            rename_spare: TextEdit::new(String::new()),
            reveal_name: None,
            read_only: Arc::default(),
            trash_dir: Arc::default(),
            sections: (std::sync::Weak::new(), Arc::default()),
            laid: std::cell::RefCell::default(),
            type_ahead: TypeAhead::default(),
            options: ViewOptions {
                details: true,
                ..ViewOptions::default()
            },
            zone: TimeZone::system(),
            columns: std::cell::RefCell::default(),
            chosen: Columns::default(),
            folder_sizes: true,
            sizing: false,
            totals: None,
            totals_before: None,
            told_in_view: (0, 0, 0),
            status: std::cell::RefCell::new(None),
            asked: Cell::new(None),
            zoom: DEFAULT_ZOOM,
            wheel_zoom: 0.0,
            mode: ViewMode::Details,
            lanes: Cell::new(1),
            compact_visible: Cell::new(1),
            wake: None,
            list_rect: Cell::new([0.0; 4]),
            scrolled: Rc::default(),
            band_start: None,
            band: None,
            band_kept: Selection::default(),
            band_ended: false,
            reload_turns: 0,
            rename_problem: None,
            shake: false,
            reloaded_at: None,
            shown: std::cell::RefCell::default(),
            thumbs: std::cell::RefCell::default(),
            git: crate::git_marks::GitMarks::default(),
            hidden_opacity: rustphin_view::colors::HIDDEN_OPACITY,
            view_epoch: 0,
            error: None,
        }
    }

    /// The list's scroll viewport's key.
    pub fn list_key(&self) -> &str {
        &self.list
    }

    /// The key of its element `part`.
    pub(crate) fn part(&self, part: &str) -> String {
        crate::target::pane_part(self.serial, part)
    }

    /// Whether [`Pane::start`] ran.
    pub fn started(&self) -> bool {
        self.wake.is_some()
    }

    /// What the pane's tab is called: its folder's name, once it shows.
    pub fn title(&self) -> Option<String> {
        if let Some(dir) = self.trash_dir() {
            return Some(rustphin_view::pane::trash_label(&dir));
        }
        self.location()
            .map(|folder| rustphin_view::workspace::folder_label(&folder))
    }

    /// Starts the pane's model and opens `folder`. `wake` is called from the
    /// model's thread whenever a snapshot is ready.
    pub fn start(&mut self, folder: PathBuf, wake: rune::Waker, fs: Arc<dyn rustphin_core::Fs>) {
        self.wake = Some(wake.clone());
        self.thumbs.get_mut().set_waker(wake);
        self.list_through(fs, folder);
    }

    /// Lists through `fs` (the administrator's helper, or the user's own
    /// filesystem again) from the folder shown, as the Qt pane's
    /// `switch_filesystem`.
    pub fn switch_filesystem(&mut self, fs: Arc<dyn rustphin_core::Fs>) {
        let Some(folder) = self.location() else {
            return;
        };
        self.state.leave_filesystem();
        self.list_through(fs, folder);
    }

    /// Starts a model over `fs` and opens `folder` in it.
    fn list_through(&mut self, fs: Arc<dyn rustphin_core::Fs>, folder: PathBuf) {
        let Some(wake) = self.wake.clone() else {
            return;
        };
        match DirectoryModel::new(fs) {
            Ok((mut model, events)) => {
                let (sender, incoming) = flume::unbounded();
                self.carried = Some(sender.clone());
                let spawned = std::thread::Builder::new()
                    .name("rustphin-pane".into())
                    .spawn(move || {
                        let mut most = 0;
                        while let Ok(event) = events.recv() {
                            let news = match event {
                                ModelEvent::Snapshot(snapshot) => {
                                    most = most.max(snapshot.total());
                                    let sections = Arc::new(sections_for(&snapshot));
                                    Incoming::Listing(snapshot, sections)
                                }
                                ModelEvent::FolderSizes(totals) => Incoming::Sizes(totals),
                                ModelEvent::Moved { generation, from } => {
                                    Incoming::Moved { generation, from }
                                }
                                ModelEvent::Failed {
                                    generation,
                                    path,
                                    error,
                                } => Incoming::Failed {
                                    generation,
                                    path,
                                    error,
                                },
                            };
                            if sender.send(news).is_err() {
                                break;
                            }
                            wake();
                        }
                        if most >= LARGE_LISTING {
                            drop(sender);
                            // Until the model's last thread has let go of it,
                            // and then the window of its rows.
                            events.iter().for_each(drop);
                            std::thread::sleep(LET_GO);
                            rustphin_platform::memory::release_free();
                        }
                    });
                if let Err(error) = spawned {
                    self.error = Some(format!("The folder cannot be listed: {error}"));
                    return;
                }
                let _ = model.set_options(self.options);
                // A new model counts once it is told to (follow_folder_sizes).
                self.sizing = false;
                self.forget_totals();
                self.ask(Some(model.open(folder)));
                self.model = Some(model);
                self.incoming = Some(incoming);
            }
            Err(error) => self.error = Some(format!("The folder cannot be listed: {error}")),
        }
    }

    /// Takes finished thumbnails; true when some arrived and rows must be
    /// drawn again.
    pub fn take_thumbnails(&mut self, shown: bool) -> bool {
        if !shown {
            self.thumbs.get_mut().hidden();
            return false;
        }
        self.thumbs.get_mut().poll()
    }

    /// Takes and asks for Git's marks while the pane is `shown`.
    pub fn follow_git(&mut self, shown: bool) -> bool {
        let folder = self
            .state
            .snapshot()
            .filter(|_| shown)
            .map(|snapshot| snapshot.path());
        self.git.follow(folder, self.wake.as_ref())
    }

    fn forget_totals(&mut self) {
        self.totals = None;
        self.totals_before = None;
    }

    /// Has the model count folders' sizes while they are wanted (D-046: the
    /// Size column or a sort by size, never the trash or as administrator),
    /// and says what is in view; true when what the rows show changed.
    pub fn follow_folder_sizes(&mut self, admin: bool, shown: bool) -> bool {
        let column = self.mode == ViewMode::Details
            && (self.chosen.shown().contains(&Column::Size)
                || self.chosen.shown().contains(&Column::Items));
        let wanted = self.folder_sizes
            && !admin
            && (column || self.options.sort == SortKey::Size)
            && self.trash_dir().is_none();
        let Some(model) = self.model.as_mut() else {
            return false;
        };
        // Before it is given the counting: a tab restored behind starts none.
        model.set_shown(shown);
        let turned = wanted != self.sizing;
        if turned {
            self.sizing = wanted;
            let generation = model.set_folder_sizes(wanted.then(folder_sizer));
            self.forget_totals();
            self.ask(generation);
        }
        if self.sizing {
            self.tell_in_view();
        }
        turned
    }

    /// Tells the model the rows in view, to count those first.
    fn tell_in_view(&mut self) {
        let (Some(model), Some(snapshot)) = (self.model.as_ref(), self.state.snapshot()) else {
            return;
        };
        let height = self.layout().row_height.max(1.0);
        let lanes = self.lanes.get().max(1);
        let line = |y: f32| (y.max(0.0) / height) as usize;
        let top = self.scrolled.get()[1];
        let bottom = line(top + self.list_rect.get()[3]) + 1;
        let (first, last) = match self.sections() {
            Some(sections) => {
                let heading = self.heading_height();
                let line = |y: f32| sections.line_at(y.max(0.0), height, heading);
                let rows = sections.rows(line(top)..line(top + self.list_rect.get()[3]) + 1);
                (rows.start, rows.end)
            }
            None => (
                (line(top) * lanes).min(snapshot.len()),
                (bottom * lanes).min(snapshot.len()),
            ),
        };
        let now = (snapshot.listing(), first, last);
        if now != self.told_in_view {
            let shown = (first..last).map(|row| snapshot.entry_id(row)).collect();
            model.show_in_view(snapshot.listing(), shown);
            self.told_in_view = now;
        }
    }

    /// Counts the folders' sizes again: an operation ended, which may have
    /// changed them deeper than the watch sees.
    pub fn recount_folders(&self) {
        if self.sizing
            && let Some(model) = &self.model
        {
            model.recount_folders();
        }
    }

    /// The count of the folder in `row`, as far as it is known.
    pub(crate) fn folder_count(
        &self,
        snapshot: &Snapshot,
        row: usize,
    ) -> Option<rustphin_core::FolderCount> {
        let newest = [&self.totals, &self.totals_before]
            .into_iter()
            .flatten()
            .find(|totals| totals.listing() == snapshot.listing());
        snapshot.folder_count(row, newest.map(|totals| &**totals))
    }

    /// Scrolls to `name` in the next frame, when it is listed.
    pub fn scroll_to(&mut self, name: Vec<u8>) {
        self.reveal_name = Some(name);
    }

    /// Scrolls to the entry selected on its arrival, or since by
    /// [`Self::scroll_to`]: it can sort far from the rows shown, where a new
    /// entry's name field would not be drawn to take the keyboard.
    pub fn take_scroll(&mut self, tx: &mut Tx) -> bool {
        let Some(name) = self.reveal_name.take() else {
            return false;
        };
        let row = self
            .state
            .snapshot()
            .and_then(|snapshot| snapshot.row_of(&name));
        let Some(row) = row else {
            return false;
        };
        self.reveal(row, tx);
        true
    }

    /// Takes what the model said since the last frame; true when the view
    /// must change. Of listings that came together only the newest (the
    /// highest generation: the model's sorts can finish out of order) is
    /// shown; one older than the listing last asked for is passed over. A
    /// re-read of the folder shown first has its selection carried over by
    /// name on the core's threads, as in the Qt pane.
    pub fn take_snapshots(&mut self) -> bool {
        let Some(incoming) = &self.incoming else {
            return false;
        };
        let news: Vec<Incoming> = incoming.try_iter().collect();
        let newest = news
            .iter()
            .enumerate()
            .filter_map(|(at, news)| match news {
                Incoming::Listing(snapshot, ..) => Some((snapshot.generation(), at)),
                _ => None,
            })
            .max()
            .map(|(_, at)| at);
        let mut changed = false;
        for (at, news) in news.into_iter().enumerate() {
            match news {
                Incoming::Listing(snapshot, sections) => {
                    if Some(at) != newest || !self.state.is_current(snapshot.generation()) {
                        continue;
                    }
                    self.sections = (Arc::downgrade(&snapshot), sections);
                    match self.state.carry_to(&snapshot) {
                        Some(carry) => self.carry(carry, snapshot),
                        None => changed |= self.arrive(snapshot, None),
                    }
                }
                Incoming::Carried {
                    snapshot,
                    revision,
                    selection,
                } => {
                    // The selection changed while it was being carried
                    // over: carry the one made since instead.
                    if self.state.selection().revision() != revision
                        && let Some(carry) = self.state.carry_to(&snapshot)
                    {
                        self.carry(carry, snapshot);
                        continue;
                    }
                    changed |= self.arrive(snapshot, Some((revision, selection)));
                }
                Incoming::Learnt => changed = true,
                Incoming::Sizes(totals) => {
                    // The listing shown keeps its own while the next arrives.
                    if self
                        .totals
                        .as_ref()
                        .is_some_and(|held| held.listing() != totals.listing())
                    {
                        self.totals_before = self.totals.take();
                    }
                    self.totals = Some(totals);
                    changed = true;
                }
                Incoming::Moved { generation, from } => {
                    if self.state.moved(generation) {
                        self.state.set_failure(Some(Failure {
                            path: from,
                            error: LoadError::NotFound,
                            moved: true,
                        }));
                        changed = true;
                    }
                }
                Incoming::Failed {
                    generation,
                    path,
                    error,
                } => {
                    if self.state.failed(generation) {
                        self.state.set_failure(Some(Failure {
                            path,
                            error,
                            moved: false,
                        }));
                        changed = true;
                    }
                }
            }
        }
        changed
    }

    /// Carries the selection over to `snapshot`, a re-read of the folder
    /// shown, on the core's threads; the listing shows once it is done.
    fn carry(&mut self, carry: rustphin_view::pane_state::Carry, snapshot: Arc<Snapshot>) {
        let (Some(model), Some(back)) = (self.model.as_ref(), self.carried.clone()) else {
            self.arrive(snapshot, None);
            return;
        };
        let receive = model.carry_selection(carry.selection, carry.old, Arc::clone(&snapshot));
        let revision = carry.revision;
        let wake = self.wake.clone();
        let spawned = std::thread::Builder::new()
            .name("rustphin-carry".into())
            .spawn(move || {
                if let Ok(selection) = receive.recv()
                    && back
                        .send(Incoming::Carried {
                            snapshot,
                            revision,
                            selection,
                        })
                        .is_ok()
                    && let Some(wake) = wake
                {
                    wake();
                }
            });
        if let Err(error) = spawned {
            eprintln!("rustphin: a selection could not be carried over: {error}");
        }
    }

    /// Shows `snapshot`, with the selection `carried` over to it when one
    /// was; true when it was shown.
    fn arrive(&mut self, snapshot: Arc<Snapshot>, carried: Option<(u64, Selection)>) -> bool {
        let path = snapshot.path().to_owned();
        let Some(arrival) = self.state.arrive(snapshot, carried) else {
            return false;
        };
        if arrival.reveal.is_some() {
            self.reveal_name = arrival.reveal;
        }
        if let Some(name) = arrival.rename {
            self.begin_renaming(name);
        } else if self.state.renaming().is_none() {
            self.rename = None;
        }
        if arrival.new_folder || arrival.reread {
            self.git.stale();
        }
        if arrival.new_folder {
            // The filter belongs to the folder it was typed in; the model
            // clears it on the way.
            self.filter = None;
            self.check_writable(path.clone());
            self.find_trash(path.clone());
            self.thumbs.get_mut().invalidate();
            if let Some(view) = crate::prefs::with(|store| store.view_for(&path)) {
                self.take_view(view);
            }
        } else if arrival.reread {
            // The folder was read again: its pictures may have changed.
            self.thumbs.get_mut().invalidate();
        }
        if arrival.visited {
            self.visited = Some(path);
        }
        if arrival.reloaded {
            self.reloaded_at = Some(Instant::now());
        }
        true
    }

    /// The failure said in place of the list, when the folder asked for
    /// could not be opened and nothing is listed for it.
    pub fn failure_in_place(&self) -> Option<&Failure> {
        let failure = self.state.failure()?;
        let listed = self
            .state
            .snapshot()
            .is_some_and(|snapshot| snapshot.path() == failure.path);
        failure
            .in_place(Some(&failure.path), listed)
            .then_some(failure)
    }

    /// The failure said in a banner over the listing (a folder that went
    /// away, the pane showing the nearest one that is there).
    pub fn failure_banner(&self) -> Option<String> {
        let failure = self.state.failure()?;
        self.failure_in_place().is_none().then(|| failure.message())
    }

    /// Whether going back is possible (the in-place error's way out).
    pub fn can_go_back(&self) -> bool {
        self.model.as_ref().is_some_and(DirectoryModel::can_go_back)
    }

    /// The folder listed in full for the first time since it was entered,
    /// once, for the recent folders.
    pub fn take_visit(&mut self) -> Option<PathBuf> {
        self.visited.take()
    }

    /// The folder whose entries are shown, if any, borrowed without cloning.
    pub fn location_path(&self) -> Option<&std::path::Path> {
        if let Some(failure) = self.failure_in_place() {
            return Some(failure.path.as_path());
        }
        self.state.snapshot().map(|s| s.path())
    }

    /// The folder whose entries are shown, if any: the snapshot's, not the
    /// model's, so the title never names a folder before its entries show;
    /// a folder that could not be opened, while it is said in place.
    pub fn location(&self) -> Option<PathBuf> {
        self.location_path().map(std::path::Path::to_path_buf)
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

    /// Whether the list of `folder` comes from deeper than the one shown
    /// before it (into a folder, not back, up or across): the side it
    /// slides in from (W-174c). The same folder keeps its direction.
    fn deeper(&self, folder: &std::path::Path) -> bool {
        let mut shown = self.shown.borrow_mut();
        match shown.as_ref() {
            Some((path, deeper)) if path == folder => *deeper,
            before => {
                let deeper = before.is_none_or(|(path, _)| folder.starts_with(path));
                *shown = Some((folder.to_owned(), deeper));
                deeper
            }
        }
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
            self.reload_turns = self.reload_turns.wrapping_add(1);
        }
        self.ask(generation)
    }

    /// Reads the folder again without saying so: for a change nothing
    /// watched (an administrator operation), not the user's F5.
    pub fn reread(&mut self) -> bool {
        let generation = self.model.as_mut().and_then(DirectoryModel::reload);
        self.ask(generation)
    }

    /// When the status line stops saying the folder was reloaded, while it
    /// says so.
    pub fn reloaded_until(&self) -> Option<Instant> {
        self.reloaded_at
            .map(|at| at + RELOADED_FOR)
            .filter(|end| *end > Instant::now())
    }

    /// The sizes the entries are drawn at, for the zoom level.
    pub fn layout(&self) -> Layout {
        self.mode.layout(self.zoom)
    }

    /// The next view mode, round: icons, compact, details, columns (the
    /// View button).
    pub fn next_mode(&mut self) {
        let next = match self.mode {
            ViewMode::Icons => ViewMode::Compact,
            ViewMode::Compact => ViewMode::Details,
            ViewMode::Details => ViewMode::Columns,
            ViewMode::Columns => ViewMode::Icons,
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
            _ => rustphin_view::layout::step_zoom(self.zoom, step),
        };
        self.save_view();
    }

    /// Ctrl+wheel over the list, as in Dolphin: a notch (or as much
    /// trackpad travel) up zooms in, down zooms out. Gives where the list
    /// scrolls to so the line under the pointer (`y`, in the list's
    /// points) stays under it, when the zoom changed.
    pub fn zoom_wheel(&mut self, dy: f32, y: f32) -> Option<f32> {
        // A Linux wheel notch, in points (RUNE's line step).
        const NOTCH: f32 = 120.0;
        self.wheel_zoom += dy;
        let step = (self.wheel_zoom / NOTCH).trunc();
        if step == 0.0 {
            return None;
        }
        self.wheel_zoom -= step * NOTCH;
        let before = self.layout();
        let width = self.list_rect.get()[2] - 2.0 * space::XS;
        let icons = self.mode == ViewMode::Icons;
        let lanes = move |layout: &Layout| {
            if icons {
                layout.columns(width.max(0.0))
            } else {
                1
            }
        };
        let old_lanes = lanes(&before);
        let zoom = self.zoom;
        self.zoom_by(step as isize);
        if self.zoom == zoom {
            return None;
        }
        let after = self.layout();
        // The entry starting the line under the pointer, and how far down
        // that line the pointer is: both the same after the zoom.
        let content = self.scrolled.get()[1] + y;
        let line = (content / before.row_height).floor().max(0.0);
        let within = content / before.row_height - line;
        let entry = line as usize * old_lanes;
        let new_line = (entry / lanes(&after)) as f32;
        Some(((new_line + within) * after.row_height - y).max(0.0))
    }

    /// The number that keys this pane's elements apart from other panes'.
    pub fn serial(&self) -> u32 {
        self.serial
    }

    /// The view shown: details, icons, compact or columns.
    pub fn mode(&self) -> ViewMode {
        self.mode
    }

    /// Takes up the settings as they are now, as the Qt pane's
    /// `adopt_settings`: the default view when it changed and this folder
    /// has no view of its own; hidden entries' opacity; thumbnails.
    pub fn adopt_settings(&mut self) {
        let location = self.location();
        let (epoch, adopt, chosen, folder_sizes, hidden_opacity, previews) =
            crate::prefs::with(|store| {
                let own = store.settings().per_folder()
                    && location.as_ref().is_some_and(|folder| {
                        store
                            .folder_view(
                                &rustphin_view::location::Location::Folder(folder.clone())
                                    .to_saved(),
                            )
                            .is_some()
                    });
                (
                    store.view_epoch(),
                    (!own).then(|| store.default_view()),
                    store.settings().columns(),
                    store.settings().folder_sizes(),
                    store.settings().hidden_opacity() as f32 / 100.0,
                    store.settings().previews(),
                )
            });
        if epoch != self.view_epoch {
            self.view_epoch = epoch;
            if let Some(view) = adopt {
                self.take_view(view);
            }
        }
        self.chosen = chosen;
        self.folder_sizes = folder_sizes;
        self.hidden_opacity = hidden_opacity;
        self.thumbs
            .get_mut()
            .settings(previews.limit_bytes(), previews.shown);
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

    /// Turns hidden files on in the view that `folder` has or will open with,
    /// and keeps it, as Ctrl+H there does. True when the pane lists its folder
    /// again for it.
    pub fn show_hidden_in(&mut self, folder: &std::path::Path) -> bool {
        let own = crate::prefs::with(|store| store.view_for(folder));
        let mut view = own.unwrap_or(FolderView {
            mode: self.mode,
            zoom: self.zoom,
            options: self.options,
        });
        if view.options.show_hidden {
            return false;
        }
        view.options.show_hidden = true;
        crate::prefs::with(|store| store.save_view(folder, view));
        // A folder with its own view takes it on arrival.
        let now = own.is_none() || self.location_path() == Some(folder);
        if now {
            self.take_view(view);
        }
        now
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

    /// Whether hidden files are shown.
    pub fn shows_hidden(&self) -> bool {
        self.options.show_hidden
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

    /// The listing shown.
    pub fn snapshot(&self) -> Option<&Arc<Snapshot>> {
        self.state.snapshot()
    }

    /// The listing's state: the selection, what is renamed, what to select.
    pub fn state(&self) -> &PaneState {
        &self.state
    }

    /// The listing's state, to change.
    pub fn state_mut(&mut self) -> &mut PaneState {
        &mut self.state
    }

    /// The row with the keyboard focus.
    pub fn focus_row(&self) -> Option<usize> {
        let snapshot = self.state.snapshot()?;
        self.state.selection().focus_row(snapshot)
    }

    /// The list viewport's rect in window points, as last laid out.
    pub fn list_rect(&self) -> [f32; 4] {
        self.list_rect.get()
    }

    /// Whether the folder shown cannot be written to, as last checked.
    pub fn read_only(&self) -> bool {
        self.read_only.get().unwrap_or(false)
    }

    /// The trash directory the folder shown belongs to, when it is a
    /// trash's contents.
    pub fn trash_dir(&self) -> Option<PathBuf> {
        self.trash_dir.get().flatten()
    }

    /// Finds out on a thread of its own whether `folder` is a trash's
    /// contents; the window is woken when it is.
    fn find_trash(&self, folder: PathBuf) {
        let found = Arc::clone(&self.trash_dir);
        found.ask(&folder);
        let Some(trash) = crate::hub::with(|hub| hub.trash()) else {
            return;
        };
        let (wake, news) = (self.wake.clone(), self.carried.clone());
        let spawned = std::thread::Builder::new()
            .name("rustphin-trash".into())
            .spawn(move || {
                let dir = trash.dir_showing(&folder);
                let is_trash = dir.is_some();
                if found.answer(&folder, dir)
                    && is_trash
                    && news.is_some_and(|news| news.send(Incoming::Learnt).is_ok())
                    && let Some(wake) = wake
                {
                    wake();
                }
            });
        if let Err(error) = spawned {
            eprintln!("rustphin: whether a folder is a trash is unknown: {error}");
        }
    }

    /// Checks on a thread of its own whether `folder` can be written to.
    fn check_writable(&self, folder: PathBuf) {
        let read_only = Arc::clone(&self.read_only);
        read_only.ask(&folder);
        let checked = std::thread::Builder::new()
            .name("rustphin-writable".into())
            .spawn(move || {
                let cannot = !rustphin_platform::devices::can_write(&folder);
                read_only.answer(&folder, cannot);
            });
        if let Err(error) = checked {
            eprintln!("rustphin: whether a folder can be written to is unknown: {error}");
        }
    }

    /// Opens the name field over the entry called `name`, its name before
    /// the extension selected.
    pub fn begin_renaming(&mut self, name: Vec<u8>) {
        let Some(is_folder) = self.state.snapshot().and_then(|snapshot| {
            let row = snapshot.row_of(&name)?;
            Some(snapshot.is_container(row))
        }) else {
            return;
        };
        let shown = rustphin_core::display_name(&name).into_owned();
        let stem = rustphin_view::operations::stem_len(&shown, is_folder);
        let mut field = TextEdit::new(shown);
        field.set_selection(0, stem);
        field.focused = true;
        self.state.start_renaming(name);
        self.rename = Some(field);
    }

    /// What the filter field holds, while it is open.
    pub fn filter_text(&self) -> Option<&str> {
        self.filter.as_ref().map(|field| field.text.as_str())
    }

    /// Whether the filter bar is open.
    pub fn filter_open(&self) -> bool {
        self.filter.is_some()
    }

    /// Closes the filter. Returns whether a new snapshot was requested.
    pub fn close_filter(&mut self) -> bool {
        if self.filter.take().is_none() {
            return false;
        }
        let generation = self.model.as_mut().and_then(|model| model.set_filter(None));
        self.ask(generation)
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
                let rows = match self.sections() {
                    Some(sections) if band.bottom >= 0.0 && band.right >= 0.0 => {
                        let layout = self.layout();
                        let heading = self.heading_height();
                        let line =
                            |y: f32| sections.line_at(y.max(0.0), layout.row_height, heading);
                        // A list's row is touched across its width.
                        let columns = match layout.cell_width {
                            Some(width) if self.mode == ViewMode::Icons => {
                                let column = |x: f32| (x.max(0.0) / width) as usize;
                                column(band.left)..=column(band.right)
                            }
                            _ => 0..=0,
                        };
                        sections.band(line(band.top)..=line(band.bottom), columns)
                    }
                    Some(_) => Vec::new(),
                    None => self.grid(snapshot.len()).rows_in(band),
                };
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
        // Columns: Left goes up with the folder left selected, Right
        // enters the focused folder (W-245).
        if self.mode == ViewMode::Columns {
            match step {
                Step::Left => {
                    let left = self.location().and_then(|location| {
                        location
                            .file_name()
                            .map(|name| name.as_encoded_bytes().to_vec())
                    });
                    if self.up()
                        && let Some(name) = left
                    {
                        self.state.select_on_arrival(vec![name]);
                    }
                    return;
                }
                Step::Right => {
                    if let Some(folder) = crate::miller::next(self) {
                        self.open(folder);
                    }
                    return;
                }
                _ => {}
            }
        }
        let target = match self.sections() {
            Some(sections) if self.mode == ViewMode::Icons => sections.step(focus, step),
            _ => self.grid(snapshot.len()).step(focus, step),
        };
        self.focus_on(target, extend, tx);
    }

    /// Moves the focus `by` entries in the view's order and gives its row;
    /// `None` at either end (the quick preview's arrows).
    pub fn step_in_order(&mut self, by: isize, tx: &mut Tx) -> Option<usize> {
        let row = self.focus_row()?.checked_add_signed(by)?;
        if row >= self.state.snapshot()?.len() {
            return None;
        }
        self.focus_on(Some(row), false, tx);
        Some(row)
    }

    /// Whether a name is being typed over the list.
    pub fn typing(&self) -> bool {
        self.type_ahead.typing(Instant::now())
    }

    /// The time zone times are shown in.
    pub fn zone(&self) -> &TimeZone {
        &self.zone
    }

    /// Jumps to the next entry starting with what was typed lately; false
    /// when `typed` is not text to look for.
    pub fn type_ahead(&mut self, typed: &str, tx: &mut Tx) -> bool {
        let Some(snapshot) = self.state.snapshot().cloned() else {
            return false;
        };
        if typed.is_empty() || (typed.trim().is_empty() && !self.typing()) {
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
        self.reveal(row, tx);
    }

    /// Scrolls the list until `row` is in view.
    fn reveal(&self, row: usize, tx: &mut Tx) {
        if self.mode == ViewMode::Compact {
            self.reveal_column(row, tx);
        } else if let Some(key) = self.line_key(row) {
            // By key path: RUNE's scope is one segment, and these keys have
            // slashes (found in W-180d: the list never scrolled).
            tx.scroll_into_view(format!("{}/{key}", self.rows_key()));
        }
    }

    /// The key of the folder's rows: one list per folder, so a folder
    /// change slides the old one out.
    fn rows_key(&self) -> String {
        let folder = self
            .state
            .snapshot()
            .map(|snapshot| snapshot.path().to_owned());
        self.part(&format!("list-{:x}/rows", folder_key(folder.as_deref())))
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

    /// Selects the entries that `pattern` matches in place of the selection
    /// and shows the first; false when none does.
    pub fn select_pattern(&mut self, pattern: &rustphin_view::dialogs::SelectPattern) -> bool {
        let Some(snapshot) = self.state.snapshot().cloned() else {
            return false;
        };
        let rows = pattern.rows(&snapshot);
        let Some(&first) = rows.first() else {
            return false;
        };
        // The last row given takes the focus.
        self.state
            .selection_mut()
            .select_rows(&snapshot, rows.into_iter().rev(), false);
        self.scroll_to(snapshot.name(first).to_vec());
        true
    }

    /// The name of the entry before (`by` -1) or after (1) the one called
    /// `name`, in the view's order.
    pub fn beside(&self, name: &[u8], by: isize) -> Option<Vec<u8>> {
        let snapshot = self.state.snapshot()?;
        let row = snapshot.row_of(name)?.checked_add_signed(by)?;
        (row < snapshot.len()).then(|| snapshot.name(row).to_vec())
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

    /// The ordering and filtering the pane asks for.
    pub fn options(&self) -> ViewOptions {
        self.options
    }

    /// The headings that the list shows, in the details view of a listing
    /// in groups.
    fn sections(&self) -> Option<Arc<Sections>> {
        let (made_for, sections) = &self.sections;
        let shown = self.state.snapshot()?;
        let lanes = match self.mode {
            ViewMode::Details => 1,
            ViewMode::Icons => self.lanes.get().max(1),
            ViewMode::Compact | ViewMode::Columns => return None,
        };
        if !self.options.groups
            || sections.is_empty()
            || !std::ptr::eq(made_for.as_ptr(), Arc::as_ptr(shown))
        {
            return None;
        }
        if lanes == 1 {
            return Some(Arc::clone(sections));
        }
        Some(self.laid.borrow_mut().of(sections, lanes))
    }

    /// A heading's height: a row's in Details, shorter in Icons.
    fn heading_height(&self) -> f32 {
        match self.mode {
            ViewMode::Icons => size::GROUP_HEADING,
            _ => self.layout().row_height,
        }
    }

    /// Groups under headings by the sort key, or one plain list (W-240).
    pub fn toggle_groups(&mut self) {
        let groups = !self.options.groups;
        self.set_options(ViewOptions {
            groups,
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
        let first = (self.scrolled.get()[0].max(0.0) / pitch) as usize;
        if column < first {
            tx.scroll_to_x(self.list.clone(), column as f32 * pitch);
        } else if column + 1 > first + visible {
            tx.scroll_to_x(self.list.clone(), (column + 1 - visible) as f32 * pitch);
        }
    }

    /// The key of the line of the list holding entry `row`: its first entry's.
    fn line_key(&self, row: usize) -> Option<String> {
        let snapshot = self.state.snapshot()?;
        let first = if let Some(sections) = self.sections() {
            match sections.line(sections.line_of(row)) {
                Line::Entries(rows) => rows.start,
                Line::Heading(_) => row,
            }
        } else {
            row - row % self.lanes.get().max(1)
        };
        Some(snapshot.entry_id(first).to_string())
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

    /// The names of the selected entries, in the displayed order.
    pub fn selected_names(&self) -> Vec<Vec<u8>> {
        let Some(snapshot) = self.state.snapshot() else {
            return Vec::new();
        };
        let rows = self.selected_rows().into_iter();
        rows.map(|row| snapshot.name(row).to_vec()).collect()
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
        if let Some(failure) = self.failure_in_place() {
            return failure.status().to_owned();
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
            self.reloaded_until().is_some(),
            self.rename.is_some(),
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

    fn status_words(&self, snapshot: &Arc<Snapshot>) -> String {
        let selection = self.state.selection();
        let shown_size = snapshot.shown_size();
        let (selected_count, selected_size) = if selection.is_empty() {
            (0, None)
        } else if selection.len() == snapshot.len()
            && (snapshot.is_empty() || selection.contains(snapshot, 0))
        {
            // O(1) fast path for Ctrl+A on 500,000 entries: reuse the total
            // precomputed off the UI thread without allocating a 4 MB Vec.
            (snapshot.len(), shown_size)
        } else {
            selection.selected_summary(snapshot)
        };
        let renaming = self
            .rename
            .as_ref()
            .and_then(|_| self.state.renaming())
            .map(rustphin_core::display_name);
        let parts = status_parts(&StatusFacts {
            shown: snapshot.len(),
            unfiltered: snapshot.unfiltered_len(),
            total: snapshot.total(),
            selected: selected_count,
            loading: snapshot.is_loading(),
            shown_size,
            selected_size,
            filter: self
                .filter_text()
                .filter(|text| NameFilter::new(text).is_some()),
            renaming: renaming.as_deref(),
            reloaded: self.reloaded_until().is_some(),
        });
        match parts.selection {
            Some(selection) => format!("{selection} · {}", parts.total),
            None => parts.total,
        }
    }

    fn headings(&self, t: &Theme, columns: &Columns, at: At) -> El {
        // A heading with no key sorts nothing: Items (W-241).
        let heading = |label: &'static str, key: Option<SortKey>, width: Option<f32>| {
            let sorted = key == Some(self.options.sort);
            // One arrow that turns when the order does (W-174d).
            let arrow = sorted.then_some(if self.options.descending {
                std::f32::consts::PI
            } else {
                0.0
            });
            let mut cell = row()
                .key(self.part(&format!("sort-{label}")))
                .h_full()
                .px(space::SM)
                .gap(space::XS)
                .center_y()
                .role("columnheader")
                .label(label)
                .child(text(label).font(t.body()).color(if sorted {
                    t.text
                } else {
                    t.text_muted
                }));
            if let Some(key) = key {
                cell = cell
                    .focusable(true)
                    .hover(t.hover)
                    .on_press(move |s: &mut Ui| {
                        s.focus_pane(at);
                        s.tabs.at_mut(at).sort_by(key);
                    });
            }
            if let Some(turn) = arrow {
                cell = cell.child(
                    el().key(self.part(&format!("sort-{label}/arrow")))
                        .rotate(turn)
                        .child(icon(&icons::ARROW_UP, size::ICON_SMALL).color(t.text_muted)),
                );
            }
            // Over its figures, which read from the right.
            if [Column::Size.title(), Column::Items.title()].contains(&label) {
                cell = cell.justify_end();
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
            .pl(space::XS)
            // The list's edge and then a row's own.
            .pr(space::XS + space::SM)
            .fill(t.chrome)
            .child(heading("Name", Some(SortKey::Name), None));
        for &column in columns.shown() {
            line = line.child(heading(column.title(), column.sort(), Some(column.width())));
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
    if let Some(search) = crate::search::view(s, cx, at) {
        return frame.child(search);
    }
    // A folder that went away: the nearest one shows under this banner.
    if let Some(message) = pane.failure_banner() {
        frame = frame.child(
            row()
                .key(pane.part("banner"))
                .w_full()
                .min_h(size::CONTROL)
                .px(space::MD)
                .py(space::SM)
                .gap(space::SM)
                .center_y()
                .fill(t.danger_surface)
                .border(1.0, t.danger_border)
                .role("alert")
                .child(icon(&icons::TRIANGLE_ALERT, size::ICON).color(t.danger))
                .child(
                    text(message)
                        .font(t.body())
                        .color(t.text)
                        .wrap()
                        .grow(1.0)
                        .shrink(),
                ),
        );
    }
    // The trash explains itself and offers its actions.
    if pane.trash_dir().is_some() {
        let title = pane.title().unwrap_or_default();
        frame = frame.child(
            col()
                .key(pane.part("trash"))
                .w_full()
                .px(space::SM)
                .py(space::SM)
                .gap(space::XS)
                .fill(t.chrome)
                .role("group")
                .label("Trash")
                .description("Items stay here until the trash is emptied.")
                .child(
                    row()
                        .w_full()
                        .gap(space::SM)
                        .center_y()
                        .child(icon(&icons::TRASH, size::ICON).color(t.text))
                        .child(text(title).font(t.body()).color(t.text).grow(1.0))
                        .child(crate::widgets::button(
                            t,
                            pane.part("trash-actions"),
                            "Trash actions",
                            None,
                            rustphin_view::questions::Style::Plain,
                            true,
                            move |s: &mut Ui, _| {
                                let [x, y, _, h] = s.tabs.at(at).list_rect.get();
                                crate::menu::open_trash(s, at, x + space::LG, y - h.min(0.0));
                            },
                        )),
                )
                .child(
                    text("Items stay here until the trash is emptied.")
                        .font(t.small())
                        .color(t.text_muted),
                ),
        );
    }
    frame = frame.child(list(s, cx, at));
    if let Some(field) = &pane.filter {
        frame = frame.child(filter_bar(s, at, field));
    }
    let status = pane.status();
    frame.child(
        row()
            .key(pane.part("status"))
            .w_full()
            .h(size::STATUS)
            .px(space::MD)
            .center_y()
            .fill(t.chrome)
            .role("status")
            // Read whole, though its digits are elements of their own.
            .label(status.clone())
            .child({
                // Its figures roll as they change (W-174c), within one folder:
                // another's words replace these, never mix with them (W-208).
                let folder = pane.snapshot().map(|snapshot| snapshot.path());
                let words = crate::widgets::rolling(
                    &pane.part("status/words"),
                    &status,
                    t.small_data(),
                    t.text_muted,
                )
                .key(pane.part(&format!("status-of-{:x}", folder_key(folder))))
                .transition(crate::motion::swapped());
                // Still loading after 0.4 s: a calm pulse, never a spinner.
                if pane
                    .snapshot()
                    .is_some_and(|snapshot| snapshot.is_loading())
                {
                    words.looping(crate::motion::loading_pulse())
                } else {
                    words
                }
            }),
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
        .transition(crate::motion::lower())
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
                .squircle(size::RADIUS)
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
                .squircle(size::RADIUS)
                .role("button")
                .label("Close the filter")
                .help("Close the filter (Esc)")
                .hover(t.hover)
                .on_press(move |s: &mut Ui| {
                    s.tabs.at_mut(at).close_filter();
                })
                .child(icon(&icons::X, size::ICON).color(t.text_muted)),
        )
}

/// What the pane says in place of the list, as the Qt pane does (mockup
/// 28): a folder that could not be opened, with ways on; an empty folder,
/// one with only hidden items, nothing matching the filter, the first
/// entries still on their way. `None` while there are rows.
fn in_place(s: &Ui, at: At) -> Option<El> {
    let pane = s.tabs.at(at);
    let t = &s.theme;
    let (glyph, ink, heading, words, buttons) = if let Some(failure) = pane.failure_in_place() {
        let way = Way::out(pane.can_go_back(), failure.path.parent().is_some());
        let mut buttons = Vec::new();
        if let Some(label) = way.label() {
            let (glyph, go): (_, fn(&mut Pane)) = match way {
                Way::Back => (&icons::ARROW_LEFT, |pane| {
                    pane.back();
                }),
                _ => (&icons::ARROW_UP, |pane| {
                    pane.up();
                }),
            };
            buttons.push(outlined(s, at, "way", label, glyph, go));
        }
        buttons.push(outlined(
            s,
            at,
            "home",
            "Home folder",
            &icons::HOUSE,
            |pane| {
                if let Some(home) = rustphin_platform::xdg::home() {
                    pane.open(home);
                }
            },
        ));
        (
            &icons::FOLDER_X,
            t.danger,
            failure.title().to_owned(),
            failure.explanation(way),
            buttons,
        )
    } else {
        let snapshot = pane.state.snapshot()?;
        if !snapshot.is_empty() {
            return None;
        }
        let filter = pane
            .filter
            .as_ref()
            .map(|field| field.text.clone())
            .filter(|text| !text.is_empty());
        let state = empty_state(
            snapshot.is_loading(),
            snapshot.total(),
            snapshot.unfiltered_len(),
            filter.as_deref(),
            snapshot.path(),
            pane.trash_dir().is_some(),
        );
        let mut buttons = Vec::new();
        if state.offer_hidden {
            buttons.push(outlined(
                s,
                at,
                "show-hidden",
                "Show hidden",
                &icons::EYE,
                Pane::toggle_hidden,
            ));
        }
        if state.offer_clear_filter {
            buttons.push(outlined(
                s,
                at,
                "clear-filter",
                "Clear filter",
                &icons::FUNNEL_X,
                |pane| {
                    pane.close_filter();
                },
            ));
        }
        (
            icons::by_name(state.icon).unwrap_or(&icons::FOLDER_OPEN),
            t.text_muted,
            state.heading,
            state.text,
            buttons,
        )
    };
    let mut column = col()
        .w_full()
        .max_w(size::STATE_TEXT_MAX)
        .gap(space::MD)
        .items_center()
        // Empty, loading and error states come in calmly (W-174g).
        .transition(crate::motion::page())
        .child(icon(glyph, size::ICON_LARGE).color(ink))
        .child(
            text(heading)
                .font(t.heading())
                .color(t.text)
                .align(rune::Align::Center)
                .wrap()
                .role("heading"),
        );
    if !words.is_empty() {
        column = column.child(
            text(words)
                .font(t.body())
                .color(t.text_muted)
                .align(rune::Align::Center)
                .wrap(),
        );
    }
    if !buttons.is_empty() {
        column = column.child(row().gap(space::SM).children(buttons));
    }
    Some(column)
}

/// An outlined button of the in-place state, acting on the pane `at`.
fn outlined(
    s: &Ui,
    at: At,
    id: &str,
    label: &str,
    glyph: &'static rune::Icon,
    act: fn(&mut Pane),
) -> El {
    let t = &s.theme;
    row()
        .key(s.tabs.at(at).part(id))
        .h(size::CONTROL)
        .px(space::MD)
        .gap(space::SM)
        .center_y()
        .squircle(size::RADIUS)
        .border(1.0, t.border_strong)
        .hover(t.hover)
        .role("button")
        .label(label.to_owned())
        .focusable(true)
        .on_press(move |s: &mut Ui| {
            s.focus_pane(at);
            act(s.tabs.at_mut(at));
        })
        .child(icon(glyph, size::ICON).color(t.text_muted))
        .child(text(label.to_owned()).font(t.body()).color(t.text))
}

/// The Menu key or Shift+F10 in the list: the menu for the selection, just
/// under the focused entry (or the folder's, with nothing selected), as the
/// Qt pane opens it.
pub fn menu_for_keyboard(s: &mut Ui) -> bool {
    let at = s.tabs.active_at();
    let pane = s.tabs.at(at);
    let [x, y, w, h] = pane.list_rect.get();
    let focus = pane
        .state
        .snapshot()
        .and_then(|snapshot| pane.state.selection().focus_row(snapshot));
    let on_selection = !pane.selected_rows().is_empty();
    let row_height = pane.layout().row_height;
    let below = focus.map_or(0.0, |row| {
        let bottom = pane.sections().map_or(
            (row / pane.lanes.get().max(1) + 1) as f32 * row_height,
            |sections| sections.top(sections.line_of(row) + 1, row_height, pane.heading_height()),
        );
        bottom - pane.scrolled.get()[1]
    });
    let (mx, my) = (x + (2.0 * space::LG).min(w), y + below.clamp(0.0, h));
    crate::menu::open(s, at, mx, my, on_selection);
    true
}

/// The entry `i`'s name, or the name field over it while it is renamed:
/// Enter renames it, Escape leaves it as it was.
fn name_or_field(s: &Ui, at: At, i: usize, name: impl FnOnce() -> El) -> El {
    let t = &s.theme;
    let pane = s.tabs.at(at);
    let renaming = pane
        .state
        .snapshot()
        .is_some_and(|snapshot| pane.state.renaming() == Some(snapshot.name(i)));
    let Some(field) = pane.rename.as_ref().filter(|_| renaming) else {
        return name();
    };
    // A refused name: the field shakes once, edged in the danger colour,
    // and says why beside it (W-174d).
    let problem = pane.rename_problem.as_ref().map(|why| {
        text(why.clone())
            .key(pane.part("rename/problem"))
            .font(t.small())
            .color(t.danger)
            .role("alert")
            .transition(crate::motion::grow())
            .truncate()
            .shrink()
    });
    let field_row = row()
        .key(pane.part("rename/box"))
        .grow(1.0)
        .shrink()
        .h(size::BUTTON - space::XS)
        .px(space::XS)
        .center_y()
        .squircle(size::RADIUS)
        .fill(t.content)
        .border(
            2.0,
            if problem.is_some() {
                t.danger
            } else {
                t.accent
            },
        )
        // Kicked at once, back on a bouncy spring: the shake.
        .offset(if pane.shake { 4.0 } else { 0.0 }, 0.0)
        .offset_motion(if pane.shake {
            rune::Spring::NONE
        } else {
            crate::motion::shake()
        })
        .child(
            text_input(field, t.body())
                .key(pane.part("rename"))
                .single_line()
                .grow(1.0)
                .color(t.text)
                .label("New name")
                .on_edit(move |s: &mut Ui| {
                    let pane = s.tabs.at_mut(at);
                    match pane.rename.as_mut() {
                        Some(field) => field,
                        None => &mut pane.rename_spare,
                    }
                })
                .on_input_key(move |s: &mut Ui, key: &rune::KeyEvent, _| match key.key {
                    rune::Key::Enter => {
                        crate::pane_ops::finish_rename(s, at, true);
                        true
                    }
                    rune::Key::Escape => {
                        crate::pane_ops::finish_rename(s, at, false);
                        true
                    }
                    // On to the entry beside it, as in Dolphin.
                    rune::Key::Tab | rune::Key::Up | rune::Key::Down
                        if !(key.mods.ctrl || key.mods.alt) =>
                    {
                        let back = key.key == rune::Key::Up || key.mods.shift;
                        crate::pane_ops::rename_beside(s, at, if back { -1 } else { 1 });
                        true
                    }
                    _ => false,
                }),
        );
    // The same structure with or without the message, so only the shake
    // moves the field.
    row()
        .grow(1.0)
        .shrink()
        .gap(space::SM)
        .center_y()
        .child(field_row)
        .children(problem)
}

/// Git's mark of the entry `i`, when it has one.
fn git_sign(s: &Ui, at: At, i: usize) -> Option<El> {
    let pane = s.tabs.at(at);
    let snapshot = pane.state.snapshot()?;
    let mark = pane.git.of(snapshot.path(), snapshot.name(i))?;
    Some(crate::git_marks::sign(&s.theme, mark))
}

/// The column headings and the list, built only where it shows.
fn list(s: &Ui, cx: &mut Cx<Ui>, at: At) -> El {
    let pane = s.tabs.at(at);
    let t = &s.theme;
    if let Some(state) = in_place(s, at) {
        let mut shown = col().w_full().grow(1.0).min_h(0.0).fill(t.content);
        if pane.mode == ViewMode::Details {
            shown = shown.child(pane.headings(t, &pane.columns.borrow(), at));
        }
        return shown.child(
            col()
                .key(pane.part("state"))
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .px(space::LG)
                .items_center()
                .justify_center()
                .on_secondary_press(move |s: &mut Ui, p: rune::PointerPress, _| {
                    s.focus_pane(at);
                    crate::menu::open(s, at, p.x, p.y, false);
                })
                .child(state),
        );
    }
    // Until the list is laid out, the window's size bounds it. With none,
    // never a boundless one: every entry was built on one line (W-204).
    let [bound_w, bound_h] = cx
        .layout_size(pane.list_key())
        .or_else(|| cx.layout_size("window"))
        .unwrap_or_default();
    if pane.mode == ViewMode::Compact {
        return col()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .fill(t.content)
            .child(with_band(s, at, compact(s, at, bound_w, bound_h)));
    }
    let width = cx.layout_size(pane.list_key()).map_or(f32::MAX, |[w, _]| w);
    if let Some(rect) = cx.layout(pane.list_key()) {
        pane.list_rect.set(rect);
    }
    // The Columns view's own column shows names only.
    let columns = if pane.mode == ViewMode::Columns {
        pane.chosen.fitting(0.0)
    } else {
        pane.chosen.fitting(width)
    };
    pane.columns.replace(columns.clone());
    let layout = pane.layout();
    let lanes = match pane.mode {
        ViewMode::Icons => layout.columns((bound_w - 2.0 * space::XS).max(0.0)),
        _ => 1,
    };
    pane.lanes.set(lanes);
    let count = pane.state.snapshot().map_or(0, |s| s.len());
    let grouped = pane.sections();
    let lines = grouped
        .as_ref()
        .map_or(count.div_ceil(lanes), |sections| sections.lines());
    let headings: Vec<usize> = grouped
        .as_ref()
        .map_or_else(Vec::new, |sections| sections.heading_lines().collect());
    let sections_made = grouped
        .as_ref()
        .map_or(0, |sections| Arc::as_ptr(sections) as usize);
    let generation = pane.state.snapshot().map_or(0, |s| s.generation());
    let build = match pane.mode {
        ViewMode::Icons => icon_line,
        _ => details_line,
    };
    // One list per folder, so a folder change slides the old one out and
    // the new one in, its first lines staggered (W-174c).
    let folder = pane.state.snapshot().map(|s| s.path().to_owned());
    let deeper = folder.as_deref().is_some_and(|folder| pane.deeper(folder));
    let rows = col()
        .key(pane.rows_key())
        .transition(crate::motion::push(deeper))
        .w_full()
        .px(space::XS)
        .growth(GrowthSpec::default())
        .role("list")
        .label("Folder contents")
        .virtual_rows_key_with(
            lines,
            layout.row_height,
            move |s: &Ui, line, emit| line_key(s, at, line, emit),
            move |s: &Ui, i| {
                let line = build(s, at, i).transition(crate::motion::grow());
                if i < rustphin_view::motion::STAGGER_MAX {
                    line.enter_delay(crate::motion::stagger(i))
                } else {
                    line
                }
            },
        )
        .virtual_overscan(0.75, 0.4)
        .on_visible_rows(move |s: &mut Ui, range| {
            let pane = s.tabs.at_mut(at);
            let rows = pane.sections().map(|sections| sections.rows(range.clone()));
            match rows {
                Some(rows) => pane.thumbs.get_mut().visible(rows, 1),
                None => pane.thumbs.get_mut().visible(range, lanes),
            }
        })
        .virtual_sticky_headers(headings)
        .virtual_rows_version((
            generation,
            pane.zoom,
            lanes,
            pane.mode == ViewMode::Icons,
            sections_made,
        ));
    // Headings are not entries: they get no place in the list's count.
    // In Icons they are shorter than a line of icons.
    let rows = match grouped {
        Some(sections) if pane.mode == ViewMode::Icons => {
            let (height, heading) = (layout.row_height, size::GROUP_HEADING);
            rows.virtual_row_set_pos(|_| None)
                .virtual_row_heights(move |_: &Ui, line| match sections.line(line) {
                    Line::Heading(_) => heading,
                    Line::Entries(_) => height,
                })
        }
        Some(sections) => rows.virtual_row_set_pos(move |line| match sections.line(line) {
            Line::Entries(rows) => Some((rows.start + 1, Some(count))),
            Line::Heading(_) => None,
        }),
        // A line of icons is no entry, so the lines are not the list's size.
        None if pane.mode == ViewMode::Icons => rows.virtual_row_set_pos(|_| None),
        None => rows,
    };
    let mut shown = col().w_full().grow(1.0).min_h(0.0).fill(t.content);
    if pane.mode == ViewMode::Details {
        shown = shown.child(pane.headings(t, &columns, at));
    }
    let scrolled = pane.scrolled.clone();
    let list = col()
        .key(pane.list_key())
        .role("list")
        .label("Folder contents")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .on_scroll_offset(move |at| scrolled.set(at.offset))
        .on_wheel(move |s: &mut Ui, wheel: rune::WheelEvent, tx: &mut Tx| {
            if !wheel.mods.ctrl {
                return false;
            }
            let pane = s.tabs.at_mut(at);
            if let Some(y) = pane.zoom_wheel(wheel.dy, wheel.y) {
                let [x, _] = pane.scrolled.get();
                tx.scroll_to_instant(pane.list_key().to_owned(), x, y);
            }
            true
        })
        .child(rows);
    let shown = shown.child(with_band(s, at, list));
    if pane.mode == ViewMode::Columns {
        let key = crate::miller::key(pane);
        let width = cx.layout_size(&key).map_or(bound_w, |[w, _]| w);
        return crate::miller::view(s, at, shown, width).key(key);
    }
    shown
}

/// What a worker found out about the folder a pane shows (is it a trash,
/// can it be written to), kept only while the pane still asks about that
/// folder: a slow answer for one folder never lands on the next.
#[derive(Debug, Default)]
pub struct Learnt<T> {
    slot: std::sync::Mutex<Option<(PathBuf, Option<T>)>>,
}

impl<T: Clone> Learnt<T> {
    /// The pane asks about `folder` now; earlier answers no longer count.
    fn ask(&self, folder: &std::path::Path) {
        if let Ok(mut slot) = self.slot.lock() {
            *slot = Some((folder.to_owned(), None));
        }
    }

    /// The answer about `folder`; false, dropping it, when the pane has
    /// asked about another folder since.
    fn answer(&self, folder: &std::path::Path, value: T) -> bool {
        let Ok(mut slot) = self.slot.lock() else {
            return false;
        };
        match slot.as_mut() {
            Some((asked, answer)) if asked == folder => {
                *answer = Some(value);
                true
            }
            _ => false,
        }
    }

    /// The answer about the folder asked last, once it came.
    fn get(&self) -> Option<T> {
        self.slot
            .lock()
            .ok()
            .and_then(|slot| slot.as_ref().and_then(|(_, answer)| answer.clone()))
    }
}

/// A short, stable name for the list of `folder`.
fn folder_key(folder: Option<&std::path::Path>) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    folder.hash(&mut hasher);
    hasher.finish()
}

/// The compact view: entries down each column, the columns side by side,
/// scrolling sideways through RUNE's `virtual_cols` (remounting columns on
/// horizontal scroll without rebuilding the view).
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
    let generation = pane.state.snapshot().map_or(0, |s| s.generation());
    let scrolled = pane.scrolled.clone();
    let strip = row()
        .key(pane.part("columns"))
        .h_full()
        .py(space::XS)
        .virtual_cols(
            columns,
            pitch,
            move |s: &Ui, column| {
                let mut key = String::new();
                line_key(s, at, column, &mut |made| key.push_str(made));
                Cow::Owned(key)
            },
            move |s: &Ui, column| compact_column(s, at, column),
        )
        .virtual_overscan(0.75, 0.4)
        .on_visible_rows(move |s: &mut Ui, range| {
            s.tabs.at_mut(at).thumbs.get_mut().visible(range, lanes)
        })
        .virtual_rows_version((generation, pane.zoom, lanes));
    col()
        .key(pane.list_key())
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .role("list")
        .label("Folder contents")
        .scroll_x()
        .on_scroll_offset(move |at| scrolled.set(at.offset))
        .child(strip)
}

/// Column `column` of the compact view: its entries stacked vertically.
fn compact_column(s: &Ui, at: At, column: usize) -> El {
    let pane = s.tabs.at(at);
    let Some(snapshot) = pane.state.snapshot() else {
        return el();
    };
    let layout = pane.layout();
    let pitch = layout.cell_width.unwrap_or(1.0);
    let lanes = pane.lanes.get().max(1);
    let start = column * lanes;
    let end = (start + lanes).min(snapshot.len());
    col()
        .w(pitch)
        .children((start..end).map(|i| compact_cell(s, at, i)))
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
    let bar = crate::widgets::scroll_bar(t);
    let bar = match pane.mode {
        ViewMode::Compact => bar.horizontal(),
        _ => bar,
    };
    let viewport = rune_kit::ScrollBar::scroll_bar_styled(viewport, bar);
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
    let name = rustphin_core::display_name(snapshot.name(i)).into_owned();
    let selected = pane.state.selection().contains(snapshot, i);
    let focused = pane.state.selection().is_focused(snapshot, i);
    let fill = match (selected, focused) {
        (true, _) => t.selection,
        (false, true) => t.current,
        (false, false) => Color::TRANSPARENT,
    };
    let cut = crate::hub::has_cut() && crate::hub::is_cut(&snapshot.entry_path(i));
    let opacity = entry_opacity(snapshot.is_hidden(i), cut, selected, pane.hidden_opacity);
    let folder = snapshot.is_container(i);
    let typed = snapshot.link_target_name(i).unwrap_or(snapshot.name(i));
    let types = crate::types::get().map(Arc::as_ref);
    let mime = types.map(|types| types.mime(typed, folder));
    let entry = row()
        .key(format!("e{id}"))
        .w(layout.cell_width.unwrap_or(1.0) - space::SM)
        .h(layout.row_height)
        .px(space::SM)
        .gap(space::SM)
        .center_y()
        .squircle(size::RADIUS)
        .fill(fill)
        .motion(crate::motion::instant())
        .hover(t.hover)
        .role("listitem")
        .label(name.clone())
        .focus_selected(selected)
        .child(entry_glyph(
            s,
            at,
            i,
            layout.icon,
            selected,
            focused,
            types,
            mime,
        ))
        .child(name_or_field(s, at, i, || {
            text(name)
                // An Arabic name starts at the left too, with its ending last.
                .dir(rune::Direction::Ltr)
                .font(rune::TextStyle::new(layout.name_text * t.text_scale, 400.0))
                .color(if selected { t.on_selection } else { t.text })
                .truncate_middle()
                .grow(1.0)
                .shrink()
        }))
        .children(git_sign(s, at, i));
    let entry = entry_handlers(entry, at, id);
    if opacity < 1.0 {
        entry.dim(opacity)
    } else {
        entry
    }
}

/// The key of line `line` of the list: its first entry's id, or its
/// heading's text.
fn line_key(s: &Ui, at: At, line: usize, emit: &mut dyn FnMut(&str)) {
    let pane = s.tabs.at(at);
    let sections = pane.sections();
    let first = match sections.as_ref().map(|sections| sections.line(line)) {
        Some(Line::Heading(n)) => {
            let label = sections.as_ref().map_or("", |sections| sections.label(n));
            return emit(&format!("section:{label}"));
        }
        Some(Line::Entries(rows)) => rows.start,
        None => line * pane.lanes.get().max(1),
    };
    match pane.state.snapshot() {
        Some(snapshot) => with_key(snapshot.entry_id(first), emit),
        None => emit(""),
    }
}

/// Whether one click opens entries (Settings, or KDE's choice).
fn one_click() -> bool {
    crate::prefs::with(|store| store.opens_with_one_click())
}

/// What every entry, in any view, does with the pointer: select on a press,
/// drag the selection out, open on a double press (or one click).
fn entry_handlers(entry: El, at: At, id: u32) -> El {
    entry
        .on_press(move |s: &mut Ui, tx: &mut Tx| {
            s.focus_pane(at);
            s.tabs.at_mut(at).press(id, tx.mods());
            if one_click() && tx.mods() == rune::Mods::default() {
                crate::pane_ops::activate(s);
            }
        })
        .on_double_press(move |s: &mut Ui, tx: &mut Tx| {
            if !one_click() && tx.mods() == rune::Mods::default() {
                crate::pane_ops::activate(s);
            }
        })
        .drag_out(move |s: &Ui| crate::desktop::drag_of(s, dragged_paths(s.tabs.at(at), id)))
        .on_secondary_press(move |s: &mut Ui, p: rune::PointerPress, _| {
            s.focus_pane(at);
            s.tabs.at_mut(at).press_for_menu(id);
            crate::menu::open(s, at, p.x, p.y, true);
        })
}

/// An entry's theme icon at `side` points, or the interface's own.
#[allow(clippy::too_many_arguments)]
fn entry_glyph(
    s: &Ui,
    at: At,
    i: usize,
    side: f32,
    selected: bool,
    focused: bool,
    types: Option<&crate::types::Types>,
    mime: Option<&str>,
) -> El {
    // The focused entry's icon flies into the quick preview and back
    // (S16). The box is there on every row, so moving the focus remounts
    // nothing and nothing flies between rows.
    let flies = focused && s.tabs.active_at() == at;
    if flies && s.preview.is_some() {
        return el().key("glyph-away").size(side, side);
    }
    let glyph = el()
        .key("glyph")
        .size(side, side)
        .child(glyph_drawn(s, at, i, side, selected, types, mime));
    if flies {
        glyph
            .matched(crate::preview::FLIGHT)
            .motion(crate::motion::reflow())
    } else {
        glyph
    }
}

fn glyph_drawn(
    s: &Ui,
    at: At,
    i: usize,
    side: f32,
    selected: bool,
    types: Option<&crate::types::Types>,
    mime: Option<&str>,
) -> El {
    let t = &s.theme;
    let Some(snapshot) = s.tabs.at(at).state.snapshot() else {
        return el();
    };
    let folder = snapshot.is_container(i);
    if let Some(picture) = thumbnail(s, at, i, mime, side) {
        // The picture takes the type icon's place with a cross-fade and a
        // small scale (W-174d).
        return el()
            .key("thumbnail")
            .transition(crate::motion::thumbnail())
            .size(side, side)
            .pixels_fit(picture.pixels(), rune::SurfaceFit::Fit);
    }
    match s
        .icons
        .as_ref()
        .zip(types)
        .zip(mime)
        .and_then(|((icons, types), mime)| {
            icons.entry_for_mime(types, mime, folder, side, s.scale.get())
        }) {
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
fn thumbnail(s: &Ui, at: At, i: usize, mime: Option<&str>, side: f32) -> Option<rune::Image> {
    let pane = s.tabs.at(at);
    let snapshot = pane.state.snapshot()?;
    let place = PreviewPlace {
        container: snapshot.is_container(i),
        previews_on: pane.thumbs.borrow().shown(),
        edge: side,
        in_trash: pane.trash_dir().is_some(),
        as_admin: false,
    };
    if !place.may_preview() {
        return None;
    }
    let original = rustphin_view::thumbs::original(mime?)?;
    let edge = (side * s.scale.get()).ceil() as u32;
    pane.thumbs.borrow_mut().get(
        snapshot.generation(),
        i,
        snapshot.entry_id(i),
        original,
        edge,
        || snapshot.entry_path(i),
    )
}

/// Line `line` of the icons view: its entries side by side.
fn icon_line(s: &Ui, at: At, line: usize) -> El {
    let pane = s.tabs.at(at);
    let Some(snapshot) = pane.state.snapshot() else {
        return el();
    };
    let lanes = pane.lanes.get().max(1);
    let (start, end) = match pane.sections().map(|sections| sections.line(line)) {
        Some(Line::Heading(n)) => return group_heading(s, at, n, size::GROUP_HEADING),
        Some(Line::Entries(rows)) => (rows.start, rows.end),
        None => (line * lanes, (line * lanes + lanes).min(snapshot.len())),
    };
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
    let name = rustphin_core::display_name(snapshot.name(i)).into_owned();
    let selected = pane.state.selection().contains(snapshot, i);
    let focused = pane.state.selection().is_focused(snapshot, i);
    let fill = match (selected, focused) {
        (true, _) => t.selection,
        (false, true) => t.current,
        (false, false) => Color::TRANSPARENT,
    };
    let cut = crate::hub::has_cut() && crate::hub::is_cut(&snapshot.entry_path(i));
    let opacity = entry_opacity(snapshot.is_hidden(i), cut, selected, pane.hidden_opacity);
    let folder = snapshot.is_container(i);
    let typed = snapshot.link_target_name(i).unwrap_or(snapshot.name(i));
    let types = crate::types::get().map(Arc::as_ref);
    let mime = types.map(|types| types.mime(typed, folder));
    let entry = col()
        .key(format!("e{id}"))
        .w(cell - space::SM)
        .h(layout.row_height - space::SM)
        .mx(space::XS)
        .my(space::XS)
        .py(space::SM)
        .gap(space::XS)
        .items_center()
        .squircle(size::RADIUS)
        .fill(fill)
        .motion(crate::motion::instant())
        .border(if selected { 1.0 } else { 0.0 }, t.accent)
        .hover(t.hover)
        .role("listitem")
        .label(name.clone())
        .focus_selected(selected)
        .child(entry_glyph(
            s,
            at,
            i,
            layout.icon,
            selected,
            focused,
            types,
            mime,
        ))
        .child(name_or_field(s, at, i, || {
            text(name)
                // An Arabic name starts at the left too, with its ending last.
                .dir(rune::Direction::Ltr)
                .font(rune::TextStyle::new(layout.name_text * t.text_scale, 400.0))
                .color(if selected { t.on_selection } else { t.text })
                .align(rune::Align::Center)
                .max_lines(2)
                .w(cell - 2.0 * space::SM)
        }))
        .children(git_sign(s, at, i).map(|sign| {
            // In the corner: the name keeps its place under the icon.
            sign.absolute(cell - space::SM - size::ICON_SMALL - space::SM, space::SM)
        }));
    let entry = entry_handlers(entry, at, id);
    if opacity < 1.0 {
        entry.dim(opacity)
    } else {
        entry
    }
}

/// The paths a drag from the entry `id` carries: the selection, or the entry
/// alone when nothing is selected.
/// What a drag from the entry `id` carries: the selection when the entry is
/// in it, else the entry alone (as in Dolphin).
pub(crate) fn dragged_paths(pane: &Pane, id: u32) -> Vec<PathBuf> {
    let Some(snapshot) = pane.state.snapshot() else {
        return Vec::new();
    };
    let Some(row) = snapshot.row_of_entry(id) else {
        return Vec::new();
    };
    if pane.state.selection().contains(snapshot, row) {
        pane.selected_paths()
    } else {
        vec![snapshot.entry_path(row)]
    }
}

/// Line `line` of the details view: an entry, or the heading of a group.
fn details_line(s: &Ui, at: At, line: usize) -> El {
    let pane = s.tabs.at(at);
    match pane.sections().map(|sections| sections.line(line)) {
        Some(Line::Heading(n)) => group_heading(s, at, n, pane.layout().row_height),
        Some(Line::Entries(rows)) => entry_row(s, at, rows.start),
        None => entry_row(s, at, line),
    }
}

/// The heading of group `n`, `height` high.
fn group_heading(s: &Ui, at: At, n: usize, height: f32) -> El {
    let t = &s.theme;
    let label = s
        .tabs
        .at(at)
        .sections()
        .map_or(String::new(), |sections| sections.label(n).to_uppercase());
    row()
        .w_full()
        .h(height)
        .px(space::SM)
        .center_y()
        .fill(t.content)
        .role("group")
        .label(label.clone())
        .child(text(label).font(t.label()).color(t.text_muted))
}

fn entry_row(s: &Ui, at: At, i: usize) -> El {
    let t = &s.theme;
    let pane = s.tabs.at(at);
    let Some(snapshot) = pane.state.snapshot() else {
        return el();
    };
    let id = snapshot.entry_id(i);
    // Names are bytes; this lossy text is for drawing only.
    let name = rustphin_core::display_name(snapshot.name(i)).into_owned();
    let folder = snapshot.is_container(i);
    let selected = pane.state.selection().contains(snapshot, i);
    let focused = pane.state.selection().is_focused(snapshot, i);
    let typed = snapshot.link_target_name(i).unwrap_or(snapshot.name(i));
    let types = crate::types::get().map(Arc::as_ref);
    let mime = types.map(|types| types.mime(typed, folder));
    let ink = if selected { t.on_selection } else { t.text };
    let fill = if selected {
        t.selection
    } else {
        Color::TRANSPARENT
    };
    let columns = pane.columns.borrow();
    let layout = pane.layout();
    // The keyboard's current row: one fill that glides from row to row
    // (W-174b), under the row's content. It and the outline come last, so
    // their coming and going renumbers none of the content (W-195).
    let current = (focused && !selected).then(|| {
        el().key("current")
            .absolute(0.0, 0.0)
            .paint_order(-1)
            .w_full()
            .h_full()
            .squircle(size::RADIUS)
            .fill(t.current)
            .matched(pane.part("current"))
            .motion(crate::motion::snap())
            .inert()
    });
    // A folder files are dragged over: an outline grows from its centre.
    let dropping = folder
        && s.desktop.drop_on
            == Some(crate::target::Target::Pane {
                serial: pane.serial(),
                entry: Some(id),
            });
    let outline = dropping.then(|| {
        el().key("drop")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .squircle(size::RADIUS)
            .border(1.0, t.border_accent)
            .transition(crate::motion::drop_outline())
            .inert()
    });
    // One row at most shines: the selected one with the focus, as it gets
    // both; never under reduced motion (D-043).
    let shine = (selected && focused && !crate::prefs::with(|store| store.motion()).reduced)
        .then(|| shine(t));
    let glyph = entry_glyph(s, at, i, layout.icon, selected, focused, types, mime);
    let cut = crate::hub::has_cut() && crate::hub::is_cut(&snapshot.entry_path(i));
    let opacity = entry_opacity(snapshot.is_hidden(i), cut, selected, pane.hidden_opacity);
    let mut line = row()
        .w_full()
        .h(layout.row_height)
        .pr(space::SM)
        .gap(space::SM)
        .center_y()
        .squircle(size::RADIUS)
        .fill(fill)
        .motion(crate::motion::instant())
        .hover(t.hover)
        .role("listitem")
        .label(name.clone())
        .focus_selected(selected)
        // A selected entry's 2 px royal-blue edge (DESIGN.md) fades in with
        // the fill (D-047). Its size never changes: RUNE slides a row's
        // whole content with its first child (W-195).
        .child(
            el().key("edge")
                .w(size::SELECTION_BAR)
                .h(layout.row_height)
                .fill(if selected {
                    t.accent
                } else {
                    Color::TRANSPARENT
                }),
        )
        .child(glyph)
        .child(name_or_field(s, at, i, || {
            text(name)
                // An Arabic name starts at the left too, with its ending last.
                .dir(rune::Direction::Ltr)
                .font(rune::TextStyle::new(layout.name_text * t.text_scale, 400.0))
                .color(ink)
                .truncate_middle()
                .grow(1.0)
                .shrink()
        }))
        .children(git_sign(s, at, i));
    // Edge to edge as the headings are, so without the row's gap between.
    // Keyed, so that a mark that comes before them does not renumber them.
    let mut cells = row().key("cells").center_y();
    for &column in columns.shown() {
        cells = cells.child(column_cell(
            t,
            pane,
            snapshot,
            i,
            column,
            types,
            mime,
            layout.data_text,
            if selected {
                t.on_selection
            } else {
                t.text_muted
            },
        ));
    }
    if !columns.shown().is_empty() {
        line = line.child(cells);
    }
    let line = entry_handlers(
        line.children(current).children(shine).children(outline),
        at,
        id,
    );
    if opacity < 1.0 {
        line.dim(opacity)
    } else {
        line
    }
}

/// The light that crosses a row once, left to right, as it gets selected
/// (W-197), under its text and clipped to it. RUNE plays an entrance only
/// for an input, and never for a row scrolling into view.
fn shine(t: &Theme) -> El {
    let peak = t.selection_shine;
    let clear = Color { a: 0.0, ..peak };
    el().key("sheen")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .paint_order(-1)
        .clip_rounded(size::RADIUS)
        .continuous_corners()
        .inert()
        .child(
            // Twice the row: the band rests in the half past its right edge.
            el().key("shine")
                .absolute(0.0, 0.0)
                .w_frac(2.0)
                .h_full()
                .linear_gradient(
                    std::f32::consts::FRAC_PI_2,
                    [(0.56, clear), (0.7, peak), (0.8, clear)],
                )
                .transition(crate::motion::shine()),
        )
}

/// One entry's cell in `column`.
#[allow(clippy::too_many_arguments)]
fn column_cell(
    t: &Theme,
    pane: &Pane,
    snapshot: &Snapshot,
    i: usize,
    column: Column,
    types: Option<&crate::types::Types>,
    mime: Option<&str>,
    data_size: f32,
    ink: Color,
) -> El {
    let folder = snapshot.is_container(i);
    let metadata = snapshot.metadata(i);
    // A folder being counted: a link to one is not.
    let counted = (matches!(column, Column::Size | Column::Items)
        && pane.sizing
        && snapshot.kind(i) == EntryKind::Directory)
        .then(|| pane.folder_count(snapshot, i));
    let words = match column {
        Column::Size if counted.is_some() => counted.map(format::folder_size),
        Column::Items => counted.map(format::folder_items),
        Column::Type => types.zip(mime).map(|(types, mime)| {
            types
                .description_nonblocking(mime, pane.wake.as_ref())
                .to_string()
        }),
        Column::Owner => types
            .zip(metadata)
            .map(|(types, found)| types.accounts.user(found.uid)),
        Column::Group => types
            .zip(metadata)
            .map(|(types, found)| types.accounts.group(found.gid)),
        _ => Some(column.words(folder, metadata, &pane.zone)),
    }
    .unwrap_or_default();
    if column == Column::Tags {
        return tags_cell(t, pane, snapshot, i, data_size, ink);
    }
    // Words take the body face at the data size; figures the data face.
    let style = rune::TextStyle::new(data_size * t.text_scale, 400.0);
    let font = if column == Column::Type {
        style
    } else {
        style.mono()
    };
    let shown = text(words).font(font).color(ink);
    if column == Column::Size {
        let cell = row()
            .w(column.width())
            .pr(space::SM)
            .justify_end()
            .child(shown);
        match counted.and_then(format::folder_size_note) {
            // Said as well as shown. Not "text": that loses its label (W-186).
            Some(why) => cell.role("group").label(why.clone()).help(why),
            None => cell,
        }
    } else if column == Column::Items {
        row()
            .w(column.width())
            .pr(space::SM)
            .justify_end()
            .child(shown)
    } else {
        el().w(column.width()).px(space::SM).child(shown.truncate())
    }
}

/// The stars, as a number beside one star, and the tags of entry `i`.
fn tags_cell(
    t: &Theme,
    pane: &Pane,
    snapshot: &Snapshot,
    i: usize,
    data_size: f32,
    ink: Color,
) -> El {
    let cell = row()
        .w(Column::Tags.width())
        .px(space::SM)
        .gap(space::XS)
        .center_y();
    let Some(wake) = &pane.wake else {
        return cell;
    };
    let path = snapshot.entry_path(i);
    let marks = crate::marks_shown::of(pane.serial, snapshot.generation(), path, wake);
    let (stars, tags) = rustphin_view::edit_marks::cell(&marks);
    let style = rune::TextStyle::new(data_size * t.text_scale, 400.0);
    let said = match stars {
        Some(1) => format!("1 star. {tags}"),
        Some(stars) => format!("{stars} stars. {tags}"),
        None => tags.clone(),
    };
    let cell = cell.children(stars.map(|stars| {
        row()
            .gap(space::XS)
            .center_y()
            .child(icon(&icons::STAR, size::ICON_SMALL).color(ink))
            .child(text(stars.to_string()).font(style.mono()).color(ink))
    }));
    if marks.is_empty() {
        return cell;
    }
    let comment = marks.comment.trim();
    let help = if comment.is_empty() { &said } else { comment };
    cell.role("group")
        .label(said.clone())
        .help(help.to_owned())
        .child(text(tags).font(style).color(ink).truncate().shrink())
}

/// What counts folders for every pane of the process (D-046).
fn folder_sizer() -> Arc<FolderSizer> {
    static SIZER: std::sync::OnceLock<Arc<FolderSizer>> = std::sync::OnceLock::new();
    Arc::clone(SIZER.get_or_init(|| Arc::new(FolderSizer::new(Arc::new(TreeWalker::for_column())))))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use rustphin_core::RealFs;

    use super::*;

    /// Ctrl+wheel zooms one step a notch, half notches adding up, and keeps
    /// the line under the pointer under it.
    #[test]
    fn ctrl_wheel_zooms_by_notches_around_the_line_under_the_pointer() {
        let mut pane = Pane::new(1);
        pane.mode = ViewMode::Details;
        let zoom = pane.zoom;
        assert_eq!(pane.zoom_wheel(60.0, 0.0), None, "half a notch");
        let before = pane.layout().row_height;
        pane.scrolled.set([0.0, 1000.0]);
        // Line 1150 / before, a share of the way down it.
        let under = 1150.0 / before;
        let to = pane.zoom_wheel(60.0, 150.0).unwrap();
        assert_eq!(pane.zoom, zoom + 1);
        let after = pane.layout().row_height;
        assert!(after > before);
        assert!(((to + 150.0) / after - under).abs() < 1e-3, "{to}");
        pane.zoom_wheel(-120.0, 0.0);
        assert_eq!(pane.zoom, zoom, "a notch down zooms back out");
    }

    /// In the icons view a zoom changes how many icons a line holds: the
    /// line that starts with the same entry comes under the pointer.
    #[test]
    fn ctrl_wheel_in_icons_keeps_the_entry_under_the_pointer() {
        let mut pane = Pane::new(1);
        pane.mode = ViewMode::Icons;
        pane.list_rect.set([0.0, 0.0, 1000.0, 600.0]);
        let width = 1000.0 - 2.0 * space::XS;
        let before = pane.layout();
        let lanes = before.columns(width);
        pane.scrolled.set([0.0, before.row_height * 10.0]);
        let to = pane.zoom_wheel(120.0, 0.0).unwrap();
        let after = pane.layout();
        let entry = 10 * lanes;
        let line = (to / after.row_height).round() as usize;
        assert_eq!(line, entry / after.columns(width));
        assert_ne!(lanes, after.columns(width), "the zoom changed the lanes");
    }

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

    /// The complete listings of one folder for two generations, the second
    /// filtered to `b`.
    fn two_generations() -> (tempfile::TempDir, Arc<Snapshot>, Arc<Snapshot>) {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a", "b"] {
            std::fs::write(dir.path().join(name), "x").unwrap();
        }
        let (mut model, events) = DirectoryModel::new(Arc::new(RealFs)).unwrap();
        let first = model.open(dir.path());
        let complete = |generation: u64| loop {
            if let Ok(ModelEvent::Snapshot(snapshot)) = events.recv()
                && snapshot.generation() == generation
                && !snapshot.is_loading()
            {
                return snapshot;
            }
        };
        let older = complete(first);
        let second = model.set_filter(NameFilter::new("b")).unwrap();
        let newer = complete(second);
        (dir, older, newer)
    }

    #[test]
    fn a_selection_made_while_a_re_read_is_carried_over_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a", "b"] {
            std::fs::write(dir.path().join(name), "x").unwrap();
        }
        let (mut model, events) = DirectoryModel::new(Arc::new(RealFs)).unwrap();
        let complete = |events: &flume::Receiver<ModelEvent>, generation: u64| loop {
            if let Ok(ModelEvent::Snapshot(snapshot)) = events.recv()
                && snapshot.generation() == generation
                && !snapshot.is_loading()
            {
                return snapshot;
            }
        };
        let first = model.open(dir.path());
        let shown = complete(&events, first);
        let mut pane = Pane::new(1);
        let (send, incoming) = flume::unbounded();
        pane.incoming = Some(incoming);
        pane.carried = Some(send.clone());
        pane.state.asked(first);
        send.send(Incoming::Listing(Arc::clone(&shown), Arc::default()))
            .unwrap();
        pane.take_snapshots();
        // The folder is read again; its carry-over starts…
        let again = model.reload().unwrap();
        let reread = complete(&events, again);
        let carry = pane.state.carry_to(&reread).unwrap();
        let stale = carry.revision;
        // …and meanwhile the user selects "b".
        let row = shown.row_of(b"b").unwrap();
        pane.state.selection_mut().select_only(&shown, row);
        pane.model = Some(model);
        send.send(Incoming::Carried {
            snapshot: reread,
            revision: stale,
            selection: Selection::default(),
        })
        .unwrap();
        pane.take_snapshots();
        let start = std::time::Instant::now();
        while pane.selected_paths() != vec![dir.path().join("b")] {
            assert!(
                start.elapsed() < std::time::Duration::from_secs(5),
                "the selection was lost"
            );
            pane.take_snapshots();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn of_listings_that_arrive_together_the_newest_generation_shows_whatever_their_order() {
        let (_dir, older, newer) = two_generations();
        let mut pane = Pane::new(1);
        let (send, incoming) = flume::unbounded();
        pane.incoming = Some(incoming);
        pane.state.asked(newer.generation());
        // The model's sorts finish out of order: the newer one arrives first.
        send.send(Incoming::Listing(Arc::clone(&newer), Arc::default()))
            .unwrap();
        send.send(Incoming::Listing(older, Arc::default())).unwrap();
        assert!(pane.take_snapshots());
        assert_eq!(
            pane.state.snapshot().map(|s| s.generation()),
            Some(newer.generation())
        );
        assert_eq!(pane.state.snapshot().map(|s| s.len()), Some(1));
    }

    #[test]
    fn a_row_s_key_is_its_entry_id_as_text() {
        for id in [0, 9, 10, 499_999, u32::MAX] {
            assert_eq!(super::with_key(id, str::to_owned), id.to_string());
        }
    }

    #[test]
    fn line_key_in_grouped_icons_view_uses_section_line_start() {
        // Section A has 5 entries (rows 0..5), Section B has 2 entries (rows 5..7).
        // With 3 lanes per line:
        //   line 0: Heading A
        //   line 1: rows 0..3 (key = row 0)
        //   line 2: rows 3..5 (key = row 3)
        //   line 3: Heading B
        //   line 4: rows 5..7 (key = row 5, NOT row 3!)
        let (_dir, snapshot) = listed(&["a1", "a2", "a3", "a4", "a5", "b1", "b2"]);
        let mut pane = Pane::new(1);
        pane.mode = ViewMode::Icons;
        pane.lanes.set(3);
        pane.options.groups = true;
        let sections = Arc::new(Sections::of(
            (0..snapshot.len()).map(|row| RowFacts {
                name: snapshot.name(row),
                container: snapshot.is_container(row),
                metadata: snapshot.metadata(row),
            }),
            SortKey::Name,
            false,
            &pane.zone,
            jiff::Timestamp::now(),
        ));
        let (send, incoming) = flume::unbounded();
        pane.incoming = Some(incoming);
        pane.state.asked(snapshot.generation());
        send.send(Incoming::Listing(Arc::clone(&snapshot), sections))
            .unwrap();
        pane.take_snapshots();

        let b1_key = snapshot.entry_id(5).to_string();
        let a4_key = snapshot.entry_id(3).to_string();
        assert_eq!(pane.line_key(4), Some(a4_key));
        assert_eq!(pane.line_key(5).as_ref(), Some(&b1_key));
        assert_eq!(pane.line_key(6), Some(b1_key));
    }
}

#[cfg(test)]
mod learnt_tests {
    use super::Learnt;
    use std::path::Path;

    /// Leaving the trash quickly: the slow "it is a trash" answer for the
    /// trash must not mark the folder shown next (it would turn Delete into
    /// delete-for-good there).
    #[test]
    fn a_late_answer_for_a_folder_left_is_dropped() {
        let learnt: Learnt<bool> = Learnt::default();
        learnt.ask(Path::new("/trash/files"));
        learnt.ask(Path::new("/home/docs"));
        assert!(!learnt.answer(Path::new("/trash/files"), true));
        assert_eq!(learnt.get(), None, "nothing known yet about /home/docs");
        assert!(learnt.answer(Path::new("/home/docs"), false));
        assert_eq!(learnt.get(), Some(false));
    }
}
