//! What the active pane's commands do to files (W-126, W-173f), as the Qt
//! pane does it: the pane hands its facts to
//! `rustphin_view::selection_actions::plan` and carries out the plan
//! through the hub (the engine, D-011); renaming in place; copying,
//! cutting and pasting through the file clipboard; Copy location.

use std::path::PathBuf;

use rustphin_core::{display_name, ops::Request};
use rustphin_view::{
    operations::Listed,
    selection_actions::{Facts, Plan, Select, Selected, SelectionAction, plan},
};

use crate::{app::Ui, hub, tabs::At};

/// Carries out `action` on the active pane's selection as the planner
/// decides; false when nothing applied.
pub fn act(s: &mut Ui, action: SelectionAction) -> bool {
    let at = s.tabs.active_at();
    let admin = s.admin();
    let pane = s.tabs.at(at);
    let Some(snapshot) = pane.snapshot().cloned() else {
        return false;
    };
    let rows = pane.selected_rows();
    let types = crate::types::get();
    let selected = rows
        .iter()
        .map(|&row| {
            let is_dir = snapshot.is_container(row);
            let name = snapshot.name(row);
            Selected {
                name,
                is_dir,
                listed: listed_of(&snapshot, row),
                archive: (action.reads_archives() && !is_dir)
                    .then(|| {
                        let mime = types.as_ref().map(|types| types.mime(name, false));
                        rustphin_view::archives::opener(name, mime)
                    })
                    .flatten(),
            }
        })
        .collect();
    let planned = plan(
        action,
        &Facts {
            folder: snapshot.path(),
            in_trash: pane.trash_dir().is_some(),
            as_administrator: admin,
            read_only: pane.read_only(),
            selected,
            listing: &*snapshot,
        },
    );
    match planned {
        Plan::Nothing => return false,
        Plan::Say(words) => hub::say(words, false),
        Plan::Trash { paths, listed } => hub::trash(paths, listed, s.admin()),
        Plan::Delete { paths, listed } => hub::delete(paths, listed, s.admin()),
        Plan::Start { requests, select } => {
            let pane = s.tabs.at_mut(at);
            match select {
                Select::Nothing => {}
                Select::All(names) => pane.state_mut().select_all_when_seen(names),
                Select::AndRename(name) => pane.state_mut().select_when_seen(name, true),
            }
            for request in requests {
                hub::start(request, admin);
            }
        }
        Plan::Open(dialog) => s.dialogs.asked = Some(dialog),
    }
    true
}

/// What a question lists for the entry at `row`.
pub fn listed_of(snapshot: &rustphin_core::Snapshot, row: usize) -> Listed {
    let folder = snapshot.is_container(row);
    Listed {
        folder,
        size: (!folder)
            .then(|| snapshot.metadata(row).map(|meta| meta.size))
            .flatten(),
    }
}

/// The active pane's selected entries and what a question lists for each.
fn listed_selection(s: &Ui) -> (Vec<PathBuf>, Vec<Listed>) {
    let pane = s.pane();
    let Some(snapshot) = pane.snapshot() else {
        return Default::default();
    };
    pane.selected_rows()
        .into_iter()
        .map(|row| (snapshot.entry_path(row), listed_of(snapshot, row)))
        .unzip()
}

/// The active pane's selected entries.
pub fn selected_paths(s: &Ui) -> Vec<PathBuf> {
    listed_selection(s).0
}

/// F2: renames the focused entry in place, or several at once (batch
/// rename) when more are selected.
pub fn begin_rename(s: &mut Ui) {
    if act(s, SelectionAction::BatchRename) {
        return;
    }
    let pane = s.pane();
    let name = pane.snapshot().and_then(|snapshot| {
        let row = pane.focus_row()?;
        pane.selected_rows()
            .contains(&row)
            .then(|| snapshot.name(row).to_vec())
    });
    if let Some(name) = name {
        let at = s.tabs.active_at();
        rename_name(s, at, name);
    }
}

