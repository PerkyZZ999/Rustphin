//! Menus on RUNE (W-173e), drawn in the window as the Qt build's
//! `JsonMenu.qml` draws them, since RUNE has no native menus on Linux: a
//! floating surface at the pointer, rows with their icon, words and key,
//! disabled rows dimmed and passed over by the keyboard, a submenu beside
//! its row. What the menu offers and how the keyboard moves through it are
//! `rustphin_view::menu`'s (`context_menu`, `MenuState`, `on_key`), as in
//! the Qt pane.

use crate::widgets::Squircle;
use rune::{El, Key, KeyEvent, Tx, col, el, icon, row, text};
use rustphin_view::{
    commands::Action,
    menu::{
        DrawnKind, DrawnRow, DropChoice, MenuCommand, MenuEffect, MenuEntry, MenuFacts, MenuKey,
        MenuState, OpenMenu, RowIcon, TabChoice, by_path, column_height, context_menu, drop_menu,
        initial, on_key, opens_upward, tab_menu,
    },
    metrics::{size, space},
};

use crate::{app::Ui, icons, tabs::At};

/// The halo just outside a floating surface (FloatingSurface.qml, D-038).
const HALO: f32 = 2.0;
/// The menu's padding, outline and halo, around its rows.
const CHROME: f32 = 2.0 * space::XS + 2.0 + 2.0 * HALO;
/// A separator's height.
const SEPARATOR: f32 = space::SM + 1.0;

/// Who takes the row chosen in a menu.
pub enum Owner {
    /// A pane's context menu, for the pane `At`.
    Pane(At, OpenMenu<MenuCommand>),
    /// The places panel's menu (`PlacesPanel::run_menu`).
    Places,
    /// The menu of a drop no key decided (W-213).
    Drop(OpenMenu<DropChoice, Dropping>),
    /// The menu of the tab with this key.
    Tab(OpenMenu<TabChoice, u32>),
    /// The menu of one of the search's filters.
    Search(OpenMenu<rustphin_view::filename_search::Choice, ()>),
}

/// Files dropped on a folder, waiting for Move or Copy.
pub struct Dropping {
    /// The files, none of them already there.
    pub sources: Vec<std::path::PathBuf>,
    /// The folder they landed on.
    pub into: std::path::PathBuf,
    /// Dropped in a window acting as administrator.
    pub admin: bool,
    /// The drag, whose source waits to hear what was chosen.
    pub drag: Option<rune::FileDragId>,
}

/// Asks at the window point (`x`, `y`) whether to move or copy `dropping`.
pub fn open_drop(s: &mut Ui, x: f32, y: f32, dropping: Dropping) {
    let mut open = OpenMenu::default();
    let types = crate::types::get();
    let archives = dropping.sources.iter().all(|path| {
        use std::os::unix::ffi::OsStrExt as _;
        let name = path.file_name().unwrap_or_default().as_bytes();
        let mime = types.map(|types| types.mime(name, false));
        rustphin_view::archives::opener(name, mime).is_some()
    });
    if open.open(drop_menu(!dropping.admin, archives), dropping) {
        let rows = open.rows().unwrap_or_default();
        s.menu = Some(Menu::new(rows, (x, y), Owner::Drop(open)));
    }
}

/// Opens the menu of the tab `key` at the window point (`x`, `y`).
pub fn open_tab(s: &mut Ui, key: u32, x: f32, y: f32) {
    let mut open = OpenMenu::default();
    if open.open(tab_menu(s.tabs.workspace().len() == 1), key) {
        let rows = open.rows().unwrap_or_default();
        s.menu = Some(Menu::new(rows, (x, y), Owner::Tab(open)));
    }
}

/// Opens the menu of the search filter `which` at the window point
/// (`x`, `y`).
pub fn open_search_filter(
    s: &mut Ui,
    now: rustphin_view::filename_search::Filters,
    which: rustphin_view::filename_search::Which,
    x: f32,
    y: f32,
) {
    let mut open = OpenMenu::default();
    if open.open(rustphin_view::filename_search::filter_menu(now, which), ()) {
        let rows = open.rows().unwrap_or_default();
        s.menu = Some(Menu::new(rows, (x, y), Owner::Search(open)));
    }
}

