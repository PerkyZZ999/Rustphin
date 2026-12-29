//! A Rustphin window on RUNE: its state, its view and its keys (W-173c).

use std::path::PathBuf;

use rune::{Cx, El, Key, KeyEvent, Tx, Waker, col, row, text};
use rustphin_view::{
    commands::Focus,
    metrics::{size, space},
    settings::TitleBar,
};

use crate::{
    chrome, desktop::Desktop, measure::Measure, pane::Pane, service::Service, tabs::Tabs,
    theme::Theme,
};

/// One window's state.
pub struct Ui {
    /// The colours and type the window draws with now.
    pub theme: Theme,
    /// The tabs and the panes they hold.
    pub tabs: Tabs,
    /// Blur and drag and drop.
    pub desktop: Desktop,
    /// The frame log and scroll benchmark, when asked for.
    pub measure: Measure,
    /// The theme's file-type icons, once RUNE gives the window its waker.
    pub icons: Option<crate::types::Icons>,
    /// The blur line was dismissed, until blur changes (DESIGN.md).
    blur_note_dismissed: bool,
    /// The view was built with the desktop's types read.
    types_drawn: bool,
    /// The answers of the Tags column that were drawn.
    marks_seen: u64,
    /// Device pixels per point, as the last view saw them.
    pub scale: std::cell::Cell<f32>,
    /// Whether `RUSTPHIN_OPAQUE` switched the glass off for this run.
    forced_opaque: bool,
    title: String,
    /// The service that opened the window, told when it closes.
    service: Option<rune::AppHandle<Service>>,
    /// The service's name for this window.
    pub(crate) window_key: u64,
    /// The places panel.
    pub places: crate::places::PlacesSide,
    /// The location bar.
    pub location: crate::toolbar::Location,
    /// Recursive filename search for the active local pane.
    pub search: crate::search::Search,
    /// Whether the places panel has the keyboard, not the list.
    pub keyboard_in_places: bool,
    /// Whether the places panel is shown (F9).
    pub places_shown: bool,
    /// The places drawer of a narrow window is open, over the folder it
    /// opened on; `places_shown` keeps the docked choice (W-243).
    pub places_drawer: Option<Option<PathBuf>>,
    /// The tab the strip last scrolled into view.
    shown_tab: Option<u32>,
    /// The side columns of the Columns view (W-245).
    pub miller: crate::miller::Columns,
    /// The Folders panel, while it is shown (F7).
    pub folders: Option<crate::folders::Folders>,
    /// Administrator operations finished, as the board counts them, last
    /// seen: KDE's helper cannot watch folders, so the panes re-read.
    admin_changes_seen: u64,
    /// How many operations had ended when the folders' sizes were last
    /// counted again for one.
    changes_seen: u64,
    /// The serial of what operations created that the panes have selected.
    created_serial: u64,
    /// What a test window would have started (`launch`).
    pub launched: Vec<crate::launch::Launch>,
    /// The newest question asked of the service menus: an answer to an
    /// older one is dropped.
    pub services_asked: u64,
    /// The quick preview, while it is open, and its reads.
    pub preview: Option<crate::preview::Preview>,
    pub preview_number: u64,
    pub preview_panel: crate::preview_panel::Panel,
    pub image_wake: Option<Waker>,
    /// Text to put on the clipboard in the next frame.
    pub clip_text: Option<String>,
    /// The menu open, the pane's or the places panel's.
    pub menu: Option<crate::menu::Menu>,
    /// The command palette, while it is open.
    pub palette: Option<crate::palette::Palette>,
    /// Whether the folders visited go in the recent folders; never in tests.
    history: bool,
    /// Work posted back from other threads.
    inbox: crate::post::Inbox,
    /// The question's password field and "for all" box.
    pub asking: crate::ops_view::Asking,
    /// The transfer or the problems dialog, while one is open.
    pub ops_dialog: Option<crate::ops_view::Dialog>,
    /// A program or shortcut waiting for the run question's answer: the
    /// file, whether it is a program, and the question.
    pub launching: Option<(PathBuf, bool, rustphin_view::questions::Shown)>,
    /// Run questions waiting their turn behind `launching`.
    pub launch_queue: std::collections::VecDeque<(PathBuf, bool, rustphin_view::questions::Shown)>,
    /// "Close the window?" while it is asked; `close_now` once answered.
    pub close_asked: Option<rustphin_view::questions::Shown>,
    pub close_now: bool,
    /// The tab that gets its own window when the drag ends now.
    pub tearing: Option<u32>,
    /// Whether a name field or the filter was open at the last poll.
    field_open: bool,
    /// Such a field closed. RUNE gives its keyboard to the control beside it,
    /// but it is the list's (F-01).
    field_closed: bool,
    /// The application chooser, while it is open.
    pub chooser: Option<crate::chooser::Chooser>,
    /// The places' icon picker, while it is open.
    pub place_icon: Option<crate::place_icon_view::Open>,
    /// Batch rename or Compress to…, while one is open.
    pub dialogs: crate::op_dialogs::Dialogs,
    /// Read-only archive browser for the selected file.
    pub archive_browser: Option<crate::archive_browser::Browser>,
    /// What takes the space in a folder, while Disk Usage is open.
    pub disk_usage: Option<crate::disk_usage::Usage>,
    /// Find duplicates, while it is open.
    pub duplicates: Option<crate::duplicates::Finder>,
    /// A drive's Properties, while they are open.
    pub drive: Option<rustphin_view::drive_properties::DriveSheet>,
    /// Where the toolbar's New button is, for its menu.
    pub new_anchor: std::cell::Cell<Option<[f32; 4]>>,
    /// The window's number for administrator mode (D-028).
    admin_window: u64,
    /// Whether the panes list as administrator now.
    admin_shown: bool,
    /// Whether the window's title says it acts as administrator.
    admin_titled: bool,
    /// As administrator: the folder whose owner was read, and the warning
    /// when it is not root's own.
    owner: Option<(PathBuf, Option<&'static str>)>,
    /// This window's Settings window, while it is open.
    pub settings: Option<rune::AppHandle<crate::settings_window::SettingsUi>>,
    /// The settings' revision this window last took up.
    settings_revision: u64,
    /// The Properties windows opened from this one, closed with it.
    pub properties: Vec<rune::AppHandle<crate::properties::Props>>,
    /// The window's size in points, as the last view laid it out, kept at
    /// close for the next window (Settings' size of new windows).
    pub(crate) size_seen: std::cell::Cell<Option<[f32; 2]>>,
    /// The start window keeps the open tabs between runs.
    session: Option<crate::session::Keeper>,
    /// Unregisters this window's wakers when closed (D-031).
    _hub_guard: Option<crate::hub::WakerGuard>,
    _prefs_guard: Option<crate::prefs::WatchGuard>,
}

impl Ui {
    /// A window that will open `start`, with the saved settings, opened by
    /// `service`.
    pub fn new(start: PathBuf, service: Option<rune::AppHandle<Service>>) -> Self {
        let mut ui = Self::opening(start);
        ui.service = service;
        ui.history = true;
        ui
    }

    /// The start window of a plain launch: the saved tabs, or what Settings,
    /// When Rustphin starts, says, on `home`; it saves its tabs as they
    /// change.
    pub fn restoring(home: PathBuf, service: Option<rune::AppHandle<Service>>) -> Self {
        let mut ui = Self::new(home.clone(), service);
        ui.restore(home, crate::session::file());
        ui
    }

    /// Restores the tabs kept in `file` (or what Settings say) on `home`.
    fn restore(&mut self, home: PathBuf, file: Option<PathBuf>) {
        let (tabs, active, keeper, notice) = crate::session::restore(&home, file);
        self.tabs = Tabs::restored(tabs, active, home);
        self.session = keeper;
        if let Some(notice) = notice {
            crate::hub::say(notice.to_owned(), true);
        }
    }

    /// A window on `tab`, moved out of another window.
    pub fn with_tab(
        tab: rustphin_view::workspace::TabStart,
        home: PathBuf,
        service: Option<rune::AppHandle<Service>>,
    ) -> Self {
        let mut ui = Self::new(home.clone(), service);
        ui.tabs = Tabs::restored(vec![tab], 0, home);
        ui
    }

    /// The state RUNE asks for before the window's own is given; never shown.
    pub fn placeholder() -> Self {
        Self::opening(PathBuf::from("/"))
    }

    /// A window on `start` over `store` instead of the saved settings.
    #[cfg(test)]
    pub fn with_store(start: PathBuf, store: rustphin_view::preferences::Store) -> Self {
        crate::prefs::install(store);
        // The operations' trash in a folder of the test's own; a clipboard
        // only this process sees.
        if let Ok(dir) = tempfile::tempdir() {
            crate::hub::install_for_tests(dir.keep().join("Trash"));
        }
        let mut ui = Self::opening(start);
        ui.places = crate::places::PlacesSide::detached();
        ui
    }

    /// A window that will open `start` with the shared settings.
    fn opening(start: PathBuf) -> Self {
        let forced_opaque = std::env::var_os("RUSTPHIN_OPAQUE").is_some_and(|v| v != "0");
        let text_size = crate::prefs::with(|store| store.settings().text_size());
        let mut ui = Self {
            theme: Theme::new(
                rustphin_view::settings::Theme {
                    glass: false,
                    blur_missing: false,
                },
                text_size,
            ),
            tabs: Tabs::new(start),
            desktop: Desktop::default(),
            measure: Measure::from_env(),
            icons: None,
            blur_note_dismissed: false,
            types_drawn: false,
            marks_seen: 0,
            scale: std::cell::Cell::new(1.0),
            forced_opaque,
            title: "Rustphin".to_owned(),
            service: None,
            window_key: 0,
            places: crate::places::PlacesSide::new(),
            location: crate::toolbar::Location::default(),
            search: crate::search::Search::default(),
            palette: None,
            menu: None,
            keyboard_in_places: false,
            places_shown: true,
            places_drawer: None,
            shown_tab: None,
            folders: None,
            miller: crate::miller::Columns::default(),
            clip_text: None,
            launched: Vec::new(),
            services_asked: 0,
            preview: None,
            preview_number: 0,
            preview_panel: crate::preview_panel::Panel::new(),
            image_wake: None,
            admin_changes_seen: 0,
            changes_seen: 0,
            created_serial: 0,
            history: false,
            inbox: crate::post::Inbox::new(None),
            asking: crate::ops_view::Asking::default(),
            ops_dialog: None,
            properties: Vec::new(),
            session: None,
            size_seen: std::cell::Cell::new(None),
            settings_revision: crate::prefs::revision(),
            settings: None,
            new_anchor: std::cell::Cell::new(None),
            admin_window: crate::admin::new_window(),
            admin_shown: false,
            admin_titled: false,
            owner: None,
            drive: None,
            dialogs: crate::op_dialogs::Dialogs::default(),
            archive_browser: None,
            disk_usage: None,
            duplicates: None,
            launching: None,
            launch_queue: std::collections::VecDeque::new(),
            chooser: None,
            place_icon: None,
            close_asked: None,
            close_now: false,
            tearing: None,
            field_open: false,
            field_closed: false,
            _hub_guard: None,
            _prefs_guard: None,
        };
        ui.follow_desktop();
        ui
    }

    /// The window is too narrow to dock the places panel: it opens as a
    /// drawer.
    pub fn narrow(&self) -> bool {
        self.size_seen
            .get()
            .is_some_and(|[width, _]| width < size::PLACES_DOCK_MIN)
    }

    /// Whether the places panel shows: docked, or as the open drawer.
    pub fn places_visible(&self) -> bool {
        if self.narrow() {
            self.places_drawer.is_some()
        } else {
            self.places_shown
        }
    }

    /// The side column is docked beside the tabs.
    pub fn side_docked(&self) -> bool {
        !self.narrow() && (self.places_shown || self.folders.is_some())
    }

    /// Opens or closes the places drawer; opening gives it the keyboard.
    pub fn toggle_drawer(&mut self) {
        if self.places_drawer.take().is_some() {
            self.keyboard_in_places = false;
        } else {
            self.places_drawer = Some(self.pane().location());
            crate::places::take_keyboard(self);
        }
    }

    /// The pane that has the keyboard.
    pub fn pane(&self) -> &Pane {
        self.tabs.active()
    }

    /// The pane that has the keyboard, to change.
    pub fn pane_mut(&mut self) -> &mut Pane {
        self.tabs.active_mut()
    }

    /// Gives the keyboard to the pane `at` (a press in it).
    pub fn focus_pane(&mut self, at: crate::tabs::At) {
        self.tabs.focus(at);
        self.keyboard_in_places = false;
    }

    /// Whether the window starts terminals and applications (not in tests,
    /// which must never start anything on the user's desktop).
    pub fn launches(&self) -> bool {
        self.history
    }

    /// Whether the folders visited go in the recent folders (not in tests,
    /// which must never touch the user's history).
    pub fn records_history(&self) -> bool {
        self.history
    }

    /// Something workers post to the window with.
    pub fn poster(&self) -> crate::post::Poster {
        self.inbox.poster()
    }

    /// Tells the user something; `is_error` when it went wrong.
    pub fn say(&mut self, words: String, is_error: bool) {
        crate::hub::say(words, is_error);
    }

    /// The notice shown and whether it is an error.
    #[cfg(test)]
    pub fn notice(&self) -> Option<(String, bool)> {
        crate::hub::with(|hub| {
            hub.board
                .notice()
                .map(|notice| (notice.text.clone(), notice.is_error))
        })
    }

    /// The window's number for administrator mode.
    pub fn admin_window(&self) -> u64 {
        self.admin_window
    }

    /// Whether the window acts as administrator.
    pub fn admin(&self) -> bool {
        crate::admin::active(self.admin_window)
    }

    /// The service that opened the window, if any.
    pub fn service(&self) -> Option<rune::AppHandle<Service>> {
        self.service.clone()
    }

    /// Whether the window draws its own title bar (Settings, Title bar).
    /// Opens `folder` in a new tab, with `select` selected once it is
    /// listed: a later launch or another application's request (Main.qml's
    /// `openTabs` and `reveal`).
    pub fn open_tab(&mut self, folder: PathBuf, select: Vec<Vec<u8>>) {
        self.tabs.open(folder, true);
        if !select.is_empty() {
            self.pane_mut().state_mut().select_on_arrival(select);
        }
    }

    /// The window's title, as Main.qml writes it.
    pub fn window_title(&self) -> String {
        if self.admin_titled {
            format!("{} (administrator) — Rustphin", self.title)
        } else {
            format!("{} — Rustphin", self.title)
        }
    }

    pub fn own_title_bar(&self) -> bool {
        crate::prefs::with(|store| store.settings().title_bar()) == TitleBar::Rustphin
    }

    /// The theme the settings and the desktop give now: glass only once KWin
    /// says it blurs (R-109).
    fn follow_desktop(&mut self) {
        let (look, text_size) =
            crate::prefs::with(|store| (store.settings().look(), store.settings().text_size()));
        let look = look.theme(self.forced_opaque, self.desktop.blur_offered);
        // Forgotten once the line has no reason to show.
        self.blur_note_dismissed &= look.blur_missing;
        self.theme = Theme::new(look, text_size);
    }
}

/// Starts the pane once RUNE gives the window its waker.
pub fn setup(s: &mut Ui, waker: Waker) {
    crate::types::load(waker.clone());
    crate::services::refresh();
    s.inbox = crate::post::Inbox::new(Some(waker.clone()));
    let poster = s.poster();
    crate::places::start(s, &poster);
    s.icons = Some(crate::types::Icons::new(waker.clone()));
    s._hub_guard = Some(crate::hub::register(waker.clone()));
    s._prefs_guard = Some(crate::prefs::watch(waker.clone()));
    s.image_wake = Some(waker.clone());
    s.tabs.start(waker);
    // Restored remote tabs wait for their mounts.
    for (at, address) in s.tabs.waiting_remote() {
        crate::launch::launch(s, crate::launch::Launch::RemotePane { at, address });
    }
    if s.history {
        crate::history::start();
        crate::prefs::follow_files(crate::hub::waker_of_all());
        recover_interrupted(s);
        // A saved file kept as it is (damaged, unreadable, newer) is said
        // once, at the first window, as the place groups and tabs are.
        for notice in crate::prefs::with(rustphin_view::preferences::Store::take_notices) {
            crate::hub::say_kept(notice);
        }
    }
}

/// A change made in Settings: the window takes it up (its look and text
/// size, the places panel, every pane); true when there was one.
pub fn adopt_settings(s: &mut Ui) -> bool {
    let revision = crate::prefs::revision();
    if revision == s.settings_revision {
        return false;
    }
    s.settings_revision = revision;
    s.follow_desktop();
    crate::places::adopt_settings(s);
    crate::preview_panel::adopt_settings(s);
    for pane in s.tabs.all_mut() {
        pane.adopt_settings();
    }
    true
}

/// Once per process, at its first window: in the saved tabs' and the recent
/// folders, an interrupted batch rename puts back the original names (D-020),
/// and unfinished copies go to the trash (F-04).
fn recover_interrupted(s: &Ui) {
    static CHECKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if CHECKED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let program = std::env::current_exe()
        .ok()
        .and_then(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "rustphin".to_owned());
    s.poster().spawn(
        "rustphin-recovery",
        move || rustphin_view::history::interrupted(&program),
        |_, found| {
            for directory in found.renames {
                let (request, words) = rustphin_view::history::recovery(directory);
                crate::hub::start_lasting(request, words);
            }
            if !found.copies.is_empty() {
                let (request, words) = rustphin_view::history::clearing(found.copies);
                crate::hub::start_lasting(request, words);
            }
        },
    );
}

/// The window is closing: the service counts it.
pub fn closing(s: &mut Ui, _: &mut Tx) {
    // shortcut: Wayland hides whether the window is maximised (RUNE's
    // placement is None there), so its size is kept as a window's; ask
    // RUNE for the state if maximised windows reopen too large.
    if let Some([width, height]) = s.size_seen.get() {
        crate::prefs::with(|store| {
            store.set_window_size(
                width.round() as i32,
                height.round() as i32,
                rustphin_view::window_size::Shown::Windowed,
            );
        });
    }
    crate::admin::leave(s.admin_window);
    for properties in s.properties.drain(..) {
        properties.close();
    }
    if let Some(service) = &s.service {
        let key = s.window_key;
        service.update(move |service: &mut Service, tx| service.closed(key, tx));
    }
}

/// Takes what arrived from the core and the desktop since the last frame.
pub fn poll(s: &mut Ui, clock: f64, tx: &mut Tx) -> bool {
    let jobs = s.inbox.take();
    let mut posted = !jobs.is_empty();
    for job in jobs {
        job(s);
    }
    let mut changed = posted;
    changed |= crate::types::arrived(&mut s.types_drawn);
    changed |= crate::marks_shown::arrived(&mut s.marks_seen);
    // The operations: their events, the workers' answers, their timers.
    let (operations, next) = crate::hub::poll(std::time::Instant::now());
    changed |= operations;
    changed |= crate::ops_view::follow_dialog(s);
    crate::prefs::adopt_outside();
    changed |= adopt_settings(s);
    // The active tab stays in view in a strip that scrolls.
    let tab = s.tabs.workspace().active().key();
    if s.shown_tab.replace(tab) != Some(tab) {
        tx.scroll_into_view(format!("tabs/{tab}/slot"));
    }
    if std::mem::take(&mut s.close_now) {
        tx.close_window();
    }
    let open = s.pane().rename.is_some() || s.pane().filter_open();
    s.field_closed |= std::mem::replace(&mut s.field_open, open) && !open;
    if s.field_closed && !tx.focused().is_some_and(is_field) {
        s.field_closed = false;
        if tx.focused().is_some() && !dialog_open(s) {
            tx.blur();
        }
    }
    // Files dropped on the window go where they landed.
    if let Some(dropped) = s.desktop.dropped.take() {
        let (x, y) = dropped.at;
        tx.element_at::<Ui>(x, y, move |s, picked, _| {
            crate::pane_ops::drop_at(s, picked.as_ref().map(rune::Picked::path), dropped);
        });
    }
    // The folder row or place under a drag of files is outlined.
    match s.desktop.drag_over {
        Some((x, y)) => tx.element_at::<Ui>(x as f32, y as f32, |s, picked, _| {
            let on = picked
                .as_ref()
                .map(|picked| crate::target::target(picked.path()));
            s.desktop.drop_on = on.filter(|on| *on != crate::target::Target::Elsewhere);
        }),
        None => changed |= s.desktop.drop_on.take().is_some(),
    }
    // A drag resting over a folder opens it.
    let resting = s
        .desktop
        .spring
        .hover(s.desktop.drag_over, std::time::Instant::now());
    if let Some((x, y)) = resting {
        tx.element_at::<Ui>(x as f32, y as f32, |s, picked, _| {
            crate::pane_ops::spring_open(s, picked.as_ref().map(rune::Picked::path));
        });
    }
    // Administrator mode began or ended: the panes list through its helper.
    let admin = s.admin();
    if admin != s.admin_shown {
        s.admin_shown = admin;
        let fs = crate::admin::filesystem(s.admin_window)
            .unwrap_or_else(|| std::sync::Arc::new(rustphin_core::RealFs));
        s.tabs.set_filesystem(fs);
        changed = true;
    }
    let changes = crate::hub::with(|hub| hub.board.changes());
    let operation_ended = std::mem::replace(&mut s.changes_seen, changes) != changes;
    if operation_ended {
        crate::disk_usage::follow_trash(s);
        crate::duplicates::follow_trash(s);
    }
    if let Some(dialog) = s.dialogs.asked.take() {
        crate::op_dialogs::open(s, dialog, tx);
        changed = true;
    }
    // The earliest of the operations' timers, the end of a "Reloaded"
    // status line and a resting drag's opening.
    let reloaded = s
        .tabs
        .all()
        .filter_map(crate::pane::Pane::reloaded_until)
        .min();
    // An administrator operation finished: nothing watches the folders the
    // helper lists, so this window's panes read them again (as the Qt
    // build did).
    let admin_changes = crate::hub::with(|hub| hub.board.admin_changes());
    if admin_changes != s.admin_changes_seen {
        s.admin_changes_seen = admin_changes;
        if admin {
            for pane in s.tabs.all_mut() {
                changed |= pane.reread();
            }
        }
    }
    // What an operation made in a pane's folder is selected once it shows.
    let seen = s.created_serial;
    let (serial, made) = crate::hub::with(|hub| {
        let (serial, made) = hub.board.created();
        // Copied only when it is news: polls run every frame.
        (
            serial,
            if serial == seen {
                Vec::new()
            } else {
                made.to_vec()
            },
        )
    });
    if serial != seen {
        s.created_serial = serial;
        for pane in s.tabs.all_mut() {
            let Some(folder) = pane.location() else {
                continue;
            };
            let names = rustphin_view::operation_board::made_in(&made, &folder);
            if !names.is_empty() {
                pane.state_mut().select_all_when_seen(names);
            }
        }
    }
    changed |= crate::toolbar::follow_editing(s, tx);
    changed |= crate::pane_ops::follow_renames(s) | crate::places::follow_rename(s);
    changed |= crate::place_icon_view::poll(s, tx);
    changed |= crate::disk_usage::take_scroll(s, tx);
    let mut moved = false;
    let searching = crate::search::active(s).then(|| s.pane().serial());
    for (pane, shown) in s.tabs.all_mut_shown() {
        let before = pane.location();
        // A refused rename's field was kicked last frame: it springs back
        // now, in motion, which is the shake (W-174d).
        if std::mem::take(&mut pane.shake) {
            tx.animated();
            changed = true;
        }
        changed |= pane.take_snapshots()
            | pane.take_scroll(tx)
            | pane.take_thumbnails(shown && searching != Some(pane.serial()));
        changed |= pane.follow_folder_sizes(admin, shown);
        if operation_ended {
            pane.recount_folders();
            pane.git.stale();
        }
        changed |= pane.follow_git(shown && !admin);
        moved |= pane.location_path() != before.as_deref();
        if let Some(folder) = pane.take_visit()
            && s.history
        {
            crate::history::visit(&folder);
        }
    }
    // A pane reached another folder: its lists trade places in motion,
    // though the entries came from the model, not from an input (W-174c).
    if moved {
        tx.animated();
    }
    changed |= crate::search::follow(s, tx);
    changed |= crate::folders::follow(s);
    changed |= crate::miller::follow(s);
    // The drawer closes once a place opened or the window grew.
    if let Some(from) = &s.places_drawer
        && (!s.narrow() || s.pane().location() != *from)
    {
        s.places_drawer = None;
        s.keyboard_in_places = false;
        changed = true;
    }
    let now = std::time::Instant::now();
    changed |= crate::preview::poll(s, now) | crate::preview_panel::poll(s, now);
    let resting = s.desktop.spring.due();
    let previewing = crate::preview::due(s);
    if let Some(next) = next
        .into_iter()
        .chain(reloaded)
        .chain(resting)
        .chain(previewing)
        .chain(crate::preview_panel::due(s))
        .min()
    {
        tx.wake_after(crate::hub::until(next));
    }
    s.tabs.report();
    if let Some(keeper) = &mut s.session {
        keeper.keep(s.tabs.workspace());
    }
    if let Some(words) = s.clip_text.take() {
        tx.copy(words);
    }
    let list = s.pane().list_key().to_owned();
    if let Some(action) = s.measure.poll(clock, s.pane().loaded_rows(), &list, tx) {
        crate::commands::run(s, action, tx);
    }
    posted = crate::places::follow(s, s.pane().location());
    changed |= posted;
    if s.desktop.take_events() {
        s.follow_desktop();
        changed = true;
    }
    let title = s
        .pane()
        .location_path()
        .map(|path| match path.file_name() {
            Some(name) => name.to_string_lossy().into_owned(),
            None => path.to_string_lossy().into_owned(),
        })
        .unwrap_or_else(|| "Rustphin".to_owned());
    // As administrator, a folder that is not root's own says so (read off
    // the UI thread, as the Qt pane does).
    let shown = s.pane().location_path().filter(|_| admin);
    if shown != s.owner.as_ref().map(|(path, _)| path.as_path()) {
        let shown = shown.map(std::path::Path::to_path_buf);
        s.owner = shown.clone().map(|path| (path, None));
        if let Some(path) = shown {
            s.poster().spawn(
                "rustphin-owner",
                {
                    let path = path.clone();
                    move || {
                        use std::os::unix::fs::MetadataExt as _;
                        std::fs::metadata(&path).ok().map(|facts| facts.uid())
                    }
                },
                move |ui, owner| {
                    if let Some((seen, warning)) = &mut ui.owner
                        && *seen == path
                    {
                        *warning = rustphin_view::pane::owner_warning(true, owner);
                    }
                },
            );
        }
    }
    if title != s.title || admin != s.admin_titled {
        s.title = title;
        s.admin_titled = admin;
        tx.set_title(s.window_title());
        changed = true;
    }
    changed
}

/// A key: the command the table gives it (docs/keyboard.md), else type-ahead
/// in the list.
pub fn on_key(s: &mut Ui, ev: &KeyEvent, tx: &mut Tx) -> bool {
    // RUNE traps focus in a dialog but still hands its unused keys here:
    // they must not act on the list behind it (W-173h).
    if dialog_open(s) {
        return false;
    }
    // A key a focused field passed on (Up in a one-line field, say) is
    // not the list's.
    let typing = tx.focused().is_some_and(is_field);
    let focus = if typing || s.location.editing.is_some() || crate::search::active(s) {
        Focus::Field
    } else if s.keyboard_in_places && s.places_visible() {
        Focus::Places
    } else {
        Focus::List
    };
    // The panel's own keys, as PlacesPanel.qml takes them: Tab goes on
    // round the window, Escape hands the keyboard back to the list.
    if focus == Focus::Places {
        match ev.key {
            Key::Tab if !ev.mods.ctrl => {
                crate::commands::run(
                    s,
                    rustphin_view::commands::Action::Window(
                        rustphin_view::commands::WindowCommand::OtherPane,
                    ),
                    tx,
                );
                return true;
            }
            Key::Escape => {
                s.keyboard_in_places = false;
                s.places_drawer = None;
                return true;
            }
            _ => {}
        }
    }
    // Space is the quick preview's, but a name being typed keeps it (S16).
    if focus == Focus::List
        && matches!(&ev.key, Key::Text(typed) if typed == " ")
        && !(ev.mods.ctrl || ev.mods.alt)
        && s.pane().typing()
    {
        return s.pane_mut().type_ahead(" ", tx);
    }
    if crate::commands::key(s, ev, focus, tx) {
        return true;
    }
    match &ev.key {
        // The Menu key and Shift+F10: the menu for the selection, at the
        // focused entry.
        Key::ContextMenu if focus == Focus::List => crate::pane::menu_for_keyboard(s),
        Key::Function(10) if focus == Focus::List && ev.mods.shift => {
            crate::pane::menu_for_keyboard(s)
        }
        Key::Text(typed) if focus == Focus::List && !ev.mods.ctrl && !ev.mods.alt => {
            s.pane_mut().type_ahead(typed, tx)
        }
        _ => false,
    }
}

/// Whether one of the window's dialogs, menus or questions is open.
pub(crate) fn dialog_open(s: &Ui) -> bool {
    s.menu.is_some()
        || s.preview.is_some()
        || s.palette.is_some()
        || s.ops_dialog.is_some()
        || s.chooser.is_some()
        || s.place_icon.is_some()
        || s.dialogs.open.is_some()
        || s.archive_browser.is_some()
        || s.disk_usage.is_some()
        || s.duplicates.is_some()
        || s.drive.is_some()
        || crate::ops_view::asking(s)
}

/// Whether the element keyed `key` is one of the window's text fields: the
/// palette's search, a pane's filter (the location field is known by its
/// state).
fn is_field(key: &str) -> bool {
    key == crate::palette::FIELD
        || key == crate::search::FIELD
        || key == crate::places::RENAME
        || key == "preview-panel/text"
        || key == "preview-panel/copy-excerpt"
        || crate::target::is_pane_field(key)
}

/// The window.
pub fn view(s: &Ui, cx: &mut Cx<Ui>) -> El {
    crate::motion::follow_setting(cx);
    s.scale.set(cx.env().scale);
    let t = &s.theme;
    crate::widgets::focus_rings(t, cx);
    // A click gives a button no keyboard: Space stays the quick preview's (F-01).
    cx.keyboard_focus_only();
    let mut window = col()
        .key("window")
        .w_full()
        .h_full()
        .fill(t.window)
        .motion(crate::motion::snap())
        .hover_motion_within(crate::motion::instant(), crate::motion::hover_out());
    if s.own_title_bar() {
        let mark = s
            .icons
            .as_ref()
            .map(|icons| icons.mark(size::ICON, s.scale.get()));
        window = window.child(chrome::title_bar(
            t,
            &s.window_title(),
            mark,
            cx.is_maximized(),
        ));
    }
    // Each pane has its status line; the window's says a drag of files is
    // over it.
    let said = s
        .desktop
        .drag_over
        .map(|_| "Drop to copy or move here".to_owned());
    let notice_line = said.map(|said| {
        row()
            .key("notice")
            .w_full()
            .h(size::STATUS)
            .px(space::MD)
            .center_y()
            .fill(t.chrome)
            .role("status")
            .child(
                text(said)
                    .font(t.small_data())
                    .color(t.text_muted)
                    .truncate(),
            )
    });
    let blur_note = (t.blur_missing && !s.blur_note_dismissed).then(|| {
        rune::row()
            .key("blur-missing")
            .w_full()
            .h(size::BLUR_STATUS)
            .pl(space::MD)
            .pr(space::XS)
            .gap(space::SM)
            .center_y()
            .fill(t.chrome)
            .child(rune::icon(&crate::icons::INFO, size::ICON).color(t.text_muted))
            .child(
                text("Background blur unavailable; using the opaque theme.")
                    .font(t.body())
                    .color(t.text_muted)
                    .truncate()
                    .grow(1.0)
                    .shrink(),
            )
            .child(crate::widgets::icon_button(
                t,
                "blur-missing/dismiss",
                &crate::icons::X,
                "Dismiss",
                "Dismiss this message",
                |s: &mut Ui, _| s.blur_note_dismissed = true,
            ))
    });
    // The crumbs shown follow the window's width, as in the Qt build.
    let width = cx.layout_size("toolbar").map_or(f32::MAX, |[w, _]| w);
    window = window.child(crate::toolbar::view(s, width));
    s.new_anchor.set(cx.layout("toolbar/new"));
    if let Some(bar) = crate::toolbar::admin_bar(s) {
        window = window.child(bar);
    }
    if let Some((_, Some(warning))) = &s.owner {
        window = window.child(
            rune::row()
                .key("owner-warning")
                .w_full()
                .min_h(size::CONTROL)
                .px(space::MD)
                .gap(space::SM)
                .center_y()
                .fill(t.danger_surface)
                .border(1.0, t.danger_border)
                .role("alert")
                .label(*warning)
                .child(rune::icon(&crate::icons::TRIANGLE_ALERT, size::ICON).color(t.danger))
                .child(
                    rune::text(*warning)
                        .font(t.body())
                        .color(t.danger)
                        .wrap()
                        .grow(1.0),
                ),
        );
    }
    let (width, height) = cx.window_size();
    s.size_seen.set(Some([width, height]));
    let preview_panel = crate::preview_panel::view(
        s,
        [width, height],
        cx.layout_size(crate::preview_panel::BODY).map(|[_, h]| h),
    );
    window = window.child(
        rune::row()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .children(s.side_docked().then(|| {
                rune::col()
                    .w(s.places.width)
                    .h_full()
                    .min_h(0.0)
                    .children(s.places_shown.then(|| crate::places::view(s)))
                    .children(crate::folders::view(s))
            }))
            .child(
                rune::col()
                    .grow(1.0)
                    .min_w(0.0)
                    .h_full()
                    .child(crate::tabs_view::strip(s, cx))
                    .child(crate::tabs_view::page(s, cx)),
            )
            .children(preview_panel),
    );
    if let Some(note) = blur_note {
        window = window.child(note);
    }
    if let Some(line) = notice_line {
        window = window.child(line);
    }
    if let Some(tray) = crate::tray::view(s) {
        window = window.child(tray);
    }
    // What the file operations are doing and the latest notice.
    if let Some(bar) = crate::ops_view::notice_bar(s) {
        window = window.child(bar);
    }
    if s.location.suggesting()
        && let Some(suggestions) =
            crate::toolbar::suggestions(s, cx.layout(crate::toolbar::LOCATION))
    {
        window = window.child(suggestions);
    }
    if s.narrow() && s.places_drawer.is_some() {
        let top = cx.layout("toolbar").map_or(0.0, |[_, y, _, h]| y + h);
        window = window.child(crate::places::drawer(s, top, height - top));
    }
    // The palette floats over everything else.
    let window_width = cx.layout_size("toolbar").map_or(f32::MAX, |[w, _]| w);
    if let Some(palette) = crate::palette::view(s, window_width) {
        window = window.child(palette);
    }
    // The transfer or the problems dialog, under a question that comes.
    let size = cx.layout_size("window").unwrap_or([f32::MAX, f32::MAX]);
    if let Some(dialog) = crate::ops_view::dialog(s, size) {
        window = window.child(dialog);
    }
    if let Some(dialog) = crate::drive_view::view(s, size) {
        window = window.child(dialog);
    }
    if let Some(dialog) = crate::op_dialogs::view(s, size) {
        window = window.child(dialog);
    }
    if let Some(dialog) = crate::archive_browser::view(s, size) {
        window = window.child(dialog);
    }
    if let Some(dialog) = crate::duplicates::view(s, size) {
        window = window.child(dialog);
    }
    if let Some(dialog) = crate::disk_usage::view(s, size, cx.layout_size(crate::disk_usage::MAP)) {
        window = window.child(dialog);
    }
    if let Some(dialog) = crate::place_icon_view::view(s, size) {
        window = window.child(dialog);
    }
    if let Some(dialog) = crate::chooser::view(s, size) {
        window = window.child(dialog);
    }
    if let Some(preview) = crate::preview::view(s, size) {
        window = window.child(preview);
    }
    // An operation's question waits over everything but menus.
    if let Some(question) = crate::ops_view::question(s) {
        window = window.child(question);
    }
    if let Some(menu) = crate::menu::view(s, size) {
        window = window.child(menu);
    }
    let window = crate::desktop::takes_files(window);
    if s.own_title_bar() {
        chrome::resize_edges(window)
    } else {
        window
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::{
        fs,
        time::{Duration, Instant},
    };

    use rune::{Env, Mods, Runtime};
    use rustphin_view::preferences::{Loaded, Store};

    use super::*;
    use crate::tabs;
    use rustphin_view::commands::WindowCommand;

    /// A headless window on a folder holding two subfolders and a file.
    fn window() -> (tempfile::TempDir, Runtime<Ui>) {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("Documents")).unwrap();
        fs::create_dir(dir.path().join("Pictures")).unwrap();
        fs::write(dir.path().join("notes.txt"), "x").unwrap();
        fs::write(dir.path().join(".secret"), "x").unwrap();
        let ui = Ui::with_store(dir.path().to_owned(), Store::new(Loaded::default()));
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = Runtime::new(ui, view, (900.0, 600.0), env);
        rt.update(|s, _| setup(s, std::sync::Arc::new(|| {})));
        (dir, rt)
    }

    /// Runs `poll` and frames until `done` holds, or fails after 20 s (a
    /// loaded machine runs every test window at once).
    fn until(rt: &mut Runtime<Ui>, done: impl Fn(&Ui) -> bool) {
        let start = Instant::now();
        while !done(&rt.state) {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "timed out: title {:?}, status {:?}, filter {:?}, notice {:?}",
                rt.state.title,
                rt.state.pane().status(),
                rt.state.pane().filter_text(),
                rt.state.notice()
            );
            rt.update(|s, tx| {
                poll(s, 0.0, tx);
            });
            rt.frame(1.0 / 60.0);
            std::thread::sleep(Duration::from_millis(5));
        }
        rt.frame(1.0 / 60.0);
    }