/// Opens the name field over the entry called `name` in the pane `at`,
/// with its name before the extension selected.
pub fn rename_name(s: &mut Ui, at: At, name: Vec<u8>) {
    s.tabs.at_mut(at).begin_renaming(name);
}

/// Ends renaming in the pane `at`: renames the entry when `apply` and the
/// name changed, then selects it under its new name.
/// A name field the keyboard left (a click elsewhere, Tab) keeps what was
/// typed, as Enter does; a name that cannot be used is cancelled and said
/// why, not left open without the keyboard (W-214). True when one closed.
pub fn follow_renames(s: &mut Ui) -> bool {
    let mut closed = false;
    for at in s.tabs.ats() {
        let left = s
            .tabs
            .at(at)
            .rename
            .as_ref()
            .is_some_and(|field| !field.focused);
        if !left {
            continue;
        }
        finish_rename(s, at, true);
        if s.tabs.at(at).rename.is_some() {
            let why = s.tabs.at_mut(at).rename_problem.take();
            finish_rename(s, at, false);
            if let Some(why) = why {
                s.say(why, true);
            }
        }
        closed = true;
    }
    closed
}

pub fn finish_rename(s: &mut Ui, at: At, apply: bool) {
    let admin = s.admin();
    let pane = s.tabs.at_mut(at);
    // A name that cannot be used keeps the field open, says why and shakes
    // it, rather than closing on an error (W-174d).
    if apply && let Some(field) = &pane.rename {
        let typed = field.text.as_str();
        if !typed.is_empty()
            && let Err(error) = rustphin_core::ops::validate_name(std::ffi::OsStr::new(typed))
        {
            pane.rename_problem = Some(rustphin_view::operations::name_problem(&error));
            pane.shake = true;
            return;
        }
    }
    pane.rename_problem = None;
    let typed = pane
        .rename
        .take()
        .map(|field| field.text.clone())
        .unwrap_or_default();
    let Some(old) = pane.state_mut().take_renaming() else {
        return;
    };
    let unchanged = typed.is_empty() || typed == display_name(&old);
    let path = pane.state().entry_path(&old);
    if let Some(path) = path.filter(|_| apply && !unchanged) {
        pane.state_mut()
            .select_when_seen(typed.clone().into_bytes(), false);
        hub::start(
            Request::Rename {
                path,
                new_name: typed.into(),
            },
            admin,
        );
    }
}

/// Keeps the name typed in the pane `at` and opens the name field on the
/// entry before (`by` -1) or after (1). At the end of the list the field only
/// closes; a name that cannot be used keeps it open.
pub fn rename_beside(s: &mut Ui, at: At, by: isize) {
    let pane = s.tabs.at(at);
    let beside = pane
        .state()
        .renaming()
        .and_then(|name| pane.beside(name, by));
    finish_rename(s, at, true);
    let pane = s.tabs.at_mut(at);
    let (Some(name), None) = (beside, &pane.rename) else {
        return;
    };
    // The renamed entry does not take the selection back when it arrives.
    pane.state_mut().forget_select_when_seen();
    if let Some(snapshot) = pane.snapshot().cloned()
        && let Some(row) = snapshot.row_of(&name)
    {
        pane.state_mut().selection_mut().select_only(&snapshot, row);
        pane.scroll_to(name.clone());
        pane.begin_renaming(name);
    }
}

/// Puts the selected entries on the clipboard; `cut` moves them on paste.
pub fn pick_up(s: &mut Ui, cut: bool) {
    let (paths, _) = listed_selection(s);
    hub::pick_up(paths, cut);
}

/// Restore: brings the selected entries back from the trash shown.
pub fn restore(s: &mut Ui) {
    let Some(dir) = s.pane().trash_dir() else {
        return;
    };
    let (contents, _) = listed_selection(s);
    if !contents.is_empty() {
        hub::restore(dir, contents);
    }
}