/// An open menu: its rows, where the keyboard is, where it opened and who
/// takes what is chosen.
pub struct Menu {
    rows: Vec<DrawnRow>,
    keys: Vec<MenuEntry<String>>,
    state: Option<MenuState>,
    at: (f32, f32),
    owner: Owner,
    /// How far the menu and its submenu are scrolled: what opens beside a
    /// row stands level with it.
    scrolled: [std::rc::Rc<std::cell::Cell<f32>>; 2],
}

impl Menu {
    /// Opens the submenu of the row named `label`, as the pointer would.
    #[cfg(test)]
    pub fn open_submenu(&mut self, label: &str) {
        if let Some(cursor) = self.rows.iter().position(|row| row.label == label) {
            self.state = Some(MenuState {
                cursor,
                submenu: true,
                sub_cursor: 0,
                nested: None,
            });
        }
    }

    /// Whether the row named `label` is offered and can be chosen.
    #[cfg(test)]
    pub fn enabled(&self, label: &str) -> Option<bool> {
        self.rows
            .iter()
            .find(|row| row.label == label)
            .map(|row| row.enabled)
    }

    fn new(rows: Vec<DrawnRow>, at: (f32, f32), owner: Owner) -> Self {
        let keys = by_path(&rows);
        Self {
            state: initial(&keys),
            keys,
            rows,
            at,
            owner,
            scrolled: Default::default(),
        }
    }

    /// The words of the row the keyboard is on.
    #[cfg(test)]
    pub fn highlighted(&self) -> Option<&str> {
        let state = self.state?;
        self.rows.get(state.cursor).map(|row| row.label.as_str())
    }

    /// The rows' words, separators as empty words.
    #[cfg(test)]
    pub fn labels(&self) -> Vec<&str> {
        self.rows.iter().map(|row| row.label.as_str()).collect()
    }

    /// Whether it is the places panel's.
    pub fn is_places(&self) -> bool {
        matches!(self.owner, Owner::Places)
    }
}

/// Opens the menu for the pane `pane` at the window point (`x`, `y`): for
/// its selection when `on_selection`, else for the folder (empty space).
/// Nothing opens when nothing in it could be chosen.
pub fn open(s: &mut Ui, pane: At, x: f32, y: f32, on_selection: bool) {
    s.services_asked += 1;
    let asked = s.services_asked;
    let query = on_selection
        .then(|| crate::services::query(s, pane))
        .flatten();
    crate::services::refresh();
    let Some(query) = query else {
        return show(s, pane, (x, y), on_selection, Default::default());
    };
    if let Some(rows) = query.at_once() {
        return show(s, pane, (x, y), on_selection, rows);
    }
    // The files are looked into first, then the whole menu opens: rows put
    // in afterwards would move the others under the pointer.
    s.tabs.focus(pane);
    let asked = Asked::now(s, pane, asked);
    s.poster().spawn(
        "rustphin-menu",
        move || query.answer(),
        move |s, rows| {
            if asked.holds(s) {
                show(s, pane, (x, y), on_selection, rows);
            }
        },
    );
}

/// What a menu waiting for its answer was asked for.
pub struct Asked {
    number: u64,
    pane: At,
    location: Option<std::path::PathBuf>,
    selected: Vec<usize>,
}

impl Asked {
    /// The question numbered `number`, for the pane's selection now.
    pub fn now(s: &Ui, pane: At, number: u64) -> Self {
        let shown = s.tabs.at(pane);
        Self {
            number,
            pane,
            location: shown.location(),
            selected: shown.selected_rows(),
        }
    }

    /// Whether the menu may still open: nothing newer was asked, nothing
    /// covers the window, and the selection is the one asked for.
    pub fn holds(&self, s: &Ui) -> bool {
        s.services_asked == self.number
            && !crate::app::dialog_open(s)
            && s.tabs.active_at() == self.pane
            && s.pane().location() == self.location
            && s.pane().selected_rows() == self.selected
    }
}

/// Shows the menu with what the service menus offer in it.
fn show(
    s: &mut Ui,
    pane: At,
    at: (f32, f32),
    on_selection: bool,
    services: rustphin_view::service_menus::ServiceRows,
) {
    let facts = MenuFacts {
        services,
        ..facts(s, pane, on_selection)
    };
    let mut open = OpenMenu::default();
    if !open.open(context_menu(&facts), ()) {
        return;
    }
    let rows = open.rows().unwrap_or_default();
    s.menu = Some(Menu::new(rows, at, Owner::Pane(pane, open)));
}