    fn row_names(rt: &Runtime<Ui>) -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter(|e| {
                e.role == "listitem"
                    && !e.exiting
                    && crate::target::unescaped(&e.path).contains("pane/")
            })
            .filter_map(|e| e.label)
            .collect()
    }

    fn key(rt: &mut Runtime<Ui>, key: Key, mods: Mods) {
        rt.update(|s, tx| {
            on_key(s, &KeyEvent { key, mods }, tx);
        });
    }

    #[test]
    fn a_folder_s_entries_show_by_name_with_their_count() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        assert_eq!(row_names(&rt), ["Documents", "Pictures", "notes.txt"]);
    }

    #[test]
    fn enter_opens_the_selected_folder_and_alt_up_comes_back() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        key(&mut rt, Key::Down, Mods::default());
        key(&mut rt, Key::Enter, Mods::default());
        // The listing may still be arriving when the title changes.
        until(&mut rt, |s| {
            s.title == "Documents" && s.pane().loaded_rows().is_some()
        });
        assert_eq!(
            rt.state.pane().location(),
            Some(dir.path().join("Documents"))
        );
        assert_eq!(rt.state.pane().status(), "This folder is empty");
        key(
            &mut rt,
            Key::Up,
            Mods {
                alt: true,
                ..Mods::default()
            },
        );
        until(&mut rt, |s| {
            s.pane().location() == Some(dir.path().to_owned())
        });
    }

    #[test]
    fn enter_on_a_file_stays_in_the_folder() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        for _ in 0..3 {
            key(&mut rt, Key::Down, Mods::default());
        }
        key(&mut rt, Key::Enter, Mods::default());
        assert_eq!(rt.state.pane().location(), Some(dir.path().to_owned()));
    }

    #[test]
    fn the_window_stays_solid_and_says_so_until_kwin_offers_blur() {
        let (_dir, mut rt) = window();
        rt.frame(1.0 / 60.0);
        assert!(
            rt.find("blur-missing").is_some(),
            "the note shows while blur is unknown"
        );
        assert_eq!(rt.state.theme.window.a, 1.0);
        rt.update(|s, _| {
            s.desktop.blur_offered = true;
            s.follow_desktop();
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.find("blur-missing").is_none());
        assert!(rt.state.theme.window.a < 1.0, "glass once KWin blurs");
    }

    /// Nothing on screen is without a name for a screen reader (W-274).
    #[test]
    fn every_control_and_picture_of_the_window_has_a_name() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let mut unnamed = Vec::new();
        for command in [
            None,
            Some(WindowCommand::ShowOperations),
            Some(WindowCommand::ToggleSplit),
            Some(WindowCommand::ToggleFolders),
            Some(WindowCommand::TogglePreviewPanel),
            Some(WindowCommand::ShowFilter),
            Some(WindowCommand::SearchNames),
            Some(WindowCommand::EditLocation),
            Some(WindowCommand::OpenPalette),
        ] {
            if let Some(command) = command {
                run_window(&mut rt, command);
            }
            rt.settle_all();
            rt.frame(1.0 / 60.0);
            unnamed.extend(
                rt.a11y_audit()
                    .into_iter()
                    .filter(|issue| {
                        matches!(
                            issue.rule,
                            rune::A11yAuditRule::UnnamedControl | rune::A11yAuditRule::UnnamedImage
                        )
                    })
                    .map(|issue| format!("{command:?}: {:?} {}", issue.key, issue.detail)),
            );
        }
        assert_eq!(unnamed, Vec::<String>::new());
    }

    /// W-201: DESIGN.md's Blur status.
    #[test]
    fn the_blur_line_says_why_and_stays_dismissed_until_blur_changes() {
        let (_dir, mut rt) = window();
        rt.frame(1.0 / 60.0);
        let announced = format!("{:?}", rt.accessibility_tree());
        assert!(announced.contains("Background blur unavailable; using the opaque theme."));
        click(&mut rt, "blur-missing/dismiss");
        rt.update(|s, _| s.follow_desktop());
        rt.frame(1.0 / 60.0);
        assert!(rt.find("blur-missing").is_none(), "dismissed");
        for offered in [true, false] {
            rt.update(|s, _| {
                s.desktop.blur_offered = offered;
                s.follow_desktop();
            });
            rt.frame(1.0 / 60.0);
        }
        assert!(rt.find("blur-missing").is_some(), "back once blur changed");
    }

    #[test]
    fn a_drag_of_files_over_the_window_says_what_a_drop_does() {
        let (_dir, mut rt) = window();
        rt.update(|s, _| s.desktop.drag_over = Some((10.0, 10.0)));
        rt.frame(1.0 / 60.0);
        let status: Vec<_> = rt.elements().into_iter().filter_map(|e| e.text).collect();
        assert!(
            status.iter().any(|t| t == "Drop to copy or move here"),
            "{status:?}"
        );
    }

    /// Files dragged over a folder row and held there open it, so the drop
    /// can reach a folder inside (spring-loaded folders).
    #[test]
    fn a_drag_resting_on_a_folder_opens_it() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let row = rt
            .elements()
            .into_iter()
            .find(|e| e.role == "listitem" && e.label.as_deref() == Some("Documents"))
            .unwrap();
        let [x, y, w, h] = row.rect;
        let over = (f64::from(x + w / 2.0), f64::from(y + h / 2.0));
        rt.update(move |s, _| s.desktop.drag_over = Some(over));
        until(&mut rt, |s| {
            s.pane()
                .location()
                .is_some_and(|at| at.ends_with("Documents"))
        });
    }

    /// A folder row with files dragged over it takes the accent outline;
    /// a file's row does not, and the outline leaves with the drag.
    #[test]
    fn a_folder_under_a_drag_is_outlined() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let centre = |rt: &Runtime<Ui>, name: &str| {
            let [x, y, w, h] = rt
                .elements()
                .into_iter()
                .find(|e| e.role == "listitem" && e.label.as_deref() == Some(name))
                .unwrap()
                .rect;
            (f64::from(x + w / 2.0), f64::from(y + h / 2.0))
        };
        let outlined = |rt: &Runtime<Ui>| {
            rt.elements()
                .into_iter()
                .any(|e| e.key.as_deref() == Some("drop") && !e.exiting)
        };
        let drag = |rt: &mut Runtime<Ui>, over: Option<(f64, f64)>| {
            rt.update(move |s, tx| {
                s.desktop.drag_over = over;
                poll(s, 0.0, tx);
            });
            rt.frame(1.0 / 60.0);
            rt.frame(1.0 / 60.0);
        };
        let file = centre(&rt, "notes.txt");
        drag(&mut rt, Some(file));
        assert!(!outlined(&rt), "a file takes no drop of its own");
        let folder = centre(&rt, "Documents");
        drag(&mut rt, Some(folder));
        assert!(outlined(&rt));
        drag(&mut rt, None);
        assert!(!outlined(&rt));
    }

    #[test]
    fn the_own_title_bar_follows_the_setting() {
        let (_dir, mut rt) = window();
        rt.frame(1.0 / 60.0);
        assert!(rt.find("chrome/close").is_some());
        let mut kde = Store::new(Loaded::default());
        kde.update(|settings| {
            let (look, size, hidden) = (
                settings.look(),
                settings.text_size(),
                settings.hidden_opacity(),
            );
            settings.set_appearance(look, TitleBar::Kde, size, hidden);
        });
        let ui = Ui::with_store(PathBuf::from("/"), kde);
        let mut rt = Runtime::new(
            ui,
            view,
            (900.0, 600.0),
            Env {
                system_dark: true,
                scale: 1.0,
            },
        );
        rt.frame(1.0 / 60.0);
        assert!(rt.find("chrome/close").is_none());
    }

    /// W-217: the title bar starts with Rustphin's own icon, drawn from
    /// `assets/rustphin.svg`, not an interface glyph.
    #[test]
    fn the_title_bar_shows_rustphin_s_own_icon() {
        let (_dir, mut rt) = window();
        rt.frame(1.0 / 60.0);
        let mark = rt.find("chrome/mark").unwrap();
        assert!(mark.0 > 0.0, "drawn in the title bar at {mark:?}");
        let image = rt.state.icons.as_ref().unwrap().mark(size::ICON, 1.0);
        assert_eq!(image.wait().ok(), Some([16, 16]), "{:?}", image.error());
    }

    fn names_selected(rt: &Runtime<Ui>) -> Vec<String> {
        names_selected_in(&rt.state)
    }

    fn names_selected_in(s: &Ui) -> Vec<String> {
        let mut names: Vec<_> = s
            .pane()
            .selected_paths()
            .iter()
            .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .collect();
        names.sort();
        names
    }

    /// A press on `name` with `mods`, as the row's handler makes it.
    fn press(rt: &mut Runtime<Ui>, name: &str, mods: Mods) {
        let id = rt.state.pane().id_of(name).unwrap();
        rt.update(|s, _| s.pane_mut().press(id, mods));
        rt.frame(1.0 / 60.0);
    }

    /// Ctrl+wheel over the list zooms; the wheel alone scrolls.
    #[test]
    fn ctrl_wheel_over_the_list_zooms() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let height = rt.state.pane().layout().row_height;
        let (x, y) = rt.find(rt.state.pane().list_key()).unwrap();
        rt.wheel_event(rune::WheelEvent::new(0.0, 120.0).at(x, y));
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.pane().layout().row_height, height);
        // A pause ends that scroll's gesture.
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        rt.wheel_event(rune::WheelEvent::new(0.0, 120.0).at(x, y).mods(ctrl));
        rt.frame(1.0 / 60.0);
        assert!(rt.state.pane().layout().row_height > height);
    }

    #[test]
    fn a_click_on_a_row_selects_it_alone() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let row = rt
            .elements()
            .into_iter()
            .find(|e| e.role == "listitem" && e.label.as_deref() == Some("Pictures"))
            .unwrap();
        let [x, y, w, h] = row.rect;
        rt.pointer_down(x + w / 2.0, y + h / 2.0);
        rt.pointer_up(x + w / 2.0, y + h / 2.0);
        rt.frame(1.0 / 60.0);
        assert_eq!(names_selected(&rt), ["Pictures"]);
    }

    #[test]
    fn ctrl_adds_to_the_selection_and_shift_extends_it() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        press(&mut rt, "Documents", Mods::default());
        assert_eq!(names_selected(&rt), ["Documents"]);
        press(
            &mut rt,
            "notes.txt",
            Mods {
                ctrl: true,
                cmd: true,
                ..Mods::default()
            },
        );
        assert_eq!(names_selected(&rt), ["Documents", "notes.txt"]);
        press(&mut rt, "Documents", Mods::default());
        press(
            &mut rt,
            "notes.txt",
            Mods {
                shift: true,
                ..Mods::default()
            },
        );
        assert_eq!(names_selected(&rt), ["Documents", "Pictures", "notes.txt"]);
    }

    /// Keys typed while a dialog is open are not the list's: a letter that
    /// missed the dialog's field must not move the selection behind it.
    #[test]
    fn keys_do_not_reach_the_list_behind_an_open_dialog() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        press(&mut rt, "Documents", Mods::default());
        press(
            &mut rt,
            "notes.txt",
            Mods {
                shift: true,
                ..Mods::default()
            },
        );
        key(&mut rt, Key::Function(2), Mods::default());
        until(&mut rt, |s| s.dialogs.open.is_some());
        key(&mut rt, Key::Text("p".into()), Mods::default());
        key(&mut rt, Key::Down, Mods::default());
        assert_eq!(names_selected(&rt), ["Documents", "Pictures", "notes.txt"]);
    }

    #[test]
    fn a_drag_from_an_unselected_entry_carries_that_entry_alone() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        press(&mut rt, "Documents", Mods::default());
        let pane = rt.state.pane();
        let notes = pane.id_of("notes.txt").unwrap();
        let documents = pane.id_of("Documents").unwrap();
        assert_eq!(
            crate::pane::dragged_paths(pane, notes),
            [dir.path().join("notes.txt")]
        );
        assert_eq!(
            crate::pane::dragged_paths(pane, documents),
            [dir.path().join("Documents")]
        );
    }

    /// Another application's "show this file": a new tab on its folder,
    /// with the file selected once listed.
    #[test]
    fn a_folder_shown_for_another_application_opens_in_a_tab_with_its_names_selected() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        fs::write(dir.path().join("Documents/report.txt"), "r").unwrap();
        let documents = dir.path().join("Documents");
        rt.update(move |s, _| s.open_tab(documents, vec![b"report.txt".to_vec()]));
        until(&mut rt, |s| s.title == "Documents");
        until(&mut rt, |s| !names_selected_in(s).is_empty());
        assert_eq!(rt.state.tabs.workspace().tabs().count(), 2);
        assert_eq!(names_selected_in(&rt.state), ["report.txt"]);
    }

    /// The rows of the folder the pane shows now, not those leaving.
    fn arriving_rows(rt: &Runtime<Ui>) -> Option<rune::ElementInfo> {
        rt.elements().into_iter().find(|e| {
            !e.exiting
                && e.key
                    .as_deref()
                    .is_some_and(|key| key.contains("/list-") && key.ends_with("/rows"))
                && crate::target::unescaped(&e.path).contains("pane/")
        })
    }

    #[test]
    fn a_folder_s_list_slides_in_from_the_side_its_depth_says() {
        let (dir, mut rt) = window();
        fs::write(dir.path().join("Documents/report.txt"), "r").unwrap();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let documents = dir.path().join("Documents");
        rt.update(move |s, _| s.pane_mut().open(documents));
        until(&mut rt, |s| s.title == "Documents");
        let rows = arriving_rows(&rt).unwrap();
        assert!(
            rows.rect[0] > rows.target[0],
            "deeper: from the trailing side"
        );
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        let rows = arriving_rows(&rt).unwrap();
        assert_eq!(rows.rect, rows.target, "it lands where layout puts it");
        rt.update(|s, _| {
            s.pane_mut().back();
        });
        until(&mut rt, |s| s.title != "Documents");
        let rows = arriving_rows(&rt).unwrap();
        assert!(rows.rect[0] < rows.target[0], "back: from the leading side");
    }

    #[test]
    fn with_animations_off_a_folder_s_list_lands_at_once() {
        let (dir, mut rt) = window();
        fs::write(dir.path().join("Documents/report.txt"), "r").unwrap();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        rt.update(|_, _| {
            crate::prefs::with(|store| {
                store.update(|settings| {
                    settings.set_animations(rustphin_view::motion::Animations::Off, 100);
                });
            });
        });
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let documents = dir.path().join("Documents");
        rt.update(move |s, _| s.pane_mut().open(documents));
        until(&mut rt, |s| s.title == "Documents");
        rt.frame(1.0 / 60.0);
        let rows = arriving_rows(&rt).unwrap();
        assert_eq!(rows.rect, rows.target, "no travel");
        assert_eq!(rows.opacity, 1.0, "no fade either");
    }

    #[test]
    fn the_keyboard_s_current_row_glides_to_the_next() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let ctrl = Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        };
        // Ctrl+click twice: the row keeps the keyboard, unselected. A click
        // is an input; `animated` stands in for it here.
        let focus_on = |rt: &mut Runtime<Ui>, name: &str| {
            let id = rt.state.pane().id_of(name).unwrap();
            rt.update(move |s, tx| {
                tx.animated();
                s.pane_mut().press(id, ctrl);
                s.pane_mut().press(id, ctrl);
            });
            rt.frame(1.0 / 60.0);
        };
        let current = |rt: &Runtime<Ui>| {
            let fill = rt.state.theme.current;
            rt.elements()
                .into_iter()
                .find(|e| {
                    e.fill == fill
                        && !e.exiting
                        && crate::target::unescaped(&e.path).contains("pane/")
                })
                .map(|e| e.rect[1])
        };
        focus_on(&mut rt, "Documents");
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        let first = current(&rt).unwrap();
        focus_on(&mut rt, "notes.txt");
        let between = current(&rt).unwrap();
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        let second = current(&rt).unwrap();
        assert!(
            first < between && between < second,
            "{first} {between} {second}"
        );
    }

    /// W-195: the selection's edge grew from nothing, and the row's content
    /// rode it up from half a row below.
    #[test]
    fn selecting_moves_nothing_in_any_view() {
        use rustphin_view::layout::ViewMode;
        for mode in [ViewMode::Details, ViewMode::Icons, ViewMode::Compact] {
            let (_dir, mut rt) = window();
            until(&mut rt, |s| s.pane().status().starts_with("3 items"));
            // The Type column's words come once the types are read.
            until(&mut rt, |_| crate::types::get().is_some());
            rt.update(|s, _| s.pane_mut().set_mode(mode));
            let frames = |rt: &mut Runtime<Ui>| {
                for _ in 0..120 {
                    rt.frame(1.0 / 60.0);
                }
            };
            frames(&mut rt);
            // Every word, icon and edge drawn in the list, and where.
            let drawn = |rt: &Runtime<Ui>| -> Vec<(String, [f32; 4])> {
                rt.elements()
                    .into_iter()
                    .filter(|e| crate::target::unescaped(&e.path).contains("/list") && !e.exiting)
                    .filter_map(|e| {
                        let what = match (e.text, e.key.as_deref()) {
                            (Some(words), _) if !words.is_empty() => words,
                            (_, Some(key @ ("glyph" | "edge"))) => key.to_owned(),
                            _ => return None,
                        };
                        Some((what, e.rect))
                    })
                    .collect()
            };
            let still = drawn(&rt);
            assert!(
                still.iter().any(|(what, _)| what == "notes.txt"),
                "{mode:?}"
            );
            let holds = |rt: &mut Runtime<Ui>, step: &str| {
                for frame in 0..30 {
                    rt.frame(1.0 / 60.0);
                    for (what, rect) in drawn(rt) {
                        assert!(
                            still.iter().any(|(was, at)| *was == what
                                && at.iter().zip(rect).all(|(a, b)| (a - b).abs() < 0.6)),
                            "{mode:?}, {step}: {what} moved to {rect:?} in frame {frame}, from {:?}",
                            still
                                .iter()
                                .filter(|(was, _)| *was == what)
                                .collect::<Vec<_>>()
                        );
                    }
                }
            };
            for name in ["Documents", "notes.txt", "Pictures"] {
                let (_, [x, y, w, h]) = still.iter().find(|(what, _)| what == name).unwrap();
                let at = (x + w.min(30.0) / 2.0, y + h / 2.0);
                rt.pointer_move(at.0, at.1);
                rt.pointer_down(at.0, at.1);
                rt.pointer_up(at.0, at.1);
                holds(&mut rt, name);
            }
            // Ctrl+click off and on again: the keyboard's row comes and goes.
            let id = rt.state.pane().id_of("Pictures").unwrap();
            for step in ["deselected", "selected again"] {
                rt.update(move |s, tx| {
                    tx.animated();
                    s.pane_mut().press(id, ctrl());
                });
                holds(&mut rt, step);
            }
        }
    }

    /// W-221c: the middle title bar button says what it will do, from the
    /// window's own state: Maximise, or Restore once it is maximised.
    #[test]
    fn the_maximise_button_says_restore_while_maximised() {
        let (_dir, mut rt) = window();
        rt.frame(1.0 / 60.0);
        let said = |rt: &Runtime<Ui>| {
            rt.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("chrome/maximise"))
                .and_then(|e| e.label)
        };
        assert_eq!(said(&rt).as_deref(), Some("Maximise"));
        rt.set_maximized(true);
        rt.frame(1.0 / 60.0);
        assert_eq!(said(&rt).as_deref(), Some("Restore"));
    }

    /// The shines drawn now, leaving ones aside.
    fn shines(rt: &Runtime<Ui>) -> Vec<rune::ElementInfo> {
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting && e.key.as_deref() == Some("shine"))
            .collect()
    }

    fn click_entry(rt: &mut Runtime<Ui>, name: &str) {
        let [x, y, _, h] = rt
            .elements()
            .into_iter()
            .find(|e| {
                e.text.as_deref() == Some(name)
                    && crate::target::unescaped(&e.path).contains("/list")
                    && !e.exiting
            })
            .unwrap_or_else(|| panic!("no entry {name}"))
            .rect;
        rt.pointer_move(x + 4.0, y + h / 2.0);
        rt.pointer_down(x + 4.0, y + h / 2.0);
        rt.pointer_up(x + 4.0, y + h / 2.0);
        rt.frame(1.0 / 60.0);
    }

    /// W-197: light crosses a row once as it gets selected.
    #[test]
    fn a_row_just_selected_shines_once_from_left_to_right() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        assert!(shines(&rt).is_empty(), "nothing is selected");
        click_entry(&mut rt, "Documents");
        let first = shines(&rt).pop().unwrap();
        assert!(first.rect[0] < first.target[0] - 100.0, "from the left");
        let mut at = first.rect[0];
        for _ in 0..120 {
            rt.frame(1.0 / 60.0);
            let now = shines(&rt).pop().unwrap().rect[0];
            assert!(now >= at - 0.1, "never back: {at} to {now}");
            at = now;
        }
        assert!((at - first.target[0]).abs() < 1.0, "it ends, past the row");
        // The same row again: nothing new happens.
        click_entry(&mut rt, "Documents");
        let again = shines(&rt).pop().unwrap();
        assert!((again.rect[0] - again.target[0]).abs() < 1.0, "only once");
        // Another row: that one shines, alone.
        click_entry(&mut rt, "notes.txt");
        let other = shines(&rt);
        assert_eq!(other.len(), 1);
        assert_ne!(other[0].rect[1], first.rect[1]);
        assert!(other[0].rect[0] < other[0].target[0] - 100.0);
        // However many are selected, one shines.
        rt.update(|s, tx| {
            tx.animated();
            s.pane_mut().select_all();
        });
        rt.frame(1.0 / 60.0);
        assert_eq!(shines(&rt).len(), 1);
    }

    #[test]
    fn a_selected_row_scrolled_back_into_view_does_not_shine_again() {
        let (_dir, mut rt) = big_window(300, (900.0, 600.0));
        until(&mut rt, |s| s.pane().status().starts_with("300 items"));
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        click_entry(&mut rt, "file0000.txt");
        assert_eq!(shines(&rt).len(), 1);
        let wheel = |rt: &mut Runtime<Ui>, by: f32| {
            rt.wheel_event(rune::WheelEvent::new(0.0, by).at(600.0, 300.0));
            for _ in 0..120 {
                rt.frame(1.0 / 60.0);
                if let Some(shine) = shines(rt).pop() {
                    assert!(
                        by < 0.0 || (shine.rect[0] - shine.target[0]).abs() < 1.0,
                        "it shines again at {:?}",
                        shine.rect
                    );
                }
            }
        };
        wheel(&mut rt, -4000.0);
        assert!(shines(&rt).is_empty(), "scrolled out of what is mounted");
        wheel(&mut rt, 8000.0);
        assert_eq!(shines(&rt).len(), 1, "back in view");
    }

    /// The list's thumb, the one bar not in the places panel.
    fn list_thumb(rt: &Runtime<Ui>) -> Option<rune::ElementInfo> {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("thumb") && !e.path.contains("places"))
    }

    /// W-215: the list shows a scroll bar whose thumb drags the list along;
    /// the compact view's runs along the bottom.
    #[test]
    fn the_list_s_scroll_bar_drags_it_and_runs_sideways_in_compact() {
        let (_dir, mut rt) = big_window(300, (900.0, 600.0));
        until(&mut rt, |s| s.pane().status().starts_with("300 items"));
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let thumb = list_thumb(&rt).unwrap().rect;
        assert!(
            thumb[3] > thumb[2] && thumb[0] + thumb[2] <= 900.0,
            "upright in the details view, inside the window: {thumb:?}"
        );
        assert_eq!(thumb[2], size::SCROLLBAR, "the token's width at rest");
        let (x, y) = (thumb[0] + thumb[2] / 2.0, thumb[1] + thumb[3] / 2.0);
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_move(x, y + 50.0);
        rt.frame(1.0 / 60.0);
        rt.pointer_move(x, y + 100.0);
        rt.pointer_up(x, y + 100.0);
        rt.frame(1.0 / 60.0);
        let first = rt
            .elements()
            .into_iter()
            .find(|e| e.label.as_deref() == Some("file0000.txt") && e.role == "listitem");
        assert!(
            first.as_ref().is_none_or(|row| row.rect[1] < 0.0),
            "dragging the thumb scrolled the first row away: {first:?}"
        );
        rt.update(|s, _| {
            s.pane_mut()
                .set_mode(rustphin_view::layout::ViewMode::Compact)
        });
        for _ in 0..30 {
            rt.frame(1.0 / 60.0);
        }
        let thumb = list_thumb(&rt).unwrap().rect;
        assert!(
            thumb[3] > 0.0 && thumb[2] > thumb[3] && thumb[1] + thumb[3] <= 600.0,
            "along the bottom in compact: {thumb:?}"
        );
    }

    #[test]
    fn under_reduced_motion_no_row_shines() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        crate::prefs::with(|store| {
            store.update(|settings| {
                settings.set_animations(rustphin_view::motion::Animations::Reduced, 100);
            });
        });
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        click_entry(&mut rt, "Documents");
        assert!(shines(&rt).is_empty());
    }

    /// W-200: the types' arrival woke the window, whose poll then said
    /// nothing changed: plain icons and an empty Type until an input.
    #[test]
    fn the_desktop_s_types_arriving_draws_the_window_again() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        until(&mut rt, |_| crate::types::get().is_some());
        let polled = |rt: &mut Runtime<Ui>| {
            let changed = std::rc::Rc::new(std::cell::Cell::new(false));
            let told = std::rc::Rc::clone(&changed);
            rt.update(move |s, tx| told.set(poll(s, 0.0, tx)));
            changed.get()
        };
        let start = Instant::now();
        while polled(&mut rt) {
            assert!(start.elapsed() < Duration::from_secs(20), "never quiet");
            std::thread::sleep(Duration::from_millis(5));
        }
        // As for a window whose last view was built before they came.
        rt.state.types_drawn = false;
        assert!(polled(&mut rt), "nothing is drawn again");
        assert!(!polled(&mut rt), "and only once");
    }

    /// F5 gives a sign it worked (W-168): the status line says the folder
    /// was reloaded, and the toolbar's Reload icon turns once.
    #[test]
    fn a_reload_says_so_and_turns_the_reload_icon() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        key(&mut rt, Key::Function(5), Mods::default());
        until(&mut rt, |s| {
            s.pane().status().starts_with("Reloaded: 3 items")
        });
        assert_eq!(rt.state.pane().reload_turns, 1);
        // A re-read nobody asked for (an administrator operation's) says
        // nothing.
        rt.update(|s, _| {
            s.pane_mut().reread();
        });
        assert_eq!(rt.state.pane().reload_turns, 1);
    }

    /// The status line's figures roll: selecting a second entry turns
    /// "1 item selected" into "2 items selected", the 1 leaving upward as
    /// the 2 comes up.
    #[test]
    fn the_status_line_s_figures_roll() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        press(&mut rt, "Documents", Mods::default());
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let id = rt.state.pane().id_of("Pictures").unwrap();
        rt.update(move |s, tx| {
            tx.animated();
            s.pane_mut().press(
                id,
                Mods {
                    shift: true,
                    ..Mods::default()
                },
            );
        });
        rt.frame(1.0 / 60.0);
        let digits: Vec<(String, bool, f32, f32)> = rt
            .elements()
            .into_iter()
            .filter_map(|e| {
                let key = e.key?;
                key.contains("status/words/")
                    .then(|| (key, e.exiting, e.rect[1], e.target[1]))
            })
            .collect();
        let leaving = digits
            .iter()
            .find(|(key, exiting, ..)| key.ends_with("/1") && *exiting);
        let coming = digits
            .iter()
            .find(|(key, exiting, ..)| key.ends_with("/2") && !*exiting);
        assert!(leaving.is_some() && coming.is_some(), "{digits:?}");
        let (_, _, y, target) = coming.unwrap();
        assert!(y > target, "the 2 comes up from below: {y} {target}");
    }

    #[test]
    fn shift_with_the_arrows_extends_and_escape_clears() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        key(&mut rt, Key::Down, Mods::default());
        key(
            &mut rt,
            Key::Down,
            Mods {
                shift: true,
                ..Mods::default()
            },
        );
        assert_eq!(names_selected(&rt), ["Documents", "Pictures"]);
        key(&mut rt, Key::Escape, Mods::default());
        assert!(names_selected(&rt).is_empty());
    }

    #[test]
    fn typing_a_name_s_first_letters_jumps_to_it() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        key(&mut rt, Key::Text("n".into()), Mods::default());
        assert_eq!(names_selected(&rt), ["notes.txt"]);
    }

    #[test]
    fn the_name_heading_turns_the_order_round_folders_first() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let (x, y) = rt.find(&rt.state.pane().part("sort-Name")).unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        let start = Instant::now();
        while row_names(&rt) != ["Pictures", "Documents", "notes.txt"] {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "{:?}",
                row_names(&rt)
            );
            rt.update(|s, tx| {
                poll(s, 0.0, tx);
            });
            rt.frame(1.0 / 60.0);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(rt.find(&rt.state.pane().part("sort-Name")).is_some());
    }

    #[test]
    fn ctrl_h_shows_the_hidden_files() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        key(
            &mut rt,
            Key::Command('h'),
            Mods {
                ctrl: true,
                cmd: true,
                ..Mods::default()
            },
        );
        until(&mut rt, |s| s.pane().status().starts_with("4 items"));
        assert!(row_names(&rt).contains(&".secret".to_owned()));
    }

    /// The details headings from left to right.
    fn shown_headings(rt: &Runtime<Ui>) -> Vec<String> {
        let mut found: Vec<(f32, String)> = rt
            .elements()
            .into_iter()
            .filter(|e| e.role == "columnheader" && !e.exiting)
            .filter_map(|e| Some((e.rect[0], e.label?)))
            .collect();
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        found.into_iter().map(|(_, label)| label).collect()
    }

    /// The tags start at the left of their column, and so does its heading.
    #[test]
    fn the_tags_heading_stands_over_the_tags() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        rt.update(|_, _| {
            crate::prefs::with(|store| {
                store.update(|settings| {
                    settings.set_columns(&rustphin_view::columns::Columns::from_ids(&[
                        "tags".to_owned(),
                        "size".to_owned(),
                    ]));
                });
            });
            crate::prefs::changed();
        });
        rt.set_viewport((960.0, 640.0), 1.0);
        until_said(&mut rt, "0 B");
        until_said(&mut rt, "Tags");
        rt.frame(1.0 / 60.0);
        // How far the words are from the left edge of their heading.
        let inset = |title: &str| {
            let all = rt.elements();
            let find = |role: &str| {
                all.iter()
                    .find(|e| e.role == role && !e.exiting && e.label.as_deref() == Some(title))
                    .unwrap()
                    .rect
            };
            let words = all
                .iter()
                .find(|e| !e.exiting && e.text.as_deref() == Some(title));
            words.unwrap().rect[0] - find("columnheader")[0]
        };
        assert!(inset("Tags") <= rustphin_view::metrics::space::SM + 1.0);
        assert!(inset("Size") > 20.0);
    }

    #[test]
    fn details_read_name_type_size_modified_at_the_default_window_s_width() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        rt.set_viewport((960.0, 640.0), 1.0);
        until_said(&mut rt, "0 B");
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
        assert_eq!(shown_headings(&rt), ["Name", "Type", "Size", "Modified"]);
        // The rows keep to the headings: the empty folders' size is under Size.
        let heading = rt
            .elements()
            .into_iter()
            .find(|e| e.role == "columnheader" && e.label.as_deref() == Some("Size"))
            .unwrap()
            .rect;
        let dash = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.text.as_deref() == Some("0 B"))
            .unwrap()
            .rect;
        assert!(
            dash[0] >= heading[0] && dash[0] < heading[0] + heading[2],
            "{dash:?} under {heading:?}"
        );
    }

    #[test]
    fn a_column_switched_off_in_settings_leaves_the_open_window() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        assert!(shown_headings(&rt).contains(&"Size".to_owned()));
        let mut facts = rustphin_view::settings_form::Facts::default();
        crate::settings::set("column-size", "false", &mut facts, None);
        rt.update(|s, tx| {
            poll(s, 0.0, tx);
        });
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
        assert!(!shown_headings(&rt).contains(&"Size".to_owned()));
    }

    #[test]
    fn the_items_column_counts_the_entries_directly_in_each_folder() {
        let (dir, mut rt) = window();
        for name in ["a", "b", ".c"] {
            fs::write(dir.path().join("Documents").join(name), "x").unwrap();
        }
        fs::create_dir_all(dir.path().join("Documents/deeper/deepest")).unwrap();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        rt.set_viewport((1600.0, 700.0), 1.0);
        let mut facts = rustphin_view::settings_form::Facts::default();
        crate::settings::set("column-items", "true", &mut facts, None);
        until_said(&mut rt, "4 items");
        until_said(&mut rt, "0 items");
        assert!(shown_headings(&rt).contains(&"Items".to_owned()));
    }

    #[test]
    fn columns_added_and_moved_in_settings_show_so_in_the_open_window() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        rt.set_viewport((1600.0, 700.0), 1.0);
        let mut facts = rustphin_view::settings_form::Facts::default();
        for (key, value) in [
            ("column-permissions", "true"),
            ("column-owner", "true"),
            ("column-left", "owner"),
            ("column-type", "false"),
        ] {
            crate::settings::set(key, value, &mut facts, None);
        }
        rt.update(|s, tx| {
            poll(s, 0.0, tx);
        });
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
        assert_eq!(
            shown_headings(&rt),
            ["Name", "Size", "Modified", "Owner", "Permissions"]
        );
        until(&mut rt, |s| s.pane().status().contains("3 items"));
        until_said(&mut rt, "rw");
    }

    #[test]
    fn each_cell_lines_up_with_its_heading_whatever_the_columns() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        rt.set_viewport((1600.0, 700.0), 1.0);
        let mut facts = rustphin_view::settings_form::Facts::default();
        for (key, value) in [
            // The folders' dash is the mark to line up.
            ("folder-sizes", "off"),
            ("column-type", "false"),
            ("column-permissions", "true"),
            ("column-left", "permissions"),
            ("column-left", "permissions"),
        ] {
            crate::settings::set(key, value, &mut facts, None);
        }
        rt.update(|s, tx| {
            poll(s, 0.0, tx);
        });
        until_said(&mut rt, "rw");
        // The list has slid in (W-174c).
        for _ in 0..120 {
            rt.frame(1.0 / 60.0);
        }
        let found = rt.elements();
        let rect = |wanted: &dyn Fn(&str) -> bool| {
            found
                .iter()
                .find(|e| !e.exiting && e.text.as_deref().is_some_and(wanted))
                .unwrap()
                .rect
        };
        let close = |a: f32, b: f32, what: &str| assert!((a - b).abs() < 1.0, "{what}: {a} {b}");
        close(
            rect(&|t| t.starts_with("rw"))[0],
            rect(&|t| t == "Permissions")[0],
            "Permissions",
        );
        let (dash, size) = (rect(&|t| t == "\u{2014}"), rect(&|t| t == "Size"));
        close(dash[0] + dash[2], size[0] + size[2], "Size's right edge");
        close(
            rect(&|t| t.starts_with("20") && t.contains(':'))[0],
            rect(&|t| t == "Modified")[0],
            "Modified",
        );
    }

    /// [`window`] with 1,500 bytes three folders down in Documents and 12
    /// in Pictures, their sizes shown.
    fn sized_window() -> (tempfile::TempDir, Runtime<Ui>) {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("Documents/a/.b")).unwrap();
        fs::write(dir.path().join("Documents/a/.b/file"), [0; 1500]).unwrap();
        fs::create_dir(dir.path().join("Pictures")).unwrap();
        fs::write(dir.path().join("Pictures/small"), [0; 12]).unwrap();
        fs::write(dir.path().join("notes.txt"), "x").unwrap();
        let ui = Ui::with_store(dir.path().to_owned(), Store::new(Loaded::default()));
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = Runtime::new(ui, view, (960.0, 640.0), env);
        rt.update(|s, _| setup(s, std::sync::Arc::new(|| {})));
        until_said(&mut rt, "1.5 KiB");
        until_said(&mut rt, "12 B");
        (dir, rt)
    }

    fn until_dashed(rt: &mut Runtime<Ui>) {
        until_said(rt, "\u{2014}");
        assert!(!words_shown(rt).contains(&"1.5 KiB".to_owned()));
    }

    #[test]
    fn folders_show_the_size_of_everything_inside_them() {
        let (_dir, rt) = sized_window();
        let words = words_shown(&rt);
        assert!(!words.contains(&"\u{2014}".to_owned()), "{words:?}");
    }

    #[test]
    fn folder_sizes_switched_off_in_settings_leave_the_dash_and_on_again_return() {
        let (_dir, mut rt) = sized_window();
        let mut facts = rustphin_view::settings_form::Facts::default();
        crate::settings::set("folder-sizes", "off", &mut facts, None);
        until_dashed(&mut rt);
        crate::settings::set("folder-sizes", "calculate", &mut facts, None);
        until_said(&mut rt, "1.5 KiB");
    }

    /// W-194: each tab behind walked its folders again at every change.
    #[test]
    fn a_tab_behind_counts_only_once_it_is_shown() {
        let (dir, mut rt) = sized_window();
        let behind = rt.state.tabs.active_at();
        let folder = dir.path().to_owned();
        rt.update(move |s, _| s.open_tab(folder, Vec::new()));
        assert_ne!(rt.state.tabs.active_at(), behind, "the new tab is in front");
        // The window polls in the turn a tab changes, which tells the tab
        // behind it is hidden; `until_said` may return without polling.
        rt.update(|s, tx| {
            poll(s, 0.0, tx);
        });
        until_said(&mut rt, "1.5 KiB");
        let from = tempfile::tempdir().unwrap();
        fs::write(from.path().join("more"), [0; 2000]).unwrap();
        rt.update(|_, _| {
            let request = rustphin_core::ops::Request::Copy {
                sources: vec![from.path().join("more")],
                into: dir.path().join("Documents/a/.b"),
            };
            crate::hub::start(request, false);
        });
        until_said(&mut rt, "3.4 KiB");
        // Time enough for the tab behind to have done as the one in front.
        for _ in 0..20 {
            rt.update(|s, tx| {
                poll(s, 0.0, tx);
            });
            rt.frame(1.0 / 60.0);
            std::thread::sleep(Duration::from_millis(5));
        }
        let pane = rt.state.tabs.at(behind);
        let shown = pane.snapshot().unwrap();
        let Some(rustphin_core::FolderCount::Counted(old)) = pane.folder_count(shown, 0) else {
            panic!("the tab behind lost its totals");
        };
        assert_eq!(old.bytes, 1500, "counted while behind");
        rt.update(|s, _| s.tabs.activate(0));
        until_said(&mut rt, "3.4 KiB");
    }

    #[test]
    fn administrator_mode_keeps_the_dash() {
        let (_dir, mut rt) = sized_window();
        rt.update(|s, _| {
            crate::admin::grant(s.admin_window(), std::sync::Arc::new(Unwatched), None);
        });
        until_dashed(&mut rt);
    }

    #[test]
    fn a_sort_by_size_puts_folders_by_what_is_inside() {
        let (_dir, mut rt) = sized_window();
        assert_eq!(row_names(&rt), ["Documents", "Pictures", "notes.txt"]);
        rt.update(|s, _| s.pane_mut().sort_by(rustphin_core::SortKey::Size));
        until(&mut rt, |s| {
            s.pane()
                .snapshot()
                .is_some_and(|shown| shown.name(0) == b"Pictures")
        });
    }

    #[test]
    fn an_operation_s_end_counts_again_what_it_changed_deep_inside() {
        let (dir, mut rt) = sized_window();
        let from = tempfile::tempdir().unwrap();
        fs::write(from.path().join("more"), [0; 2000]).unwrap();
        rt.update(|_, _| {
            // Below what the folder's watch sees.
            let request = rustphin_core::ops::Request::Copy {
                sources: vec![from.path().join("more")],
                into: dir.path().join("Documents/a/.b"),
            };
            crate::hub::start(request, false);
        });
        until_said(&mut rt, "3.4 KiB");
    }

    #[test]
    fn a_total_that_lacks_something_says_so_and_why() {
        use std::os::unix::fs::PermissionsExt as _;
        let (dir, mut rt) = sized_window();
        if made_by_root(dir.path()) {
            return; // Root reads closed folders.
        }
        let closed = dir.path().join("Documents/a/closed");
        fs::create_dir(&closed).unwrap();
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
        rt.update(|s, _| s.pane().recount_folders());
        until_said(&mut rt, "1.5 KiB+");
        let said: Vec<String> = rt
            .elements()
            .into_iter()
            .filter_map(|e| e.label)
            .filter(|label| label.contains("inside could not be read."))
            .collect();
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(
            said,
            ["At least 1.5 KiB: 1 folder or file inside could not be read."]
        );
    }

    /// Whether what these tests make is root's.
    fn made_by_root(made: &std::path::Path) -> bool {
        use std::os::unix::fs::MetadataExt as _;
        fs::metadata(made).unwrap().uid() == 0
    }

    #[test]
    fn a_narrow_pane_keeps_the_names_and_drops_the_columns() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        assert!(rt.find(&rt.state.pane().part("sort-Size")).is_some());
        rt.set_viewport((320.0, 600.0), 1.0);
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
        assert!(rt.find(&rt.state.pane().part("sort-Size")).is_none());
        assert!(rt.find(&rt.state.pane().part("sort-Name")).is_some());
    }

    fn row_height(rt: &Runtime<Ui>) -> f32 {
        rt.elements()
            .into_iter()
            .find(|e| e.role == "listitem")
            .map(|e| e.rect[3])
            .unwrap()
    }

    #[test]
    fn ctrl_plus_and_minus_zoom_the_rows_and_ctrl_0_resets() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let normal = row_height(&rt);
        let ctrl = Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        };
        key(&mut rt, Key::Command('='), ctrl);
        rt.frame(1.0 / 60.0);
        let larger = row_height(&rt);
        assert!(larger > normal, "{larger} > {normal}");
        key(&mut rt, Key::Command('0'), ctrl);
        key(&mut rt, Key::Command('-'), ctrl);
        rt.frame(1.0 / 60.0);
        assert!(row_height(&rt) < normal);
    }

    #[test]
    fn ctrl_1_lays_the_entries_out_side_by_side_and_ctrl_3_brings_the_details_back() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let ctrl = Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        };
        key(&mut rt, Key::Command('1'), ctrl);
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
        assert!(
            rt.find(&rt.state.pane().part("sort-Name")).is_none(),
            "the icons view has no headings"
        );
        let tops: Vec<f32> = rt
            .elements()
            .into_iter()
            .filter(|e| {
                e.role == "listitem"
                    && !e.exiting
                    && crate::target::unescaped(&e.path).contains("pane/")
            })
            .map(|e| e.rect[1])
            .collect();
        assert_eq!(tops.len(), 3);
        assert!(
            tops.iter().all(|y| (y - tops[0]).abs() < 0.5),
            "one line: {tops:?}"
        );
        key(&mut rt, Key::Command('3'), ctrl);
        rt.frame(1.0 / 60.0);
        assert!(rt.find(&rt.state.pane().part("sort-Name")).is_some());
    }

    #[test]
    fn in_the_icons_view_right_moves_to_the_neighbour() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let ctrl = Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        };
        key(&mut rt, Key::Command('1'), ctrl);
        rt.frame(1.0 / 60.0);
        key(&mut rt, Key::Right, Mods::default());
        key(&mut rt, Key::Right, Mods::default());
        assert_eq!(names_selected(&rt), ["Pictures"]);
    }

    /// A headless window on a folder of `n` files, `size` points large.
    fn big_window(n: usize, size: (f32, f32)) -> (tempfile::TempDir, Runtime<Ui>) {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..n {
            fs::write(dir.path().join(format!("file{i:04}.txt")), "x").unwrap();
        }
        let ui = Ui::with_store(dir.path().to_owned(), Store::new(Loaded::default()));
        let mut rt = Runtime::new(
            ui,
            view,
            size,
            Env {
                system_dark: true,
                scale: 1.0,
            },
        );
        rt.update(|s, _| setup(s, std::sync::Arc::new(|| {})));
        (dir, rt)
    }

    /// W-204: before the list's size was known every entry went on one
    /// line: 1.75 s and 791 MB for 65,536 of them.
    #[test]
    fn a_long_folder_opened_in_icons_or_compact_builds_only_what_shows() {
        use rustphin_view::layout::ViewMode;
        for mode in [ViewMode::Icons, ViewMode::Compact] {
            let (_dir, mut rt) = big_window(1500, (900.0, 600.0));
            rt.update(|s, _| s.pane_mut().set_mode(mode));
            let mut most = 0;
            let start = Instant::now();
            while !rt.state.pane().status().starts_with("1,500 items") || most == 0 {
                assert!(start.elapsed() < Duration::from_secs(20), "never listed");
                rt.update(|s, tx| {
                    poll(s, 0.0, tx);
                });
                rt.frame(1.0 / 60.0);
                let built = rt
                    .elements()
                    .iter()
                    .filter(|e| e.role == "listitem")
                    .count();
                most = most.max(built);
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(most < 400, "{mode:?} built {most} entries at once");
        }
    }

    fn shown(rt: &Runtime<Ui>) -> Vec<(String, [f32; 4])> {
        rt.elements()
            .into_iter()
            .filter(|e| {
                e.role == "listitem"
                    && !e.exiting
                    && crate::target::unescaped(&e.path).contains("pane/")
            })
            .filter_map(|e| Some((e.label?, e.rect)))
            .collect()
    }

    #[test]
    fn compact_fills_columns_downwards_and_builds_only_those_in_view() {
        let (_dir, mut rt) = big_window(400, (700.0, 400.0));
        until(&mut rt, |s| s.pane().status().starts_with("400 items"));
        let ctrl = Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        };
        key(&mut rt, Key::Command('2'), ctrl);
        for _ in 0..3 {
            rt.frame(1.0 / 60.0);
        }
        let cells = shown(&rt);
        let first = cells.iter().find(|(n, _)| n == "file0000.txt").unwrap().1;
        let second = cells.iter().find(|(n, _)| n == "file0001.txt").unwrap().1;
        assert!(
            (first[0] - second[0]).abs() < 0.5 && second[1] > first[1],
            "down the column"
        );
        assert!(
            cells.len() < 200,
            "only the columns in view are built: {}",
            cells.len()
        );
        assert!(!cells.iter().any(|(n, _)| n == "file0399.txt"));
    }

    #[test]
    fn scrolling_compact_sideways_builds_the_columns_reached() {
        let (_dir, mut rt) = big_window(400, (700.0, 400.0));
        until(&mut rt, |s| s.pane().status().starts_with("400 items"));
        let ctrl = Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        };
        key(&mut rt, Key::Command('2'), ctrl);
        rt.frame(1.0 / 60.0);
        key(&mut rt, Key::End, Mods::default());
        for _ in 0..10 {
            rt.update(|s, tx| {
                poll(s, 0.0, tx);
            });
            rt.frame(1.0 / 60.0);
        }
        assert_eq!(names_selected(&rt), ["file0399.txt"]);
        assert!(
            shown(&rt).iter().any(|(n, _)| n == "file0399.txt"),
            "the last column is built"
        );
    }

    fn rect_of(rt: &Runtime<Ui>, name: &str) -> [f32; 4] {
        rt.elements()
            .into_iter()
            .find(|e| {
                e.role == "listitem"
                    && !e.exiting
                    && crate::target::unescaped(&e.path).contains("pane/")
                    && e.label.as_deref() == Some(name)
            })
            .map(|e| e.rect)
            .unwrap()
    }

    #[test]
    fn a_press_on_empty_space_clears_the_selection_and_focus() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        key(&mut rt, Key::Down, Mods::default());
        assert_eq!(names_selected(&rt), ["Documents"]);
        rt.pointer_down(450.0, 500.0);
        rt.pointer_up(450.0, 500.0);
        rt.frame(1.0 / 60.0);
        assert!(names_selected(&rt).is_empty());
        key(&mut rt, Key::Down, Mods::default());
        assert_eq!(
            names_selected(&rt),
            ["Documents"],
            "arrows start again from the first entry"
        );
    }

    #[test]
    fn a_band_dragged_from_empty_space_selects_the_rows_it_crosses() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let pictures = rect_of(&rt, "Pictures");
        rt.pointer_down(450.0, 500.0);
        for y in [450.0, 300.0, 200.0, pictures[1] + 2.0] {
            rt.pointer_move(450.0, y);
            rt.frame(1.0 / 60.0);
        }
        assert!(
            rt.find(&rt.state.pane().part("band")).is_some(),
            "the band is drawn"
        );
        rt.pointer_up(450.0, pictures[1] + 2.0);
        rt.frame(1.0 / 60.0);
        assert_eq!(names_selected(&rt), ["Pictures", "notes.txt"]);
        assert!(rt.find(&rt.state.pane().part("band")).is_none());
    }

    #[test]
    fn with_a_view_per_folder_each_folder_comes_back_as_it_was_left() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("Documents")).unwrap();
        fs::write(dir.path().join("notes.txt"), "x").unwrap();
        let mut store = Store::new(Loaded::default());
        store.update(|settings| settings.set_per_folder(true));
        let ui = Ui::with_store(dir.path().to_owned(), store);
        let mut rt = Runtime::new(
            ui,
            view,
            (900.0, 600.0),
            Env {
                system_dark: true,
                scale: 1.0,
            },
        );
        rt.update(|s, _| setup(s, std::sync::Arc::new(|| {})));
        until(&mut rt, |s| s.pane().status().starts_with("2 items"));
        let ctrl = Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        };
        key(&mut rt, Key::Command('1'), ctrl);
        key(&mut rt, Key::Home, Mods::default());
        key(&mut rt, Key::Enter, Mods::default());
        until(&mut rt, |s| s.title == "Documents");
        assert!(
            rt.find(&rt.state.pane().part("sort-Name")).is_some(),
            "Documents has the default view"
        );
        key(
            &mut rt,
            Key::Up,
            Mods {
                alt: true,
                ..Mods::default()
            },
        );
        until(&mut rt, |s| s.title != "Documents");
        rt.frame(1.0 / 60.0);
        assert!(
            rt.find(&rt.state.pane().part("sort-Name")).is_none(),
            "the first folder is in icons again"
        );
    }

    fn crumb(rt: &Runtime<Ui>, label: &str) -> Option<rune::ElementInfo> {
        rt.elements()
            .into_iter()
            .find(|e| e.role == "link" && e.label.as_deref() == Some(label))
    }

    #[test]
    fn the_crumbs_name_the_folders_above_and_a_click_opens_one() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        key(&mut rt, Key::Down, Mods::default());
        key(&mut rt, Key::Enter, Mods::default());
        until(&mut rt, |s| s.title == "Documents");
        rt.frame(1.0 / 60.0);
        let parent = dir
            .path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let [x, y, w, h] = crumb(&rt, &parent).unwrap().rect;
        assert!(crumb(&rt, "Documents").is_some());
        rt.pointer_down(x + w / 2.0, y + h / 2.0);
        rt.pointer_up(x + w / 2.0, y + h / 2.0);
        until(&mut rt, |s| {
            s.pane().location() == Some(dir.path().to_owned())
        });
    }

    #[test]
    fn ctrl_l_takes_a_typed_folder_and_escape_brings_the_crumbs_back() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let ctrl = Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        };
        key(&mut rt, Key::Command('l'), ctrl);
        rt.frame(1.0 / 60.0);
        let edit = rt.state.location.editing.as_ref().unwrap();
        assert_eq!(edit.selected(), edit.text, "the whole location is selected");
        rt.update(|s, _| {
            let edit = s.location.editing.as_mut().unwrap();
            edit.replace_text("Pictures");
        });
        rt.frame(1.0 / 60.0);
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        until(&mut rt, |s| {
            s.pane().location() == Some(dir.path().join("Pictures"))
        });
        assert!(rt.state.location.editing.is_none());

        key(&mut rt, Key::Command('l'), ctrl);
        rt.update(|s, _| {
            s.location
                .editing
                .as_mut()
                .unwrap()
                .replace_text("1sftp://host/srv")
        });
        rt.frame(1.0 / 60.0);
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert!(
            rt.state.location.editing.is_some(),
            "the field stays to be corrected"
        );
        assert!(
            matches!(&rt.state.notice(), Some((words, true)) if words.contains("not an address"))
        );
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.location.editing.is_none());

        // Ctrl+L twice goes back to the crumbs, as in Dolphin.
        key(&mut rt, Key::Command('l'), ctrl);
        key(&mut rt, Key::Command('l'), ctrl);
        assert!(rt.state.location.editing.is_none());
    }

    /// W-207: the path being edited outlived the keyboard leaving it, in
    /// every tab, and the window's keys stayed a field's.
    #[test]
    fn the_path_bar_shows_crumbs_again_once_left() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let polled = |rt: &mut Runtime<Ui>| {
            rt.update(|s, tx| {
                poll(s, 0.0, tx);
            });
            rt.frame(1.0 / 60.0);
            rt.settle_all();
            rt.frame(1.0 / 60.0);
        };
        let edit = |rt: &mut Runtime<Ui>| {
            let [x, y, w, h] = rt.presented("toolbar/location").unwrap().0;
            let at = (x + w - 12.0, y + h / 2.0);
            rt.pointer_down(at.0, at.1);
            rt.pointer_up(at.0, at.1);
            polled(rt);
            assert!(rt.state.location.editing.is_some(), "the press edits");
            until_typing(rt, crate::toolbar::FIELD);
        };

        // The window behind another keeps what is being typed.
        edit(&mut rt);
        rt.window_focus(false);
        polled(&mut rt);
        assert!(rt.state.location.editing.is_some(), "kept for a paste");
        rt.window_focus(true);
        polled(&mut rt);

        // A click on the bar's edge is still in it.
        let [x, y, _, h] = rt.presented("toolbar/location").unwrap().0;
        rt.pointer_down(x + 3.0, y + h / 2.0);
        rt.pointer_up(x + 3.0, y + h / 2.0);
        polled(&mut rt);
        assert!(rt.state.location.editing.is_some(), "its own edge");

        // A click anywhere else.
        rt.pointer_down(700.0, 450.0);
        rt.pointer_up(700.0, 450.0);
        polled(&mut rt);
        assert!(rt.state.location.editing.is_none(), "left by a click");
        assert!(rt.find("toolbar/crumb-0").is_some(), "the crumbs show");

        // Another tab, by the keyboard.
        rt.update(|s, _| s.open_tab(dir.path().join("Pictures"), Vec::new()));
        until(&mut rt, |s| s.title == "Pictures");
        polled(&mut rt);
        edit(&mut rt);
        rt.update(|s, _| s.tabs.activate(0));
        polled(&mut rt);
        assert!(rt.state.location.editing.is_none(), "not the next tab's");
        assert!(
            !rt.elements().iter().any(|e| e.focused),
            "the list has the keyboard"
        );
    }

    fn tool(rt: &mut Runtime<Ui>, id: &str) {
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let key = format!("toolbar/{id}");
        let [x, y, w, h] = rt
            .elements()
            .into_iter()
            .find(|e| e.role == "button" && crate::target::unescaped(&e.path).ends_with(&key))
            .unwrap_or_else(|| panic!("no {key} button"))
            .rect;
        rt.pointer_down(x + w / 2.0, y + h / 2.0);
        rt.pointer_up(x + w / 2.0, y + h / 2.0);
        rt.frame(1.0 / 60.0);
    }

    #[test]
    fn the_up_and_back_buttons_move_through_the_folders() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        key(&mut rt, Key::Down, Mods::default());
        key(&mut rt, Key::Enter, Mods::default());
        until(&mut rt, |s| s.title == "Documents");
        tool(&mut rt, "up");
        until(&mut rt, |s| {
            s.pane().location() == Some(dir.path().to_owned())
        });
        tool(&mut rt, "back");
        until(&mut rt, |s| {
            s.pane().location() == Some(dir.path().join("Documents"))
        });
    }

    fn ctrl() -> Mods {
        Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        }
    }

    /// The tabs' labels in the strip, and which is selected.
    fn tab_labels(rt: &Runtime<Ui>) -> Vec<(String, bool)> {
        let active = rt.state.tabs.workspace().active_index();
        rt.elements()
            .into_iter()
            .filter(|e| e.role == "tab" && !e.exiting)
            .enumerate()
            .map(|(row, e)| (e.label.clone().unwrap_or_default(), row == active))
            .collect()
    }

    /// Where `key` is once the strip's motion has settled.
    fn centre(rt: &mut Runtime<Ui>, key: &str) -> (f32, f32) {
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        rt.find(key).unwrap_or_else(|| panic!("no {key}"))
    }

    #[test]
    fn a_new_tab_opens_where_the_pane_is_and_keeps_its_own_history() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        key(&mut rt, Key::Command('t'), ctrl());
        until(&mut rt, |s| {
            s.tabs.workspace().len() == 2 && s.pane().location().is_some()
        });
        let first = rt.state.tabs.workspace().tab(0).unwrap().key();
        assert_ne!(rt.state.tabs.active_at().tab, first, "the new tab shows");
        // Going into Documents in the new tab leaves the first tab where it was.
        key(&mut rt, Key::Down, Mods::default());
        key(&mut rt, Key::Enter, Mods::default());
        until(&mut rt, |s| s.title == "Documents");
        let folder = dir
            .path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert_eq!(
            tab_labels(&rt),
            vec![(folder.clone(), false), ("Documents".to_owned(), true)]
        );
        // Alt+1 goes back to the first tab, on its own folder.
        let alt = Mods {
            alt: true,
            ..Mods::default()
        };
        key(&mut rt, Key::Text("1".into()), alt);
        until(&mut rt, |s| s.title == folder);
        assert_eq!(rt.state.pane().location(), Some(dir.path().to_owned()));
        // Ctrl+Tab goes on to the next.
        key(&mut rt, Key::Tab, ctrl());
        until(&mut rt, |s| s.title == "Documents");
    }

    #[test]
    fn a_closed_tab_comes_back_with_ctrl_shift_t_and_the_last_one_stays() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        key(&mut rt, Key::Command('t'), ctrl());
        until(&mut rt, |s| {
            s.tabs.workspace().len() == 2 && s.pane().location().is_some()
        });
        key(&mut rt, Key::Down, Mods::default());
        key(&mut rt, Key::Enter, Mods::default());
        until(&mut rt, |s| s.title == "Documents");
        key(&mut rt, Key::Command('w'), ctrl());
        assert_eq!(rt.state.tabs.workspace().len(), 1);
        until(&mut rt, |s| {
            s.pane().location() == Some(dir.path().to_owned())
        });
        let shift = Mods {
            shift: true,
            ..ctrl()
        };
        key(&mut rt, Key::Command('t'), shift);
        until(&mut rt, |s| {
            s.pane().location() == Some(dir.path().join("Documents"))
        });
        assert_eq!(rt.state.tabs.workspace().len(), 2);
        // Closing every tab leaves the last for the window to close.
        key(&mut rt, Key::Command('w'), ctrl());
        key(&mut rt, Key::Command('w'), ctrl());
        assert_eq!(rt.state.tabs.workspace().len(), 1);
    }

    #[test]
    fn a_tab_is_chosen_by_a_click_and_closed_by_its_button_or_a_middle_click() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        key(&mut rt, Key::Command('t'), ctrl());
        key(&mut rt, Key::Command('t'), ctrl());
        until(&mut rt, |s| s.tabs.workspace().len() == 3);
        rt.frame(1.0 / 60.0);
        let keys: Vec<u32> = rt.state.tabs.workspace().tabs().map(|t| t.key()).collect();
        let (x, y) = centre(&mut rt, &format!("tabs/{}", keys[0]));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.tabs.workspace().active_index(), 0);
        // Ctrl+Tab and Ctrl+Shift+Tab go right and left.
        key(&mut rt, Key::Tab, ctrl());
        assert_eq!(rt.state.tabs.workspace().active_index(), 1);
        key(
            &mut rt,
            Key::Tab,
            Mods {
                shift: true,
                ..ctrl()
            },
        );
        assert_eq!(rt.state.tabs.workspace().active_index(), 0);
        // The active tab's close button.
        let (x, y) = centre(&mut rt, &format!("tabs/{}/close", keys[0]));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
        let left: Vec<u32> = rt.state.tabs.workspace().tabs().map(|t| t.key()).collect();
        assert_eq!(left, keys[1..].to_vec());
        let (x, y) = centre(&mut rt, &format!("tabs/{}", keys[2]));
        rt.pointer_move(x, y);
        rt.button_down(x, y, rune::PointerButton::Middle);
        rt.button_up(x, y, rune::PointerButton::Middle);
        rt.frame(1.0 / 60.0);
        let left: Vec<u32> = rt.state.tabs.workspace().tabs().map(|t| t.key()).collect();
        assert_eq!(left, vec![keys[1]]);
    }

    #[test]
    fn f3_splits_the_view_each_side_browses_alone_and_f3_joins_keeping_the_active_side() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        key(&mut rt, Key::Function(3), Mods::default());
        until(&mut rt, |s| s.pane().location().is_some());
        let tab = rt.state.tabs.active_at().tab;
        assert_eq!(
            rt.state.tabs.active_at().side,
            1,
            "the new view has the keyboard"
        );
        // The right view goes into Pictures; the left stays.
        key(&mut rt, Key::Text("p".into()), Mods::default());
        key(&mut rt, Key::Enter, Mods::default());
        let left = tabs::At { tab, side: 0 };
        let right = tabs::At { tab, side: 1 };
        until(&mut rt, |s| {
            s.tabs.at(right).location() == Some(dir.path().join("Pictures"))
        });
        assert_eq!(
            rt.state.tabs.at(left).location(),
            Some(dir.path().to_owned())
        );
        // Each view says where it is; a press on the left one's gives it the keyboard.
        rt.frame(1.0 / 60.0);
        let header = rt.state.tabs.at(left).part("header");
        let (x, y) = centre(&mut rt, &header);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.tabs.active_at(), left);
        // F3 again keeps the left view, where it is.
        key(&mut rt, Key::Function(3), Mods::default());
        assert!(!rt.state.tabs.workspace().active().is_split());
        assert_eq!(rt.state.pane().location(), Some(dir.path().to_owned()));
        // Split again, go into Documents on the right, join: the right stays.
        key(&mut rt, Key::Function(3), Mods::default());
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        key(&mut rt, Key::Text("d".into()), Mods::default());
        key(&mut rt, Key::Enter, Mods::default());
        until(&mut rt, |s| {
            s.pane().location() == Some(dir.path().join("Documents"))
        });
        key(&mut rt, Key::Function(3), Mods::default());
        assert!(!rt.state.tabs.workspace().active().is_split());
        assert_eq!(
            rt.state.pane().location(),
            Some(dir.path().join("Documents"))
        );
    }

    #[test]
    fn dragging_a_tab_sideways_moves_it() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        key(&mut rt, Key::Command('t'), ctrl());
        key(&mut rt, Key::Command('t'), ctrl());
        until(&mut rt, |s| s.tabs.workspace().len() == 3);
        rt.frame(1.0 / 60.0);
        let keys: Vec<u32> = rt.state.tabs.workspace().tabs().map(|t| t.key()).collect();
        let (x, y) = centre(&mut rt, &format!("tabs/{}", keys[0]));
        rt.pointer_down(x, y);
        // Two tabs' widths right, then back by one: one place right.
        let path = (1..=20)
            .chain((10..=19).rev())
            .map(|step| step as f32 * 16.0);
        for dx in path {
            rt.pointer_move(x + dx, y);
            rt.frame(1.0 / 60.0);
        }
        rt.pointer_up(x + 160.0, y);
        rt.frame(1.0 / 60.0);
        let order: Vec<u32> = rt.state.tabs.workspace().tabs().map(|t| t.key()).collect();
        assert_eq!(order, vec![keys[1], keys[0], keys[2]]);
    }

    /// Runs frames until a text field keyed `…key` has the keyboard.
    fn until_typing(rt: &mut Runtime<Ui>, key: &str) {
        let start = Instant::now();
        while !rt
            .elements()
            .iter()
            .any(|e| e.focused && e.key.as_deref().is_some_and(|k| k.ends_with(key)))
        {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "{key} never took the keyboard"
            );
            rt.frame(1.0 / 60.0);
        }
    }

    fn type_text(rt: &mut Runtime<Ui>, words: &str) {
        for c in words.chars() {
            rt.key(KeyEvent {
                key: Key::Text(c.to_string()),
                mods: Mods::default(),
            });
            rt.frame(1.0 / 60.0);
        }
    }

    fn open_palette(rt: &mut Runtime<Ui>) {
        let shift = Mods {
            shift: true,
            ..ctrl()
        };
        key(rt, Key::Command('p'), shift);
        rt.frame(1.0 / 60.0);
        until(rt, |s| {
            s.palette.as_ref().is_some_and(|p| !p.results().is_empty())
        });
    }

    /// The labels of the results listed, best first.
    fn results(rt: &Runtime<Ui>) -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter(|e| e.role == "option" && !e.exiting)
            .filter_map(|e| e.label)
            .collect()
    }

    #[test]
    fn the_palette_finds_a_command_by_a_few_letters_and_enter_runs_it() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        open_palette(&mut rt);
        assert!(results(&rt).len() >= 7, "every command is offered");
        // Page Down, which the field passes on, does not page the list under it.
        key(&mut rt, Key::PageDown, Mods::default());
        assert!(names_selected(&rt).is_empty());
        type_text(&mut rt, "split");
        until(&mut rt, |s| {
            s.palette
                .as_ref()
                .is_some_and(|p| p.chosen_label() == Some("Workspace: Toggle split view"))
        });
        assert_eq!(
            results(&rt).first().map(String::as_str),
            Some("Workspace: Toggle split view")
        );
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert!(
            rt.state.palette.is_none(),
            "running a result closes the palette"
        );
        assert!(rt.state.tabs.workspace().active().is_split());
    }

    #[test]
    fn the_palette_offers_the_tabs_moves_with_the_arrows_and_escape_closes_it() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        // A second tab goes into Documents; the first stays where it was.
        key(&mut rt, Key::Command('t'), ctrl());
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        key(&mut rt, Key::Down, Mods::default());
        key(&mut rt, Key::Enter, Mods::default());
        until(&mut rt, |s| s.title == "Documents");
        key(
            &mut rt,
            Key::Text("1".into()),
            Mods {
                alt: true,
                ..Mods::default()
            },
        );
        until(&mut rt, |s| s.title != "Documents");
        // The first tab shows; the palette takes us to the second.
        open_palette(&mut rt);
        type_text(&mut rt, "tab documents");
        until(&mut rt, |s| {
            s.palette
                .as_ref()
                .is_some_and(|p| p.chosen_label() == Some("Tab: Documents"))
        });
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.palette.is_none(), "Escape closes it");
        assert_eq!(rt.state.tabs.workspace().active_index(), 0);
        // Down moves the highlight; a press on a result runs it.
        open_palette(&mut rt);
        let first = rt
            .state
            .palette
            .as_ref()
            .unwrap()
            .chosen_label()
            .map(str::to_owned);
        rt.key(KeyEvent {
            key: Key::Down,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        let second = rt
            .state
            .palette
            .as_ref()
            .unwrap()
            .chosen_label()
            .map(str::to_owned);
        assert_eq!(first.as_ref(), results(&rt).first());
        assert_eq!(
            second.as_ref(),
            results(&rt).get(1),
            "Down goes to the next result"
        );
        type_text(&mut rt, "tab documents");
        until(&mut rt, |s| {
            s.palette
                .as_ref()
                .is_some_and(|p| p.chosen_label() == Some("Tab: Documents"))
        });
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let row = rt
            .elements()
            .into_iter()
            .find(|e| e.role == "option" && e.label.as_deref() == Some("Tab: Documents"))
            .unwrap()
            .rect;
        rt.pointer_down(row[0] + 20.0, row[1] + row[3] / 2.0);
        rt.pointer_up(row[0] + 20.0, row[1] + row[3] / 2.0);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.palette.is_none());
        assert_eq!(rt.state.tabs.workspace().active_index(), 1);
    }

    #[test]
    fn choosing_a_palette_result_moves_none_of_its_words() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        open_palette(&mut rt);
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        // Where the second result's name starts, before and after Down.
        let name_x = |rt: &Runtime<Ui>| {
            let second = results(rt)[1].clone();
            let (_, name) = rustphin_view::palette::split_label(&second);
            let row = rt
                .elements()
                .into_iter()
                .find(|e| e.role == "option" && e.label.as_deref() == Some(second.as_str()))
                .unwrap();
            rt.elements()
                .into_iter()
                .find(|e| e.path.starts_with(&row.path) && e.text.as_deref() == Some(name))
                .unwrap()
                .rect[0]
        };
        let before = name_x(&rt);
        rt.key(KeyEvent {
            key: Key::Down,
            mods: Mods::default(),
        });
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        assert_eq!(name_x(&rt), before);
    }

    #[test]
    fn the_palette_runs_the_command_chosen() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        open_palette(&mut rt);
        type_text(&mut rt, "workspace settings");
        until(&mut rt, |s| {
            s.palette
                .as_ref()
                .is_some_and(|p| p.chosen_label() == Some("Workspace: Settings\u{2026}"))
        });
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.launched, vec![crate::launch::Launch::Settings]);
    }

    /// W-199: DESIGN.md gives a selected entry's data the selection's text
    /// colour; muted, it was 4.3:1 under the pointer.
    #[test]
    fn a_selected_row_s_data_takes_the_selection_s_text_colour() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        until(&mut rt, |_| crate::types::get().is_some());
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        select_named(&mut rt, "Documents");
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let ink = rt.state.theme.on_selection;
        let drawn = rt.elements();
        let row = drawn
            .iter()
            .find(|e| {
                e.role == "listitem"
                    && e.item_selected
                    && crate::target::unescaped(&e.path).contains("/rows/")
            })
            .unwrap();
        let words: Vec<_> = drawn
            .iter()
            .filter(|e| {
                crate::target::unescaped(&e.path)
                    .starts_with(&format!("{}/", crate::target::unescaped(&row.path)))
            })
            .filter(|e| e.text.as_deref().is_some_and(|words| !words.is_empty()))
            .collect();
        assert!(words.len() >= 3, "the name and its data");
        for word in words {
            assert_eq!(word.text_color, Some(ink), "{:?}", word.text);
        }
    }

    #[test]
    fn clearing_the_recent_folders_keeps_the_palette_open_to_say_so() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        open_palette(&mut rt);
        type_text(&mut rt, "clear recent");
        until(&mut rt, |s| {
            s.palette
                .as_ref()
                .is_some_and(|p| p.chosen_label() == Some("History: Clear recent folders"))
        });
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.palette.is_some());
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.label.as_deref() == Some("Recent folders cleared.")
                    || e.text.as_deref() == Some("Recent folders cleared."))
        );
    }

    #[test]
    fn the_split_and_palette_buttons_do_what_their_keys_do() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        tool(&mut rt, "split");
        rt.frame(1.0 / 60.0);
        assert!(rt.state.tabs.workspace().active().is_split());
        tool(&mut rt, "palette");
        rt.frame(1.0 / 60.0);
        assert!(rt.state.palette.is_some());
    }

    #[test]
    fn the_filter_bar_shows_only_matching_names_and_escape_brings_all_back() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        key(&mut rt, Key::Command('i'), ctrl());
        rt.frame(1.0 / 60.0);
        assert!(rt.state.pane().filter_open());
        until_typing(&mut rt, "/filter");
        type_text(&mut rt, "doc");
        until(&mut rt, |_| true);
        until(&mut rt, |s| s.pane().status().starts_with("1 of 3 items"));
        rt.frame(1.0 / 60.0);
        assert_eq!(row_names(&rt), vec!["Documents"]);
        // A key the field passes on to the window is not the list's.
        key(&mut rt, Key::Down, Mods::default());
        assert!(names_selected(&rt).is_empty());
        // Escape in the field closes the bar; every entry shows again.
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert!(!rt.state.pane().filter_open());
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
    }

    #[test]
    fn escape_in_the_list_closes_the_filter_first_and_a_new_folder_ends_it() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        key(&mut rt, Key::Text("/".into()), Mods::default());
        until_typing(&mut rt, "/filter");
        type_text(&mut rt, "o");
        until(&mut rt, |s| s.pane().status().starts_with("2 of 3 items"));
        // Enter hands the keyboard back to the list, where the arrows work.
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        key(&mut rt, Key::Down, Mods::default());
        assert_eq!(names_selected(&rt), vec!["Documents"]);
        key(&mut rt, Key::Escape, Mods::default());
        assert!(!rt.state.pane().filter_open(), "the filter goes first");
        assert_eq!(names_selected(&rt), vec!["Documents"]);
        key(&mut rt, Key::Escape, Mods::default());
        assert!(names_selected(&rt).is_empty(), "then the selection");
        // A filter does not follow the pane into another folder.
        key(&mut rt, Key::Command('i'), ctrl());
        until_typing(&mut rt, "/filter");
        type_text(&mut rt, "o");
        until(&mut rt, |s| s.pane().status().starts_with("2 of 3 items"));
        rt.update(|s, _| s.pane_mut().open(dir.path().join("Documents")));
        until(&mut rt, |s| s.title == "Documents");
        assert!(!rt.state.pane().filter_open());
    }

    /// Where the row of `name` is in the active pane, once still.
    fn entry_at(rt: &mut Runtime<Ui>, name: &str) -> (f32, f32) {
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let [x, y, _, h] = rt
            .elements()
            .into_iter()
            .find(|e| e.role == "listitem" && !e.exiting && e.label.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("no row {name}"))
            .rect;
        (x + 40.0, y + h / 2.0)
    }

    fn right_click(rt: &mut Runtime<Ui>, (x, y): (f32, f32)) {
        rt.pointer_move(x, y);
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        rt.frame(1.0 / 60.0);
    }

    fn menu_labels(rt: &Runtime<Ui>) -> Vec<String> {
        rt.state
            .menu
            .as_ref()
            .map(|menu| menu.labels().into_iter().map(str::to_owned).collect())
            .unwrap_or_default()
    }

    #[test]
    fn a_right_click_on_an_entry_selects_it_and_offers_what_can_be_done_with_it() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let at = entry_at(&mut rt, "notes.txt");
        right_click(&mut rt, at);
        assert_eq!(names_selected(&rt), vec!["notes.txt"]);
        let labels = menu_labels(&rt);
        assert_eq!(labels.first().map(String::as_str), Some("Open"));
        for wanted in ["Copy", "Rename", "Move to trash", "Properties"] {
            assert!(labels.iter().any(|l| l == wanted), "{wanted} in {labels:?}");
        }
        // Escape closes it, running nothing.
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.menu.is_none());
    }

    #[test]
    fn a_right_click_inside_the_selection_keeps_it_and_beside_the_entries_offers_the_folder_s_menu()
    {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        key(&mut rt, Key::Command('a'), ctrl());
        let at = entry_at(&mut rt, "Pictures");
        right_click(&mut rt, at);
        assert_eq!(names_selected(&rt).len(), 3, "the selection stays");
        assert!(menu_labels(&rt).iter().any(|l| l == "Copy"));
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        // Below the rows: the folder's menu, with New folder.
        right_click(&mut rt, (500.0, 500.0));
        assert!(
            menu_labels(&rt).iter().any(|l| l == "New folder"),
            "{:?}",
            menu_labels(&rt)
        );
        assert!(!menu_labels(&rt).iter().any(|l| l == "Rename"));
    }

    #[test]
    fn enter_runs_the_highlighted_row_and_rows_this_build_lacks_say_so() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let at = entry_at(&mut rt, "Documents");
        right_click(&mut rt, at);
        // "Open" is highlighted first: Enter goes into the folder.
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.menu.is_none());
        until(&mut rt, |s| {
            s.pane().location() == Some(dir.path().join("Documents"))
        });
        // The folder's menu starts on New folder: Enter makes one and opens
        // its name field.
        right_click(&mut rt, (500.0, 500.0));
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.menu.is_none());
        until(&mut rt, |s| s.pane().rename.is_some());
        assert_eq!(
            fs::read_dir(dir.path().join("Documents")).unwrap().count(),
            1
        );
    }

    #[test]
    fn the_arrows_move_through_the_menu_and_a_press_runs_a_row() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let at = entry_at(&mut rt, "Documents");
        right_click(&mut rt, at);
        let highlighted = |rt: &Runtime<Ui>| {
            rt.state
                .menu
                .as_ref()
                .and_then(|m| m.highlighted())
                .map(str::to_owned)
        };
        assert_eq!(highlighted(&rt).as_deref(), Some("Open"));
        for (pressed, then) in [
            (Key::Down, "Add to Places"),
            (Key::Down, "Cut"),
            (Key::Down, "Copy"),
            (Key::Up, "Cut"),
        ] {
            rt.key(KeyEvent {
                key: pressed,
                mods: Mods::default(),
            });
            rt.frame(1.0 / 60.0);
            assert_eq!(highlighted(&rt).as_deref(), Some(then));
        }
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let [x, y, _, h] = rt
            .elements()
            .into_iter()
            .find(|e| {
                e.role == "menuitem"
                    && e.label
                        .as_deref()
                        .is_some_and(|l| l.starts_with("Properties"))
            })
            .unwrap()
            .rect;
        rt.pointer_down(x + 30.0, y + h / 2.0);
        rt.pointer_up(x + 30.0, y + h / 2.0);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.menu.is_none());
        assert_eq!(
            rt.state.launched,
            vec![crate::launch::Launch::Properties(
                dir.path().join("Documents")
            )]
        );
    }

    /// The heading said in place of the active pane's list, if any.
    fn state_heading(rt: &Runtime<Ui>) -> Option<String> {
        rt.elements()
            .into_iter()
            .find(|e| {
                e.role == "heading"
                    && !e.exiting
                    && crate::target::unescaped(&e.path).contains("/state")
            })
            .and_then(|e| e.text.or(e.label))
    }

    fn press_button(rt: &mut Runtime<Ui>, label: &str) {
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let [x, y, w, h] = rt
            .elements()
            .into_iter()
            .find(|e| e.role == "button" && !e.exiting && e.label.as_deref() == Some(label))
            .unwrap_or_else(|| panic!("no {label} button"))
            .rect;
        rt.pointer_down(x + w / 2.0, y + h / 2.0);
        rt.pointer_up(x + w / 2.0, y + h / 2.0);
        rt.frame(1.0 / 60.0);
    }

    #[test]
    fn a_folder_that_cannot_be_opened_is_said_in_place_with_a_way_back() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        rt.update(|s, _| s.pane_mut().open(dir.path().join("Gone")));
        until(&mut rt, |s| s.title == "Gone");
        rt.frame(1.0 / 60.0);
        assert_eq!(
            state_heading(&rt).as_deref(),
            Some("This folder does not exist")
        );
        assert_eq!(rt.state.pane().status(), "Does not exist");
        press_button(&mut rt, "Go back");
        until(&mut rt, |s| {
            s.pane().location() == Some(dir.path().to_owned())
        });
        rt.frame(1.0 / 60.0);
        assert_eq!(state_heading(&rt), None);
    }

    #[test]
    fn a_folder_that_goes_away_shows_its_parent_under_a_banner() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        rt.update(|s, _| s.pane_mut().open(dir.path().join("Documents")));
        until(&mut rt, |s| s.title == "Documents");
        fs::remove_dir(dir.path().join("Documents")).unwrap();
        until(&mut rt, |s| {
            s.pane().location() == Some(dir.path().to_owned())
        });
        rt.frame(1.0 / 60.0);
        let banner = rt
            .elements()
            .into_iter()
            .find(|e| e.role == "alert" && !e.exiting)
            .map(|e| format!("{:?}", e));
        assert!(banner.is_some(), "the banner shows");
        assert!(
            rt.state
                .pane()
                .failure_banner()
                .unwrap()
                .contains("no longer exists")
        );
    }

    #[test]
    fn the_selection_stays_when_the_folder_is_read_again() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        key(&mut rt, Key::End, Mods::default());
        assert_eq!(names_selected(&rt), vec!["notes.txt"]);
        fs::write(dir.path().join("new.txt"), "x").unwrap();
        until(&mut rt, |s| s.pane().status().contains("4 items"));
        assert_eq!(
            names_selected(&rt),
            vec!["notes.txt"],
            "carried over by name"
        );
    }

    #[test]
    fn an_empty_folder_and_a_filter_matching_nothing_say_so_in_place() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        rt.update(|s, _| s.pane_mut().open(dir.path().join("Pictures")));
        until(&mut rt, |s| {
            s.title == "Pictures" && s.pane().loaded_rows().is_some()
        });
        rt.frame(1.0 / 60.0);
        assert_eq!(state_heading(&rt).as_deref(), Some("This folder is empty"));
        rt.update(|s, _| {
            s.pane_mut().up();
        });
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        key(&mut rt, Key::Command('i'), ctrl());
        until_typing(&mut rt, "/filter");
        type_text(&mut rt, "zzz");
        until(&mut rt, |s| s.pane().loaded_rows() == Some(0));
        rt.frame(1.0 / 60.0);
        assert_eq!(
            state_heading(&rt).as_deref(),
            Some("Nothing matches \u{201c}zzz\u{201d}")
        );
        press_button(&mut rt, "Clear filter");
        assert!(!rt.state.pane().filter_open());
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
    }

    #[test]
    fn a_folder_of_hidden_items_offers_to_show_them() {
        let (dir, mut rt) = window();
        fs::write(dir.path().join("Pictures/.thumb"), "x").unwrap();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        rt.update(|s, _| s.pane_mut().open(dir.path().join("Pictures")));
        until(&mut rt, |s| {
            s.title == "Pictures" && s.pane().loaded_rows().is_some()
        });
        rt.frame(1.0 / 60.0);
        assert_eq!(
            state_heading(&rt).as_deref(),
            Some("This folder has only hidden items")
        );
        press_button(&mut rt, "Show hidden");
        until(&mut rt, |s| s.pane().loaded_rows() == Some(1));
    }

    #[test]
    fn the_filter_and_terminal_buttons_and_a_command_button_do_their_work() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        tool(&mut rt, "filter");
        rt.frame(1.0 / 60.0);
        assert!(rt.state.pane().filter_open());
        tool(&mut rt, "filter");
        rt.frame(1.0 / 60.0);
        assert!(!rt.state.pane().filter_open());
        tool(&mut rt, "terminal");
        assert_eq!(
            rt.state.launched,
            vec![crate::launch::Launch::Terminal(dir.path().to_owned())],
            "a test window notes the terminal, never starts it"
        );
        // A button for any command of the table: Home here.
        rt.update(|_, _| {
            crate::prefs::with(|store| {
                store.update(|settings| {
                    let toolbar = rustphin_view::toolbar_items::Toolbar::from_ids(
                        &["location".to_owned(), "command:go-up".to_owned()],
                        &[],
                    );
                    settings.set_toolbar(&toolbar);
                });
            });
        });
        rt.update(|s, _| s.pane_mut().open(dir.path().join("Documents")));
        until(&mut rt, |s| s.title == "Documents");
        tool(&mut rt, "command:go-up");
        until(&mut rt, |s| {
            s.pane().location() == Some(dir.path().to_owned())
        });
    }

    #[test]
    fn the_menu_key_opens_the_selection_s_menu_under_the_focused_entry() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        key(&mut rt, Key::Down, Mods::default());
        key(&mut rt, Key::ContextMenu, Mods::default());
        assert_eq!(menu_labels(&rt).first().map(String::as_str), Some("Open"));
        rt.update(|s, _| s.menu = None);
        key(
            &mut rt,
            Key::Function(10),
            Mods {
                shift: true,
                ..Mods::default()
            },
        );
        assert!(rt.state.menu.is_some());
    }

    #[test]
    fn a_typed_remote_address_is_mounted_through_kio_fuse() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        key(&mut rt, Key::Command('l'), ctrl());
        rt.update(|s, _| {
            s.location
                .editing
                .as_mut()
                .unwrap()
                .replace_text("sftp://host/srv")
        });
        rt.frame(1.0 / 60.0);
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        let asked = rustphin_platform::remote::RemoteAddress::parse("sftp://host/srv").unwrap();
        assert_eq!(
            rt.state.launched,
            vec![crate::launch::Launch::Remote {
                address: asked,
                new_tab: false
            }]
        );
    }

    /// The names in `folder`, sorted.
    fn names_in(folder: &std::path::Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(folder)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    fn select_named(rt: &mut Runtime<Ui>, name: &str) {
        rt.update(|s, _| {
            let id = s.pane().id_of(name).unwrap();
            s.pane_mut().press(id, Mods::default());
        });
        rt.frame(1.0 / 60.0);
    }

    fn press_key(rt: &mut Runtime<Ui>, key: Key) {
        rt.key(KeyEvent {
            key,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
    }

    #[test]
    fn delete_moves_to_the_trash_and_ctrl_z_brings_it_back() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        select_named(&mut rt, "notes.txt");
        key(&mut rt, Key::Delete, Mods::default());
        until(&mut rt, |_| !dir.path().join("notes.txt").exists());
        until(&mut rt, |s| {
            s.notice().is_some_and(|(words, _)| words.contains("trash"))
        });
        key(&mut rt, Key::Command('z'), ctrl());
        until(&mut rt, |_| dir.path().join("notes.txt").exists());
    }

    #[test]
    fn shift_delete_asks_first_and_escape_keeps_the_file() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        select_named(&mut rt, "notes.txt");
        key(
            &mut rt,
            Key::Delete,
            Mods {
                shift: true,
                ..Mods::default()
            },
        );
        rt.frame(1.0 / 60.0);
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.role == "dialog" && !e.exiting),
            "the question shows"
        );
        press_key(&mut rt, Key::Escape);
        assert!(dir.path().join("notes.txt").exists());
        key(
            &mut rt,
            Key::Delete,
            Mods {
                shift: true,
                ..Mods::default()
            },
        );
        rt.frame(1.0 / 60.0);
        press_key(&mut rt, Key::Enter);
        until(&mut rt, |_| !dir.path().join("notes.txt").exists());
    }

    /// W-203: RUNE drops a window whose key is open, and a second window's
    /// Settings then never opened.
    #[test]
    fn each_window_has_its_own_settings_and_properties_windows() {
        use std::os::unix::ffi::OsStrExt as _;
        let path = |bytes: &'static [u8]| std::path::Path::new(std::ffi::OsStr::from_bytes(bytes));
        let (one, other) = (path(b"/a/\xff"), path(b"/a/\xfe"));
        assert_ne!(
            crate::settings_window::key_for(1),
            crate::settings_window::key_for(2)
        );
        let key = crate::properties::key_for;
        assert_ne!(key(1, one), key(2, one), "two windows");
        assert_ne!(key(1, one), key(1, other), "two names that read the same");
    }

    /// Tab until the control named `label` has the keyboard.
    fn tab_to(rt: &mut Runtime<Ui>, label: &str) {
        for _ in 0..24 {
            let there = rt
                .elements()
                .iter()
                .any(|e| e.focused && e.focus_visible && e.label.as_deref() == Some(label));
            if there {
                return;
            }
            press_key(rt, Key::Tab);
            rt.settle_all();
        }
        panic!("Tab never reached {label}");
    }

    /// W-202: the keyboard went on to the toolbar's New button, so the next
    /// Space pressed it instead of previewing.
    #[test]
    fn leaving_the_location_field_gives_the_list_the_keyboard() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        for done in [Key::Enter, Key::Escape] {
            key(&mut rt, Key::Command('l'), ctrl());
            rt.frame(1.0 / 60.0);
            until_typing(&mut rt, crate::toolbar::FIELD);
            press_key(&mut rt, Key::End);
            press_key(&mut rt, done);
            rt.settle_all();
            rt.frame(1.0 / 60.0);
            let at: Vec<_> = rt.elements().into_iter().filter(|e| e.focused).collect();
            assert!(at.is_empty(), "focus left on {:?}", at[0].key);
        }
    }

    #[test]
    fn location_completion_inserts_the_highlighted_folder_then_opens_it() {
        let (dir, mut rt) = window();
        fs::create_dir(dir.path().join("Reports-1")).unwrap();
        fs::create_dir(dir.path().join("Reports-2")).unwrap();
        until(&mut rt, |s| s.pane().location().is_some());

        key(&mut rt, Key::Command('l'), ctrl());
        until_typing(&mut rt, crate::toolbar::FIELD);
        type_text(&mut rt, "Rep");
        until(&mut rt, |s| s.location.suggesting());
        let offered: Vec<_> = rt
            .elements()
            .into_iter()
            .filter(|e| !e.exiting && e.role == "option")
            .filter_map(|e| e.label)
            .collect();
        assert_eq!(offered, ["Reports-1", "Reports-2"]);

        press_key(&mut rt, Key::Down);
        press_key(&mut rt, Key::Down);
        press_key(&mut rt, Key::Tab);
        assert_eq!(
            rt.state.location.editing.as_ref().unwrap().text,
            "Reports-2/"
        );
        assert_eq!(rt.state.pane().location_path(), Some(dir.path()));
        press_key(&mut rt, Key::Enter);
        let destination = dir.path().join("Reports-2");
        until(&mut rt, |s| {
            s.pane().location_path() == Some(destination.as_path())
        });
    }

    #[test]
    fn location_completion_tab_preserves_filename_bytes() {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt as _};

        let (dir, mut rt) = window();
        let destination = dir.path().join(OsStr::from_bytes(b"raw-\xff"));
        fs::create_dir(&destination).unwrap();
        until(&mut rt, |s| s.pane().location().is_some());
        key(&mut rt, Key::Command('l'), ctrl());
        until_typing(&mut rt, crate::toolbar::FIELD);
        type_text(&mut rt, "raw-");
        until(&mut rt, |s| s.location.suggesting());

        press_key(&mut rt, Key::Tab);
        assert_eq!(
            rt.state.location.editing.as_ref().unwrap().text,
            format!("{}/", rustphin_platform::uri::file_uri(&destination))
        );
        press_key(&mut rt, Key::Enter);
        until(&mut rt, |s| {
            s.pane().location_path() == Some(destination.as_path())
        });
    }

    #[test]
    fn location_completion_escape_dismisses_before_leaving_the_field() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().location().is_some());
        key(&mut rt, Key::Command('l'), ctrl());
        until_typing(&mut rt, crate::toolbar::FIELD);
        type_text(&mut rt, "Pic");
        until(&mut rt, |s| s.location.suggesting());

        press_key(&mut rt, Key::Escape);
        assert!(!rt.state.location.suggesting());
        assert_eq!(rt.state.location.editing.as_ref().unwrap().text, "Pic");
        press_key(&mut rt, Key::Escape);
        assert!(rt.state.location.editing.is_none());
    }

    #[test]
    fn filename_search_reveals_a_nested_result_using_the_exact_name_bytes() {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt as _};

        let (dir, mut rt) = window();
        let parent = dir.path().join("Documents");
        let result = parent.join(OsStr::from_bytes(b"quarter-\xff.txt"));
        fs::write(&result, b"report").unwrap();
        until(&mut rt, |s| s.pane().loaded_rows() == Some(3));
        key(&mut rt, Key::Command('f'), ctrl());
        until_typing(&mut rt, crate::search::FIELD);
        type_text(&mut rt, "quarter");
        until(&mut rt, |s| s.search.matches() == 1);

        press_key(&mut rt, Key::Enter);

        until(&mut rt, |s| {
            s.pane().location_path() == Some(parent.as_path()) && s.pane().loaded_rows() == Some(1)
        });
        assert_eq!(rt.state.pane().selected_paths(), [result]);
    }

    /// W-281: the search looks inside files, says which line holds the text,
    /// and a filter chosen from its menu narrows it.
    #[test]
    fn a_search_inside_files_shows_the_line_and_a_filter_narrows_it() {
        let (dir, mut rt) = window();
        fs::write(dir.path().join("Documents/plan.txt"), "a\nthe Budget\n").unwrap();
        fs::write(dir.path().join("Pictures/budget.txt"), "nothing").unwrap();
        until(&mut rt, |s| s.pane().loaded_rows() == Some(3));
        key(&mut rt, Key::Command('f'), ctrl());
        until_typing(&mut rt, crate::search::FIELD);
        type_text(&mut rt, "budget");
        until(&mut rt, |s| s.search.matches() == 1);
        let press = |rt: &mut Runtime<Ui>, [x, y, w, h]: [f32; 4]| {
            rt.pointer_move(x + w / 2.0, y + h / 2.0);
            rt.pointer_down(x + w / 2.0, y + h / 2.0);
            rt.pointer_up(x + w / 2.0, y + h / 2.0);
            rt.frame(1.0 / 60.0);
        };
        let labelled = |rt: &mut Runtime<Ui>, label: &str| {
            rt.settle_all();
            rt.frame(1.0 / 60.0);
            rt.elements()
                .into_iter()
                .find(|e| e.label.as_deref() == Some(label) && !e.exiting)
                .unwrap_or_else(|| panic!("no {label}"))
        };
        assert!(
            labelled(&mut rt, "budget.txt").role == "option",
            "by its name"
        );
        let contents = labelled(&mut rt, "Contents").rect;
        press(&mut rt, contents);
        until(&mut rt, |s| s.search.matches() == 1);
        let hit = labelled(&mut rt, "plan.txt");
        assert_eq!(
            hit.description.as_deref(),
            Some("Documents \u{b7} line 2: the Budget")
        );
        let size = labelled(&mut rt, "Size: Any size").rect;
        press(&mut rt, size);
        let large = menu_row(&mut rt, "Over 100 MB");
        press(&mut rt, large);
        labelled(&mut rt, "Size: Over 100 MB");
        until(&mut rt, |s| s.search.done());
        assert_eq!(rt.state.search.matches(), 0);
    }

    #[test]
    fn an_entry_shown_in_its_folder_is_scrolled_to() {
        let (dir, mut rt) = window();
        let many = dir.path().join("Documents");
        for n in 0..300 {
            fs::write(many.join(format!("f{n:03}")), "x").unwrap();
        }
        until(&mut rt, |s| s.pane().loaded_rows() == Some(3));
        // From another folder, then with its folder already open.
        for name in ["f290", "f004"] {
            rt.update(|s, _| {
                crate::properties::reveal_in(s, many.clone(), name.as_bytes().to_vec());
            });
            until(&mut rt, |s| s.pane().selected_paths() == [many.join(name)]);
            rt.update(|s, tx| {
                poll(s, 0.0, tx);
            });
            rt.settle_all();
            rt.frame(1.0 / 60.0);
            assert!(
                row_names(&rt).contains(&name.to_owned()),
                "{name} not in {:?}",
                row_names(&rt)
            );
        }
    }

    #[test]
    fn filename_search_escape_restores_the_original_listing_and_selection() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().loaded_rows() == Some(3));
        select_named(&mut rt, "notes.txt");
        key(&mut rt, Key::Command('f'), ctrl());
        until_typing(&mut rt, crate::search::FIELD);
        type_text(&mut rt, "pictures");
        until(&mut rt, |s| s.search.matches() == 1);
        press_key(&mut rt, Key::Down);

        press_key(&mut rt, Key::Escape);

        assert_eq!(
            rt.state.pane().selected_paths(),
            [dir.path().join("notes.txt")]
        );
        assert!(row_names(&rt).contains(&"notes.txt".to_owned()));
        assert!(!crate::search::active(&rt.state));
    }

    #[test]
    fn filename_search_prevents_renaming_the_hidden_pane_selection() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().loaded_rows() == Some(3));
        select_named(&mut rt, "notes.txt");
        key(&mut rt, Key::Command('f'), ctrl());
        until_typing(&mut rt, crate::search::FIELD);

        rt.update(|s, tx| {
            let action = rustphin_view::commands::parse("rename").unwrap();
            crate::commands::run(s, action, tx);
        });

        assert!(rt.state.pane().state().renaming().is_none());
        assert!(crate::search::active(&rt.state));
    }

    #[test]
    fn filename_search_reveals_a_result_hidden_by_the_current_folder_filter() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().loaded_rows() == Some(3));
        key(&mut rt, Key::Command('i'), ctrl());
        until_typing(&mut rt, "filter");
        type_text(&mut rt, "pictures");
        until(&mut rt, |s| s.pane().loaded_rows() == Some(1));
        key(&mut rt, Key::Command('f'), ctrl());
        until_typing(&mut rt, crate::search::FIELD);
        type_text(&mut rt, "notes");
        until(&mut rt, |s| s.search.matches() == 1);

        press_key(&mut rt, Key::Enter);

        until(&mut rt, |s| s.pane().loaded_rows() == Some(3));
        assert_eq!(
            rt.state.pane().selected_paths(),
            [dir.path().join("notes.txt")]
        );
    }

    /// W-202: without a ring Enter is still the dialog's default.
    #[test]
    fn enter_after_a_press_slid_off_a_button_is_the_default() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        select_named(&mut rt, "notes.txt");
        key(
            &mut rt,
            Key::Delete,
            Mods {
                shift: true,
                ..Mods::default()
            },
        );
        rt.frame(1.0 / 60.0);
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let [x, y, w, h] = rt
            .elements()
            .into_iter()
            .find(|e| e.role == "button" && e.label.as_deref() == Some("Cancel (Esc)"))
            .unwrap()
            .rect;
        rt.pointer_down(x + w / 2.0, y + h / 2.0);
        rt.pointer_move(2.0, 2.0);
        rt.pointer_up(2.0, 2.0);
        rt.frame(1.0 / 60.0);
        press_key(&mut rt, Key::Enter);
        until(&mut rt, |_| !dir.path().join("notes.txt").exists());
    }

    /// W-202: Enter was the dialog's default wherever the keyboard was, so
    /// on a focused Cancel it deleted for good.
    #[test]
    fn enter_on_a_focused_cancel_deletes_nothing() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        select_named(&mut rt, "notes.txt");
        key(
            &mut rt,
            Key::Delete,
            Mods {
                shift: true,
                ..Mods::default()
            },
        );
        rt.frame(1.0 / 60.0);
        tab_to(&mut rt, "Cancel (Esc)");
        press_key(&mut rt, Key::Enter);
        rt.frame(1.0 / 60.0);
        assert!(!crate::ops_view::asking(&rt.state), "answered");
        // A later operation on the file finishes only if it is still there.
        key(&mut rt, Key::Command('d'), ctrl());
        until(&mut rt, |_| {
            dir.path().join("notes copy.txt").exists()
                && crate::hub::with(|hub| hub.board.running_count() == 0)
        });
        assert!(dir.path().join("notes.txt").exists(), "nothing deleted");
    }

    /// W-202: the button with the ring is the one Enter presses.
    #[test]
    fn enter_on_a_focused_replace_replaces() {
        let (dir, mut rt) = window();
        fs::write(dir.path().join("Documents/notes.txt"), "older").unwrap();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        select_named(&mut rt, "notes.txt");
        key(&mut rt, Key::Command('c'), ctrl());
        until(&mut rt, |s| s.notice().is_some());
        rt.update(|s, _| s.pane_mut().open(dir.path().join("Documents")));
        until(&mut rt, |s| {
            s.title == "Documents" && s.pane().loaded_rows().is_some()
        });
        key(&mut rt, Key::Command('v'), ctrl());
        until(&mut rt, |_| {
            crate::hub::with(|hub| hub.board.question(&jiff::tz::TimeZone::UTC).is_some())
        });
        rt.frame(1.0 / 60.0);
        tab_to(&mut rt, "Replace (R)");
        press_key(&mut rt, Key::Enter);
        until(&mut rt, |_| {
            fs::read_to_string(dir.path().join("Documents/notes.txt")).is_ok_and(|kept| kept == "x")
        });
    }

    /// The label or key of what has the keyboard, once `poll` and a frame ran.
    fn keyboard_on(rt: &mut Runtime<Ui>) -> Option<String> {
        for _ in 0..3 {
            rt.update(|s, tx| {
                poll(s, 0.0, tx);
            });
            rt.frame(1.0 / 60.0);
        }
        let on = rt.elements().into_iter().find(|e| e.focused)?;
        Some(on.label.unwrap_or(on.path))
    }

    /// F-01: Space pressed the button or heading again in place of the
    /// quick preview.
    #[test]
    fn a_click_on_a_button_or_a_heading_leaves_the_keyboard_to_the_list() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        click(&mut rt, "toolbar/reload");
        assert_eq!(keyboard_on(&mut rt), None);
        let heading = rt.state.pane().part("sort-Size");
        click(&mut rt, &heading);
        assert_eq!(keyboard_on(&mut rt), None);
    }

    #[test]
    fn enter_still_answers_a_question_after_a_click_on_its_box() {
        let (dir, mut rt) = window();
        fs::write(dir.path().join("Documents/notes.txt"), "older").unwrap();
        crate::hub::start(
            rustphin_core::ops::Request::Copy {
                sources: vec![dir.path().join("notes.txt")],
                into: dir.path().join("Documents"),
            },
            false,
        );
        until(&mut rt, crate::ops_view::asking);
        rt.settle_all();
        click(&mut rt, "question/all");
        press_key(&mut rt, Key::Enter);
        until(&mut rt, |_| {
            dir.path().join("Documents/notes (1).txt").exists()
        });
    }

    #[test]
    fn a_name_field_that_closes_leaves_the_keyboard_to_the_list() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        select_named(&mut rt, "notes.txt");
        for close in [Key::Escape, Key::Enter] {
            key(&mut rt, Key::Function(2), Mods::default());
            assert!(keyboard_on(&mut rt).is_some_and(|on| on == "New name"));
            press_key(&mut rt, close);
            assert_eq!(keyboard_on(&mut rt), None);
        }
    }

    #[test]
    fn a_filter_that_closes_leaves_the_keyboard_to_the_list() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        run_window(&mut rt, WindowCommand::ShowFilter);
        assert!(keyboard_on(&mut rt).is_some_and(|on| on == "Filter"));
        press_key(&mut rt, Key::Escape);
        assert_eq!(keyboard_on(&mut rt), None);
    }

    /// F-14: a folder cut and pasted into itself left an empty clipboard.
    #[test]
    fn cut_files_can_be_pasted_again_after_a_refused_paste() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let documents = dir.path().join("Documents");
        crate::hub::pick_up(vec![documents.clone()], true);
        until(&mut rt, |_| crate::hub::is_cut(&documents));
        crate::hub::paste(documents.clone(), false);
        until(&mut rt, |s| {
            s.notice()
                .is_some_and(|(words, _)| words.contains("itself"))
        });
        until(&mut rt, |_| crate::hub::is_cut(&documents));
        crate::hub::paste(dir.path().join("Pictures"), false);
        until(&mut rt, |_| dir.path().join("Pictures/Documents").is_dir());
    }

    /// F-18: a screen reader heard no tab that it could go to.
    #[test]
    fn the_arrow_keys_go_from_tab_to_tab() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        rt.update(|s, _| s.tabs.duplicate(0));
        rt.settle_all();
        let keys: Vec<u32> = rt
            .state
            .tabs
            .workspace()
            .tabs()
            .map(|tab| tab.key())
            .collect();
        let on = |rt: &Runtime<Ui>| {
            let on = rt.elements().into_iter().find(|e| e.focused);
            on.and_then(|e| e.key)
        };
        let title = rt.state.title.clone();
        tab_to(&mut rt, &title);
        let active = rt.state.tabs.workspace().active().key();
        assert_eq!(on(&rt), Some(format!("tabs/{active}")));
        press_key(
            &mut rt,
            if active == keys[0] {
                Key::Right
            } else {
                Key::Left
            },
        );
        let other = keys.into_iter().find(|key| *key != active).unwrap();
        assert_eq!(on(&rt), Some(format!("tabs/{other}")));
        press_key(&mut rt, Key::Text(" ".into()));
        assert_eq!(rt.state.tabs.workspace().active().key(), other);
    }

    /// F-22: the row showed a name that the system runs as a program.
    #[test]
    fn a_name_with_a_hidden_mark_shows_the_mark() {
        let (dir, mut rt) = window();
        fs::write(dir.path().join("invoice\u{202e}gnp.exe"), "x").unwrap();
        until(&mut rt, |s| s.pane().status().starts_with("4 items"));
        rt.settle_all();
        let labels: Vec<_> = rt.elements().into_iter().filter_map(|e| e.label).collect();
        assert!(labels.iter().any(|label| label == "invoice\u{fffd}gnp.exe"));
        assert!(!labels.iter().any(|label| label.contains('\u{202e}')));
    }

    /// F-02: the wording was there, but the pane never gave it the filter.
    #[test]
    fn the_status_line_says_how_many_entries_the_filter_leaves() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        run_window(&mut rt, WindowCommand::ShowFilter);
        keyboard_on(&mut rt);
        type_text(&mut rt, "note");
        until(&mut rt, |s| {
            s.pane().status() == "1 of 3 items match \u{201c}note\u{201d}, 1 hidden"
        });
    }

    #[test]
    fn the_status_line_says_how_to_finish_a_rename() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        select_named(&mut rt, "notes.txt");
        key(&mut rt, Key::Function(2), Mods::default());
        until(&mut rt, |s| {
            s.pane()
                .status()
                .starts_with("Renaming \u{201c}notes.txt\u{201d}: Enter keeps")
        });
    }

    /// F-15: closing the split kept the new view, which had none.
    #[test]
    fn a_split_view_that_opens_and_closes_keeps_the_selection() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        select_named(&mut rt, "notes.txt");
        rt.update(|s, _| s.tabs.toggle_split());
        until(&mut rt, |s| {
            s.pane().status().starts_with("1 item selected")
        });
        rt.update(|s, _| s.tabs.toggle_split());
        until(&mut rt, |s| {
            s.pane().status().starts_with("1 item selected")
        });
    }

    /// F-03: a click on Contents took the keyboard from the field.
    #[test]
    fn a_click_on_contents_keeps_the_keyboard_in_the_search_field() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        run_window(&mut rt, WindowCommand::SearchNames);
        assert!(keyboard_on(&mut rt).is_some());
        click(&mut rt, "filename-search/look/1");
        assert_eq!(keyboard_on(&mut rt).as_deref(), Some("Search inside files"));
    }

    /// F-20: the field looked ready while the card had the keyboard, and
    /// Enter then stopped the extraction.
    #[test]
    fn an_archive_password_can_be_typed_at_once() {
        let (dir, mut rt) = window();
        let archive = dir.path().join("locked.zip");
        fs::write(&archive, include_bytes!("../tests/fixtures/locked.zip")).unwrap();
        crate::hub::start(
            rustphin_core::ops::Request::Extract {
                archive,
                into: dir.path().to_owned(),
                layout: rustphin_core::ops::Layout::Here,
                trash_archive: false,
            },
            false,
        );
        until(&mut rt, crate::ops_view::asking);
        rt.settle_all();
        type_text(&mut rt, "sesame");
        press_key(&mut rt, Key::Enter);
        until(&mut rt, |_| dir.path().join("inside.txt").exists());
    }

    /// W-202: in the dialogs with an Enter default and in those without.
    #[test]
    fn enter_presses_a_dialog_s_focused_button() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        run_window(&mut rt, WindowCommand::ShowOperations);
        tab_to(&mut rt, "Close");
        press_key(&mut rt, Key::Enter);
        assert!(rt.state.ops_dialog.is_none(), "Close closes");

        key(&mut rt, Key::Command('a'), ctrl());
        key(&mut rt, Key::Function(2), Mods::default());
        rt.update(|s, tx| {
            poll(s, 0.0, tx);
        });
        rt.frame(1.0 / 60.0);
        until_typing(&mut rt, "batch/find");
        tab_to(&mut rt, "Cancel (Esc)");
        press_key(&mut rt, Key::Enter);
        assert!(rt.state.dialogs.open.is_none(), "Cancel cancels");
    }

    /// W-214: a name field kept what was typed only on Enter. A click
    /// elsewhere keeps it too; a name that cannot be used is not left open
    /// without the keyboard, but cancelled and said why.
    #[test]
    fn a_rename_is_kept_when_the_field_is_left_and_refused_when_unusable() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let rename_to = |rt: &mut Runtime<Ui>, name: &'static str| {
            key(rt, Key::Function(2), Mods::default());
            rt.frame(1.0 / 60.0);
            until_typing(rt, "/rename");
            rt.update(|s, _| s.pane_mut().rename.as_mut().unwrap().replace_text(name));
            rt.frame(1.0 / 60.0);
            // Below the rows: the list's empty space.
            rt.pointer_down(700.0, 520.0);
            rt.pointer_up(700.0, 520.0);
            for _ in 0..3 {
                rt.update(|s, tx| {
                    poll(s, 0.0, tx);
                });
                rt.frame(1.0 / 60.0);
            }
        };
        select_named(&mut rt, "notes.txt");
        rename_to(&mut rt, "plans.txt");
        until(&mut rt, |_| dir.path().join("plans.txt").exists());
        assert!(rt.state.pane().rename.is_none(), "the field is gone");

        until(&mut rt, |s| s.pane().id_of("plans.txt").is_some());
        select_named(&mut rt, "plans.txt");
        rename_to(&mut rt, "a/b");
        assert!(rt.state.pane().rename.is_none(), "not left open");
        assert!(
            rt.state
                .notice()
                .is_some_and(|(words, error)| error && words.contains("/")),
            "{:?}",
            rt.state.notice()
        );
        assert!(dir.path().join("plans.txt").exists(), "kept its name");
    }

    #[test]
    fn f2_renames_in_place_with_the_name_before_the_extension_selected() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        select_named(&mut rt, "notes.txt");
        key(&mut rt, Key::Function(2), Mods::default());
        rt.frame(1.0 / 60.0);
        let field = rt.state.pane().rename.as_ref().unwrap();
        assert_eq!(field.selected(), "notes");
        until_typing(&mut rt, "/rename");
        rt.update(|s, _| {
            s.pane_mut()
                .rename
                .as_mut()
                .unwrap()
                .replace_text("plans.txt")
        });
        rt.frame(1.0 / 60.0);
        press_key(&mut rt, Key::Enter);
        until(&mut rt, |_| dir.path().join("plans.txt").exists());
        until(&mut rt, |rt_state| {
            rt_state.pane().selected_paths() == vec![dir.path().join("plans.txt")]
        });
    }

    /// A name that cannot be used: the field stays, says why and shakes;
    /// a good name then renames (W-174d).
    #[test]
    fn a_refused_name_keeps_the_field_says_why_and_shakes() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        select_named(&mut rt, "notes.txt");
        key(&mut rt, Key::Function(2), Mods::default());
        rt.frame(1.0 / 60.0);
        until_typing(&mut rt, "/rename");
        rt.update(|s, _| s.pane_mut().rename.as_mut().unwrap().replace_text("a/b"));
        // The field's own opening has settled.
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        press_key(&mut rt, Key::Enter);
        assert!(rt.state.pane().rename.is_some(), "the field stays open");
        assert_eq!(
            rt.state.pane().rename_problem.as_deref(),
            Some("A name cannot contain \u{201c}/\u{201d}.")
        );
        // The kick, then the spring back: away from its place, then home.
        rt.update(|s, tx| {
            poll(s, 0.0, tx);
        });
        rt.frame(1.0 / 60.0);
        // Drawn away from where layout puts it while it shakes; home after.
        let off_place = |rt: &Runtime<Ui>| {
            rt.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(rt.state.pane().part("rename/box").as_str()))
                .map(|e| (e.rect[0] - e.target[0]).abs())
                .unwrap()
        };
        let shaking = off_place(&rt);
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        let still = off_place(&rt);
        assert!(shaking > 2.0 && still < 0.1, "{shaking} {still}");
        assert!(dir.path().join("notes.txt").exists(), "nothing renamed");
        rt.update(|s, _| {
            s.pane_mut()
                .rename
                .as_mut()
                .unwrap()
                .replace_text("plans.txt")
        });
        rt.frame(1.0 / 60.0);
        press_key(&mut rt, Key::Enter);
        until(&mut rt, |_| dir.path().join("plans.txt").exists());
        assert!(rt.state.pane().rename_problem.is_none());
    }

    #[test]
    fn copy_and_paste_copies_into_the_folder() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        select_named(&mut rt, "notes.txt");
        key(&mut rt, Key::Command('c'), ctrl());
        until(&mut rt, |s| {
            s.notice()
                .is_some_and(|(words, _)| words.contains("Copied"))
        });
        rt.update(|s, _| s.pane_mut().open(dir.path().join("Documents")));
        until(&mut rt, |s| {
            s.title == "Documents" && s.pane().loaded_rows().is_some()
        });
        key(&mut rt, Key::Command('v'), ctrl());
        until(&mut rt, |_| dir.path().join("Documents/notes.txt").exists());
        assert!(
            dir.path().join("notes.txt").exists(),
            "a copy leaves the original"
        );
    }

    #[test]
    fn cut_and_paste_moves_and_a_name_taken_asks_what_to_do() {
        let (dir, mut rt) = window();
        fs::write(dir.path().join("Documents/notes.txt"), "older").unwrap();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        select_named(&mut rt, "notes.txt");
        key(&mut rt, Key::Command('x'), ctrl());
        until(&mut rt, |s| s.notice().is_some());
        rt.update(|s, _| s.pane_mut().open(dir.path().join("Documents")));
        until(&mut rt, |s| {
            s.title == "Documents" && s.pane().loaded_rows().is_some()
        });
        key(&mut rt, Key::Command('v'), ctrl());
        // The name is taken: the question asks; R replaces.
        until(&mut rt, |_| {
            crate::hub::with(|hub| hub.board.question(&jiff::tz::TimeZone::UTC).is_some())
        });
        rt.frame(1.0 / 60.0);
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.role == "dialog" && !e.exiting)
        );
        press_key(&mut rt, Key::Text("r".into()));
        until(&mut rt, |_| !dir.path().join("notes.txt").exists());
        assert_eq!(
            fs::read_to_string(dir.path().join("Documents/notes.txt")).unwrap(),
            "x"
        );
    }

    /// The words shown, leaving out what is on its way out.
    fn shown_texts(rt: &Runtime<Ui>) -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text)
            .collect()
    }

    /// A text with a character of RUNE's symbol range has it load the
    /// system's math fonts on the UI thread, some 260 ms (W-184).
    fn no_symbol_text(rt: &Runtime<Ui>) {
        for shown in shown_texts(rt) {
            assert!(
                !shown.chars().any(|c| matches!(c, '\u{2100}'..='\u{2bff}')),
                "draw an icon instead: {shown:?}"
            );
        }
    }

    /// A click in the middle of the element `key`.
    fn click(rt: &mut Runtime<Ui>, key: &str) {
        let (x, y) = centre(rt, key);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
    }

    fn run_window(rt: &mut Runtime<Ui>, command: WindowCommand) {
        rt.update(|s, tx| {
            crate::commands::run(s, rustphin_view::commands::Action::Window(command), tx);
        });
        rt.frame(1.0 / 60.0);
    }

    /// W-288: the marks follow a change in the folder, and a commit made
    /// elsewhere once the window has the keyboard again.
    #[test]
    fn entries_show_what_git_says_and_a_commit_clears_it() {
        let (dir, mut rt) = window();
        let git = |args: &[&str]| {
            let done = std::process::Command::new("/usr/bin/git")
                .current_dir(dir.path())
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .output()
                .unwrap();
            assert!(done.status.success(), "{done:?}");
        };
        let says = |rt: &mut Runtime<Ui>, words: &str| {
            // A view just left fades out first.
            for _ in 0..90 {
                rt.frame(1.0 / 60.0);
            }
            rt.elements()
                .iter()
                .filter(|e| e.label.as_deref() == Some(words))
                .count()
        };
        let changed = "Changed since the last commit";
        git(&["init", "-q"]);
        git(&["add", "."]);
        git(&["commit", "-qm", "first"]);
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        assert_eq!(says(&mut rt, changed), 0);
        fs::write(dir.path().join("notes.txt"), "something else").unwrap();
        fs::write(dir.path().join("fresh.txt"), "").unwrap();
        let mark = |s: &Ui, name: &str| s.pane().git.of(&s.pane().location()?, name.as_bytes());
        // Git can see the new file before the list does.
        until(&mut rt, |s| {
            s.pane().status().starts_with("4 items")
                && mark(s, "notes.txt").is_some()
                && mark(s, "fresh.txt").is_some()
        });
        use rustphin_view::layout::ViewMode;
        for mode in [ViewMode::Details, ViewMode::Icons, ViewMode::Compact] {
            rt.update(|s, _| s.pane_mut().set_mode(mode));
            assert_eq!(says(&mut rt, changed), 1, "{mode:?}");
            assert_eq!(says(&mut rt, "New: not committed yet"), 1, "{mode:?}");
        }
        // Nothing left to read that would find the commit by chance.
        until(&mut rt, |s| s.pane().git.is_settled());
        git(&["add", "."]);
        git(&["commit", "-qm", "second"]);
        crate::hub::window_focus(1, false);
        crate::hub::window_focus(1, true);
        until(&mut rt, |s| mark(s, "notes.txt").is_none());
        assert_eq!(says(&mut rt, changed), 0);
    }

    #[test]
    fn the_transfer_dialog_shows_each_running_operation_and_closes_after_the_last() {
        let (dir, mut rt) = window();
        // Nothing runs: the dialog says so and stays until closed.
        run_window(&mut rt, WindowCommand::ShowOperations);
        assert!(
            shown_texts(&rt)
                .iter()
                .any(|words| words.starts_with("Nothing has run yet"))
        );
        rt.update(|s, _| {
            crate::ops_view::follow_dialog(s);
        });
        assert!(rt.state.ops_dialog.is_some(), "an empty dialog stays open");
        click(&mut rt, "transfers/close");
        assert_eq!(rt.state.ops_dialog, None);

        // A move waits on a question long enough to be shown on a card.
        fs::write(dir.path().join("Documents/notes.txt"), "older").unwrap();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        select_named(&mut rt, "notes.txt");
        key(&mut rt, Key::Command('x'), ctrl());
        rt.update(|s, _| s.pane_mut().open(dir.path().join("Documents")));
        until(&mut rt, |s| {
            s.title == "Documents" && s.pane().loaded_rows().is_some()
        });
        key(&mut rt, Key::Command('v'), ctrl());
        until(&mut rt, |_| {
            crate::hub::with(|hub| !hub.board.transfers(std::time::Instant::now()).is_empty())
        });
        run_window(&mut rt, WindowCommand::ShowOperations);
        rt.update(|s, _| {
            crate::ops_view::follow_dialog(s);
        });
        rt.frame(1.0 / 60.0);
        let elements = rt.elements();
        let card = elements
            .iter()
            .find(|e| {
                e.role == "group"
                    && crate::target::unescaped(&e.path).contains("transfers/cards/")
                    && e.label.is_some()
            })
            .unwrap_or_else(|| panic!("no card for the move"));
        let label = card.label.clone().unwrap_or_default();
        assert!(label.starts_with("Moving"), "{label}");
        assert!(elements.iter().any(|e| {
            e.role == "button"
                && e.label
                    .as_deref()
                    .is_some_and(|l| l.starts_with("Stop: Moving"))
        }));
        assert!(elements.iter().any(|e| {
            e.label
                .as_deref()
                .is_some_and(|l| l.starts_with("Speed over the last minute"))
        }));
        // Paused, it stands still after the answer and says so (W-286).
        let pause = |rt: &mut Runtime<Ui>, words: &str| {
            rt.elements().iter().any(|e| {
                e.role == "button" && e.label.as_deref().is_some_and(|l| l.starts_with(words))
            })
        };
        assert!(pause(&mut rt, "Pause: Moving"));
        run_window(&mut rt, WindowCommand::PauseOperations);
        assert!(pause(&mut rt, "Resume: Moving"));
        assert!(shown_texts(&rt).contains(&"Paused".to_owned()));
        rt.update(|s, _| crate::ops_view::answer(s, rustphin_view::questions::Answer::Replace));
        let until_quiet = Instant::now() + Duration::from_millis(100);
        while Instant::now() < until_quiet {
            rt.update(|s, tx| {
                poll(s, 0.0, tx);
            });
            assert!(dir.path().join("notes.txt").exists(), "it waits");
        }
        // Once the move ends the dialog closes itself.
        run_window(&mut rt, WindowCommand::PauseOperations);
        until(&mut rt, |s| s.ops_dialog.is_none());
        assert!(dir.path().join("Documents/notes.txt").exists());
    }

    #[test]
    fn the_notice_s_details_list_what_the_operation_left_out() {
        use rustphin_core::ops::{Finished, OpEvent, OpId, Outcome, Request, Skipped};
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        // Nothing was left out: the command says so.
        run_window(&mut rt, WindowCommand::ShowProblems);
        assert_eq!(rt.state.ops_dialog, None);
        assert!(
            rt.state
                .notice()
                .is_some_and(|(words, _)| words.contains("left nothing out"))
        );
        let left = dir.path().join("Documents/locked.txt");
        crate::hub::with(|hub| {
            let now = std::time::Instant::now();
            let id = OpId::from_u64(900);
            let _ = hub.board.on_event(
                OpEvent::Started {
                    id,
                    request: Request::Copy {
                        sources: vec![dir.path().join("Documents")],
                        into: dir.path().join("Pictures"),
                    },
                    undo: false,
                },
                now,
            );
            let _ = hub.board.on_event(
                OpEvent::Finished {
                    id,
                    result: Finished::Done(Outcome {
                        completed: true,
                        changes: Vec::new(),
                        skipped: vec![Skipped {
                            path: left.clone(),
                            reason: "Permission denied".to_owned(),
                        }],
                        bare: 0,
                    }),
                },
                now,
            );
        });
        rt.frame(1.0 / 60.0);
        click(&mut rt, "ops/problems");
        assert_eq!(rt.state.ops_dialog, Some(crate::ops_view::Dialog::Problems));
        let words = shown_texts(&rt);
        assert!(
            words.iter().any(|w| w.ends_with(": what was left out")),
            "{words:?}"
        );
        assert!(words.contains(&left.to_string_lossy().into_owned()));
        assert!(words.contains(&"Permission denied".to_owned()));
        click(&mut rt, "problems/close");
        assert_eq!(rt.state.ops_dialog, None);
        // Dismissing the notice takes the problems with it.
        rt.update(|s, _| crate::ops_view::show_problems(s));
        crate::hub::dismiss_notice();
        rt.update(|s, _| {
            crate::ops_view::follow_dialog(s);
        });
        assert_eq!(rt.state.ops_dialog, None);
    }

    /// W-272, W-273: the notice of an undo offers Redo, and the Operations
    /// dialog lists what ran, also a rename, which gives no notice.
    #[test]
    fn an_undo_can_be_redone_and_finished_operations_stay_listed() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        run_window(&mut rt, WindowCommand::Redo);
        assert!(
            rt.state
                .notice()
                .is_some_and(|(words, _)| words.contains("nothing to redo"))
        );
        let reported = |rt: &mut Runtime<Ui>, count: usize| {
            until(rt, |_| {
                let zone = jiff::tz::TimeZone::UTC;
                crate::hub::with(|hub| hub.board.reports().shown(&zone).len() == count)
            });
        };
        let (old, new) = (dir.path().join("notes.txt"), dir.path().join("kept.txt"));
        crate::hub::start(
            rustphin_core::ops::Request::Rename {
                path: old.clone(),
                new_name: "kept.txt".into(),
            },
            false,
        );
        reported(&mut rt, 1);
        run_window(&mut rt, WindowCommand::Undo);
        until(&mut rt, |s| {
            s.notice()
                .is_some_and(|(words, _)| words.starts_with("Undid"))
        });
        assert!(old.exists());
        rt.frame(1.0 / 60.0);
        click(&mut rt, "ops/redo");
        reported(&mut rt, 3);
        assert!(new.exists() && !old.exists());

        run_window(&mut rt, WindowCommand::ShowOperations);
        rt.frame(1.0 / 60.0);
        let words = shown_texts(&rt);
        let renamed = words.iter().filter(|w| w.starts_with("Renamed")).count();
        assert_eq!(renamed, 2, "the rename and its redo: {words:?}");
        assert!(words.iter().any(|w| w.starts_with("Undid")), "{words:?}");
        click(&mut rt, "transfers/clear");
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        assert!(
            shown_texts(&rt)
                .iter()
                .any(|w| w.starts_with("Nothing has run yet"))
        );
    }

    #[test]
    fn properties_opens_a_window_for_the_selected_entry_or_the_folder_shown() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let run = |rt: &mut Runtime<Ui>| {
            rt.update(|s, tx| {
                crate::commands::run(
                    s,
                    rustphin_view::commands::Action::Pane(
                        rustphin_view::commands::PaneCommand::Properties,
                    ),
                    tx,
                );
            });
        };
        run(&mut rt);
        assert_eq!(
            rt.state.launched,
            vec![crate::launch::Launch::Properties(dir.path().to_owned())],
            "nothing selected: the folder shown, as in Dolphin"
        );
        rt.state.launched.clear();
        select_named(&mut rt, "notes.txt");
        run(&mut rt);
        assert_eq!(
            rt.state.launched,
            vec![crate::launch::Launch::Properties(
                dir.path().join("notes.txt")
            )]
        );
    }

    #[test]
    fn show_in_its_folder_opens_the_folder_with_the_entry_selected() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        rt.update(|s, _| s.pane_mut().open(dir.path().join("Documents")));
        until(&mut rt, |s| s.title == "Documents");
        rt.update(|s, _| {
            crate::properties::reveal_in(s, dir.path().to_owned(), b"notes.txt".to_vec());
        });
        until(&mut rt, |s| {
            s.pane().selected_paths() == vec![dir.path().join("notes.txt")]
        });
        // In the folder shown: selected at once.
        rt.update(|s, _| {
            crate::properties::reveal_in(s, dir.path().to_owned(), b"Pictures".to_vec());
        });
        assert_eq!(
            rt.state.pane().selected_paths(),
            vec![dir.path().join("Pictures")]
        );
    }

    #[test]
    fn the_selection_copies_and_moves_to_the_other_view() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        select_named(&mut rt, "notes.txt");
        // Not split: it says how.
        run_window(&mut rt, WindowCommand::CopyToOtherView);
        assert!(
            rt.state
                .notice()
                .is_some_and(|(words, _)| words.contains("Split"))
        );
        rt.update(|s, _| s.tabs.toggle_split());
        rt.update(|s, _| {
            s.tabs.focus_other();
            s.pane_mut().open(dir.path().join("Documents"));
        });
        until(&mut rt, |s| s.title == "Documents");
        rt.update(|s, _| s.tabs.focus_other());
        until(&mut rt, |s| {
            s.pane().location().as_deref() == Some(dir.path())
        });
        select_named(&mut rt, "notes.txt");
        run_window(&mut rt, WindowCommand::CopyToOtherView);
        until(&mut rt, |_| dir.path().join("Documents/notes.txt").exists());
        assert!(dir.path().join("notes.txt").exists(), "a copy");
        select_named(&mut rt, "Pictures");
        run_window(&mut rt, WindowCommand::MoveToOtherView);
        until(&mut rt, |_| dir.path().join("Documents/Pictures").is_dir());
        assert!(!dir.path().join("Pictures").exists(), "a move");
    }

    #[test]
    fn a_drive_s_properties_show_its_usage_and_facts_and_close() {
        use rustphin_platform::devices::{Device, DriveDetails};
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let stick = Device {
            id: "/org/freedesktop/UDisks2/block_devices/sdb1".into(),
            label: Some("STICK".into()),
            mount_point: Some(dir.path().to_owned()),
            size: 1 << 30,
            removable: true,
            power_off: None,
            filesystem: Some("exfat".into()),
            encrypted: false,
            container: None,
            locked: false,
            details: DriveDetails {
                device_file: Some("/dev/sdb1".into()),
                ..DriveDetails::default()
            },
        };
        let open = |rt: &mut Runtime<Ui>, device: &Device| {
            let device = device.clone();
            rt.update(move |s, _| {
                crate::places::apply(
                    s,
                    vec![rustphin_view::places_panel::Effect::DriveProperties(device)],
                );
            });
            until(rt, |s| s.drive.is_some());
            rt.settle_all();
            rt.frame(1.0 / 60.0);
        };
        open(&mut rt, &stick);
        let words = shown_texts(&rt);
        assert!(
            words.contains(&"STICK \u{2014} Properties".to_owned()),
            "{words:?}"
        );
        assert!(
            words.contains(&"used".to_owned()),
            "the ring says what it shows"
        );
        assert!(words.contains(&"/dev/sdb1".to_owned()));
        for legend in ["Used", "Free", "Total"] {
            assert!(words.contains(&legend.to_owned()), "{legend}");
        }
        // W-186: a text loses its label over AT-SPI.
        let lost: Vec<String> = rt
            .elements()
            .into_iter()
            .filter(|e| !e.exiting && e.role == "text")
            .filter_map(|e| e.label)
            .collect();
        assert_eq!(lost, Vec::<String>::new());
        press_key(&mut rt, Key::Escape);
        assert!(rt.state.drive.is_none(), "Escape closes it");
        // Not mounted: no ring, the note says why.
        let unmounted = Device {
            mount_point: None,
            ..stick
        };
        open(&mut rt, &unmounted);
        let words = shown_texts(&rt);
        assert!(!words.contains(&"used".to_owned()));
        assert!(
            words.iter().any(|w| w.starts_with("Not mounted")),
            "{words:?}"
        );
        click(&mut rt, "drive/close");
        assert!(rt.state.drive.is_none());
    }

    fn run_pane(rt: &mut Runtime<Ui>, command: rustphin_view::commands::PaneCommand) {
        rt.update(|s, tx| {
            crate::commands::run(s, rustphin_view::commands::Action::Pane(command), tx);
        });
        rt.update(|s, tx| {
            poll(s, 0.0, tx);
        });
        rt.frame(1.0 / 60.0);
    }

    #[test]
    fn batch_rename_previews_the_names_and_renames_on_enter() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        key(&mut rt, Key::Command('a'), ctrl());
        key(&mut rt, Key::Function(2), Mods::default());
        rt.update(|s, tx| {
            poll(s, 0.0, tx);
        });
        rt.frame(1.0 / 60.0);
        assert!(shown_texts(&rt).contains(&"Rename 3 items".to_owned()));
        // Escape cancels and changes nothing.
        until_typing(&mut rt, "batch/find");
        press_key(&mut rt, Key::Escape);
        assert!(rt.state.dialogs.open.is_none());
        key(&mut rt, Key::Function(2), Mods::default());
        rt.update(|s, tx| {
            poll(s, 0.0, tx);
        });
        rt.frame(1.0 / 60.0);
        until_typing(&mut rt, "batch/find");
        type_text(&mut rt, "o");
        click(&mut rt, "batch/replace");
        until_typing(&mut rt, "batch/replace");
        type_text(&mut rt, "0");
        let rows: Vec<String> = rt
            .elements()
            .into_iter()
            .filter(|e| {
                e.role == "listitem" && crate::target::unescaped(&e.path).contains("batch/row/")
            })
            .filter_map(|e| e.label)
            .collect();
        assert!(
            rows.contains(&"notes.txt becomes n0tes.txt".to_owned()),
            "{rows:?}"
        );
        no_symbol_text(&rt);
        press_key(&mut rt, Key::Enter);
        until(&mut rt, |_| dir.path().join("n0tes.txt").exists());
        assert!(dir.path().join("D0cuments").is_dir());
        assert!(dir.path().join("Pictures").is_dir(), "no o: unchanged");
        assert!(rt.state.dialogs.open.is_none());
    }

    #[test]
    fn compress_to_makes_the_archive_chosen_and_extract_to_asks_where() {
        use rustphin_view::{
            commands::PaneCommand,
            menu::{CompressHow, ExtractHow},
        };
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        select_named(&mut rt, "notes.txt");
        run_pane(&mut rt, PaneCommand::Compress(CompressHow::Choose));
        assert!(shown_texts(&rt).iter().any(|w| w.starts_with("Compress")));
        click(&mut rt, "compress/format/1");
        // The segment took the keyboard; a click past the name gives it back
        // to the field, the caret after the name.
        click(&mut rt, "compress/name");
        until_typing(&mut rt, "compress/name");
        type_text(&mut rt, "-old");
        assert!(
            shown_texts(&rt)
                .iter()
                .any(|w| w.contains("\u{201c}notes-old.tar.gz\u{201d}")),
            "the note names the archive"
        );
        click(&mut rt, "compress/accept");
        until(&mut rt, |_| dir.path().join("notes-old.tar.gz").exists());
        assert!(rt.state.dialogs.open.is_none());
        until(&mut rt, |s| s.pane().id_of("notes-old.tar.gz").is_some());
        select_named(&mut rt, "notes-old.tar.gz");
        run_pane(&mut rt, PaneCommand::Extract(ExtractHow::To));
        assert!(rt.file_dialog().is_some(), "the desktop's folder dialog");
        rt.resolve_file_dialog(Some(dir.path().join("Pictures")))
            .unwrap();
        rt.frame(1.0 / 60.0);
        until(&mut rt, |_| dir.path().join("Pictures/notes.txt").exists());
    }

    #[test]
    fn a_recovered_rename_says_so_until_dismissed() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let (request, words) = rustphin_view::history::recovery(dir.path().join("Documents"));
        let done = words.done.to_lowercase();
        crate::hub::start_lasting(request, words);
        until(&mut rt, |s| {
            s.notice()
                .is_some_and(|(text, _)| text.to_lowercase().contains(&done))
        });
        // Long after a notice would expire, it is still there.
        let later = Instant::now() + Duration::from_secs(60);
        crate::hub::poll(later);
        assert!(rt.state.notice().is_some(), "a lasting notice stays");
    }

    #[test]
    fn a_change_made_in_settings_reaches_the_open_window() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let scale = rt.state.theme.text_scale;
        let mut facts = rustphin_view::settings_form::Facts::default();
        crate::settings::set("view-mode", "icons", &mut facts, None);
        crate::settings::set("text-size", "larger", &mut facts, None);
        crate::settings::set("places-width", "300", &mut facts, None);
        rt.update(|s, tx| {
            poll(s, 0.0, tx);
        });
        assert_eq!(
            rt.state.pane().mode(),
            rustphin_view::layout::ViewMode::Icons
        );
        assert!(rt.state.theme.text_scale > scale, "the larger text shows");
        assert_eq!(rt.state.places.width, 300.0);
    }

    #[test]
    fn the_settings_button_opens_settings_once() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        run_window(&mut rt, WindowCommand::OpenSettings);
        assert_eq!(rt.state.launched, vec![crate::launch::Launch::Settings]);
    }

    #[test]
    fn a_group_edit_from_settings_changes_the_places_panel() {
        let (_dir, mut rt) = window();
        rt.update(|s, _| {
            let mut groups = s.places.panel.groups().clone();
            groups.add("Old");
            groups.add("Spare");
            let effects = s.places.panel.set_groups(groups);
            crate::places::apply(s, effects);
        });
        let count = crate::places::group_lines(&rt.state).len();
        assert!(count > 0);
        rt.update(|s, _| {
            crate::places::edit_group(
                s,
                crate::settings_window::GroupEdit::Rename(0, "Work".into()),
            );
        });
        assert_eq!(crate::places::group_lines(&rt.state)[0].name, "Work");
        rt.update(|s, _| {
            crate::places::edit_group(s, crate::settings_window::GroupEdit::Delete(0))
        });
        assert_eq!(crate::places::group_lines(&rt.state).len(), count - 1);
    }

    #[test]
    fn one_click_opens_a_folder_only_when_settings_say_so() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let click_on = |rt: &mut Runtime<Ui>, name: &str| {
            rt.settle_all();
            rt.frame(1.0 / 60.0);
            let [x, y, w, h] = rect_of(rt, name);
            rt.pointer_down(x + w / 4.0, y + h / 2.0);
            rt.pointer_up(x + w / 4.0, y + h / 2.0);
            rt.frame(1.0 / 60.0);
        };
        click_on(&mut rt, "Documents");
        // Long enough for an opened folder to arrive.
        for _ in 0..40 {
            rt.update(|s, tx| {
                poll(s, 0.0, tx);
            });
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_ne!(rt.state.title, "Documents", "a click only selects");
        // A double click opens.
        let [x, y, w, h] = rect_of(&rt, "Documents");
        rt.pointer_move(x + w / 4.0, y + h / 2.0);
        for _ in 0..2 {
            rt.pointer_down(x + w / 4.0, y + h / 2.0);
            rt.pointer_up(x + w / 4.0, y + h / 2.0);
            rt.frame(1.0 / 60.0);
        }
        until(&mut rt, |s| s.title == "Documents");
        rt.update(|s, _| {
            s.pane_mut().up();
        });
        until(&mut rt, |s| {
            s.pane().location().as_deref() == Some(dir.path()) && s.pane().loaded_rows().is_some()
        });
        let mut facts = rustphin_view::settings_form::Facts::default();
        crate::settings::set("click", "single", &mut facts, None);
        click_on(&mut rt, "Documents");
        until(&mut rt, |s| s.title == "Documents");
    }

    #[test]
    fn a_double_click_that_wobbles_a_little_still_opens() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let [x, y, w, h] = rect_of(&rt, "Documents");
        let (x, y) = (x + w / 4.0, y + h / 2.0);
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        // A hand moves a point or two while pressing again: no drag.
        rt.pointer_down(x + 1.0, y);
        rt.pointer_move(x + 2.0, y + 1.0);
        rt.pointer_up(x + 2.0, y + 1.0);
        rt.frame(1.0 / 60.0);
        until(&mut rt, |s| s.title == "Documents");
    }

    /// A selected entry pulled past the threshold carries the whole
    /// selection; one that is not selected carries itself. The target may
    /// copy, move or ask.
    #[test]
    fn an_entry_dragged_out_carries_the_selection() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let mut pull = |name: &str| {
            let [x, y, w, h] = rect_of(&rt, name);
            let (x, y) = (x + w / 4.0, y + h / 2.0);
            rt.pointer_move(x, y);
            rt.pointer_down(x, y);
            rt.pointer_move(x + 20.0, y);
            let item = rt.take_drag_out().unwrap().item;
            rt.pointer_up(x + 20.0, y);
            rt.frame(1.0 / 60.0);
            rt.update(|s, _| s.pane_mut().select_all());
            item
        };
        let one = pull("notes.txt");
        assert_eq!(one.paths(), [dir.path().join("notes.txt")]);
        let all = pull("notes.txt");
        assert_eq!(all.paths().len(), 3);
        for operation in [
            rune::DragOperation::Copy,
            rune::DragOperation::Move,
            rune::DragOperation::Ask,
        ] {
            assert!(all.offers(operation), "{operation:?}");
        }
        assert!(all.drops_within_app(), "Rustphin's own windows take it");
    }

    /// A stand-in for KDE's helper: lists as the user does (counting its
    /// listings in `HELPER_LISTED`), makes folders, and, as the helper,
    /// cannot watch a folder.
    struct Unwatched;

    static HELPER_LISTED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    use std::path::Path;

    impl rustphin_core::Fs for Unwatched {
        fn read_dir(
            &self,
            path: &Path,
        ) -> std::io::Result<Box<dyn Iterator<Item = std::io::Result<rustphin_core::RawEntry>> + '_>>
        {
            HELPER_LISTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            rustphin_core::RealFs.read_dir(path)
        }
        fn is_dir(&self, path: &Path) -> bool {
            rustphin_core::RealFs.is_dir(path)
        }
        fn metadata(&self, path: &Path) -> std::io::Result<rustphin_core::Metadata> {
            rustphin_core::RealFs.metadata(path)
        }
        fn watch(
            &self,
            _: &Path,
            _: Box<dyn Fn() + Send + Sync>,
        ) -> std::io::Result<rustphin_core::WatchGuard> {
            Err(std::io::ErrorKind::Unsupported.into())
        }
        fn info(&self, path: &Path) -> std::io::Result<rustphin_core::FileInfo> {
            rustphin_core::RealFs.info(path)
        }
        fn create_dir(&self, path: &Path, mode: u32) -> std::io::Result<()> {
            rustphin_core::RealFs.create_dir(path, mode)
        }
    }

    /// KDE's helper cannot watch folders: after an administrator operation
    /// the window's panes read their folders again.
    #[test]
    fn an_administrator_operation_reads_the_window_s_folders_again() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        rt.update(|s, _| {
            crate::admin::grant(s.admin_window(), std::sync::Arc::new(Unwatched), None);
        });
        until(&mut rt, |s| {
            s.admin_shown && s.pane().loaded_rows() == Some(3)
        });
        crate::hub::start(
            rustphin_core::ops::Request::CreateDir {
                parent: dir.path().to_owned(),
                name: "Made".into(),
            },
            true,
        );
        until(&mut rt, |_| dir.path().join("Made").exists());
        until(&mut rt, |s| s.pane().loaded_rows() == Some(4));
    }

    /// A tab opened while the window acts as administrator lists through
    /// the helper too, as the tabs already open do.
    #[test]
    fn the_tabs_open_when_administrator_mode_begins_list_through_the_helper() {
        use std::sync::atomic::Ordering::Relaxed;
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let before = HELPER_LISTED.load(Relaxed);
        rt.update(|s, _| {
            crate::admin::grant(s.admin_window(), std::sync::Arc::new(Unwatched), None);
        });
        until(&mut rt, |s| {
            s.admin_shown && s.pane().loaded_rows() == Some(3)
        });
        // No new tab: the one that was open.
        let end = Instant::now() + Duration::from_secs(5);
        while HELPER_LISTED.load(Relaxed) == before {
            assert!(Instant::now() < end, "the open tab listed as the user");
            std::thread::yield_now();
        }
    }

    #[test]
    fn a_new_tab_of_an_administrator_window_lists_through_the_helper() {
        use std::sync::atomic::Ordering::Relaxed;
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        rt.update(|s, _| {
            crate::admin::grant(s.admin_window(), std::sync::Arc::new(Unwatched), None);
        });
        until(&mut rt, |s| {
            s.admin_shown && s.pane().loaded_rows() == Some(3)
        });
        let before = HELPER_LISTED.load(Relaxed);
        run_window(&mut rt, WindowCommand::NewTab);
        until(&mut rt, |s| {
            s.tabs.workspace().tabs().count() == 2 && s.pane().loaded_rows().is_some()
        });
        assert!(
            HELPER_LISTED.load(Relaxed) > before,
            "the new tab listed as the user"
        );
    }

    #[test]
    fn acting_as_administrator_says_so_and_runs_the_window_s_operations_as_one() {
        use rustphin_core::ops::faults::{Fault, FaultFs};
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        select_named(&mut rt, "notes.txt");
        // A stand-in for KDE's helper whose every change fails, so what runs
        // through it shows.
        rt.update(|s, _| {
            crate::admin::grant(
                s.admin_window(),
                std::sync::Arc::new(FaultFs::failing_at(0, Fault::Crash)),
                None,
            );
        });
        until(&mut rt, |s| {
            s.admin_shown
                && s.pane().status().contains("3 items")
                && s.owner.as_ref().is_some_and(|(_, w)| w.is_some())
        });
        assert!(
            rt.state.pane().selected_paths().is_empty(),
            "the folder was listed again, through the helper"
        );
        let words = shown_texts(&rt);
        assert!(
            words
                .iter()
                .any(|w| w.starts_with("Acting as administrator")),
            "{words:?}"
        );
        let titled = format!(
            "{} (administrator) — Rustphin",
            dir.path().file_name().unwrap().to_string_lossy()
        );
        assert!(words.contains(&titled), "{words:?}");
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.label.as_deref() == Some("Stop acting as administrator"))
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("owner-warning")),
            "a folder root does not own says so"
        );
        // Delete as administrator asks to delete for good (there is no
        // trash), through the helper, which fails here.
        select_named(&mut rt, "notes.txt");
        key(&mut rt, Key::Delete, Mods::default());
        rt.frame(1.0 / 60.0);
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.role == "dialog" && !e.exiting)
        );
        press_key(&mut rt, Key::Enter);
        until(&mut rt, |_| {
            crate::hub::with(|hub| {
                hub.board
                    .question(&jiff::tz::TimeZone::UTC)
                    .is_some_and(|q| q.title.starts_with("Couldn't delete"))
            })
        });
        rt.update(|s, _| crate::ops_view::answer(s, rustphin_view::questions::Answer::Cancel));
        assert!(dir.path().join("notes.txt").exists());
        // And back.
        rt.update(|s, _| crate::admin::toggle(s));
        until(&mut rt, |s| !s.admin_shown);
        assert!(
            !shown_texts(&rt)
                .iter()
                .any(|w| w.starts_with("Acting as administrator"))
        );
    }

    #[test]
    fn the_new_button_s_menu_makes_a_file_from_a_template() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        tool(&mut rt, "new");
        assert!(rt.state.menu.is_some(), "the New menu opens");
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let [x, y, w, h] = rt
            .elements()
            .into_iter()
            .find(|e| {
                e.role == "menuitem" && e.label.as_deref().is_some_and(|l| l.starts_with("Text"))
            })
            .unwrap()
            .rect;
        rt.pointer_move(x + w / 2.0, y + h / 2.0);
        rt.pointer_down(x + w / 2.0, y + h / 2.0);
        rt.pointer_up(x + w / 2.0, y + h / 2.0);
        rt.frame(1.0 / 60.0);
        until(&mut rt, |_| {
            names_in(dir.path())
                .iter()
                .any(|n| n.ends_with(".txt") && n != "notes.txt")
        });
        until(&mut rt, |s| s.pane().rename.is_some());
    }

    /// Another application drags `paths` in and drops them at `at`, with the
    /// action the compositor chose.
    fn drop_files(
        rt: &mut Runtime<Ui>,
        paths: Vec<PathBuf>,
        at: (f32, f32),
        action: Option<rune::DragOperation>,
        all: rune::DragOperations,
    ) {
        rt.drag_files_with(paths.clone(), Some(at), Mods::default(), all);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.desktop.drag_over.is_some(), "the drag is followed");
        rt.drop_files_with(paths, Some(at), Mods::default(), all, action);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.desktop.drag_over.is_none(), "and over");
        rt.update(|s, tx| {
            poll(s, 0.0, tx);
        });
        rt.frame(1.0 / 60.0);
    }

    #[test]
    fn files_dropped_go_into_the_folder_they_land_on() {
        use rune::{DragOperation, DragOperations as Ops};
        let (dir, mut rt) = window();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("a.txt"), "a").unwrap();
        fs::write(outside.path().join("b.txt"), "b").unwrap();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let drop_at = |rt: &mut Runtime<Ui>, at: (f32, f32), name: &str, action| {
            let paths = vec![outside.path().join(name)];
            let all = Ops::COPY | Ops::MOVE | Ops::ASK;
            drop_files(rt, paths, at, action, all);
        };
        // On a folder's row: into it.
        let [x, y, w, h] = rect_of(&rt, "Documents");
        drop_at(
            &mut rt,
            (x + w / 4.0, y + h / 2.0),
            "a.txt",
            Some(DragOperation::Copy),
        );
        until(&mut rt, |_| dir.path().join("Documents/a.txt").exists());
        assert!(outside.path().join("a.txt").exists(), "copied, not moved");
        // On the list's empty space, moved: into the folder shown.
        let [lx, ly, lw, lh] = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(rt.state.pane().list_key()))
            .unwrap()
            .rect;
        drop_at(
            &mut rt,
            (lx + lw / 2.0, ly + lh - 10.0),
            "b.txt",
            Some(DragOperation::Move),
        );
        until(&mut rt, |_| dir.path().join("b.txt").exists());
        assert!(!outside.path().join("b.txt").exists(), "moved");
    }

    /// The middle of the element keyed `key`.
    fn middle_of(rt: &Runtime<Ui>, key: &str) -> (f32, f32) {
        let found = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key));
        let [x, y, w, h] = found.unwrap_or_else(|| panic!("no {key}")).rect;
        (x + w / 2.0, y + h / 2.0)
    }

    /// The key and place of the location bar's folder labelled `label`.
    fn crumb_of(rt: &Runtime<Ui>, label: &str) -> (f32, f32) {
        let found = rt.elements().into_iter().find(|e| {
            e.label.as_deref() == Some(label)
                && e.key
                    .as_deref()
                    .is_some_and(|key| key.starts_with("toolbar/crumb-"))
        });
        middle_of(rt, &found.unwrap().key.unwrap())
    }

    /// I-09: the location bar took no drops.
    #[test]
    fn files_dropped_on_a_folder_in_the_location_bar_go_into_it() {
        use rune::{DragOperation, DragOperations as Ops};
        let (dir, mut rt) = window();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("a.txt"), "a").unwrap();
        fs::create_dir(dir.path().join("Documents/deep")).unwrap();
        rt.update(|s, _| s.pane_mut().open(dir.path().join("Documents/deep")));
        until(&mut rt, |s| s.title == "deep");
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let at = crumb_of(&rt, "Documents");
        let all = Ops::COPY | Ops::MOVE | Ops::ASK;
        let paths = vec![outside.path().join("a.txt")];
        drop_files(&mut rt, paths, at, Some(DragOperation::Copy), all);
        until(&mut rt, |_| dir.path().join("Documents/a.txt").exists());
        assert!(outside.path().join("a.txt").exists());
        // What the folder already holds stays without a word.
        let paths = vec![dir.path().join("Documents/a.txt")];
        drop_files(&mut rt, paths, at, None, all);
        assert!(rt.state.menu.is_none());
    }

    /// Rests a drag of `path` at `at` until something opens.
    fn rest_drag(
        rt: &mut Runtime<Ui>,
        path: PathBuf,
        at: (f32, f32),
        opened: impl Fn(&Ui) -> bool,
    ) {
        let all = rune::DragOperations::COPY | rune::DragOperations::MOVE;
        rt.drag_files_with(vec![path], Some(at), Mods::default(), all);
        rt.frame(1.0 / 60.0);
        until(rt, opened);
    }

    /// I-21 and I-09: only folders in a pane opened under a drag.
    #[test]
    fn a_drag_that_rests_opens_a_tab_or_a_folder_in_the_location_bar() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let first = rt.state.tabs.workspace().active().key();
        rt.update(|s, _| s.tabs.open(dir.path().join("Documents"), true));
        until(&mut rt, |s| s.title == "Documents");
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let file = dir.path().join("notes.txt");
        let at = middle_of(&rt, &format!("tabs/{first}"));
        rest_drag(&mut rt, file.clone(), at, move |s| {
            s.tabs.workspace().active().key() == first
        });
        rt.update(|s, _| s.pane_mut().open(dir.path().join("Documents")));
        until(&mut rt, |s| s.title == "Documents");
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let name = dir
            .path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let at = crumb_of(&rt, &name);
        rest_drag(&mut rt, file, at, |s| {
            s.pane().location().as_deref() == Some(dir.path())
        });
    }

    /// I-08: an archive could only be moved, copied or linked.
    #[test]
    fn an_archive_dropped_on_a_folder_can_be_extracted_there() {
        let (dir, mut rt) = window();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("a.txt"), "a").unwrap();
        let archive = outside.path().join("a.zip");
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        crate::hub::start(
            rustphin_core::ops::Request::Compress {
                sources: vec![outside.path().join("a.txt")],
                archive: archive.clone(),
                format: rustphin_core::archive::Format::Zip,
                level: rustphin_core::archive::Level::default(),
            },
            false,
        );
        until(&mut rt, |_| archive.exists());
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let [x, y, w, h] = rect_of(&rt, "Documents");
        let at = (x + w / 4.0, y + h / 2.0);
        let all = rune::DragOperations::COPY | rune::DragOperations::MOVE;
        let mixed = vec![archive.clone(), outside.path().join("a.txt")];
        drop_files(&mut rt, mixed, at, None, all);
        let labels = |rt: &Runtime<Ui>| rt.state.menu.as_ref().unwrap().labels().join(",");
        assert!(!labels(&rt).contains("Extract"), "not for other files");
        press_key(&mut rt, Key::Escape);
        drop_files(&mut rt, vec![archive.clone()], at, None, all);
        assert_eq!(
            labels(&rt),
            "Move here,Copy here,Link here,Extract here,,Cancel"
        );
        for _ in 0..3 {
            press_key(&mut rt, Key::Down);
        }
        press_key(&mut rt, Key::Enter);
        until(&mut rt, |_| dir.path().join("Documents/a.txt").exists());
        assert!(archive.exists(), "the archive stays");
    }

    /// I-07: only the tab's menu gave it a window.
    #[test]
    fn a_tab_let_go_off_the_strip_leaves_the_window() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        rt.update(|s, _| s.tabs.open(dir.path().join("Documents"), true));
        until(&mut rt, |s| s.title == "Documents");
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let key = rt.state.tabs.workspace().active().key();
        let (x, y) = middle_of(&rt, &format!("tabs/{key}"));
        let mut pull = |down: f32| {
            rt.pointer_move(x, y);
            rt.pointer_down(x, y);
            rt.pointer_move(x, y + down / 2.0);
            rt.pointer_move(x, y + down);
            rt.frame(1.0 / 60.0);
            let tearing = rt.state.tearing.is_some();
            rt.pointer_up(x, y + down);
            rt.frame(1.0 / 60.0);
            (tearing, rt.state.tabs.workspace().len())
        };
        assert_eq!(pull(12.0), (false, 2), "a slip keeps it");
        assert_eq!(pull(200.0), (true, 1));
        assert_eq!(pull(200.0), (false, 1), "the only tab stays");
        assert_eq!(rt.state.tearing, None);
    }

    /// I-03: the menu had no Properties for more than one entry.
    #[test]
    fn several_entries_share_a_properties_dialog_and_one_undo() {
        use std::os::unix::fs::PermissionsExt as _;
        let (dir, mut rt) = window();
        fs::write(dir.path().join("Documents/in.txt"), "12345").unwrap();
        let mode = |name: &str| {
            let meta = fs::metadata(dir.path().join(name)).unwrap();
            meta.permissions().mode() & 0o777
        };
        let set = |name: &str, mode| {
            let permissions = fs::Permissions::from_mode(mode);
            fs::set_permissions(dir.path().join(name), permissions).unwrap();
        };
        set("notes.txt", 0o644);
        set("Documents", 0o750);
        set("Pictures", 0o755);
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        rt.update(|s, _| s.pane_mut().select_all());
        run_pane(&mut rt, rustphin_view::commands::PaneCommand::Properties);
        let said = |s: &Ui| match &s.dialogs.open {
            Some(crate::op_dialogs::Open::Several(several, _)) => {
                format!("{:?}", several.facts(&jiff::tz::TimeZone::UTC))
            }
            _ => String::new(),
        };
        until(&mut rt, |s| said(s).contains("(\"Size\", \"6 "));
        assert!(said(&rt.state).contains("1 file, 2 folders"));
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        click(&mut rt, "several/access-2/2");
        click(&mut rt, "several/accept");
        until(&mut rt, |_| mode("Pictures") == 0o750);
        assert_eq!((mode("notes.txt"), mode("Documents")), (0o640, 0o750));
        assert!(rt.state.dialogs.open.is_none());
        until(&mut rt, |s| s.notice().is_some());
        run_window(&mut rt, WindowCommand::Undo);
        until(&mut rt, |_| {
            mode("Pictures") == 0o755 && mode("notes.txt") == 0o644
        });
    }

    /// I-05: tags as Dolphin has them: set, shown, found and undone.
    #[test]
    fn tags_and_a_rating_are_saved_shown_in_the_column_and_found() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        rt.set_viewport((1600.0, 700.0), 1.0);
        let mut facts = rustphin_view::settings_form::Facts::default();
        crate::settings::set("column-tags", "true", &mut facts, None);
        select_named(&mut rt, "notes.txt");
        run_pane(&mut rt, rustphin_view::commands::PaneCommand::EditTags);
        until(&mut rt, |s| s.dialogs.open.is_some());
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        type_text(&mut rt, "Sea, sun");
        click(&mut rt, "marks/stars/4");
        press_key(&mut rt, Key::Enter);
        let noted = || rustphin_platform::marks::read(&dir.path().join("notes.txt"));
        until(&mut rt, |_| noted().rating == 8);
        assert_eq!(noted().tags, ["Sea", "sun"]);
        until_said(&mut rt, "Sea, sun");
        run_window(&mut rt, WindowCommand::SearchNames);
        rt.settle_all();
        type_text(&mut rt, "tag:sea rating:4");
        until(&mut rt, |s| s.search.done() && s.search.matches() == 1);
        press_key(&mut rt, Key::Escape);
        run_window(&mut rt, WindowCommand::Undo);
        until(&mut rt, |_| noted().is_empty());
    }

    /// I-10: chosen copies go, and one of each always stays.
    #[test]
    fn find_duplicates_moves_the_chosen_copies_to_the_trash() {
        let (dir, mut rt) = window();
        for name in ["Documents/a.bin", "Documents/b.bin", "Pictures/c.bin"] {
            fs::write(dir.path().join(name), "the same").unwrap();
        }
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        run_pane(
            &mut rt,
            rustphin_view::commands::PaneCommand::FindDuplicates,
        );
        until(&mut rt, |s| {
            s.duplicates
                .as_ref()
                .is_some_and(|finder| finder.found().is_some())
        });
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let count = |rt: &Runtime<Ui>| {
            let found = rt.state.duplicates.as_ref().unwrap().found().unwrap();
            (found.lines().len(), found.chosen().len())
        };
        assert_eq!(count(&rt), (4, 0), "a heading and 3 files, none chosen");
        press_key(&mut rt, Key::Text(" ".into()));
        press_key(&mut rt, Key::Down);
        press_key(&mut rt, Key::Text(" ".into()));
        press_key(&mut rt, Key::Down);
        press_key(&mut rt, Key::Text(" ".into()));
        assert_eq!(count(&rt), (4, 2), "the third stays");
        rt.frame(1.0 / 60.0);
        click(&mut rt, "duplicates/trash");
        // Another operation waits for an answer meanwhile.
        fs::write(dir.path().join("Documents/notes.txt"), "other").unwrap();
        let request = rustphin_core::ops::Request::Copy {
            sources: vec![dir.path().join("notes.txt")],
            into: dir.path().join("Documents"),
        };
        crate::hub::start(request, false);
        until(&mut rt, |_| {
            crate::hub::with(|hub| hub.board.question(&jiff::tz::TimeZone::UTC).is_some())
        });
        let left = || {
            let names = ["Documents/a.bin", "Documents/b.bin", "Pictures/c.bin"];
            names
                .iter()
                .filter(|name| dir.path().join(name).exists())
                .count()
        };
        until(&mut rt, |s| {
            left() == 1
                && s.duplicates
                    .as_ref()
                    .unwrap()
                    .found()
                    .unwrap()
                    .lines()
                    .is_empty()
        });
        press_key(&mut rt, Key::Escape);
        until(&mut rt, |_| {
            crate::hub::with(|hub| hub.board.running_count()) == 0
        });
        run_window(&mut rt, WindowCommand::Undo);
        until(&mut rt, |_| left() == 3);
    }

    /// I-20: entries of 2 folders go to a third together.
    #[test]
    fn the_tray_collects_from_several_folders_and_moves_them_together() {
        let (dir, mut rt) = window();
        fs::write(dir.path().join("Documents/notes.txt"), "other").unwrap();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        rt.settle_all();
        let shown = |rt: &Runtime<Ui>, key: &str| {
            let mut all = rt.elements().into_iter();
            all.any(|e| e.key.as_deref() == Some(key))
        };
        assert!(!shown(&rt, "tray"), "nothing collected");
        select_named(&mut rt, "notes.txt");
        run_pane(&mut rt, rustphin_view::commands::PaneCommand::AddToTray);
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        assert!(shown(&rt, "tray"));
        let all = rune::DragOperations::COPY | rune::DragOperations::MOVE;
        let at = middle_of(&rt, "tray/names");
        let second = dir.path().join("Documents/notes.txt");
        let wrong = dir.path().join("Documents");
        drop_files(&mut rt, vec![second, wrong.clone()], at, None, all);
        rt.update(|s, _| s.pane_mut().open(dir.path().join("Pictures")));
        until(&mut rt, |s| s.title == "Pictures");
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        click(&mut rt, "tray/2/out");
        assert_eq!(crate::hub::with(|hub| hub.board.tray().len()), 2);
        assert!(wrong.exists(), "out of the tray, not deleted");
        click(&mut rt, "tray/move");
        let pictures = dir.path().join("Pictures");
        until(&mut rt, |_| pictures.join("notes (1).txt").exists());
        assert_eq!(fs::read(pictures.join("notes.txt")).unwrap(), b"x");
        assert_eq!(fs::read(pictures.join("notes (1).txt")).unwrap(), b"other");
        assert!(!dir.path().join("notes.txt").exists());
        until(&mut rt, |_| {
            crate::hub::with(|hub| hub.board.tray().is_empty())
        });
        rt.update(|_, _| {});
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        assert!(!shown(&rt, "tray"));
    }

    /// A second press while the first copy ran asked "already exists".
    #[test]
    fn a_double_click_on_copy_here_copies_the_tray_once() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        crate::hub::collect(vec![dir.path().join("notes.txt")]);
        let pictures = dir.path().join("Pictures");
        crate::hub::empty_tray(pictures.clone(), false, false);
        crate::hub::empty_tray(pictures.clone(), false, false);
        assert!(crate::hub::with(|hub| hub.board.notice().is_none()));
        until(&mut rt, |_| {
            crate::hub::with(|hub| hub.board.tray().is_empty() && hub.board.running_count() == 0)
        });
        let names: Vec<_> = fs::read_dir(&pictures).unwrap().flatten().collect();
        assert_eq!(names.len(), 1, "{names:?}");
        // The folder shown is the one collected.
        crate::hub::collect(vec![pictures.clone()]);
        crate::hub::empty_tray(pictures, false, false);
        let said = crate::hub::with(|hub| hub.board.notice().unwrap().text.clone());
        assert_eq!(said, "Nothing in the tray can go into this folder.");
    }

    /// Files let go on a tab at once went nowhere, without a word.
    #[test]
    fn files_dropped_on_a_tab_go_into_its_folder() {
        use rune::{DragOperation, DragOperations as Ops};
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let first = rt.state.tabs.workspace().active().key();
        rt.update(|s, _| s.tabs.open(dir.path().join("Pictures"), true));
        until(&mut rt, |s| s.title == "Pictures");
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("a.txt"), "a").unwrap();
        let at = middle_of(&rt, &format!("tabs/{first}"));
        let paths = vec![outside.path().join("a.txt")];
        let all = Ops::COPY | Ops::MOVE | Ops::ASK;
        drop_files(&mut rt, paths, at, Some(DragOperation::Copy), all);
        until(&mut rt, |_| dir.path().join("a.txt").exists());
        assert_eq!(rt.state.title, "Pictures", "the tab in front stays");
    }

    /// The command palette offers it there too, and nothing happened.
    #[test]
    fn tags_as_administrator_say_why_not() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        rt.update(|s, _| {
            crate::admin::grant(s.admin_window(), std::sync::Arc::new(Unwatched), None)
        });
        run_pane(&mut rt, rustphin_view::commands::PaneCommand::EditTags);
        let said = crate::hub::with(|hub| hub.board.notice().unwrap().text.clone());
        assert!(said.contains("administrator"), "{said}");
    }

    /// W-213: a plain drag became a copy. Without Shift or Ctrl a small
    /// menu at the drop asks, as in Dolphin; Escape leaves all as it was.
    #[test]
    fn a_drop_without_a_key_asks_move_or_copy_in_a_menu() {
        use rune::{DragOperation, DragOperations as Ops};
        let (dir, mut rt) = window();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("a.txt"), "a").unwrap();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let [x, y, w, h] = rect_of(&rt, "Documents");
        let at = (x + w / 4.0, y + h / 2.0);
        let drops = [
            // Dolphin offers no Ask, so KWin falls back to Copy (W-221a).
            (Some(DragOperation::Copy), Ops::COPY | Ops::MOVE),
            (None, Ops::COPY | Ops::MOVE | Ops::ASK),
            (Some(DragOperation::Ask), Ops::COPY | Ops::MOVE | Ops::ASK),
        ];
        for (round, (action, offered)) in drops.into_iter().enumerate() {
            let paths = vec![outside.path().join("a.txt")];
            drop_files(&mut rt, paths, at, action, offered);
            assert_eq!(
                rt.state.menu.as_ref().map(|m| m.labels()),
                Some(vec!["Move here", "Copy here", "Link here", "", "Cancel"]),
                "{action:?}"
            );
            if round < 2 {
                press_key(&mut rt, Key::Escape);
                assert!(rt.state.menu.is_none(), "Escape cancels");
            }
        }
        assert!(outside.path().join("a.txt").exists(), "nothing done yet");
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let [x, y, w, h] = rt
            .elements()
            .into_iter()
            .find(|e| {
                e.role == "menuitem"
                    && e.label
                        .as_deref()
                        .is_some_and(|l| l.starts_with("Move here"))
            })
            .unwrap()
            .rect;
        rt.pointer_move(x + w / 2.0, y + h / 2.0);
        rt.pointer_down(x + w / 2.0, y + h / 2.0);
        rt.pointer_up(x + w / 2.0, y + h / 2.0);
        rt.frame(1.0 / 60.0);
        until(&mut rt, |_| dir.path().join("Documents/a.txt").exists());
        assert!(!outside.path().join("a.txt").exists(), "moved");
    }

    /// Two programs opened together: each one's run question comes in
    /// turn, none lost.
    #[test]
    fn programs_opened_together_are_asked_about_one_by_one() {
        use std::os::unix::fs::PermissionsExt as _;
        let (dir, mut rt) = window();
        for name in ["a.sh", "b.sh"] {
            let script = dir.path().join(name);
            fs::write(&script, "#!/bin/sh\n").unwrap();
            fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        }
        until(&mut rt, |s| s.pane().status().starts_with("5 items"));
        press(&mut rt, "a.sh", Mods::default());
        press(
            &mut rt,
            "b.sh",
            Mods {
                shift: true,
                ..Mods::default()
            },
        );
        key(&mut rt, Key::Enter, Mods::default());
        until(&mut rt, |s| s.launching.is_some());
        press_key(&mut rt, Key::Text("r".into()));
        until(&mut rt, |s| s.launching.is_some());
        press_key(&mut rt, Key::Text("r".into()));
        let ran: Vec<_> = rt
            .state
            .launched
            .iter()
            .filter_map(|launch| match launch {
                crate::launch::Launch::Run { path, .. } => path.file_name(),
                _ => None,
            })
            .collect();
        assert_eq!(ran, ["a.sh", "b.sh"]);
    }

    #[test]
    fn enter_opens_a_document_and_asks_before_running_a_program() {
        use std::os::unix::fs::PermissionsExt as _;
        let (dir, mut rt) = window();
        let script = dir.path().join("run.sh");
        fs::write(&script, "#!/bin/sh\n").unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        until(&mut rt, |s| s.pane().status().starts_with("4 items"));
        select_named(&mut rt, "notes.txt");
        key(&mut rt, Key::Enter, Mods::default());
        until(&mut rt, |s| !s.launched.is_empty());
        assert_eq!(
            rt.state.launched,
            vec![crate::launch::Launch::Open {
                path: dir.path().join("notes.txt"),
                app: None
            }]
        );
        rt.update(|s, _| s.launched.clear());
        // A program: the question first; R runs it.
        select_named(&mut rt, "run.sh");
        key(&mut rt, Key::Enter, Mods::default());
        until(&mut rt, |s| s.launching.is_some());
        rt.frame(1.0 / 60.0);
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.role == "dialog" && !e.exiting)
        );
        assert!(
            rt.state.launched.is_empty(),
            "nothing runs before the answer"
        );
        press_key(&mut rt, Key::Text("r".into()));
        assert_eq!(
            rt.state.launched,
            vec![crate::launch::Launch::Run {
                path: script.clone(),
                program: true
            }]
        );
        // Settings answered once for all: no question.
        rt.update(|s, _| s.launched.clear());
        let mut facts = rustphin_view::settings_form::Facts::default();
        crate::settings::set("programs", "open", &mut facts, None);
        key(&mut rt, Key::Enter, Mods::default());
        until(&mut rt, |s| !s.launched.is_empty());
        assert_eq!(
            rt.state.launched,
            vec![crate::launch::Launch::Open {
                path: script,
                app: None
            }]
        );
        assert!(rt.state.launching.is_none());
    }

    #[test]
    fn the_folder_s_menu_offers_paste_once_files_are_copied() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let paste_offered = |rt: &mut Runtime<Ui>| {
            rt.update(|s, _| {
                let at = s.tabs.active_at();
                crate::menu::open(s, at, 10.0, 10.0, false);
            });
            let enabled = rt
                .state
                .menu
                .as_ref()
                .and_then(|menu| menu.enabled("Paste"));
            rt.update(|s, _| s.menu = None);
            enabled
        };
        assert_eq!(paste_offered(&mut rt), Some(false));
        select_named(&mut rt, "notes.txt");
        key(&mut rt, Key::Command('c'), ctrl());
        until(&mut rt, |s| s.notice().is_some());
        assert_eq!(paste_offered(&mut rt), Some(true));
    }

    #[test]
    fn add_to_places_on_a_folder_s_menu_adds_that_folder() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        rt.state.places = crate::places::PlacesSide::over(
            dir.path().join("user-places.xbel"),
            dir.path().join("place-groups.toml"),
        );
        let at = entry_at(&mut rt, "Pictures");
        right_click(&mut rt, at);
        click_menu_row(&mut rt, "Add to Places");
        until(&mut rt, |s| {
            let panel = &s.places.panel;
            panel.rows().iter().any(|row| {
                matches!(row, rustphin_view::places_panel::Row::Place(_))
                    && panel.view(row).is_some_and(|view| view.title == "Pictures")
            })
        });
    }

    #[test]
    fn paste_on_one_folder_moves_the_cut_folders_into_it() {
        let (dir, mut rt) = window();
        fs::create_dir(dir.path().join("Archive")).unwrap();
        until(&mut rt, |s| s.pane().status().starts_with("4 items"));
        select_named(&mut rt, "Documents");
        rt.update(|s, _| {
            let id = s.pane().id_of("Pictures").unwrap();
            let ctrl = Mods {
                ctrl: true,
                ..Mods::default()
            };
            s.pane_mut().press(id, ctrl);
        });
        key(&mut rt, Key::Command('x'), ctrl());
        until(&mut rt, |s| s.notice().is_some());
        // The menu of another folder in the same view pastes into it, not
        // into the folder shown, where the cut folders already are.
        let at = entry_at(&mut rt, "Archive");
        right_click(&mut rt, at);
        assert_eq!(
            rt.state.menu.as_ref().unwrap().enabled("Paste into folder"),
            Some(true)
        );
        click_menu_row(&mut rt, "Paste into folder");
        let archive = dir.path().join("Archive");
        until(&mut rt, |_| {
            archive.join("Documents").is_dir() && archive.join("Pictures").is_dir()
        });
        assert!(!dir.path().join("Documents").exists());
    }

    #[test]
    fn the_chooser_opens_the_file_with_the_application_chosen_and_keeps_it() {
        use rustphin_view::{app_chooser::AppChooser, menu::AppChoice};
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let app = |id: &str| AppChoice {
            id: id.into(),
            name: id.into(),
            icon: None,
        };
        let path = dir.path().join("notes.txt");
        let state = AppChooser::new(
            "notes.txt".into(),
            "Plain text document".into(),
            vec![app("kate"), app("kwrite")],
            vec![app("kate"), app("kwrite"), app("gimp")],
            false,
        );
        rt.update(|s, _| {
            s.chooser = Some(crate::chooser::Chooser::over(
                path.clone(),
                "text/plain",
                state,
            ))
        });
        rt.frame(1.0 / 60.0);
        let words = shown_texts(&rt);
        assert!(
            words.contains(&"kwrite".to_owned()) && words.contains(&"gimp".to_owned()),
            "{words:?}"
        );
        click(&mut rt, "chooser/app/kwrite");
        click(&mut rt, "chooser/remember");
        click(&mut rt, "chooser/accept");
        assert!(rt.state.chooser.is_none());
        assert_eq!(
            rt.state.launched,
            vec![
                crate::launch::Launch::Default {
                    mime: "text/plain".into(),
                    app: "kwrite".into()
                },
                crate::launch::Launch::Open {
                    path,
                    app: Some("kwrite".into())
                },
            ]
        );
    }

    /// A start window on `dir` restoring the session kept in `file`.
    fn restoring(
        dir: &std::path::Path,
        file: std::path::PathBuf,
        settings: Option<(&str, &str)>,
    ) -> Runtime<Ui> {
        let mut ui = Ui::with_store(dir.to_owned(), Store::new(Loaded::default()));
        if let Some((key, value)) = settings {
            crate::settings::set(
                key,
                value,
                &mut rustphin_view::settings_form::Facts::default(),
                None,
            );
        }
        ui.restore(dir.to_owned(), Some(file));
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = Runtime::new(ui, view, (900.0, 600.0), env);
        rt.update(|s, _| setup(s, std::sync::Arc::new(|| {})));
        rt
    }

    #[test]
    fn the_start_window_restores_the_saved_tabs_and_saves_them_as_they_change() {
        let (dir, _) = window();
        let file = dir.path().join("session.toml");
        let session = rustphin_view::session::Session::folders(vec![
            dir.path().join("Documents"),
            dir.path().join("Pictures"),
        ]);
        fs::write(&file, session.to_toml().unwrap()).unwrap();
        let mut rt = restoring(dir.path(), file.clone(), None);
        assert_eq!(rt.state.tabs.workspace().len(), 2);
        until(&mut rt, |s| {
            s.pane().location() == Some(dir.path().join("Documents"))
        });
        // A third tab is saved.
        key(&mut rt, Key::Command('t'), ctrl());
        until(&mut rt, |_| {
            fs::read_to_string(&file)
                .ok()
                .and_then(|text| rustphin_view::session::Session::parse(&text).ok())
                .is_some_and(|saved| saved.tabs.len() == 3)
        });
    }

    #[test]
    fn a_damaged_session_is_kept_and_settings_can_start_at_home() {
        let (dir, _) = window();
        let file = dir.path().join("session.toml");
        fs::write(&file, "this is not toml [[[").unwrap();
        let mut rt = restoring(dir.path(), file.clone(), None);
        assert!(
            rt.state.notice().is_some_and(|(_, error)| error),
            "it says so"
        );
        key(&mut rt, Key::Command('t'), ctrl());
        until(&mut rt, |s| s.tabs.workspace().len() == 2);
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "this is not toml [[[",
            "kept as it is"
        );
        // Start in the home folder: the saved tabs are not opened.
        let saved = rustphin_view::session::Session::folders(vec![
            dir.path().join("Documents"),
            dir.path().join("Pictures"),
        ]);
        fs::write(&file, saved.to_toml().unwrap()).unwrap();
        let rt = restoring(dir.path(), file, Some(("start", "home")));
        assert_eq!(rt.state.tabs.workspace().len(), 1);
    }

    #[test]
    fn a_restored_remote_tab_waits_for_its_mount_and_stays_remote() {
        use rustphin_platform::remote::RemoteAddress;
        use rustphin_view::{
            location::Location,
            session::{Session, SessionTab},
        };
        let (dir, _) = window();
        let file = dir.path().join("session.toml");
        let remote = RemoteAddress::parse("sftp://host/srv").unwrap();
        let session = Session::new(
            vec![
                SessionTab {
                    panes: vec![Location::Folder(dir.path().join("Documents"))],
                    active_pane: 0,
                },
                SessionTab {
                    panes: vec![Location::Remote(remote.clone())],
                    active_pane: 0,
                },
            ],
            0,
        );
        fs::write(&file, session.to_toml().unwrap()).unwrap();
        let mut rt = restoring(dir.path(), file.clone(), None);
        assert!(matches!(
            rt.state.launched.as_slice(),
            [crate::launch::Launch::RemotePane { address, .. }] if *address == remote
        ));
        // A change saves the remote tab as remote, not as the home folder.
        rt.update(|s, _| s.tabs.open(dir.path().join("Pictures"), false));
        until(&mut rt, |_| {
            fs::read_to_string(&file)
                .ok()
                .and_then(|text| Session::parse(&text).ok())
                .is_some_and(|saved| {
                    saved.tabs.len() == 3
                        && saved.tabs[2].panes == vec![Location::Remote(remote.clone())]
                })
        });
    }

    #[test]
    fn closing_keeps_the_window_s_size_for_the_next_window() {
        let (_dir, mut rt) = window();
        rt.frame(1.0 / 60.0);
        rt.update(closing);
        let kept = crate::prefs::with(|store| store.window_size());
        assert_eq!((kept.width, kept.height, kept.maximised), (900, 600, false));
    }

    #[test]
    fn closing_several_tabs_asks_first_when_settings_say_so() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        // One tab: no question.
        rt.update(crate::chrome::close);
        assert_eq!(rt.shell_request, Some(rune::Shell::Close));
        rt.shell_request = None;
        key(&mut rt, Key::Command('t'), ctrl());
        crate::settings::set(
            "ask-close",
            "true",
            &mut rustphin_view::settings_form::Facts::default(),
            None,
        );
        rt.update(crate::chrome::close);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.shell_request, None, "it asks first");
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.role == "dialog" && !e.exiting)
        );
        press_key(&mut rt, Key::Enter);
        rt.update(|s, tx| {
            poll(s, 0.0, tx);
        });
        assert_eq!(rt.shell_request, Some(rune::Shell::Close));
    }

    /// Installs service menus from fixture files: `(name, entry keys,
    /// action names)`, each action running `run %F`.
    fn install_services(menus: &[(&str, &str, &[&str])]) {
        use std::os::unix::fs::PermissionsExt as _;
        let data = tempfile::tempdir().unwrap();
        let folder = data.path().join("kio/servicemenus");
        fs::create_dir_all(&folder).unwrap();
        for (name, entry, actions) in menus {
            let mut text = format!("[Desktop Entry]\n{entry}\nActions={}\n", actions.join(";"));
            for action in *actions {
                text.push_str(&format!(
                    "[Desktop Action {action}]\nName={action}\nExec=run %F\n"
                ));
            }
            let path = folder.join(format!("{name}.desktop"));
            fs::write(&path, text).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        // As the system's database has it.
        fs::create_dir_all(data.path().join("mime")).unwrap();
        fs::write(
            data.path().join("mime/subclasses"),
            "text/x-shellscript application/x-executable\n",
        )
        .unwrap();
        crate::services::install(rustphin_platform::service_menus::ServiceMenus::load(&[
            data.path().to_owned(),
        ]));
    }

    #[test]
    fn a_service_action_in_actions_runs_on_the_selection() {
        install_services(&[
            ("count", "MimeType=inode/directory;", &["Count"]),
            (
                "top",
                "MimeType=inode/directory;\nX-KDE-Priority=TopLevel",
                &["Here"],
            ),
            ("picture", "MimeType=image/png;", &["Rotate"]),
        ]);
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let at = entry_at(&mut rt, "Documents");
        right_click(&mut rt, at);
        assert_eq!(
            menu_labels(&rt)[..5],
            ["Open", "Add to Places", "Here", "Actions", ""]
        );
        rt.update(|s, _| s.menu.as_mut().unwrap().open_submenu("Actions"));
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        click_menu_row(&mut rt, "Count");
        assert_eq!(
            rt.state.launched,
            vec![crate::launch::Launch::Service {
                id: "count.desktop:Count".into(),
                files: vec![dir.path().join("Documents")],
            }]
        );
    }

    fn click_menu_row(rt: &mut Runtime<Ui>, name: &str) {
        let [x, y, w, h] = rt
            .elements()
            .into_iter()
            .find(|e| e.role == "menuitem" && !e.exiting && e.label.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("no menu row {name}"))
            .rect;
        rt.pointer_move(x + w / 2.0, y + h / 2.0);
        rt.pointer_down(x + w / 2.0, y + h / 2.0);
        rt.pointer_up(x + w / 2.0, y + h / 2.0);
        rt.frame(1.0 / 60.0);
    }

    #[test]
    fn a_submenu_inside_actions_opens_in_the_window_and_runs() {
        install_services(&[(
            "send",
            "MimeType=inode/directory;\nX-KDE-Submenu=Send to",
            &["Phone"],
        )]);
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        select_named(&mut rt, "Documents");
        rt.update(|s, _| {
            let at = s.tabs.active_at();
            // Where Actions fits beside the menu and a third level does not.
            crate::menu::open(s, at, 300.0, 100.0, true);
            s.menu.as_mut().unwrap().open_submenu("Actions");
        });
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        click_menu_row(&mut rt, "Send to");
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let [x, y, w, h] = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("menu/nested"))
            .unwrap()
            .rect;
        assert!(
            x >= 0.0 && x + w <= 900.0 && y >= 0.0 && y + h <= 600.0,
            "{:?}",
            [x, y, w, h]
        );
        click_menu_row(&mut rt, "Phone");
        assert_eq!(
            rt.state.launched,
            vec![crate::launch::Launch::Service {
                id: "send.desktop:Phone".into(),
                files: vec![dir.path().join("Documents")],
            }]
        );
    }

    #[test]
    fn a_file_whose_name_tells_nothing_is_looked_into_before_its_menu_opens() {
        install_services(&[(
            "konsole",
            "MimeType=application/x-executable;",
            &["Run In Konsole"],
        )]);
        let (dir, mut rt) = window();
        fs::write(dir.path().join("runme"), "#!/bin/sh\n").unwrap();
        until(&mut rt, |s| s.pane().status().starts_with("4 items"));
        select_named(&mut rt, "runme");
        rt.update(|s, _| {
            let at = s.tabs.active_at();
            crate::menu::open(s, at, 100.0, 100.0, true);
            assert!(s.menu.is_none(), "no rows arrive under the pointer later");
        });
        until(&mut rt, |s| s.menu.is_some());
        assert!(menu_labels(&rt).iter().any(|label| label == "Actions"));
    }

    #[test]
    fn a_waiting_menu_is_dropped_once_the_selection_moves() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        select_named(&mut rt, "notes.txt");
        let asked = crate::menu::Asked::now(&rt.state, rt.state.tabs.active_at(), 0);
        assert!(asked.holds(&rt.state));
        select_named(&mut rt, "Documents");
        assert!(!asked.holds(&rt.state), "another entry is selected");
    }

    #[test]
    fn a_waiting_menu_is_dropped_once_another_is_asked_for() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        select_named(&mut rt, "notes.txt");
        let asked = crate::menu::Asked::now(&rt.state, rt.state.tabs.active_at(), 0);
        rt.update(|s, _| s.services_asked += 1);
        assert!(!asked.holds(&rt.state));
    }

    #[test]
    fn an_action_switched_off_in_settings_leaves_the_next_menu() {
        install_services(&[("count", "MimeType=inode/directory;", &["Count"])]);
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        crate::settings::show_service("count.desktop:Count", false, None);
        let at = entry_at(&mut rt, "Documents");
        right_click(&mut rt, at);
        assert!(!menu_labels(&rt).iter().any(|label| label == "Actions"));
    }

    #[test]
    fn actions_opens_settings_at_the_context_menu_page() {
        install_services(&[("count", "MimeType=inode/directory;", &["Count"])]);
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let at = entry_at(&mut rt, "Documents");
        right_click(&mut rt, at);
        rt.update(|s, _| s.menu.as_mut().unwrap().open_submenu("Actions"));
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        click_menu_row(&mut rt, "Context menu settings\u{2026}");
        assert_eq!(
            rt.state.launched,
            vec![crate::launch::Launch::SettingsPage(
                rustphin_view::settings_form::Page::ContextMenu
            )]
        );
    }

    /// A menu row's rectangle, once still.
    fn menu_row(rt: &mut Runtime<Ui>, name: &str) -> [f32; 4] {
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        rt.elements()
            .into_iter()
            .find(|e| {
                e.role == "menuitem"
                    && !e.exiting
                    && e.label
                        .as_deref()
                        .is_some_and(|label| label.starts_with(name))
            })
            .unwrap_or_else(|| panic!("no menu row {name}"))
            .rect
    }

    /// W-193: the last row of a file's and a folder's menu was past twelve
    /// rows, out of sight with nothing saying the menu scrolled.
    #[test]
    fn properties_shows_without_scrolling_wherever_the_menu_opens() {
        install_services(&[(
            "count",
            "MimeType=inode/directory;application/octet-stream;text/plain;",
            &["Count"],
        )]);
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        for name in ["Documents", "notes.txt"] {
            select_named(&mut rt, name);
            for pointer in [40.0, 200.0, 300.0, 590.0] {
                rt.update(|s, _| {
                    let at = s.tabs.active_at();
                    crate::menu::open(s, at, 300.0, pointer, true);
                });
                until(&mut rt, |s| s.menu.is_some());
                let [_, y, _, h] = menu_row(&mut rt, "Properties");
                let [_, top, _, height] = rt
                    .elements()
                    .into_iter()
                    .find(|e| e.key.as_deref() == Some("menu/rows") && !e.exiting)
                    .unwrap()
                    .rect;
                assert!(
                    y >= top && y + h <= top + height && y + h <= 600.0,
                    "{name} at {pointer}: Properties at {y}, shown {top} to {}",
                    top + height
                );
                rt.update(|s, _| s.menu = None);
                rt.settle_all();
                rt.frame(1.0 / 60.0);
            }
        }
    }

    #[test]
    fn empty_space_offers_the_shown_folder_s_properties_whatever_is_selected() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        select_named(&mut rt, "notes.txt");
        rt.update(|s, _| {
            let at = s.tabs.active_at();
            crate::menu::open(s, at, 400.0, 300.0, false);
        });
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        click_menu_row(&mut rt, "Properties");
        assert_eq!(
            rt.state.launched,
            vec![crate::launch::Launch::Properties(dir.path().to_owned())]
        );
    }

    /// A long menu's keyboard row scrolls into view (seen in W-180d: Up
    /// from Open landed on Properties, out of sight under the twelve rows
    /// shown). Taller than the window, so it still scrolls since W-193.
    #[test]
    fn the_keyboard_s_row_in_a_long_menu_is_scrolled_into_view() {
        install_services(&[(
            "one",
            "MimeType=inode/directory;\nX-KDE-Priority=TopLevel",
            &[
                "A1", "A2", "A3", "A4", "A5", "A6", "A7", "A8", "A9", "A10", "A11", "A12",
            ],
        )]);
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let at = entry_at(&mut rt, "Documents");
        right_click(&mut rt, at);
        rt.settle_all();
        rt.key(KeyEvent {
            key: Key::Up,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        let [_, y, _, h] = menu_row(&mut rt, "Properties");
        let [_, top, _, height] = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("menu/rows"))
            .unwrap()
            .rect;
        assert!(
            y >= top - 1.0 && y + h <= top + height + 1.0,
            "Properties at {y}, shown {top} to {}",
            top + height
        );
    }

    #[test]
    fn a_submenu_of_a_scrolled_menu_is_level_with_its_row() {
        // Enough to scroll in this window, and a submenu far enough from
        // its bottom to stand level with its row.
        install_services(&[
            (
                "many",
                "MimeType=inode/directory;\nX-KDE-Priority=TopLevel",
                &[
                    "A1", "A2", "A3", "A4", "A5", "A6", "A7", "A8", "A9", "A10", "A11", "A12",
                ],
            ),
            ("count", "MimeType=inode/directory;", &["Count"]),
        ]);
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        select_named(&mut rt, "Documents");
        rt.update(|s, _| {
            let at = s.tabs.active_at();
            crate::menu::open(s, at, 100.0, 20.0, true);
        });
        rt.settle_all();
        let press = |rt: &mut Runtime<Ui>, key: Key| {
            rt.key(KeyEvent {
                key,
                mods: Mods::default(),
            });
            rt.frame(1.0 / 60.0);
            rt.settle_all();
            rt.frame(1.0 / 60.0);
        };
        // Up from the end, which scrolls the menu, to Actions, Right into it.
        for _ in 0..40 {
            press(&mut rt, Key::Up);
            if rt.state.menu.as_ref().and_then(|menu| menu.highlighted()) == Some("Actions") {
                break;
            }
        }
        press(&mut rt, Key::Right);
        let [_, row, _, _] = menu_row(&mut rt, "Actions");
        let [_, sub, _, _] = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("menu/sub"))
            .unwrap()
            .rect;
        assert!(
            (sub - row).abs() < 24.0,
            "submenu at {sub}, its row at {row}"
        );
    }

    #[test]
    fn the_keyboard_s_row_in_a_long_list_is_scrolled_into_view() {
        let (_dir, mut rt) = big_window(100, (900.0, 600.0));
        until(&mut rt, |s| s.pane().status().starts_with("100 items"));
        rt.settle_all();
        key(&mut rt, Key::End, Mods::default());
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let shown = rt
            .elements()
            .into_iter()
            .find(|e| e.role == "listitem" && e.label.as_deref() == Some("file0099.txt"));
        assert!(
            shown.is_some_and(|row| row.rect[1] + row.rect[3] <= 600.0),
            "the last file is in view"
        );
    }

    #[test]
    fn a_new_folder_far_from_the_rows_shown_comes_into_view_with_its_name_field_focused() {
        let (_dir, mut rt) = big_window(300, (900.0, 600.0));
        until(&mut rt, |s| s.pane().status().starts_with("300 items"));
        key(&mut rt, Key::End, Mods::default());
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        rt.update(|s, tx| {
            let action = rustphin_view::commands::parse("new-folder").unwrap();
            crate::commands::run(s, action, tx);
        });
        // Folders sort first: the new one is far above the last file.
        until(&mut rt, |s| s.pane().rename.is_some());
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let field = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref().is_some_and(|k| k.ends_with("/rename")));
        assert!(
            field.is_some_and(|e| e.focused && e.rect[1] >= 0.0 && e.rect[1] < 600.0),
            "the name field is in view and focused"
        );
    }

    #[test]
    fn the_keyboard_s_icon_in_a_long_folder_is_scrolled_into_view_and_back() {
        let (_dir, mut rt) = big_window(300, (900.0, 600.0));
        until(&mut rt, |s| s.pane().status().starts_with("300 items"));
        rt.update(|s, _| {
            s.pane_mut()
                .set_mode(rustphin_view::layout::ViewMode::Icons)
        });
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        for (pressed, name) in [(Key::End, "file0299.txt"), (Key::Home, "file0000.txt")] {
            key(&mut rt, pressed, Mods::default());
            rt.settle_all();
            rt.frame(1.0 / 60.0);
            let shown = rt
                .elements()
                .into_iter()
                .find(|e| e.role == "listitem" && e.label.as_deref() == Some(name));
            assert!(
                shown.is_some_and(|cell| cell.rect[1] >= 0.0 && cell.rect[1] < 600.0),
                "{name} is in view"
            );
        }
    }

    #[test]
    fn the_keyboard_s_row_in_the_palette_is_scrolled_into_view() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        open_palette(&mut rt);
        until(&mut rt, |s| {
            s.palette.as_ref().is_some_and(|p| !p.results().is_empty())
        });
        rt.settle_all();
        for _ in 0..12 {
            rt.key(KeyEvent {
                key: Key::Down,
                mods: Mods::default(),
            });
            rt.frame(1.0 / 60.0);
        }
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let [_, top, _, height] = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("palette/list"))
            .unwrap()
            .rect;
        let row = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("12"))
            .map(|e| e.rect);
        assert!(
            row.is_some_and(|[_, y, _, h]| y >= top - 1.0 && y + h <= top + height + 1.0),
            "row 12 at {row:?}, shown {top} to {}",
            top + height
        );
    }

    #[test]
    fn the_palette_runs_a_matching_service_action() {
        install_services(&[("count", "MimeType=inode/directory;", &["Count"])]);
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        select_named(&mut rt, "Documents");
        open_palette(&mut rt);
        type_text(&mut rt, "actions count");
        until(&mut rt, |s| {
            s.palette
                .as_ref()
                .is_some_and(|p| p.chosen_label() == Some("Actions: Count"))
        });
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert_eq!(
            rt.state.launched,
            vec![crate::launch::Launch::Service {
                id: "count.desktop:Count".into(),
                files: vec![dir.path().join("Documents")],
            }]
        );
    }

    /// A window `size` over `files` (name, bytes), the type database read.
    fn preview_window(
        files: &[(&str, &[u8])],
        size: (f32, f32),
    ) -> (tempfile::TempDir, Runtime<Ui>) {
        let dir = tempfile::tempdir().unwrap();
        for (name, bytes) in files {
            fs::write(dir.path().join(name), bytes).unwrap();
        }
        let ui = Ui::with_store(dir.path().to_owned(), Store::new(Loaded::default()));
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = Runtime::new(ui, view, size, env);
        rt.update(|s, _| setup(s, std::sync::Arc::new(|| {})));
        let count = files.len();
        until(&mut rt, |s| {
            crate::types::get().is_some() && s.pane().snapshot().is_some_and(|l| l.len() == count)
        });
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        (dir, rt)
    }

    /// Selects `name` and presses Space on it.
    fn preview_of(rt: &mut Runtime<Ui>, name: &str) {
        select_named(rt, name);
        key(rt, Key::Text(" ".into()), Mods::default());
        assert!(rt.state.preview.is_some(), "Space opens the preview");
        rt.settle_all();
        rt.frame(1.0 / 60.0);
    }

    /// A key to what has the keyboard: the card, while it is open.
    fn preview_key(rt: &mut Runtime<Ui>, pressed: Key) {
        rt.key(KeyEvent {
            key: pressed,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        rt.settle_all();
        rt.frame(1.0 / 60.0);
    }

    fn words_shown(rt: &Runtime<Ui>) -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text)
            .collect()
    }

    /// Runs the window until words starting `wanted` are shown.
    fn until_said(rt: &mut Runtime<Ui>, wanted: &str) {
        let start = Instant::now();
        // A count still running ("0 B…", on a loaded machine) is not yet it.
        while !words_shown(rt)
            .iter()
            .any(|words| words.starts_with(wanted) && !words.ends_with('\u{2026}'))
        {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "no {wanted:?} in {:?}",
                words_shown(rt)
            );
            rt.update(|s, tx| {
                poll(s, 0.0, tx);
            });
            rt.settle_all();
            rt.frame(1.0 / 60.0);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn png_of(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&vec![200; (width * height * 4) as usize])
            .unwrap();
        writer.finish().unwrap();
        bytes
    }

    /// A window on the files `names` alone.
    fn files_window(names: &[&str]) -> (tempfile::TempDir, Runtime<Ui>) {
        let files: Vec<(&str, &[u8])> = names.iter().map(|&name| (name, &b"x"[..])).collect();
        preview_window(&files, (900.0, 600.0))
    }

    #[test]
    fn select_by_pattern_counts_as_it_is_typed_and_selects_whole_names() {
        let (dir, mut rt) = files_window(&["a.jpg", "a.jpg.part", "b.JPG", "c.txt"]);
        key(&mut rt, Key::Command('s'), ctrl());
        rt.update(|s, tx| {
            poll(s, 0.0, tx);
        });
        rt.frame(1.0 / 60.0);
        until_typing(&mut rt, "select/pattern");
        type_text(&mut rt, "*.png");
        until_said(&mut rt, "No name here matches.");
        press_key(&mut rt, Key::Enter);
        assert!(rt.state.dialogs.open.is_some(), "nothing to select yet");
        for _ in 0..3 {
            press_key(&mut rt, Key::Backspace);
        }
        type_text(&mut rt, "jpg");
        until_said(&mut rt, "Selects 2 of 4 entries.");
        press_key(&mut rt, Key::Enter);
        assert!(rt.state.dialogs.open.is_none());
        let path = |name: &str| dir.path().join(name);
        assert_eq!(
            crate::pane_ops::selected_paths(&rt.state),
            [path("a.jpg"), path("b.JPG")]
        );
        assert_eq!(rt.state.pane().focus_row(), Some(0));
    }

    #[test]
    fn tab_while_renaming_keeps_the_name_and_goes_on_to_the_next_entry() {
        let (dir, mut rt) = files_window(&["a.txt", "b.txt", "c.txt"]);
        let renaming = |rt: &Runtime<Ui>| {
            let name = rt.state.pane().state().renaming();
            name.map(|name| String::from_utf8_lossy(name).into_owned())
        };
        let type_name = |rt: &mut Runtime<Ui>, name: &str| {
            until_typing(rt, "/rename");
            // The name before the extension is selected.
            type_text(rt, name);
        };
        select_named(&mut rt, "a.txt");
        key(&mut rt, Key::Function(2), Mods::default());
        rt.frame(1.0 / 60.0);
        // It sorts last once renamed, and the field stays on "b.txt".
        type_name(&mut rt, "z");
        press_key(&mut rt, Key::Tab);
        assert_eq!(renaming(&rt).as_deref(), Some("b.txt"));
        until(&mut rt, |s| {
            s.pane().id_of("z.txt").is_some() && s.pane().id_of("a.txt").is_none()
        });
        assert_eq!(renaming(&rt).as_deref(), Some("b.txt"));
        assert_eq!(
            crate::pane_ops::selected_paths(&rt.state),
            [dir.path().join("b.txt")]
        );
        type_name(&mut rt, "bb");
        press_key(&mut rt, Key::Down);
        assert_eq!(renaming(&rt).as_deref(), Some("c.txt"));
        until(&mut rt, |s| s.pane().id_of("bb.txt").is_some());
        // Unchanged, back, then a name that cannot be used stays open.
        until_typing(&mut rt, "/rename");
        key_with_shift_tab(&mut rt);
        assert_eq!(renaming(&rt).as_deref(), Some("bb.txt"));
        type_name(&mut rt, "x/y");
        press_key(&mut rt, Key::Tab);
        assert_eq!(renaming(&rt).as_deref(), Some("bb.txt"));
        press_key(&mut rt, Key::Escape);
        // The last entry: the field closes.
        select_named(&mut rt, "z.txt");
        key(&mut rt, Key::Function(2), Mods::default());
        rt.frame(1.0 / 60.0);
        type_name(&mut rt, "end");
        press_key(&mut rt, Key::Tab);
        assert_eq!(renaming(&rt), None);
        until(&mut rt, |_| dir.path().join("end.txt").exists());
        for name in ["bb.txt", "c.txt", "end.txt"] {
            assert!(dir.path().join(name).exists(), "{name}");
        }
    }

    fn key_with_shift_tab(rt: &mut Runtime<Ui>) {
        rt.key(KeyEvent {
            key: Key::Tab,
            mods: Mods {
                shift: true,
                ..Mods::default()
            },
        });
        rt.frame(1.0 / 60.0);
    }

    /// A clipboard that holds a screenshot.
    struct Screenshot;

    impl rustphin_platform::clipboard::FileClipboard for Screenshot {
        fn write(
            &self,
            _: &rustphin_platform::clipboard::FileClip,
        ) -> Result<(), rustphin_platform::clipboard::ClipboardError> {
            Ok(())
        }
        fn read(
            &self,
        ) -> Result<
            Option<rustphin_platform::clipboard::FileClip>,
            rustphin_platform::clipboard::ClipboardError,
        > {
            Ok(None)
        }
        fn has_image(&self) -> bool {
            true
        }
        fn image(
            &self,
        ) -> Result<
            Option<rustphin_platform::clipboard::Image>,
            rustphin_platform::clipboard::ClipboardError,
        > {
            Ok(Some(rustphin_platform::clipboard::Image {
                extension: "png",
                bytes: b"pixels".to_vec(),
            }))
        }
        fn clear(&self) -> Result<(), rustphin_platform::clipboard::ClipboardError> {
            Ok(())
        }
        fn watch(
            &self,
            _: Box<dyn Fn() + Send>,
        ) -> Option<rustphin_platform::clipboard::WatchGuard> {
            None
        }
        fn is_shared(&self) -> bool {
            true
        }
    }

    /// W-282: a picture on the clipboard is pasted as a file, under a free
    /// name, and selected.
    #[test]
    fn a_screenshot_is_pasted_as_a_file_and_selected() {
        let (dir, mut rt) = window();
        let trash = dir.path().join(".trash");
        crate::hub::install_with(trash, std::sync::Arc::new(Screenshot));
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        until(&mut rt, |_| {
            crate::hub::with(|hub| hub.board.can_paste() && !hub.board.can_link())
        });
        for name in ["Pasted image.png", "Pasted image 2.png"] {
            key(&mut rt, Key::Command('v'), ctrl());
            until(&mut rt, |s| {
                s.pane().selected_paths() == [dir.path().join(name)]
            });
            assert_eq!(fs::read(dir.path().join(name)).unwrap(), b"pixels");
        }
    }

    /// W-284: links to the copied files, from the menu of empty space.
    #[test]
    fn copied_files_are_pasted_as_links_and_selected() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        select_named(&mut rt, "notes.txt");
        key(&mut rt, Key::Command('c'), ctrl());
        until(&mut rt, |_| crate::hub::with(|hub| hub.board.can_link()));
        rt.update(|s, tx| {
            let action = rustphin_view::commands::parse("paste-link").unwrap();
            crate::commands::run(s, action, tx);
        });
        let link = dir.path().join("Link to notes.txt");
        until(&mut rt, |s| s.pane().selected_paths() == [link.clone()]);
        assert_eq!(fs::read_link(&link).unwrap(), dir.path().join("notes.txt"));
        assert!(crate::hub::with(|hub| hub.board.can_link()), "still copied");
    }

    /// W-283: Ctrl+N opens a window on the folder shown, as Dolphin does.
    #[test]
    fn ctrl_n_opens_a_window_on_the_folder_shown() {
        use rustphin_view::{location::Location, workspace::PaneStart};
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        run_window(&mut rt, WindowCommand::ToggleSplit);
        let pictures = dir.path().join("Pictures");
        rt.update(|s, _| s.pane_mut().open(pictures.clone()));
        until(&mut rt, |s| s.pane().location() == Some(pictures.clone()));
        key(&mut rt, Key::Command('n'), ctrl());
        let [crate::launch::Launch::Window(tab)] = rt.state.launched.as_slice() else {
            panic!("{:?}", rt.state.launched);
        };
        assert_eq!(tab.panes, [PaneStart::At(Location::Folder(pictures))]);
        assert!(
            rt.state.tabs.workspace().active().is_split(),
            "this one stays"
        );
    }

    #[test]
    fn a_split_tab_is_duplicated_then_moved_to_a_window_of_its_own() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        run_window(&mut rt, WindowCommand::MoveTabToNewWindow);
        assert_eq!(rt.state.tabs.workspace().len(), 1, "the only tab stays");
        assert!(rt.state.launched.is_empty());
        run_window(&mut rt, WindowCommand::ToggleSplit);
        let pictures = dir.path().join("Pictures");
        rt.update(|s, _| s.pane_mut().open(pictures.clone()));
        until(&mut rt, |s| s.pane().location() == Some(pictures.clone()));
        run_window(&mut rt, WindowCommand::DuplicateTab);
        until(&mut rt, |s| s.pane().location() == Some(pictures.clone()));
        let workspace = rt.state.tabs.workspace();
        assert_eq!((workspace.len(), workspace.active_index()), (2, 1));
        assert!(workspace.active().is_split());
        run_window(&mut rt, WindowCommand::MoveTabToNewWindow);
        let workspace = rt.state.tabs.workspace();
        assert_eq!(workspace.len(), 1);
        assert!(!workspace.can_reopen(), "a moved tab is not a closed one");
        let [crate::launch::Launch::Window(tab)] = rt.state.launched.as_slice() else {
            panic!("{:?}", rt.state.launched);
        };
        // The new window shows the same two folders, the same one active.
        let moved = Ui::with_tab(tab.clone(), PathBuf::from("/"), None);
        let starts: Vec<_> = moved.tabs.workspace().active().panes().iter().collect();
        let folder = |path: PathBuf| {
            rustphin_view::workspace::PaneStart::At(rustphin_view::location::Location::Folder(path))
        };
        assert_eq!(starts[0].start(), &folder(dir.path().to_owned()));
        assert_eq!(starts[1].start(), &folder(pictures));
        assert_eq!(moved.tabs.workspace().active().active_pane(), 1);
    }

    #[test]
    fn a_tab_s_menu_acts_on_that_tab_and_not_on_the_active_one() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        rt.update(|s, _| s.tabs.open(dir.path().join("Pictures"), true));
        until(&mut rt, |s| s.title == "Pictures");
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let first = rt.state.tabs.workspace().tab(0).unwrap().key();
        rt.update(|s, _| crate::menu::open_tab(s, first, 60.0, 60.0));
        rt.frame(1.0 / 60.0);
        assert_eq!(
            rt.state.menu.as_ref().unwrap().labels(),
            ["Duplicate tab", "Move to new window", "", "Close tab"]
        );
        press_key(&mut rt, Key::Down);
        press_key(&mut rt, Key::Enter);
        assert_eq!(rt.state.tabs.workspace().len(), 1);
        assert_eq!(rt.state.launched.len(), 1);
        assert!(rt.state.tabs.workspace().row_of(first).is_none());
    }

    /// The words of the Disk Usage dialog's rows or areas, in their order.
    fn usage_entries(rt: &Runtime<Ui>) -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter(|e| e.role == "option" && !e.exiting)
            .filter_map(|e| e.label)
            .collect()
    }

    /// A window with Disk Usage measured, over: `film` (300 kB) and, in
    /// folders, `music/album/song` (200 kB) and the hidden `.cache/big` (1 MB).
    fn usage_window() -> (tempfile::TempDir, Runtime<Ui>) {
        use rustphin_view::commands::{Action, PaneCommand};

        let (dir, mut rt) = preview_window(&[("film", &[7; 300_000])], (900.0, 600.0));
        fs::create_dir_all(dir.path().join("music/album")).unwrap();
        fs::write(dir.path().join("music/album/song"), [7; 200_000]).unwrap();
        fs::create_dir(dir.path().join(".cache")).unwrap();
        fs::write(dir.path().join(".cache/big"), vec![7; 1_000_000]).unwrap();
        // Some filesystems give files their blocks only then.
        for file in ["film", "music/album/song", ".cache/big"] {
            fs::File::open(dir.path().join(file))
                .unwrap()
                .sync_all()
                .unwrap();
        }
        rt.update(|s, tx| {
            s.pane_mut().clear_selection();
            crate::commands::run(s, Action::Pane(PaneCommand::DiskUsage), tx);
        });
        until(&mut rt, |s| {
            s.disk_usage
                .as_ref()
                .is_some_and(crate::disk_usage::Usage::complete)
        });
        (dir, rt)
    }

    #[test]
    fn disk_usage_ranks_a_folder_and_goes_in_and_out_by_keyboard() {
        let (_dir, mut rt) = usage_window();
        assert_eq!(usage_entries(&rt), [".cache", "film", "music"]);
        press_key(&mut rt, Key::End);
        press_key(&mut rt, Key::Enter);
        until_said(&mut rt, "album: ");
        assert_eq!(usage_entries(&rt), ["album"]);
        press_key(&mut rt, Key::Backspace);
        until_said(&mut rt, "music: ");
        assert_eq!(
            usage_entries(&rt),
            [".cache", "film", "music"],
            "the folder it came from is selected again"
        );
        // Enter on a file does nothing.
        press_key(&mut rt, Key::Up);
        press_key(&mut rt, Key::Enter);
        until_said(&mut rt, "film: ");
        press_key(&mut rt, Key::Escape);
        assert!(rt.state.disk_usage.is_none());
    }

    /// I-06: Disk Usage could only show an entry in its folder.
    #[test]
    fn disk_usage_moves_an_entry_to_the_trash_and_counts_without_it() {
        let (dir, mut rt) = usage_window();
        press_key(&mut rt, Key::End);
        until_said(&mut rt, "music: ");
        until(&mut rt, |s| s.disk_usage.as_ref().unwrap().complete());
        press_key(&mut rt, Key::Delete);
        until(&mut rt, |_| !dir.path().join("music").exists());
        until_said(&mut rt, "film: ");
        assert_eq!(usage_entries(&rt), [".cache", "film"]);
        run_window(&mut rt, WindowCommand::Undo);
        until(&mut rt, |_| dir.path().join("music/album").exists());
    }

    #[test]
    fn disk_usage_shows_a_hidden_entry_selected_in_its_folder() {
        let (dir, mut rt) = usage_window();
        press_key(&mut rt, Key::Enter);
        until_said(&mut rt, "big: ");
        press_button(&mut rt, "Up");
        until_said(&mut rt, ".cache: ");
        press_button(&mut rt, "Show in Folder");
        assert!(rt.state.disk_usage.is_none());
        until(&mut rt, |s| {
            crate::pane_ops::selected_paths(s) == [dir.path().join(".cache")]
        });
    }

    #[test]
    fn disk_usage_stays_at_the_largest_entry_while_folders_grow() {
        use rustphin_core::{FolderCount, FolderTotal};
        use rustphin_platform::disk_usage::{Part, PartKind};
        use rustphin_view::disk_usage::Tally;

        let (_dir, mut rt) = usage_window();
        let parts = (0..100)
            .map(|n| Part {
                name: format!("d{n:02}").into_bytes(),
                kind: PartKind::Folder,
                bytes: 0,
            })
            .collect();
        let mut tally = Tally::new(parts, 0);
        for id in [None, Some(60), Some(80), Some(99)] {
            if let Some(id) = id {
                let total = FolderTotal {
                    bytes: 1000 * u64::from(id),
                    ..FolderTotal::default()
                };
                tally.count(&[(id, FolderCount::Counted(total))]);
            }
            let ranking = tally.ranking(false);
            rt.update(|s, tx| {
                s.disk_usage.as_mut().unwrap().show(Ok(ranking));
                poll(s, 0.0, tx);
            });
            rt.settle_all();
            rt.frame(1.0 / 60.0);
        }
        let [_, top, ..] = rt
            .elements()
            .into_iter()
            .find(|e| e.role == "listbox" && !e.exiting)
            .unwrap()
            .rect;
        let first = rt
            .elements()
            .into_iter()
            .find(|e| e.role == "option" && e.label.as_deref() == Some("d99"))
            .unwrap();
        assert!((first.rect[1] - top).abs() < 1.0, "{:?} {top}", first.rect);
    }

    #[test]
    fn disk_usage_draws_a_map_that_the_arrows_and_a_double_press_use() {
        let (_dir, mut rt) = usage_window();
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let [x, y, w, h] = rt
            .elements()
            .into_iter()
            .find(|e| e.role == "radio" && e.label.as_deref() == Some("Map"))
            .unwrap()
            .rect;
        rt.pointer_down(x + w / 2.0, y + h / 2.0);
        rt.pointer_up(x + w / 2.0, y + h / 2.0);
        until(&mut rt, |s| {
            s.disk_usage
                .as_ref()
                .is_some_and(|usage| usage.areas() == 3)
        });
        assert_eq!(usage_entries(&rt), [".cache", "film", "music"]);
        let [x, y, _, h] = rt
            .elements()
            .into_iter()
            .find(|e| e.role == "option" && e.label.as_deref() == Some(".cache"))
            .unwrap()
            .rect;
        press_key(&mut rt, Key::Right);
        assert!(!words_shown(&rt).iter().any(|w| w.starts_with(".cache: ")));
        press_key(&mut rt, Key::Left);
        until_said(&mut rt, ".cache: ");
        for _ in 0..2 {
            rt.pointer_move(x + 20.0, y + h / 2.0);
            rt.pointer_down(x + 20.0, y + h / 2.0);
            rt.pointer_up(x + 20.0, y + h / 2.0);
        }
        until_said(&mut rt, "big: ");
    }

    #[test]
    fn archive_browser_mounts_the_virtual_rows_and_opens_a_folder_by_keyboard() {
        use rustphin_core::archive::{Format, Kind, Level, Source, write_archive};
        use rustphin_view::commands::{Action, PaneCommand};

        let mut zip = std::io::Cursor::new(Vec::new());
        let fixture = b"Archive member excerpt";
        write_archive(
            Format::Zip,
            Level::Normal,
            &mut zip,
            &[Source {
                path: PathBuf::new(),
                name: b"documents/readme.txt".to_vec(),
                kind: Kind::File,
                mode: 0o644,
                modified: 0,
                size: fixture.len() as u64,
            }],
            &|_| Ok(Box::new(std::io::Cursor::new(fixture))),
            &mut |_| std::ops::ControlFlow::Continue(()),
            &mut |_, why| panic!("fixture member omitted: {why}"),
        )
        .unwrap();
        let (dir, mut rt) = preview_window(&[("sample.zip", zip.get_ref())], (900.0, 600.0));
        select_named(&mut rt, "sample.zip");
        rt.update(|s, tx| {
            crate::commands::run(s, Action::Pane(PaneCommand::BrowseArchive), tx);
        });
        until_said(&mut rt, "documents");
        assert!(!words_shown(&rt).iter().any(|words| words == "readme.txt"));
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        until_said(&mut rt, "readme.txt");
        rt.key(KeyEvent {
            key: Key::Text(" ".to_owned()),
            mods: Mods::default(),
        });
        until_said(&mut rt, "1 selected");
        press_button(&mut rt, "Extract Selected To…");
        let (kind, options) = rt.file_dialog().unwrap();
        assert_eq!(kind, rune::FileDialogKind::Folder);
        assert_eq!(options.directory.as_deref(), Some(dir.path()));
        rt.resolve_file_dialog(None).unwrap();
        until_said(&mut rt, "1 selected");
        let clipboard = rune::clipboard::memory();
        rt.use_clipboard(&clipboard);
        press_button(&mut rt, "Preview Text");
        until_said(&mut rt, "Archive member excerpt");
        press_button(&mut rt, "Copy excerpt");
        assert_eq!(
            clipboard.text().as_deref().map(String::as_str),
            Some("Archive member excerpt")
        );
        press_button(&mut rt, "Contents");
        until_said(&mut rt, "1 selected");
        assert!(!dir.path().join("sample").exists());
    }

    #[test]
    fn archive_browser_opens_an_archive_inside_the_archive_and_returns_to_it() {
        use rustphin_core::archive::{Format, Kind, Level, Source, write_archive};
        use rustphin_view::commands::{Action, PaneCommand};

        let archive = |format, name: &[u8], data: &[u8]| {
            let mut out = std::io::Cursor::new(Vec::new());
            let data = data.to_vec();
            write_archive(
                format,
                Level::Normal,
                &mut out,
                &[Source {
                    path: PathBuf::new(),
                    name: name.to_vec(),
                    kind: Kind::File,
                    mode: 0o644,
                    modified: 0,
                    size: data.len() as u64,
                }],
                &|_| Ok(Box::new(std::io::Cursor::new(data.clone()))),
                &mut |_| std::ops::ControlFlow::Continue(()),
                &mut |_, why| panic!("fixture member omitted: {why}"),
            )
            .unwrap();
            out.into_inner()
        };
        let inner = archive(Format::Tar, b"notes.txt", b"Nested member text");
        let outer = archive(Format::Zip, b"bundles/inner.tar", &inner);
        let (dir, mut rt) = preview_window(&[("outer.zip", &outer)], (900.0, 600.0));
        let enter = |rt: &mut rune::Runtime<Ui>, key| {
            rt.key(KeyEvent {
                key,
                mods: Mods::default(),
            });
        };
        select_named(&mut rt, "outer.zip");
        rt.update(|s, tx| {
            crate::commands::run(s, Action::Pane(PaneCommand::BrowseArchive), tx);
        });
        until_said(&mut rt, "bundles");
        enter(&mut rt, Key::Enter);
        until_said(&mut rt, "inner.tar");
        enter(&mut rt, Key::Enter);
        until_said(&mut rt, "notes.txt");
        until_said(&mut rt, "To extract members of an inner archive");
        assert!(
            words_shown(&rt)
                .iter()
                .any(|words| words == "bundles/inner.tar")
        );
        press_button(&mut rt, "Preview Text");
        until_said(&mut rt, "Nested member text");
        enter(&mut rt, Key::Backspace);
        until_said(&mut rt, "notes.txt");
        enter(&mut rt, Key::Backspace);
        until_said(&mut rt, "inner.tar");
        until_said(&mut rt, "0 selected");
        assert!(!words_shown(&rt).iter().any(|words| words == "notes.txt"));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn show_in_groups_draws_a_heading_above_each_group_and_keys_skip_them() {
        use rustphin_view::commands::{Action, PaneCommand};

        let (_dir, mut rt) = preview_window(
            &[("a1.txt", b"1"), ("a2.txt", b"2"), ("c.txt", b"3")],
            (900.0, 600.0),
        );
        rt.update(|s, _| {
            s.pane_mut()
                .set_mode(rustphin_view::layout::ViewMode::Details)
        });
        until_said(&mut rt, "c.txt");
        let shown = |rt: &Runtime<Ui>, words: &str| words_shown(rt).iter().any(|w| w == words);
        assert!(!shown(&rt, "C"), "{:?}", words_shown(&rt));
        rt.update(|s, tx| {
            crate::commands::run(s, Action::Pane(PaneCommand::ToggleGroups), tx);
        });
        let start = Instant::now();
        while !(shown(&rt, "A") && shown(&rt, "C")) {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "{:?}",
                words_shown(&rt)
            );
            rt.update(|s, tx| {
                poll(s, 0.0, tx);
            });
            rt.frame(1.0 / 60.0);
            std::thread::sleep(Duration::from_millis(5));
        }
        select_named(&mut rt, "a2.txt");
        key(&mut rt, Key::Down, Mods::default());
        let focused = |s: &Ui| {
            let pane = s.pane();
            let snapshot = pane.snapshot().unwrap();
            pane.selected_rows()
                .iter()
                .map(|&row| String::from_utf8_lossy(snapshot.name(row)).into_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(focused(&rt.state), ["c.txt"]);
        rt.update(|s, tx| {
            crate::commands::run(s, Action::Pane(PaneCommand::ToggleGroups), tx);
        });
        until(&mut rt, |s| !s.pane().options().groups);
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
        assert!(!shown(&rt, "C"));
    }

    #[test]
    fn icons_in_groups_start_each_group_on_its_own_line_under_a_short_heading() {
        use rustphin_view::commands::{Action, PaneCommand};

        let (_dir, mut rt) = preview_window(
            &[
                ("a1.txt", b"1"),
                ("a2.txt", b"2"),
                ("b1.txt", b"3"),
                ("b2.txt", b"4"),
                ("b3.txt", b"5"),
            ],
            (900.0, 600.0),
        );
        rt.update(|s, _| {
            s.pane_mut()
                .set_mode(rustphin_view::layout::ViewMode::Icons)
        });
        until_said(&mut rt, "b1.txt");
        rt.update(|s, tx| {
            crate::commands::run(s, Action::Pane(PaneCommand::ToggleGroups), tx);
        });
        let rect = |rt: &Runtime<Ui>, label: &str, role: &str| {
            rt.elements()
                .into_iter()
                .find(|e| e.role == role && !e.exiting && e.label.as_deref() == Some(label))
                .map(|e| e.rect)
        };
        let start = Instant::now();
        while rect(&rt, "B", "group").is_none() {
            assert!(start.elapsed() < Duration::from_secs(20));
            rt.update(|s, tx| {
                poll(s, 0.0, tx);
            });
            rt.frame(1.0 / 60.0);
            std::thread::sleep(Duration::from_millis(5));
        }
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let heading = rect(&rt, "B", "group").unwrap();
        assert_eq!(heading[3], size::GROUP_HEADING);
        let cell = |rt: &Runtime<Ui>, name: &str| {
            rt.elements()
                .into_iter()
                .find(|e| !e.exiting && e.role != "group" && e.label.as_deref() == Some(name))
                .map(|e| e.rect)
                .unwrap()
        };
        let (a1, a2, b1) = (
            cell(&rt, "a1.txt"),
            cell(&rt, "a2.txt"),
            cell(&rt, "b1.txt"),
        );
        assert_eq!(a1[1], a2[1], "a group shares its line");
        assert_eq!(b1[0], a1[0], "the next group starts its own line");
        assert!(b1[1] >= heading[1] + heading[3]);
        // Down keeps the column, over the heading.
        select_named(&mut rt, "a2.txt");
        key(&mut rt, Key::Down, Mods::default());
        let focused = |s: &Ui| {
            let pane = s.pane();
            let snapshot = pane.snapshot().unwrap();
            pane.selected_rows()
                .iter()
                .map(|&row| String::from_utf8_lossy(snapshot.name(row)).into_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(focused(&rt.state), ["b2.txt"]);
        key(&mut rt, Key::Right, Mods::default());
        key(&mut rt, Key::Up, Mods::default());
        assert_eq!(focused(&rt.state), ["a2.txt"], "the last of a shorter line");
    }

    #[test]
    fn preview_text_selection_and_the_excerpt_copy_only_the_shown_text() {
        let (_dir, mut rt) =
            preview_window(&[("a.txt", b"alpha first\nbeta second\n")], (1140.0, 600.0));
        let clipboard = rune::clipboard::memory();
        rt.use_clipboard(&clipboard);
        select_named(&mut rt, "a.txt");
        key(&mut rt, Key::Function(11), Mods::default());
        until_said(&mut rt, "alpha first");
        rt.update(|_, tx| {
            tx.focus("preview-panel/text", true);
            tx.select_text("preview-panel/text-line/0", 0..5);
        });
        rt.frame(1.0 / 60.0);
        rt.key(KeyEvent {
            key: Key::Command('c'),
            mods: Mods {
                ctrl: true,
                cmd: true,
                ..Mods::default()
            },
        });
        rt.frame(1.0 / 60.0);
        assert_eq!(
            clipboard.text().as_deref().map(String::as_str),
            Some("alpha")
        );

        press_button(&mut rt, "Copy excerpt");
        assert_eq!(
            clipboard.text().as_deref().map(String::as_str),
            Some("alpha first\nbeta second")
        );
    }

    #[test]
    fn preview_panel_follows_the_active_split_and_space_still_opens() {
        let (_dir, mut rt) = preview_window(
            &[
                ("alpha.txt", b"Contents of alpha"),
                ("beta.txt", b"Contents of beta"),
            ],
            (1320.0, 700.0),
        );
        assert!(rt.find("preview-panel").is_none());
        key(&mut rt, Key::Function(11), Mods::default());
        until_said(&mut rt, "Select one item to preview it.");
        select_named(&mut rt, "alpha.txt");
        until_said(&mut rt, "Contents of alpha");

        key(&mut rt, Key::Function(3), Mods::default());
        until(&mut rt, |s| {
            s.pane()
                .snapshot()
                .is_some_and(|snapshot| snapshot.len() == 2)
        });
        select_named(&mut rt, "beta.txt");
        until_said(&mut rt, "Contents of beta");
        rt.update(|s, _| s.tabs.focus_other());
        until_said(&mut rt, "Contents of alpha");
        assert!(
            !words_shown(&rt)
                .iter()
                .any(|word| word == "Contents of beta")
        );

        key(&mut rt, Key::Text(" ".into()), Mods::default());
        until(&mut rt, |s| {
            s.preview.is_some() && crate::preview::due(s).is_none()
        });
        assert!(rt.find("preview/text").is_some());
        assert!(rt.find("preview-panel/text").is_some());
        preview_key(&mut rt, Key::Escape);
        key(
            &mut rt,
            Key::Text("a".into()),
            Mods {
                ctrl: true,
                ..Mods::default()
            },
        );
        until_said(&mut rt, "Select one item to preview it.");
        assert!(rt.find("preview-panel/text").is_none());
    }

    #[test]
    fn preview_panel_releases_its_read_when_disabled_in_another_window() {
        let (_dir, mut rt) =
            preview_window(&[("note.txt", b"Shared preview text")], (1140.0, 600.0));
        select_named(&mut rt, "note.txt");
        key(&mut rt, Key::Function(11), Mods::default());
        until_said(&mut rt, "Shared preview text");

        crate::prefs::with(|store| store.update(|settings| settings.set_preview_panel(false)));
        crate::prefs::changed();
        rt.update(|s, tx| {
            poll(s, 0.0, tx);
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.find("preview-panel").is_none());
        assert!(rt.state.preview_panel.current().is_none());
    }

    #[test]
    fn preview_panel_preserves_its_width_after_auto_collapse() {
        let (_dir, mut rt) = preview_window(&[("note.txt", b"Some text")], (1140.0, 600.0));
        key(&mut rt, Key::Function(11), Mods::default());
        rt.frame(1.0 / 60.0);
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let panel_width = |rt: &Runtime<Ui>| {
            rt.elements()
                .into_iter()
                .find(|node| node.key.as_deref() == Some("preview-panel") && !node.exiting)
                .map(|node| node.rect[2])
        };
        let width = panel_width(&rt).unwrap();
        rt.update(|_, tx| tx.focus("preview-panel/resize", true));
        rt.key(KeyEvent {
            key: Key::Left,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        assert_eq!(panel_width(&rt), Some(width + size::PREVIEW_PANEL_STEP));

        rt.set_viewport((720.0, 600.0), 1.0);
        rt.frame(1.0 / 60.0);
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        assert!(rt.find("preview-panel").is_none());
        rt.set_viewport((1140.0, 600.0), 1.0);
        rt.frame(1.0 / 60.0);
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        assert_eq!(panel_width(&rt), Some(width + size::PREVIEW_PANEL_STEP));
    }

    #[test]
    fn space_previews_a_text_and_space_closes_with_the_focus_where_it_was() {
        let (_dir, mut rt) = preview_window(
            &[("a.txt", b"first line\nsecond line\n"), ("b.txt", b"b")],
            (900.0, 600.0),
        );
        preview_of(&mut rt, "a.txt");
        until_said(&mut rt, "second line");
        let dialog = rt
            .elements()
            .into_iter()
            .find(|e| e.role == "dialog")
            .unwrap();
        assert_eq!(dialog.label.as_deref(), Some("Preview of a.txt"));
        no_symbol_text(&rt);
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.role == "group"
                    && e.label.as_deref() == Some(rustphin_view::preview::KEYS)),
            "the keys are read out, arrows and all"
        );
        preview_key(&mut rt, Key::Text(" ".into()));
        assert!(rt.state.preview.is_none());
        assert_eq!(names_selected(&rt), ["a.txt"]);
        key(&mut rt, Key::Down, Mods::default());
        assert_eq!(
            names_selected(&rt),
            ["b.txt"],
            "the list has the keys again"
        );
    }

    #[test]
    fn the_preview_names_its_entry_first_with_the_facts_underneath() {
        let (_dir, mut rt) = preview_window(&[("a.txt", b"alpha")], (900.0, 600.0));
        preview_of(&mut rt, "a.txt");
        until_said(&mut rt, "alpha");
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let detail = rt.state.preview.as_ref().unwrap().detail();
        let elements = rt.elements();
        let name = elements
            .iter()
            .find(|e| e.role == "heading" && e.text.as_deref() == Some("a.txt"))
            .unwrap()
            .rect;
        let facts = elements
            .iter()
            .find(|e| e.text.as_deref() == Some(detail.as_str()))
            .unwrap()
            .rect;
        assert_eq!(facts[0], name[0], "one left edge");
        assert!(facts[1] >= name[1] + name[3], "the facts under the name");
    }

    #[test]
    fn escape_closes_the_preview() {
        let (_dir, mut rt) = preview_window(&[("a.txt", b"alpha")], (900.0, 600.0));
        preview_of(&mut rt, "a.txt");
        preview_key(&mut rt, Key::Escape);
        assert!(rt.state.preview.is_none());
    }

    #[test]
    fn the_arrows_move_through_the_folder_and_the_preview_follows() {
        let (_dir, mut rt) = preview_window(
            &[("a.txt", b"alpha"), ("b.txt", b"beta"), ("c.txt", b"gamma")],
            (900.0, 600.0),
        );
        preview_of(&mut rt, "a.txt");
        for (pressed, text, position, name) in [
            (Key::Right, "beta", "2 of 3", "b.txt"),
            (Key::Down, "gamma", "3 of 3", "c.txt"),
            (Key::Down, "gamma", "3 of 3", "c.txt"),
            (Key::Up, "beta", "2 of 3", "b.txt"),
            (Key::Left, "alpha", "1 of 3", "a.txt"),
        ] {
            preview_key(&mut rt, pressed);
            until_said(&mut rt, text);
            assert!(words_shown(&rt).iter().any(|words| words == position));
            assert_eq!(names_selected(&rt), [name]);
        }
    }

    #[test]
    fn keys_the_preview_does_not_take_never_reach_the_list_behind_it() {
        let (_dir, mut rt) = preview_window(&[("a.txt", b"a"), ("b.txt", b"b")], (900.0, 600.0));
        preview_of(&mut rt, "a.txt");
        key(&mut rt, Key::Text("b".into()), Mods::default());
        assert_eq!(names_selected(&rt), ["a.txt"]);
    }

    #[test]
    fn enter_opens_the_previewed_file_alone_and_closes() {
        let (dir, mut rt) = preview_window(&[("a.txt", b"a"), ("b.txt", b"b")], (900.0, 600.0));
        key(&mut rt, Key::Command('a'), ctrl());
        key(&mut rt, Key::Text(" ".into()), Mods::default());
        assert!(rt.state.preview.is_some());
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        preview_key(&mut rt, Key::Enter);
        assert!(rt.state.preview.is_none());
        until(&mut rt, |s| !s.launched.is_empty());
        let opened: Vec<_> = rt
            .state
            .launched
            .iter()
            .map(|launch| match launch {
                crate::launch::Launch::Open { path, .. } => path.clone(),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(opened.len(), 1, "the one shown, not the selection");
        assert!(opened[0].starts_with(dir.path()));
    }

    #[test]
    fn enter_on_a_previewed_folder_goes_into_it() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        preview_of(&mut rt, "Documents");
        until_said(&mut rt, "This folder is empty.");
        preview_key(&mut rt, Key::Enter);
        until(&mut rt, |s| s.title == "Documents");
    }

    #[test]
    fn a_space_within_a_typed_name_goes_to_the_name() {
        let (_dir, mut rt) = preview_window(
            &[("my file.txt", b"a"), ("myfile.txt", b"b")],
            (900.0, 600.0),
        );
        for typed in ["m", "y", " ", "f"] {
            key(&mut rt, Key::Text(typed.into()), Mods::default());
        }
        assert!(rt.state.preview.is_none());
        assert_eq!(names_selected(&rt), ["my file.txt"]);
    }

    #[test]
    fn the_palette_offers_the_preview_too() {
        let (_dir, mut rt) = preview_window(&[("a.txt", b"alpha")], (900.0, 600.0));
        select_named(&mut rt, "a.txt");
        open_palette(&mut rt);
        type_text(&mut rt, "quick preview");
        until(&mut rt, |s| {
            s.palette
                .as_ref()
                .is_some_and(|p| p.chosen_label() == Some("View: Quick preview"))
        });
        preview_key(&mut rt, Key::Enter);
        until_said(&mut rt, "alpha");
    }

    #[test]
    fn a_picture_is_drawn_with_its_dimensions() {
        let png = png_of(40, 20);
        let (_dir, mut rt) = preview_window(&[("p.png", &png)], (1000.0, 700.0));
        preview_of(&mut rt, "p.png");
        until(&mut rt, |s| crate::preview::due(s).is_none());
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let picture = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("preview/picture"))
            .unwrap();
        assert_eq!(picture.rect[2..], [80.0, 40.0], "never past twice its size");
        assert_eq!(picture.label.as_deref(), Some("p.png"));
        assert!(words_shown(&rt).iter().any(|w| w.ends_with("40 \u{d7} 20")));
    }

    #[test]
    fn a_folder_refresh_updates_the_open_preview_for_an_edited_picture() {
        let picture = png_of(40, 20);
        let (dir, mut rt) = preview_window(&[("p.png", &picture)], (1000.0, 700.0));
        preview_of(&mut rt, "p.png");
        until(&mut rt, |s| crate::preview::due(s).is_none());
        assert!(words_shown(&rt).iter().any(|w| w.ends_with("40 \u{d7} 20")));
        let listing = rt.state.pane().snapshot().unwrap().listing();

        std::fs::write(dir.path().join("p.png"), png_of(20, 60)).unwrap();
        rt.update(|s, _| {
            s.pane_mut().reread();
        });

        until(&mut rt, |s| {
            s.pane()
                .snapshot()
                .is_some_and(|snapshot| snapshot.listing() != listing)
                && crate::preview::due(s).is_none()
        });
        assert!(words_shown(&rt).iter().any(|w| w.ends_with("20 \u{d7} 60")));
        assert!(rt.find("preview/picture").is_some());
    }

    #[test]
    fn a_damaged_picture_says_it_could_not_be_read() {
        let (_dir, mut rt) = preview_window(&[("p.png", b"not a picture")], (900.0, 600.0));
        preview_of(&mut rt, "p.png");
        until_said(&mut rt, "This picture could not be read");
    }

    #[test]
    fn a_type_without_a_preview_shows_its_facts_and_says_so() {
        let (dir, mut rt) = preview_window(&[("disc.iso", b"ISO fixture")], (900.0, 600.0));
        preview_of(&mut rt, "disc.iso");
        until_said(&mut rt, "No preview for this type.");
        let folder = dir.path().to_string_lossy().into_owned();
        assert!(words_shown(&rt).contains(&folder), "its Location");
    }

    #[test]
    fn a_thumbnail_another_application_left_is_shown_without_its_dimensions() {
        use std::os::unix::fs::MetadataExt as _;
        let (dir, mut rt) = preview_window(&[("doc.pdf", b"%PDF-1.4\x00")], (900.0, 600.0));
        let file = dir.path().join("doc.pdf");
        let cache = rustphin_platform::thumbnails::ThumbnailCache::for_user().unwrap();
        let size = rustphin_platform::thumbnails::ThumbSize::Large;
        let thumb = cache.path_for(&file, size);
        fs::create_dir_all(thumb.parent().unwrap()).unwrap();
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, 30, 40);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .add_text_chunk(
                "Thumb::MTime".to_owned(),
                fs::metadata(&file).unwrap().mtime().to_string(),
            )
            .unwrap();
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[90; 30 * 40 * 4]).unwrap();
        writer.finish().unwrap();
        fs::write(&thumb, bytes).unwrap();

        preview_of(&mut rt, "doc.pdf");
        until(&mut rt, |s| crate::preview::due(s).is_none());
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        assert!(rt.find("preview/picture").is_some());
        assert!(!words_shown(&rt).iter().any(|w| w.ends_with("30 \u{d7} 40")));
    }

    #[test]
    fn a_read_past_two_seconds_gives_way_to_the_facts() {
        let png = png_of(40, 20);
        let (_dir, mut rt) = preview_window(&[("p.png", &png)], (900.0, 600.0));
        preview_of(&mut rt, "p.png");
        assert!(
            words_shown(&rt)
                .iter()
                .any(|w| w == "Reading the picture\u{2026}")
        );
        // No poll has taken the answer: the read is as good as stuck.
        rt.update(|s, _| {
            assert!(crate::preview::due(s).is_some());
            let late = Instant::now() + rustphin_view::preview::READ_TIME;
            assert!(crate::preview::poll(s, late));
        });
        until_said(&mut rt, "Taking too long to preview.");
        assert!(
            rt.find("preview/picture").is_none(),
            "a late answer is dropped"
        );
    }

    #[test]
    fn moving_fast_ends_on_the_last_preview() {
        let files: Vec<(String, String)> = (0..12)
            .map(|n| (format!("f{n:02}.txt"), format!("text number {n}")))
            .collect();
        let borrowed: Vec<(&str, &[u8])> = files
            .iter()
            .map(|(name, text)| (name.as_str(), text.as_bytes()))
            .collect();
        let (_dir, mut rt) = preview_window(&borrowed, (900.0, 600.0));
        preview_of(&mut rt, "f00.txt");
        for _ in 0..11 {
            preview_key(&mut rt, Key::Right);
        }
        until_said(&mut rt, "text number 11");
    }

    #[test]
    fn the_preview_closes_when_the_folder_under_it_changes() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        preview_of(&mut rt, "notes.txt");
        let into = dir.path().join("Documents");
        rt.update(|s, _| s.pane_mut().open(into));
        until(&mut rt, |s| s.preview.is_none());
    }

    #[test]
    fn page_down_scrolls_a_long_text() {
        let text: String = (0..300).map(|n| format!("line {n}\n")).collect();
        let (_dir, mut rt) = preview_window(&[("long.txt", text.as_bytes())], (900.0, 600.0));
        preview_of(&mut rt, "long.txt");
        until_said(&mut rt, "line 1");
        let first_line = |rt: &Runtime<Ui>| {
            rt.elements()
                .into_iter()
                .find(|e| e.text.as_deref() == Some("line 0"))
                .map(|e| e.rect[1])
        };
        let shown = first_line(&rt).unwrap();
        preview_key(&mut rt, Key::PageDown);
        assert!(
            first_line(&rt).is_none_or(|now| now < shown - 100.0),
            "scrolled a page"
        );
    }

    #[test]
    fn the_preview_stays_inside_the_smallest_window() {
        let (_dir, mut rt) = preview_window(&[("a.txt", b"alpha")], (480.0, 320.0));
        preview_of(&mut rt, "a.txt");
        let card = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(crate::preview::CARD))
            .unwrap()
            .rect;
        assert!(
            card[0] >= 7.0 && card[0] + card[2] <= 473.0,
            "a margin of the scrim: {card:?}"
        );
        for wanted in [crate::preview::CARD, "preview/open", "preview/close"] {
            let [x, y, w, h] = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(wanted))
                .unwrap()
                .rect;
            assert!(
                x >= 0.0 && y >= 0.0 && x + w <= 480.0 && y + h <= 320.0,
                "{wanted}: {:?}",
                [x, y, w, h]
            );
        }
    }

    #[test]
    fn the_preview_s_buttons_have_names_and_are_reached_without_a_pointer() {
        let (_dir, mut rt) = preview_window(&[("a.txt", b"alpha")], (900.0, 600.0));
        preview_of(&mut rt, "a.txt");
        for wanted in ["preview/open", "preview/close"] {
            let button = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(wanted))
                .unwrap();
            assert_eq!(button.role, "button");
            assert!(
                button.label.is_some_and(|label| !label.is_empty()),
                "{wanted}"
            );
        }
        preview_key(&mut rt, Key::Tab);
        preview_key(&mut rt, Key::Tab);
        preview_key(&mut rt, Key::Enter);
        assert!(
            rt.state.preview.is_none(),
            "a button was reached and pressed"
        );
    }

    #[test]
    fn the_entry_s_icon_flies_into_the_preview() {
        let (_dir, mut rt) = preview_window(&[("a.txt", b"alpha")], (900.0, 600.0));
        select_named(&mut rt, "a.txt");
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        rt.update(|s, tx| {
            assert!(crate::preview::open(s, tx));
        });
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
        let icon = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("preview/icon"))
            .unwrap();
        let [x, y, ..] = icon.rect;
        let [to_x, to_y, ..] = icon.target;
        assert!(
            (x - to_x).abs() + (y - to_y).abs() > 8.0,
            "still under way: at {x},{y}, going to {to_x},{to_y}"
        );
    }

    #[test]
    fn a_submenu_near_the_window_s_bottom_stays_inside_it() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        select_named(&mut rt, "notes.txt");
        rt.update(|s, _| {
            let at = s.tabs.active_at();
            crate::menu::open(s, at, 100.0, 200.0, true);
            if let Some(menu) = s.menu.as_mut() {
                menu.open_submenu("Compress");
            }
        });
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let [_, y, _, h] = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("menu/sub"))
            .unwrap()
            .rect;
        assert!(
            y + h <= 600.0,
            "the submenu ends at {} in a window 600 high",
            y + h
        );
    }

    #[test]
    fn duplicate_and_a_new_folder_named_in_place() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        select_named(&mut rt, "notes.txt");
        key(&mut rt, Key::Command('d'), ctrl());
        until(&mut rt, |_| names_in(dir.path()).len() == 5);
        // F10: a new folder, its name field open; Enter keeps the name typed.
        key(&mut rt, Key::Function(10), Mods::default());
        until(&mut rt, |s| s.pane().rename.is_some());
        until_typing(&mut rt, "/rename");
        rt.update(|s, _| {
            s.pane_mut()
                .rename
                .as_mut()
                .unwrap()
                .replace_text("Projects")
        });
        rt.frame(1.0 / 60.0);
        press_key(&mut rt, Key::Enter);
        until(&mut rt, |_| dir.path().join("Projects").is_dir());
    }

    #[test]
    fn copy_location_puts_the_path_on_the_clipboard_as_text() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        select_named(&mut rt, "notes.txt");
        let alt_ctrl = Mods {
            alt: true,
            ..ctrl()
        };
        key(&mut rt, Key::Command('c'), alt_ctrl);
        let expected = dir.path().join("notes.txt").to_string_lossy().into_owned();
        assert_eq!(rt.state.clip_text.as_deref(), Some(expected.as_str()));
    }

    #[test]
    fn the_trash_shows_what_was_deleted_restores_it_and_empties_after_asking() {
        use rustphin_view::commands::PaneCommand as P;
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        select_named(&mut rt, "notes.txt");
        key(&mut rt, Key::Delete, Mods::default());
        until(&mut rt, |_| !dir.path().join("notes.txt").exists());
        run_pane(&mut rt, P::OpenTrash);
        until(&mut rt, |s| {
            s.pane().trash_dir().is_some() && s.pane().id_of("notes.txt").is_some()
        });
        assert_eq!(rt.state.pane().title().as_deref(), Some("Home trash"));
        // The window's next poll takes the news and draws the header.
        until(&mut rt, |s| s.pane().trash_dir().is_some());
        rt.update(|s, tx| {
            poll(s, 0.0, tx);
        });
        rt.frame(1.0 / 60.0);
        assert!(
            rt.find(&rt.state.pane().part("trash-actions")).is_some(),
            "the trash explains itself"
        );
        select_named(&mut rt, "notes.txt");
        run_pane(&mut rt, P::RestoreTrash);
        until(&mut rt, |_| dir.path().join("notes.txt").exists());
        // Again, then Empty trash: it asks, Enter empties.
        rt.update(|s, _| {
            s.pane_mut().back();
        });
        until(&mut rt, |s| {
            s.pane().location() == Some(dir.path().to_owned())
                && s.pane().id_of("notes.txt").is_some()
        });
        select_named(&mut rt, "notes.txt");
        key(&mut rt, Key::Delete, Mods::default());
        until(&mut rt, |_| !dir.path().join("notes.txt").exists());
        run_pane(&mut rt, P::OpenTrash);
        until(&mut rt, |s| {
            s.pane().id_of("notes.txt").is_some() && s.pane().trash_dir().is_some()
        });
        run_pane(&mut rt, P::EmptyTrash);
        until(&mut rt, |_| {
            crate::hub::with(|hub| hub.board.question(&jiff::tz::TimeZone::UTC).is_some())
        });
        rt.frame(1.0 / 60.0);
        press_key(&mut rt, Key::Enter);
        until(&mut rt, |s| s.pane().loaded_rows() == Some(0));
    }

    fn tree_items(rt: &Runtime<Ui>) -> Vec<rune::ElementInfo> {
        rt.elements()
            .into_iter()
            .filter(|e| e.role == "treeitem" && !e.exiting)
            .collect()
    }

    #[test]
    fn f7_shows_a_folder_tree_that_follows_the_pane_and_opens_lazily() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane().loaded_rows() == Some(3));
        let name = dir
            .path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        // The tree alone in the side column, so its rows fit the test window.
        key(&mut rt, Key::Function(9), Mods::default());
        key(&mut rt, Key::Function(7), Mods::default());
        // The folders above the pane's open; its own folder is read only
        // when it opens.
        until(&mut rt, |s| {
            s.folders.as_ref().is_some_and(|folders| {
                folders.tree.current() == Some(dir.path())
                    && folders.tree.rows().iter().any(|row| row.name == name)
            })
        });
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let items = tree_items(&rt);
        let here = items
            .iter()
            .find(|e| e.label.as_deref() == Some(name.as_str()))
            .unwrap();
        assert!(
            !items
                .iter()
                .any(|e| e.label.as_deref() == Some("Documents"))
        );
        // Its chevron opens it without leaving the folder shown.
        let [_, y, _, h] = here.rect;
        let chevron = rt
            .elements()
            .into_iter()
            .find(|e| {
                e.role == "button"
                    && e.label.as_deref() == Some("Expand")
                    && e.rect[1] >= y
                    && e.rect[1] < y + h
            })
            .unwrap()
            .rect;
        rt.pointer_down(chevron[0] + 2.0, chevron[1] + 2.0);
        rt.pointer_up(chevron[0] + 2.0, chevron[1] + 2.0);
        until(&mut rt, |s| {
            s.folders
                .as_ref()
                .is_some_and(|folders| folders.tree.rows().iter().any(|row| row.name == "Pictures"))
        });
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.pane().location().as_deref(), Some(dir.path()));
        let labels: Vec<String> = tree_items(&rt)
            .into_iter()
            .filter_map(|e| e.label)
            .collect();
        let at = labels.iter().position(|label| *label == name).unwrap();
        assert_eq!(
            labels[at + 1..at + 3],
            ["Documents", "Pictures"],
            "files are left out"
        );
        // A row opens its folder in the pane, and the tree follows.
        rt.wheel(100.0, 300.0, -200.0);
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let documents = tree_items(&rt)
            .into_iter()
            .find(|e| e.label.as_deref() == Some("Documents"))
            .unwrap()
            .rect;
        rt.pointer_down(documents[0] + documents[2] / 2.0, documents[1] + 4.0);
        rt.pointer_up(documents[0] + documents[2] / 2.0, documents[1] + 4.0);
        let target = dir.path().join("Documents");
        until(&mut rt, |s| {
            s.pane().location().as_deref() == Some(target.as_path())
        });
        until(&mut rt, |s| {
            s.folders.as_ref().unwrap().tree.current() == Some(target.as_path())
        });
        key(&mut rt, Key::Function(7), Mods::default());
        rt.frame(1.0 / 60.0);
        assert!(rt.state.folders.is_none());
        assert!(tree_items(&rt).is_empty());
    }

    #[test]
    fn a_narrow_window_opens_its_places_as_a_drawer_and_keeps_the_docked_choice() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("Documents")).unwrap();
        let ui = Ui::with_store(dir.path().to_owned(), Store::new(Loaded::default()));
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = Runtime::new(ui, view, (560.0, 600.0), env);
        rt.update(|s, _| setup(s, std::sync::Arc::new(|| {})));
        until(&mut rt, |s| s.pane().loaded_rows() == Some(1));
        let shown = |rt: &Runtime<Ui>, key: &str| {
            rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some(key) && !e.exiting)
        };
        assert!(!shown(&rt, "places"), "no docked panel");
        // F9 opens the drawer with the keyboard in it; Escape closes it.
        key(&mut rt, Key::Function(9), Mods::default());
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        assert!(shown(&rt, "places-drawer") && shown(&rt, "places"));
        assert!(rt.state.keyboard_in_places);
        key(&mut rt, Key::Escape, Mods::default());
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        assert!(!shown(&rt, "places-drawer"));
        // The toolbar button opens it; a press beside it closes it.
        press_button(&mut rt, "Places");
        assert!(rt.state.places_drawer.is_some());
        rt.pointer_down(500.0, 400.0);
        rt.pointer_up(500.0, 400.0);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.places_drawer.is_none());
        // Another folder in the pane closes it.
        press_button(&mut rt, "Places");
        let documents = dir.path().join("Documents");
        rt.update(|s, _| s.pane_mut().open(documents.clone()));
        until(&mut rt, |s| s.places_drawer.is_none());
        assert!(rt.state.places_shown, "the docked choice stays");
    }

    #[test]
    fn the_active_tab_scrolls_into_view_when_the_strip_overflows() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        for _ in 0..11 {
            rt.update(|s, _| crate::tabs_view::new_tab(s));
        }
        for _ in 0..3 {
            rt.update(|s, tx| {
                poll(s, 0.0, tx);
            });
            rt.settle_all();
            rt.frame(1.0 / 60.0);
        }
        let elements = rt.elements();
        let strip = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("tabs/row"))
            .unwrap()
            .rect;
        let active = rt.state.tabs.workspace().active().key();
        let tab = elements
            .iter()
            .find(|e| e.key.as_deref() == Some(format!("tabs/{active}").as_str()))
            .unwrap()
            .rect;
        assert!(
            tab[0] >= strip[0] - 0.5 && tab[0] + tab[2] <= strip[0] + strip[2] + 0.5,
            "tab {tab:?} in strip {strip:?}"
        );
    }

    #[test]
    fn a_tab_keeps_its_whole_target_and_draws_an_inset_fill_without_rules() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        rt.update(|s, _| crate::tabs_view::new_tab(s));
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let elements = rt.elements();
        let tabs: Vec<_> = elements
            .iter()
            .filter(|e| e.role == "tab" && !e.exiting)
            .collect();
        assert_eq!(tabs.len(), 2);
        for tab in &tabs {
            let [x, y, w, h] = tab.rect;
            assert_eq!(w, size::TAB, "the whole tab takes presses");
            let fill = elements
                .iter()
                .find(|e| {
                    e.key
                        .as_deref()
                        .is_some_and(|key| key.ends_with("/fill") && key.starts_with("tabs/"))
                        && e.path.starts_with(&tab.path)
                })
                .unwrap();
            let [fx, fy, fw, fh] = fill.rect;
            assert_eq!((fx - x, x + w - (fx + fw)), (space::XS, space::XS));
            assert!(fy > y && fy + fh < y + h, "inset from top and bottom");
        }
        // No vertical rule between the tabs.
        assert!(!elements.iter().any(|e| {
            crate::target::unescaped(&e.path).contains("tabs/row")
                && e.rect[2] == size::HAIRLINE
                && !e.exiting
        }));
        // Only the active tab carries the short top marker, 8 px in.
        let markers: Vec<_> = elements
            .iter()
            .filter(|e| {
                crate::target::unescaped(&e.path).contains("tabs/row")
                    && e.fill == rt.state.theme.accent
                    && e.rect[3] == size::SELECTION_BAR
            })
            .collect();
        assert_eq!(markers.len(), 1);
        assert_eq!(
            markers[0].rect[2],
            size::TAB - 2.0 * space::XS - 2.0 * space::SM
        );
    }

    #[test]
    fn a_toolbar_choice_that_is_on_keeps_its_fill() {
        use rustphin_view::toolbar_items::Item;
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let fill = |rt: &Runtime<Ui>, key: &str| {
            rt.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
                .map(|e| e.fill)
                .unwrap()
        };
        let selection = rt.state.theme.selection;
        for (key, item) in [
            ("toolbar/hidden", Item::Hidden),
            ("toolbar/split", Item::Split),
            ("toolbar/filter", Item::Filter),
        ] {
            assert_ne!(fill(&rt, key), selection, "{key} is off");
            rt.update(|s, tx| match item {
                Item::Hidden => s.pane_mut().toggle_hidden(),
                Item::Split => s.tabs.toggle_split(),
                _ => s.pane_mut().show_filter(tx),
            });
            rt.settle_all();
            rt.frame(1.0 / 60.0);
            assert_eq!(fill(&rt, key), selection, "{key} is on");
        }
    }

    #[test]
    fn a_toolbar_separator_is_a_short_accent_line_between_groups() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane().status().starts_with("3 items"));
        let accent = rt.state.theme.accent;
        let lines: Vec<_> = rt
            .elements()
            .into_iter()
            .filter(|e| e.key.as_deref() == Some("toolbar/separator") && !e.exiting)
            .collect();
        assert!(!lines.is_empty(), "the default toolbar has separators");
        for line in lines {
            let [_, _, w, h] = line.rect;
            assert_eq!(line.fill, accent);
            assert_eq!(w, rustphin_view::metrics::size::HAIRLINE);
            assert_eq!(h, rustphin_view::metrics::size::ICON);
        }
    }

    #[test]
    fn every_toolbar_control_is_drawn_whole_inside_the_window() {
        use rustphin_view::toolbar_items::Toolbar;
        for words in [false, true] {
            for width in [480.0, 560.0, 639.0, 640.0, 1000.0] {
                let dir = tempfile::tempdir().unwrap();
                let ui = Ui::with_store(dir.path().to_owned(), Store::new(Loaded::default()));
                let env = Env {
                    system_dark: true,
                    scale: 1.0,
                };
                let mut rt = Runtime::new(ui, view, (width, 600.0), env);
                rt.update(|s, _| setup(s, std::sync::Arc::new(|| {})));
                rt.update(|_, _| {
                    crate::prefs::with(|store| {
                        store.update(|settings| {
                            let mut toolbar = Toolbar::default();
                            for index in 0..toolbar.items.len() {
                                toolbar.set_words(index, words);
                            }
                            settings.set_toolbar(&toolbar);
                        });
                    });
                });
                until(&mut rt, |s| s.pane().loaded_rows() == Some(0));
                rt.settle_all();
                rt.frame(1.0 / 60.0);
                let parts: Vec<_> = rt
                    .elements()
                    .into_iter()
                    .filter(|e| {
                        !e.exiting
                            && e.key.as_deref().is_some_and(|key| {
                                key.starts_with("toolbar/") && key.matches('/').count() == 1
                            })
                    })
                    .collect();
                for part in &parts {
                    let [x, _, w, _] = part.rect;
                    assert!(
                        x >= 0.0 && x + w <= width + 0.5,
                        "{:?} at {x}+{w} in {width} (words {words})",
                        part.key
                    );
                }
                assert!(
                    parts
                        .iter()
                        .any(|e| e.key.as_deref() == Some("toolbar/palette")),
                    "the palette stays at {width}"
                );
                let location = parts
                    .iter()
                    .find(|e| e.key.as_deref() == Some(crate::toolbar::LOCATION))
                    .unwrap();
                assert!(location.rect[2] >= size::TOOLBAR_LOCATION_MIN - 0.5);
            }
        }
    }

    #[test]
    fn the_columns_view_shows_the_folders_above_and_the_focused_folder_beside_the_pane() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("Documents/Work")).unwrap();
        fs::write(dir.path().join("Documents/plan.txt"), "x").unwrap();
        fs::create_dir(dir.path().join("Pictures")).unwrap();
        let ui = Ui::with_store(dir.path().to_owned(), Store::new(Loaded::default()));
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = Runtime::new(ui, view, (1400.0, 600.0), env);
        rt.update(|s, _| setup(s, std::sync::Arc::new(|| {})));
        until(&mut rt, |s| s.pane().loaded_rows() == Some(2));
        key(
            &mut rt,
            Key::Text("4".into()),
            Mods {
                ctrl: true,
                ..Mods::default()
            },
        );
        assert_eq!(
            rt.state.pane().mode(),
            rustphin_view::layout::ViewMode::Columns
        );
        let items = |rt: &Runtime<Ui>| -> Vec<String> {
            rt.elements()
                .into_iter()
                .filter(|e| e.role == "listitem" && !e.exiting)
                .filter_map(|e| e.label)
                .collect()
        };
        select_named(&mut rt, "Documents");
        // The focused folder's entries show in the next column, folders first.
        until(&mut rt, |s| {
            crate::miller::next(s.pane()).is_some_and(|next| next.ends_with("Documents"))
        });
        let start = Instant::now();
        while !items(&rt).contains(&"plan.txt".to_owned()) {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "{:?}",
                items(&rt)
            );
            rt.update(|s, tx| {
                poll(s, 0.0, tx);
            });
            rt.frame(1.0 / 60.0);
            std::thread::sleep(Duration::from_millis(5));
        }
        let shown = items(&rt);
        let work = shown.iter().position(|name| name == "Work").unwrap();
        let plan = shown.iter().position(|name| name == "plan.txt").unwrap();
        assert!(work < plan, "{shown:?}");
        // The folder above shows as a column, with the pane's folder marked.
        let parent = dir.path().parent().unwrap().to_path_buf();
        assert_eq!(
            crate::miller::above(rt.state.pane(), 2).last(),
            Some(&parent)
        );
        let name = dir
            .path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        // A worker reads the parent's column.
        until(&mut rt, |s| {
            crate::miller::shown(s, s.tabs.active_at(), &parent) > 0
        });
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.role == "listitem" && e.label.as_deref() == Some(name.as_str())),
            "the pane's folder in its parent's column"
        );
        // The path is quieter than the selection the keyboard acts on.
        let fill_of = |label: &str| {
            rt.elements()
                .into_iter()
                .find(|e| e.role == "listitem" && e.label.as_deref() == Some(label) && !e.exiting)
                .unwrap()
                .fill
        };
        assert_eq!(fill_of(&name), rt.state.theme.current);
        assert_eq!(fill_of("Documents"), rt.state.theme.selection);
        // Right enters the focused folder, Left comes back with it selected.
        key(&mut rt, Key::Right, Mods::default());
        let documents = dir.path().join("Documents");
        until(&mut rt, |s| {
            s.pane().location().as_deref() == Some(documents.as_path())
        });
        key(&mut rt, Key::Left, Mods::default());
        until(&mut rt, |s| {
            s.pane().location().as_deref() == Some(dir.path())
                && s.pane().selected_rows().len() == 1
        });
        let pane = rt.state.pane();
        let row = pane.selected_rows()[0];
        assert_eq!(pane.snapshot().unwrap().name(row), b"Documents");
    }
}