/// Empty trash…: asks, then removes everything in the trash shown.
pub fn empty_trash(s: &mut Ui) {
    if let Some(dir) = s.pane().trash_dir() {
        hub::empty_trash(dir);
    }
}

/// Opens the user's own trash.
pub fn open_trash(s: &mut Ui) {
    match crate::hub::with(|hub| hub.trash()).map(|trash| trash.home_files_dir()) {
        Some(Ok(folder)) => s.pane_mut().open(folder),
        Some(Err(error)) => hub::say(format!("The trash could not be opened: {error}."), true),
        None => hub::say("There is no trash for this user.".to_owned(), true),
    }
}

/// Pastes the clipboard's files into the folder shown.
pub fn paste(s: &mut Ui) {
    if s.pane().trash_dir().is_some() {
        return;
    }
    if let Some(folder) = s.pane().location() {
        hub::paste(folder, s.admin());
    }
}

/// Puts the selected entries in the tray.
pub fn add_to_tray(s: &mut Ui) {
    if s.pane().trash_dir().is_none() {
        let (paths, _) = listed_selection(s);
        hub::collect(paths);
    }
}

/// Copies, or moves, the tray's entries into the folder shown.
pub fn empty_tray(s: &mut Ui, moving: bool) {
    if let Some(folder) = s
        .pane()
        .location()
        .filter(|_| s.pane().trash_dir().is_none())
    {
        hub::empty_tray(folder, moving, s.admin());
    }
}

/// Makes links to the clipboard's files in the folder shown.
pub fn paste_links(s: &mut Ui) {
    if s.pane().trash_dir().is_some() || s.admin() {
        return;
    }
    if let Some(folder) = s.pane().location() {
        hub::paste_links(folder);
    }
}

/// Copy (or move) the selection to the other view: into the folder the
/// other side of a split view shows, or why not.
pub fn to_other_view(s: &mut Ui, moving: bool) {
    let (selected, _) = listed_selection(s);
    let how = if moving {
        rustphin_view::workspace::Transfer::Move
    } else {
        rustphin_view::workspace::Transfer::Copy
    };
    match s.tabs.workspace().transfer(how, selected) {
        Ok(request) => hub::start(request, s.admin()),
        Err(reason) => hub::say(reason.to_owned(), false),
    }
}

/// Files dropped on the window at the element `picked` (its path in the
/// element tree): on a place, folders become places; on a folder of a pane,
/// they go into it; elsewhere in a pane, into the folder it shows.
pub fn drop_at(s: &mut Ui, picked: Option<&str>, dropped: crate::desktop::Dropped) {
    use crate::target::{Target, target};
    let (serial, entry) = match picked.map_or(Target::Elsewhere, target) {
        Target::Crumb(at) => {
            if let Some(into) = crate::toolbar::crumb_folder(s, at) {
                drop_into(s, into, dropped);
            }
            return;
        }
        Target::Place(id) => {
            // Which are folders is asked off the UI thread: a path on a
            // network mount can take long to answer.
            let paths = dropped.paths;
            s.poster().spawn(
                "rustphin-drop",
                move || {
                    paths
                        .into_iter()
                        .filter(|path| path.is_dir())
                        .collect::<Vec<_>>()
                },
                move |ui, folders| {
                    let panel = &mut ui.places.panel;
                    let at = panel
                        .rows()
                        .iter()
                        .position(|row| crate::target::place_id(row) == id);
                    let effects = panel.drop_folders(folders, at);
                    crate::places::apply(ui, effects);
                },
            );
            return;
        }
        Target::Pane { serial, entry } => (serial, entry),
        Target::Tray => return hub::collect(dropped.paths),
        // As in Dolphin. A tab also opens when the drag rests on it.
        Target::Tab(key) => {
            let workspace = s.tabs.workspace();
            let tab = workspace.row_of(key).and_then(|row| workspace.tab(row));
            let into = tab.and_then(|tab| {
                let side = tab.active_pane();
                let pane = s.tabs.at(At { tab: key, side });
                pane.location().filter(|_| pane.trash_dir().is_none())
            });
            if let Some(into) = into {
                drop_into(s, into, dropped);
            }
            return;
        }
        Target::Hidden(_) | Target::Elsewhere => return,
    };
    let Some(pane) = s.tabs.all_mut().find(|pane| pane.serial() == serial) else {
        return;
    };
    if pane.trash_dir().is_some() {
        return;
    }
    let Some(snapshot) = pane.snapshot().cloned() else {
        return;
    };
    // shortcut: a row's key is its entry id in the details view only; in the
    // icons and compact views a drop goes into the folder shown.
    let into = row_folder(&snapshot, entry).unwrap_or_else(|| snapshot.path().to_owned());
    drop_into(s, into, dropped);
}