/// The trash's own menu for the pane `at`, showing a trash's contents:
/// Restore, Empty trash…, and the other trashes to browse.
pub fn open_trash(s: &mut Ui, pane: At, x: f32, y: f32) {
    let shown = s.tabs.at(pane);
    let Some(dir) = shown.trash_dir() else {
        return;
    };
    let others: Vec<(String, std::path::PathBuf)> = crate::hub::with(|hub| hub.trash())
        .map(|trash| {
            trash
                .dirs()
                .into_iter()
                .filter(|other| *other != dir)
                .map(|other| {
                    (
                        rustphin_view::pane::trash_label(&other),
                        other.join("files"),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let entries = rustphin_view::menu::trash_actions(!shown.selected_rows().is_empty(), others);
    let mut open = OpenMenu::default();
    if !open.open(entries, ()) {
        return;
    }
    let rows = open.rows().unwrap_or_default();
    s.menu = Some(Menu::new(rows, (x, y), Owner::Pane(pane, open)));
}

/// The toolbar's New menu for the active pane, under (`x`, `y`): a folder,
/// then each template; nothing in the trash.
pub fn open_new(s: &mut Ui, x: f32, y: f32) {
    use rustphin_view::menu::TemplateKind;
    let pane = s.tabs.active_at();
    let shown = s.tabs.at(pane);
    if shown.trash_dir().is_some() || shown.snapshot().is_none() {
        return;
    }
    let templates: Vec<(String, TemplateKind)> = crate::pane_ops::new_files()
        .into_iter()
        .map(|file| {
            use rustphin_platform::templates::BuiltIn;
            let kind = match file.built_in {
                Some(BuiltIn::Text) => TemplateKind::Text,
                Some(BuiltIn::Markdown) => TemplateKind::Markdown,
                Some(BuiltIn::Empty) => TemplateKind::Empty,
                Some(BuiltIn::Html) => TemplateKind::Html,
                None => TemplateKind::Other,
            };
            (file.label, kind)
        })
        .collect();
    let mut open = OpenMenu::default();
    if !open.open(rustphin_view::menu::new_menu(&templates), ()) {
        return;
    }
    let rows = open.rows().unwrap_or_default();
    s.menu = Some(Menu::new(rows, (x, y), Owner::Pane(pane, open)));
}

/// Shows the places panel's menu, which it has just opened, at (`x`, `y`).
pub fn open_places(s: &mut Ui, x: f32, y: f32) {
    if let Some(rows) = s.places.panel.menu_rows() {
        s.menu = Some(Menu::new(rows, (x, y), Owner::Places));
    }
}

/// What the RUNE build knows for the menu now. The clipboard, the
/// applications for a file, archives, the trash and administrator mode
/// come with W-173f and W-173g; until then their rows are left out or
/// shown as the facts make them.
fn facts(s: &Ui, pane: At, on_selection: bool) -> MenuFacts {
    let shown = s.tabs.at(pane);
    let rows = if on_selection {
        shown.selected_rows()
    } else {
        Vec::new()
    };
    let snapshot = shown.snapshot().filter(|_| on_selection);
    let single_container = rows.len() == 1 && shown.is_container(rows[0]);
    let types = crate::types::get();
    // Open with: the applications of a single file's type, the default first.
    let applications = match (rows.as_slice(), snapshot, types) {
        ([row], Some(snapshot), Some(types)) if !single_container => types
            .applications(types.mime(snapshot.name(*row), false))
            .into_iter()
            .map(|app| rustphin_view::menu::AppChoice {
                icon: types.app_icon(&app.id).map(std::sync::Arc::from),
                id: app.id,
                name: app.name,
            })
            .collect(),
        _ => Vec::new(),
    };
    let (all_archives, extract_folder, compress_names) = match snapshot {
        Some(snapshot) if !rows.is_empty() => {
            let all_archives = rows.iter().all(|&row| {
                let name = snapshot.name(row);
                !snapshot.is_container(row)
                    && rustphin_view::archives::opener(
                        name,
                        types.map(|types| types.mime(name, false)),
                    )
                    .is_some()
            });
            let extract_folder = (rows.len() == 1)
                .then(|| rustphin_view::archives::folder_for(snapshot.name(rows[0])));
            let entries: Vec<(&[u8], bool)> = rows
                .iter()
                .map(|&row| (snapshot.name(row), snapshot.is_container(row)))
                .collect();
            let listed = snapshot.listed_names();
            (
                all_archives,
                extract_folder,
                rustphin_view::archives::quick_names(&entries, |name| listed.contains(name)),
            )
        }
        _ => (false, None, Default::default()),
    };
    MenuFacts {
        on_selection,
        count: rows.len(),
        single_container,
        in_trash: shown.trash_dir().is_some(),
        as_administrator: s.admin(),
        read_only: shown.read_only(),
        can_paste: crate::hub::with(|hub| hub.board.can_paste()),
        can_link: !s.admin() && crate::hub::with(|hub| hub.board.can_link()),
        applications,
        types_ready: types.is_some(),
        all_archives,
        remote: snapshot
            .is_some_and(|snapshot| crate::remote::address_of(snapshot.path()).is_some()),
        extract_folder,
        compress_names,
        phones: match snapshot {
            Some(snapshot) if !rows.iter().any(|&row| snapshot.is_container(row)) => {
                crate::phones::known()
            }
            _ => Vec::new(),
        },
        services: Default::default(),
    }
}

/// Closes the menu without running anything.
fn close(s: &mut Ui, tx: &mut Tx) {
    match s.menu.take().map(|menu| menu.owner) {
        Some(Owner::Places) => {
            let effects = s.places.panel.run_menu("");
            crate::places::apply(s, effects);
        }
        Some(Owner::Drop(mut open)) => {
            if let Some(drag) = open.close().and_then(|dropping| dropping.drag) {
                tx.finish_drop(drag, None);
            }
        }
        _ => {}
    }
}

/// Closes the menu and hands the row at `path` to its owner. A pane
/// command this build does not carry out yet says so.
fn run(s: &mut Ui, path: &str, tx: &mut Tx) {
    let Some(menu) = s.menu.take() else {
        return;
    };
    let label = find(&menu.rows, path)
        .map(|row| row.label.clone())
        .unwrap_or_default();
    match menu.owner {
        Owner::Places => {
            let effects = s.places.panel.run_menu(path);
            crate::places::apply(s, effects);
        }
        Owner::Drop(mut open) => {
            if let Some((choice, dropping)) = open.choose(path) {
                let Dropping {
                    sources,
                    into,
                    admin,
                    drag,
                } = dropping;
                if let Some(drag) = drag {
                    let done = match choice {
                        DropChoice::Move => Some(rune::DragOperation::Move),
                        // For the source a link is a copy: its files stay.
                        DropChoice::Copy | DropChoice::Link | DropChoice::Extract => {
                            Some(rune::DragOperation::Copy)
                        }
                        DropChoice::Cancel => None,
                    };
                    tx.finish_drop(drag, done);
                }
                match choice {
                    DropChoice::Move => crate::hub::drop_files(sources, into, false, admin),
                    DropChoice::Copy => crate::hub::drop_files(sources, into, true, admin),
                    DropChoice::Link => {
                        crate::hub::start(
                            rustphin_core::ops::Request::Link { sources, into },
                            false,
                        );
                    }
                    DropChoice::Extract => {
                        let requests = rustphin_view::selection_actions::extract_requests(
                            sources,
                            &into,
                            rustphin_core::ops::Layout::Here,
                            false,
                        );
                        for request in requests {
                            crate::hub::start(request, admin);
                        }
                    }
                    DropChoice::Cancel => {}
                }
            }
        }
        Owner::Search(mut open) => {
            if let Some((choice, ())) = open.choose(path) {
                crate::search::filter(s, choice.filters, tx);
            }
        }
        Owner::Tab(mut open) => {
            if let Some((choice, key)) = open.choose(path)
                && let Some(row) = s.tabs.workspace().row_of(key)
            {
                match choice {
                    TabChoice::Duplicate => s.tabs.duplicate(row),
                    TabChoice::ToNewWindow => crate::tabs_view::to_new_window(s, row),
                    TabChoice::Close => crate::tabs_view::close_tab(s, row, tx),
                }
            }
        }
        Owner::Pane(pane, mut open) => {
            s.tabs.focus(pane);
            let done = open
                .choose(path)
                .is_some_and(|(command, ())| match command {
                    // Another trash, to browse.
                    MenuCommand::OpenTrash(files) => {
                        s.tabs.at_mut(pane).open(files);
                        true
                    }
                    MenuCommand::OpenWith(app) => {
                        if let [path] = crate::pane_ops::selected_paths(s).as_slice() {
                            let what = crate::launch::Launch::Open {
                                path: path.clone(),
                                app: Some(app.id),
                            };
                            crate::launch::launch(s, what);
                        }
                        true
                    }
                    MenuCommand::Service(choice) => {
                        run_service(s, choice.id);
                        true
                    }
                    MenuCommand::FolderDiskUsage => {
                        crate::pane_ops::folder_disk_usage(s);
                        true
                    }
                    MenuCommand::SendTo(phone) => {
                        let files = crate::pane_ops::selected_paths(s);
                        crate::phones::send_to(s, phone, files);
                        true
                    }
                    MenuCommand::FolderDuplicates => {
                        crate::pane_ops::folder_duplicates(s);
                        true
                    }
                    MenuCommand::FolderProperties => {
                        crate::pane_ops::folder_properties(s);
                        true
                    }
                    MenuCommand::ContextMenuSettings => {
                        crate::launch::launch(
                            s,
                            crate::launch::Launch::SettingsPage(
                                rustphin_view::settings_form::Page::ContextMenu,
                            ),
                        );
                        true
                    }
                    MenuCommand::ChooseApplication => {
                        if let [path] = crate::pane_ops::selected_paths(s).as_slice() {
                            crate::chooser::open(s, path.clone(), false);
                            tx.focus_when_shown(crate::chooser::SEARCH, false);
                        }
                        true
                    }
                    MenuCommand::AddToPlaces => {
                        if let [folder] = crate::pane_ops::selected_paths(s).as_slice() {
                            let effects = s.places.panel.add_folder(folder.clone(), None);
                            crate::places::apply(s, effects);
                        }
                        true
                    }
                    MenuCommand::PasteInto => {
                        if let [folder] = crate::pane_ops::selected_paths(s).as_slice() {
                            crate::hub::paste(folder.clone(), s.admin());
                        }
                        true
                    }
                    MenuCommand::NewFromTemplate { index, .. } => {
                        crate::pane_ops::create_from_template(s, index);
                        true
                    }
                    command => command
                        .action()
                        .is_some_and(|action| crate::commands::run(s, Action::Pane(action), tx)),
                });
            if !done {
                s.say(
                    format!(
                        "\u{201c}{label}\u{201d} comes to this build with the desktop exchange (W-173g)."
                    ),
                    false,
                );
            }
        }
    }
}

/// Runs the service menus' action `id` on the active pane's selection.
pub fn run_service(s: &mut Ui, id: String) {
    let files = crate::pane_ops::selected_paths(s);
    if !files.is_empty() {
        crate::launch::launch(s, crate::launch::Launch::Service { id, files });
    }
}

/// The row at `path`, in the menu or a submenu.
fn find<'a>(rows: &'a [DrawnRow], path: &str) -> Option<&'a DrawnRow> {
    rows.iter().find_map(|row| {
        if row.path == path {
            return Some(row);
        }
        match &row.kind {
            DrawnKind::Submenu(items) => find(items, path),
            _ => None,
        }
    })
}

/// A key while the menu is open.
fn key(s: &mut Ui, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let key = match ev.key {
        Key::Up => MenuKey::Up,
        Key::Down => MenuKey::Down,
        Key::Left => MenuKey::Left,
        Key::Right => MenuKey::Right,
        Key::Enter => MenuKey::Accept,
        // Escape is the modal's: it dismisses the menu.
        _ => return false,
    };
    let Some(menu) = s.menu.as_mut() else {
        return false;
    };
    let Some(state) = menu.state.as_mut() else {
        return false;
    };
    match on_key(&menu.keys, state, key) {
        MenuEffect::Stay => {
            // The keyboard's row stays in view, at each level shown.
            // (By key path: RUNE's scope is one segment, and these keys
            // have slashes.)
            tx.scroll_into_view(format!("menu/rows/row-{}", state.cursor));
            if state.submenu {
                tx.scroll_into_view(format!("menu/sub/rows/row-{}", state.sub_cursor));
                if let Some(at) = state.nested {
                    tx.scroll_into_view(format!("menu/nested/rows/row-{at}"));
                }
            }
        }
        MenuEffect::Close => close(s, tx),
        MenuEffect::Run(path) => run(s, &path, tx),
    }
    true
}

/// A row's height in the menu.
fn row_height(row: &DrawnRow) -> f32 {
    match row.kind {
        DrawnKind::Separator => SEPARATOR,
        _ => size::MENU_ROW,
    }
}

/// The menu over the window, when one is open.
pub fn view(s: &Ui, window: [f32; 2]) -> Option<El> {
    let menu = s.menu.as_ref()?;
    // As tall as its rows; it scrolls only in a window too short for them
    // (W-193).
    let height = column_height(&menu.keys, size::MENU_ROW, SEPARATOR, CHROME).min(window[1]);
    let (x, y) = menu.at;
    let wanted = if opens_upward(height, window[1] - y, y) {
        y - height
    } else {
        y
    };
    let top = wanted.min(window[1] - height).max(0.0);
    let left = x.min(window[0] - size::MENU - 2.0 * HALO).max(0.0);
    let state = menu.state;
    let rows = menu.rows.iter().enumerate().map(|(index, row)| {
        let cursor = state.is_some_and(|state| state.cursor == index);
        entry_row(s, row, cursor, Place::Top(index)).key(format!("row-{index}"))
    });
    let card = surface(s, "menu", rows, window[1], Some(&menu.scrolled[0]))
        .focusable(true)
        .autofocus()
        .on_key(|s: &mut Ui, ev: &KeyEvent, tx: &mut Tx| key(s, ev, tx))
        .role("menu")
        .label(if menu.is_places() {
            "Places menu"
        } else {
            "Context menu"
        });
    // The submenus are the layer's too: a press in one is not outside.
    let mut layer = el()
        .key("menu/layer")
        .absolute(left, top)
        .w(size::MENU + 2.0 * HALO)
        .modal_tx(true, close)
        .child(card);
    // The open submenu, beside its row.
    if let Some(state) = state.filter(|state| state.submenu)
        && let Some(DrawnKind::Submenu(items)) = menu.rows.get(state.cursor).map(|row| &row.kind)
    {
        // Level with its row, moved up as far as it must to stay in the
        // window.
        let sub_height = (items.iter().map(row_height).sum::<f32>() + CHROME).min(window[1]);
        let row_top = (menu.rows[..state.cursor]
            .iter()
            .map(row_height)
            .sum::<f32>()
            - menu.scrolled[0].get())
        .min(window[1] - sub_height - top)
        .max(-top);
        let beside = if left + 2.0 * size::MENU <= window[0] {
            size::MENU
        } else {
            -size::MENU
        };
        let sub_rows = items.iter().enumerate().map(|(index, row)| {
            entry_row(s, row, state.sub_cursor == index, Place::Sub(index))
                .key(format!("row-{index}"))
        });
        layer = layer.child(
            el().absolute(beside, row_top)
                .w(size::MENU + 2.0 * HALO)
                .child(
                    surface(s, "menu/sub", sub_rows, window[1], Some(&menu.scrolled[1]))
                        .role("menu"),
                ),
        );
        // A submenu of the submenu (an action's own, inside Actions):
        // onward on the same side where there is room, else back over the
        // menu, and never out of the window.
        if let (Some(at), Some(DrawnKind::Submenu(inner))) = (
            state.nested,
            items.get(state.sub_cursor).map(|row| &row.kind),
        ) {
            let card = size::MENU + 2.0 * HALO;
            let onward = left + 2.0 * beside;
            let across = if onward >= 0.0 && onward + card <= window[0] {
                2.0 * beside
            } else {
                0.0
            };
            let height = (inner.iter().map(row_height).sum::<f32>() + CHROME).min(window[1]);
            let down = (row_top
                + items[..state.sub_cursor]
                    .iter()
                    .map(row_height)
                    .sum::<f32>()
                - menu.scrolled[1].get())
            .min(window[1] - height - top)
            .max(-top);
            let rows = inner.iter().enumerate().map(|(index, row)| {
                entry_row(s, row, at == index, Place::Nested(index)).key(format!("row-{index}"))
            });
            layer = layer.child(
                el().absolute(across, down)
                    .w(card)
                    .child(surface(s, "menu/nested", rows, window[1], None).role("menu")),
            );
        }
    }
    Some(layer)
}

/// A floating surface: solid, outlined in royal blue (D-017, D-038).
/// It scrolls only when the window's height (`room`) cannot hold it, and
/// then fades at the edge with rows past it, so none hides unannounced
/// (W-193).
fn surface(
    s: &Ui,
    key: &str,
    rows: impl IntoIterator<Item = El>,
    room: f32,
    scrolled: Option<&std::rc::Rc<std::cell::Cell<f32>>>,
) -> El {
    let t = &s.theme;
    let mut card = col()
        .key(format!("{key}/rows"))
        .w_full()
        .max_h(room - 2.0 * HALO)
        .px(space::XS)
        .py(space::XS)
        .squircle(size::RADIUS_LG)
        .fill(t.raised)
        .border(1.0, t.border_accent)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        .scroll_edge_fade(space::LG)
        .scroll_margin(space::LG)
        .children(rows);
    if let Some(scrolled) = scrolled {
        let scrolled = scrolled.clone();
        card = card.on_scroll_offset(move |at| scrolled.set(at.offset[1]));
    }
    el().key(key.to_owned())
        .transition(crate::motion::menu())
        .w_full()
        .px(HALO)
        .py(HALO)
        .squircle(size::RADIUS_LG + HALO)
        .border(HALO, t.glow)
        .child(card)
}

/// Which row: of the menu, of its open submenu, or of that one's.
#[derive(Clone, Copy)]
enum Place {
    Top(usize),
    Sub(usize),
    Nested(usize),
}

/// One row: icon, words, key; a chevron for a submenu; a hairline for a
/// separator.
fn entry_row(s: &Ui, drawn: &DrawnRow, cursor: bool, place: Place) -> El {
    let t = &s.theme;
    let submenu = match drawn.kind {
        DrawnKind::Separator => {
            return el()
                .w_full()
                .h(SEPARATOR)
                .center()
                .child(crate::widgets::divider(t));
        }
        DrawnKind::Submenu(_) => true,
        DrawnKind::Item => false,
    };
    let enabled = drawn.enabled;
    let ink = if enabled { t.text } else { t.text_disabled };
    let quiet = if enabled {
        t.text_muted
    } else {
        t.text_disabled
    };
    // An application's own icon, in colour; else the row's outline.
    let image = match (&drawn.icon, s.icons.as_ref()) {
        (Some(RowIcon::Image(path)), Some(icons)) => Some(
            el().size(size::ICON, size::ICON)
                .pixels(icons.picture(path, size::ICON, s.scale.get()).pixels()),
        ),
        _ => None,
    };
    let glyph = match &drawn.icon {
        Some(RowIcon::Symbol(symbol)) => icons::by_name(&symbol.lucide_name()),
        _ => None,
    }
    .unwrap_or(&icons::APP_WINDOW);
    let mut line = row()
        .w_full()
        .h(size::MENU_ROW)
        .px(space::SM)
        .gap(space::SM)
        .center_y()
        .squircle(size::RADIUS)
        .fill(if cursor && enabled {
            t.hover
        } else {
            rune::Color::TRANSPARENT
        })
        .role("menuitem")
        .label(if drawn.shortcut.is_empty() {
            drawn.label.clone()
        } else {
            format!("{} ({})", drawn.label, drawn.shortcut)
        })
        .disabled(!enabled)
        .child(image.unwrap_or_else(|| icon(glyph, size::ICON).color(quiet)))
        .child(
            text(drawn.label.clone())
                .font(t.body())
                .color(ink)
                .truncate()
                .grow(1.0)
                .shrink(),
        );
    if !drawn.shortcut.is_empty() {
        line = line.child(
            text(drawn.shortcut.clone())
                .font(t.small_data())
                .color(quiet),
        );
    }
    if submenu {
        line = line.child(icon(&icons::CHEVRON_RIGHT, size::ICON_SMALL).color(quiet));
    }
    if !enabled {
        return line;
    }
    let path = drawn.path.clone();
    line.hover(t.hover)
        .on_hover(move |s: &mut Ui| point_at(s, place, submenu))
        .on_press(move |s: &mut Ui, tx: &mut Tx| {
            if submenu {
                point_at(s, place, true);
            } else {
                run(s, &path, tx);
            }
        })
}

/// The pointer is on a row: the keyboard follows it, and a submenu's row
/// opens its submenu.
fn point_at(s: &mut Ui, place: Place, submenu: bool) {
    let Some(state) = s.menu.as_mut().and_then(|menu| menu.state.as_mut()) else {
        return;
    };
    match place {
        Place::Top(index) => {
            state.cursor = index;
            state.submenu = submenu;
            state.sub_cursor = 0;
            state.nested = None;
        }
        Place::Sub(index) => {
            state.submenu = true;
            state.sub_cursor = index;
            state.nested = submenu.then_some(0);
        }
        Place::Nested(index) => state.nested = Some(index),
    }
}