/// Moves or copies what was `dropped` into the folder `into`, or asks which.
fn drop_into(s: &mut Ui, into: std::path::PathBuf, dropped: crate::desktop::Dropped) {
    let admin = s.admin();
    let sources = rustphin_view::operations::droppable(dropped.paths, &into);
    if sources.is_empty() {
        return;
    }
    use rune::DragOperation;
    match dropped.action {
        Some(DragOperation::Copy) => hub::drop_files(sources, into, true, admin),
        Some(DragOperation::Move) => hub::drop_files(sources, into, false, admin),
        // No key said which: ask where it landed, as Dolphin does (W-213).
        _ => {
            let (x, y) = dropped.at;
            crate::menu::open_drop(
                s,
                x,
                y,
                crate::menu::Dropping {
                    sources,
                    into,
                    admin,
                    drag: dropped.drag,
                },
            );
        }
    }
}

/// The folder of the row with entry id `entry`, when it is one.
fn row_folder(
    snapshot: &rustphin_core::Snapshot,
    entry: Option<u32>,
) -> Option<std::path::PathBuf> {
    entry
        .and_then(|id| snapshot.row_of_entry(id))
        .filter(|&row| snapshot.is_container(row))
        .map(|row| snapshot.entry_path(row))
}

/// A drag of files rested over the element at `picked` (spring-loaded
/// folders, docs/history/plans.md): a folder row there opens in its pane, so the
/// drop can go deeper.
pub fn spring_open(s: &mut Ui, picked: Option<&str>) {
    use crate::target::{Target, target};
    let (serial, entry) = match picked.map_or(Target::Elsewhere, target) {
        Target::Pane { serial, entry } => (serial, entry),
        Target::Tab(key) => {
            if let Some(row) = s.tabs.workspace().row_of(key) {
                s.tabs.activate(row);
            }
            return;
        }
        Target::Crumb(at) | Target::Hidden(at) => {
            if let Some(folder) = crate::toolbar::crumb_folder(s, at) {
                s.pane_mut().open(folder);
            }
            return;
        }
        Target::Place(_) | Target::Tray | Target::Elsewhere => return,
    };
    let Some(pane) = s.tabs.all_mut().find(|pane| pane.serial() == serial) else {
        return;
    };
    if let Some(folder) = pane
        .snapshot()
        .and_then(|snapshot| row_folder(snapshot, entry))
    {
        pane.open(folder);
    }
}

/// Enter, or a click that opens: one folder opens here; files open with
/// their applications, as the Qt pane's `activate_selected`.
pub fn activate(s: &mut Ui) {
    let pane = s.pane_mut();
    let Some(snapshot) = pane.snapshot().cloned() else {
        return;
    };
    let mut rows = pane.selected_rows();
    if rows.is_empty() {
        rows.extend(pane.focus_row());
    }
    if let [row] = rows[..]
        && snapshot.is_container(row)
    {
        pane.open(snapshot.entry_path(row));
        return;
    }
    let files = rows
        .into_iter()
        .filter(|&row| !snapshot.is_container(row))
        .map(|row| snapshot.entry_path(row))
        .collect();
    activate_files(s, files);
}

/// Files activated (together): what each one is is read on one worker. A
/// document opens with its type's default application; a program or an
/// application shortcut runs after asking, unless Settings already answered
/// (Confirmations), each question asked in turn.
pub fn activate_files(s: &mut Ui, paths: Vec<PathBuf>) {
    use rustphin_platform::apps::launch_kind;
    if paths.is_empty() {
        return;
    }
    s.poster().spawn(
        "rustphin-activate",
        move || {
            paths
                .into_iter()
                .map(|path| {
                    let kind = launch_kind(&path);
                    (path, kind)
                })
                .collect::<Vec<_>>()
        },
        |s, kinds| {
            for (path, kind) in kinds {
                launch_as(s, path, kind);
            }
        },
    );
}

/// Opens, runs or asks about `path`, which is `kind`.
fn launch_as(s: &mut Ui, path: PathBuf, kind: rustphin_platform::apps::LaunchKind) {
    use rustphin_platform::apps::LaunchKind;
    let (name, program) = match kind {
        LaunchKind::Document => {
            return crate::launch::launch(s, crate::launch::Launch::Open { path, app: None });
        }
        LaunchKind::Unreadable(message) => return hub::say(message, true),
        LaunchKind::Program => (String::new(), true),
        LaunchKind::Desktop { name } => (name, false),
    };
    use rustphin_view::{questions::Answer, settings::Programs};
    let choice = crate::prefs::with(|store| store.settings().confirmations().programs);
    let decided = match (choice, program) {
        (Programs::Run, _) => Some(Answer::Run),
        (Programs::Open, true) => Some(Answer::Open),
        _ => None,
    };
    match decided {
        Some(answer) => carry_out(s, path, program, answer),
        None => {
            let name = if name.is_empty() {
                rustphin_view::questions::label(&path)
            } else {
                name
            };
            let location = path
                .parent()
                .map(|folder| folder.display().to_string())
                .unwrap_or_default();
            let shown = rustphin_view::questions::launch(&name, &location, program);
            // One question at a time; the others wait their turn.
            if s.launching.is_none() {
                s.launching = Some((path, program, shown));
            } else {
                s.launch_queue.push_back((path, program, shown));
            }
        }
    }
}

/// Runs, opens or leaves the file, as the run question was answered.
pub fn carry_out(
    s: &mut Ui,
    path: PathBuf,
    program: bool,
    answer: rustphin_view::questions::Answer,
) {
    use rustphin_view::questions::Answer;
    let what = match answer {
        Answer::Run => crate::launch::Launch::Run { path, program },
        Answer::Open => crate::launch::Launch::Open { path, app: None },
        _ => return,
    };
    crate::launch::launch(s, what);
}

/// The New menu's templates, from the user's and the system's folders:
/// read once in the background; KDE's built-in ones until then.
pub fn new_files() -> Vec<rustphin_platform::templates::NewFile> {
    use rustphin_platform::{templates, xdg};
    static FILES: std::sync::OnceLock<Vec<templates::NewFile>> = std::sync::OnceLock::new();
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        std::thread::spawn(|| {
            let folder = xdg::home()
                .and_then(|home| templates::templates_dir(&home, xdg::config_home().as_deref()));
            let _ = FILES.set(templates::load(folder.as_deref(), &xdg::data_dirs()));
        });
    });
    FILES.get().cloned().unwrap_or_else(templates::built_in)
}

/// New, from the template at `index` of [`new_files`]: a free name in the
/// folder shown, then its name field open, as the Qt pane does.
pub fn create_from_template(s: &mut Ui, index: usize) {
    let admin = s.admin();
    let Some(file) = new_files().get(index).cloned() else {
        return;
    };
    let pane = s.pane_mut();
    let Some(snapshot) = pane.snapshot().cloned() else {
        return;
    };
    let name = rustphin_platform::templates::free_file_name(&file.file_name, |name| {
        snapshot.row_of(name.as_bytes()).is_some()
    });
    pane.state_mut()
        .select_when_seen(name.clone().into_bytes(), true);
    hub::start(
        Request::CreateFromTemplate {
            parent: snapshot.path().to_owned(),
            name: name.into(),
            template: file.template,
        },
        admin,
    );
}

/// Properties: the selected entry's, in a window of its own; those of several
/// together in a dialog (I-03); with nothing selected the folder's that is shown, as in Dolphin.
pub fn properties(s: &mut Ui) {
    let (paths, _) = listed_selection(s);
    match paths.len() {
        0 => folder_properties(s),
        1 => paths
            .into_iter()
            .for_each(|path| crate::properties::open(s, path)),
        _ => crate::op_dialogs::open_several(s, paths),
    }
}

/// Tags and rating…: the dialog for the selected entries. KDE's administrator
/// helper sets no attributes.
pub fn edit_tags(s: &mut Ui) {
    let (paths, _) = listed_selection(s);
    if s.pane().trash_dir().is_some() {
        return;
    }
    if s.admin() {
        s.say("Tags cannot be changed as administrator.".to_owned(), false);
        return;
    }
    if paths.is_empty() {
        s.say("Select what to tag.".to_owned(), false);
        return;
    }
    crate::op_dialogs::open_tags(s, paths);
}

/// The Properties of the folder the active pane shows; a trash has none.
pub fn folder_properties(s: &mut Ui) {
    let pane = s.pane();
    if pane.trash_dir().is_some() {
        return;
    }
    if let Some(folder) = pane.location() {
        crate::properties::open(s, folder);
    }
}

/// Disk Usage of the one folder selected, else of the folder shown.
pub fn disk_usage(s: &mut Ui) {
    match measured_folder(s) {
        Some(folder) => crate::disk_usage::open(s, folder),
        None => folder_disk_usage(s),
    }
}

/// Finds duplicates in the one folder selected, else in the folder shown.
pub fn find_duplicates(s: &mut Ui) {
    match measured_folder(s) {
        Some(folder) => crate::duplicates::open(s, folder),
        None => folder_duplicates(s),
    }
}

/// Finds duplicates in the folder the active pane shows; not in a trash.
pub fn folder_duplicates(s: &mut Ui) {
    let pane = s.pane();
    match pane.location() {
        Some(folder) if pane.trash_dir().is_none() => crate::duplicates::open(s, folder),
        _ => s.say(
            "Find duplicates searches local folders only.".to_owned(),
            false,
        ),
    }
}

/// The one folder selected, outside a trash.
fn measured_folder(s: &Ui) -> Option<std::path::PathBuf> {
    if s.pane().trash_dir().is_some() {
        return None;
    }
    match s.pane().selected_rows().as_slice() {
        &[row] => s
            .pane()
            .snapshot()
            .filter(|snapshot| snapshot.is_container(row))
            .map(|snapshot| snapshot.entry_path(row)),
        _ => None,
    }
}

/// Disk Usage of the folder the active pane shows; a trash has none.
pub fn folder_disk_usage(s: &mut Ui) {
    let pane = s.pane();
    match pane.location() {
        Some(folder) if pane.trash_dir().is_none() => crate::disk_usage::open(s, folder),
        _ => s.say("Disk Usage measures local folders only.".to_owned(), false),
    }
}

/// Copy location: the first selected entry's path (or remote address) as
/// text on the clipboard.
pub fn copy_location(s: &mut Ui) {
    let (paths, _) = listed_selection(s);
    let Some(path) = paths.into_iter().next() else {
        return hub::say("Select an item to copy its location.".to_owned(), false);
    };
    let words =
        crate::remote::address_of(&path).unwrap_or_else(|| path.to_string_lossy().into_owned());
    s.clip_text = Some(words);
    let name = path
        .file_name()
        .map(|name| display_name(name.as_encoded_bytes()).into_owned())
        .unwrap_or_default();
    hub::say(
        format!("Copied the location of \u{201c}{name}\u{201d}."),
        false,
    );
}
