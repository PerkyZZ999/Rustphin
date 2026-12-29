//! The places panel on RUNE (W-173e): KDE's shared places, Rustphin's own
//! groups (D-008) and the volumes, drawn from `rustphin_view::places_panel`.
//! The panel decides everything and returns `Effect`s; this adapter reads and
//! writes the files and asks UDisks2 on worker threads, posting the answers
//! back to the window (`post`), as the Qt app's `places.rs` does.

use crate::widgets::Squircle;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use rune::{Color, El, col, el, icon, row, text};
use rustphin_core::{Fs as _, RealFs, WatchGuard};
use rustphin_platform::{
    config,
    devices::{self, Device, Devices, NoDevices, UDisks2},
    places::{EMPTY, Place, Places},
    xdg,
};
use rustphin_view::{
    commands::PlacesCommand,
    groups::GroupsFile,
    metrics::{size, space, text as type_size},
    places_panel::{Effect, Opening, PlacesEdit, PlacesPanel, RowKind, RowView, device_name},
    saved_file::SavedFile,
    settings::DriveStyle,
};

use crate::{app::Ui, icons, post::Poster};

/// How long the places file and the volumes settle before they are read
/// again after a change.
const RELOAD_DELAY: Duration = Duration::from_millis(300);

/// The time now, in seconds since the Unix epoch; KDE builds identifiers from it.
fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// The places panel's adapter state.
pub struct PlacesSide {
    /// The panel: places, groups, volumes and what is going on.
    pub panel: PlacesPanel,
    places_path: Option<PathBuf>,
    groups_path: Option<PathBuf>,
    groups_file: GroupsFile,
    places_load: u64,
    devices: Arc<dyn Devices>,
    _watch: Option<WatchGuard>,
    /// The panel's width, from Settings.
    pub width: f32,
    /// The name being edited in place (F2, Rename…, a new group).
    pub rename: Option<rune::TextEdit>,
    /// What the name field edits in the frame it closes in.
    rename_spare: rune::TextEdit,
    /// Where the menu the panel is opening goes, in window points.
    menu_at: (f32, f32),
    /// The row being dragged to a new place, and how far it has moved.
    lifted: Option<(usize, f32)>,
    /// Reads the places and groups files and watches them; off in tests
    /// unless they give their own files.
    live: bool,
    /// Asks UDisks2 for the volumes; never in tests (the user's own drives).
    with_devices: bool,
}

impl PlacesSide {
    /// The panel as Settings chooses it; nothing is read until [`start`].
    pub fn new() -> Self {
        let choice = crate::prefs::with(|store| store.settings().places());
        let width = choice.width as f32;
        let mut panel = PlacesPanel::new(choice, xdg::home());
        // The Trash place is marked while its folder is shown (as the Qt
        // build did).
        panel.set_trash_folder(
            crate::hub::with(|hub| hub.trash()).map(|trash| trash.home_trash().join("files")),
        );
        Self {
            panel,
            places_path: xdg::data_dirs()
                .into_iter()
                .next()
                .map(|dir| dir.join("user-places.xbel")),
            groups_path: config::config_dir().map(|dir| dir.join("place-groups.toml")),
            groups_file: GroupsFile::default(),
            places_load: 0,
            devices: Arc::new(NoDevices),
            _watch: None,
            width,
            rename: None,
            rename_spare: rune::TextEdit::new(String::new()),
            menu_at: (0.0, 0.0),
            lifted: None,
            live: true,
            with_devices: true,
        }
    }

    /// The panel over the places and groups files at these paths, with no
    /// device service: what tests use for the places panel itself.
    #[cfg(test)]
    pub fn over(places: PathBuf, groups: PathBuf) -> Self {
        Self {
            places_path: Some(places),
            groups_path: Some(groups),
            with_devices: false,
            ..Self::new()
        }
    }

    /// The panel with no files read and no device service: what tests use.
    #[cfg(test)]
    pub fn detached() -> Self {
        Self {
            places_path: None,
            groups_path: None,
            live: false,
            with_devices: false,
            ..Self::new()
        }
    }
}

/// Reads the places, the groups and the volumes, and watches the places file
/// and UDisks2 for changes.
pub fn start(ui: &mut Ui, poster: &Poster) {
    if !ui.places.live {
        return;
    }
    let (changed, changes) = flume::unbounded::<()>();
    ui.places._watch = ui
        .places
        .places_path
        .as_deref()
        .and_then(Path::parent)
        .and_then(|folder| {
            RealFs
                .watch(
                    folder,
                    Box::new(move || {
                        let _ = changed.send(());
                    }),
                )
                .ok()
        });
    let reloads = poster.clone();
    let _ = std::thread::Builder::new()
        .name("rustphin-places-watch".into())
        .spawn(move || {
            while changes.recv().is_ok() {
                std::thread::sleep(RELOAD_DELAY);
                while changes.try_recv().is_ok() {}
                if !reloads.post(reload) {
                    break;
                }
            }
        });
    load_groups(ui);
    reload(ui);
    if ui.places.with_devices {
        connect_devices(poster);
    }
}

fn load_groups(ui: &mut Ui) {
    let Some(path) = ui.places.groups_path.clone() else {
        return;
    };
    ui.poster().spawn(
        "rustphin-groups",
        move || config::read(&path),
        |ui, read| {
            // Changes are not written until the file has been read, nor over a
            // file that could not be used (W-140).
            let (groups, issue) = ui.places.groups_file.loaded(read);
            // Another window's change may still be on its way to the file.
            let groups = shared_groups().or(groups);
            if let Some(issue) = issue {
                crate::hub::say_kept(issue.notice(SavedFile::Groups));
            }
            if let Some(groups) = groups {
                let effects = ui.places.panel.set_groups(groups);
                apply(ui, effects);
            }
        },
    );
}

/// Saves of the place groups, numbered as they are asked for: each runs on
/// its own thread, and one asked for earlier never lands over a later one.
static GROUP_SAVES: Ordered = Ordered::new();

/// Edits of KDE's shared places file: one read, change and write at a time,
/// so two quick edits never both start from the old file.
static PLACES_FILE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Writes numbered in the order they were asked for, the older skipped once
/// a newer one has been written.
struct Ordered {
    asked: std::sync::atomic::AtomicU64,
    written: std::sync::Mutex<u64>,
}

impl Ordered {
    const fn new() -> Self {
        Self {
            asked: std::sync::atomic::AtomicU64::new(0),
            written: std::sync::Mutex::new(0),
        }
    }

    /// The number of a write asked for now.
    fn ask(&self) -> u64 {
        self.asked
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            + 1
    }

    /// Runs `write` for the write numbered `number` unless a later one has
    /// been written; false when skipped.
    fn write(&self, number: u64, write: impl FnOnce()) -> bool {
        let Ok(mut written) = self.written.lock() else {
            return false;
        };
        if number < *written {
            return false;
        }
        write();
        *written = number;
        true
    }
}

thread_local! {
    /// The groups as last changed by any window: each takes them up, or its
    /// next save would undo the others' (W-209).
    static GROUPS: std::cell::RefCell<Option<rustphin_view::groups::Groups>> =
        const { std::cell::RefCell::new(None) };
}

fn shared_groups() -> Option<rustphin_view::groups::Groups> {
    GROUPS.with(|shared| shared.borrow().clone())
}

fn save_groups(ui: &Ui) {
    if !ui.places.groups_file.may_save() {
        return;
    }
    GROUPS.with(|shared| *shared.borrow_mut() = Some(ui.places.panel.groups().clone()));
    // Wakes every window, which takes them up in `adopt_settings`.
    crate::prefs::changed();
    let Some(path) = ui.places.groups_path.clone() else {
        return;
    };
    let text = ui.places.panel.groups().to_toml();
    let number = GROUP_SAVES.ask();
    let _ = std::thread::Builder::new()
        .name("rustphin-groups-save".into())
        .spawn(move || {
            GROUP_SAVES.write(number, || {
                if let Err(error) = config::write_atomic(&path, text.as_bytes()) {
                    eprintln!("rustphin: could not save the place groups: {error}");
                }
            });
        });
}

fn reload(ui: &mut Ui) {
    let Some(path) = ui.places.places_path.clone() else {
        return;
    };
    ui.places.places_load = ui.places.places_load.wrapping_add(1);
    let load = ui.places.places_load;
    ui.poster().spawn(
        "rustphin-places",
        move || {
            config::read(&path)
                .map_err(|error| error.to_string())
                .and_then(|text| {
                    Places::parse(&text.unwrap_or_else(|| EMPTY.to_owned()))
                        .map_err(|error| error.to_string())
                })
        },
        move |ui, read| {
            if ui.places.places_load != load {
                return;
            }
            match read {
                Ok(places) => {
                    let places: Vec<Place> = places.places().cloned().collect();
                    let effects = ui.places.panel.set_places(places);
                    apply(ui, effects);
                }
                Err(error) => ui.say(
                    format!(
                        "Could not update places: {error}. Your bookmarks have not been changed. Repair or restore user-places.xbel to reload them."
                    ),
                    true,
                ),
            }
        },
    );
}

/// Changes the shared places file on a worker, tells the panel, then reads
/// the file again.
fn edit_places(ui: &mut Ui, edit: PlacesEdit) {
    let Some(path) = ui.places.places_path.clone() else {
        return;
    };
    let applied = edit.clone();
    ui.poster().spawn(
        "rustphin-places-edit",
        move || {
            let _one_at_a_time = PLACES_FILE.lock().map_err(|error| error.to_string())?;
            let text = config::read(&path)
                .map_err(|error| error.to_string())?
                .unwrap_or_else(|| EMPTY.to_owned());
            let places = Places::parse(&text).map_err(|error| error.to_string())?;
            let (new_text, added) = edit
                .apply(&places, now())
                .map_err(|error| error.to_string())?;
            config::write_atomic(&path, new_text.as_bytes()).map_err(|error| error.to_string())?;
            Ok::<_, String>(added)
        },
        move |ui, written| match written {
            Ok(added) => {
                let effects = ui.places.panel.edited(&applied, added);
                apply(ui, effects);
                reload(ui);
            }
            Err(error) => ui.say(format!("The places could not be changed: {error}."), true),
        },
    );
}

fn connect_devices(poster: &Poster) {
    let posts = poster.clone();
    let _ = std::thread::Builder::new()
        .name("rustphin-devices".into())
        .spawn(move || {
            let (changed, changes) = flume::unbounded::<()>();
            let service = UDisks2::connect().and_then(|service| {
                service.watch(Box::new(move || {
                    let _ = changed.send(());
                }))?;
                Ok(service)
            });
            match service {
                Ok(service) => {
                    let service: Arc<dyn Devices> = Arc::new(service);
                    if !posts.post(move |ui| {
                        ui.places.devices = service;
                        reload_devices(ui);
                    }) {
                        return;
                    }
                }
                Err(error) => {
                    eprintln!("rustphin: no device service; volumes are not listed: {error}");
                    posts.post(|ui| {
                        let effects = ui.places.panel.devices_failed();
                        apply(ui, effects);
                    });
                    return;
                }
            }
            while changes.recv().is_ok() {
                std::thread::sleep(RELOAD_DELAY);
                while changes.try_recv().is_ok() {}
                if !posts.post(reload_devices) {
                    break;
                }
            }
        });
}

fn reload_devices(ui: &mut Ui) {
    let service = ui.places.devices.clone();
    ui.poster().spawn(
        "rustphin-volumes",
        move || {
            service.list().map(|devices| {
                let usage: HashMap<String, (u64, u64)> = devices
                    .iter()
                    .filter_map(|device| {
                        let usage = devices::usage(device.mount_point.as_deref()?)?;
                        Some((device.id.clone(), usage))
                    })
                    .collect();
                (devices, usage)
            })
        },
        |ui, listed| {
            let effects = match listed {
                Ok((devices, usage)) => ui.places.panel.set_devices(devices, usage),
                Err(_) => ui.places.panel.devices_failed(),
            };
            apply(ui, effects);
        },
    );
}

/// Carries out what the panel decided, in order.
pub fn apply(ui: &mut Ui, effects: Vec<Effect>) {
    for effect in effects {
        match effect {
            // Rows are drawn from the panel each frame; nothing to lay out.
            Effect::Relayout | Effect::Focus => {}
            Effect::SaveGroups => {
                save_groups(ui);
                // The Settings window lists them too.
                if let Some(settings) = &ui.settings {
                    let lines = group_lines(ui);
                    settings.update(move |s, _| s.groups = lines);
                }
            }
            Effect::EditPlaces(edit) => edit_places(ui, edit),
            Effect::Open { opening, new_tab } => open(ui, opening, new_tab),
            Effect::Mount(device) => mount(ui, device, false),
            Effect::Unmount(device) => remove(ui, device, false),
            Effect::SafelyRemove(device) => remove(ui, device, true),
            Effect::Say(words) => ui.say(words, false),
            Effect::Rename(name) => {
                let mut field = rune::TextEdit::new(name);
                let end = field.text.len();
                field.set_selection(0, end);
                field.focused = true;
                ui.places.rename = Some(field);
            }
            Effect::MenuClosed => {
                if ui.menu.as_ref().is_some_and(crate::menu::Menu::is_places) {
                    ui.menu = None;
                }
            }
            Effect::MenuOpened => {
                let (x, y) = ui.places.menu_at;
                crate::menu::open_places(ui, x, y);
            }
            // A path outside UTF-8 is copied with replacement characters,
            // as the views' Copy location does.
            Effect::CopyLocation(path) => {
                ui.clip_text = Some(path.to_string_lossy().into_owned());
            }
            Effect::ShowHidden(show) => {
                let choice = crate::prefs::with(|store| {
                    store.update(|settings| {
                        let choice = settings.places();
                        settings.set_places(rustphin_view::settings::PlacesChoice {
                            show_hidden: show,
                            ..choice
                        });
                    });
                    store.settings().places()
                });
                let effects = ui.places.panel.set_choice(choice);
                apply(ui, effects);
            }
            Effect::ChangeIcon(picker) => crate::place_icon_view::open(ui, picker),
            Effect::AddNetworkFolder => {
                ui.dialogs.asked = Some(rustphin_view::selection_actions::Dialog::NetworkFolder(
                    rustphin_view::dialogs::NetworkFolder::default(),
                ));
            }
            Effect::DriveProperties(device) => crate::drive_view::open(ui, device),
            Effect::DiskUsage(path) => crate::disk_usage::open(ui, path),
            Effect::Properties(path) => crate::properties::open(ui, path),
            Effect::EmptyTrash => {
                if let Some(trash) = crate::hub::with(|hub| hub.trash()) {
                    crate::hub::empty_trash(trash.home_trash().to_owned());
                }
            }
        }
    }
}

/// The panel's groups, as the Settings window lists them.
pub fn group_lines(ui: &Ui) -> Vec<crate::settings_window::GroupLine> {
    ui.places
        .panel
        .groups()
        .groups
        .iter()
        .map(|group| crate::settings_window::GroupLine {
            name: group.name.clone(),
            count: group.place_count(),
            separator: !group.is_group(),
        })
        .collect()
}

/// A change to the groups made in Settings.
pub fn edit_group(ui: &mut Ui, edit: crate::settings_window::GroupEdit) {
    use crate::settings_window::GroupEdit as E;
    let effects = match edit {
        E::Shift(at, delta) => ui.places.panel.shift_group(at, delta),
        E::Rename(at, name) => ui.places.panel.rename_group(at, &name),
        E::Delete(at) => ui.places.panel.delete_group(at),
    };
    apply(ui, effects);
}

/// Takes up the settings as they are now, as the Qt panel's
/// `adopt_settings`: its choices, the drive figures' units, its width.
pub fn adopt_settings(ui: &mut Ui) {
    let (choice, units) =
        crate::prefs::with(|store| (store.settings().places(), store.settings().formats().1));
    ui.places.width = choice.width as f32;
    let mut effects = ui.places.panel.set_choice(choice);
    effects.extend(ui.places.panel.set_units(units));
    if let Some(groups) = shared_groups().filter(|groups| groups != ui.places.panel.groups()) {
        effects.extend(ui.places.panel.set_groups(groups));
    }
    apply(ui, effects);
}

fn open(ui: &mut Ui, opening: Opening, new_tab: bool) {
    match opening {
        // A middle click opens it in a tab behind this one, as in Qt.
        Opening::Folder(path) if new_tab => ui.tabs.open(path, false),
        Opening::Folder(path) => ui.pane_mut().open(path),
        Opening::Mount(device) => mount(ui, *device, true),
        Opening::Trash => crate::pane_ops::open_trash(ui),
        Opening::Remote(address) => {
            crate::launch::launch(ui, crate::launch::Launch::Remote { address, new_tab });
        }
        // A KDE network folder: its address is in its .desktop file.
        Opening::NetworkFolder(name) => {
            let address = xdg::data_home()
                .and_then(|home| rustphin_platform::remote::network_folder_address(&home, &name));
            match address {
                Some(address) => {
                    crate::launch::launch(ui, crate::launch::Launch::Remote { address, new_tab });
                }
                None => ui.say(
                    format!("The network folder \u{201c}{name}\u{201d} has no address."),
                    true,
                ),
            }
        }
    }
}

/// Mounts `device`, then opens it when `then_open`, or says it was mounted.
fn mount(ui: &mut Ui, device: Device, then_open: bool) {
    if device.locked {
        // The panel waits for no answer while the passphrase is typed.
        let effects = ui.places.panel.set_busy(None);
        apply(ui, effects);
        crate::op_dialogs::open_unlock(ui, device, then_open);
        return;
    }
    let service = ui.places.devices.clone();
    let name = device_name(&device);
    ui.poster().spawn(
        "rustphin-mount",
        move || service.mount(&device),
        move |ui, mounted| {
            match (mounted, then_open) {
                (Ok(path), true) => ui.pane_mut().open(path),
                (Ok(_), false) => ui.say(format!("\u{201c}{name}\u{201d} was mounted."), false),
                (Err(error), _) => ui.say(
                    format!("\u{201c}{name}\u{201d} could not be mounted: {error}."),
                    true,
                ),
            }
            let effects = ui.places.panel.set_busy(None);
            apply(ui, effects);
        },
    );
}

/// Unlocks `device` with what was typed in its dialog, which stays open and
/// says so when the passphrase is another one.
pub fn unlock(ui: &mut Ui, device: Device, passphrase: String, then_open: bool) {
    let service = ui.places.devices.clone();
    let name = device_name(&device);
    ui.poster().spawn(
        "rustphin-unlock",
        move || service.unlock(&device, &passphrase),
        move |ui, unlocked| match unlocked {
            Ok(path) => {
                crate::op_dialogs::unlocked(ui);
                if then_open {
                    ui.pane_mut().open(path);
                } else {
                    ui.say(format!("\u{201c}{name}\u{201d} was unlocked."), false);
                }
            }
            Err(error) => {
                let error = rustphin_view::operations::plain(&error.to_string());
                crate::op_dialogs::unlock_failed(ui, &error);
            }
        },
    );
}

/// Unmounts `device`; with `power_off`, then powers its drive off when it
/// can be, so it can be unplugged.
fn remove(ui: &mut Ui, device: Device, power_off: bool) {
    let service = ui.places.devices.clone();
    let name = device_name(&device);
    ui.poster().spawn(
        "rustphin-unmount",
        move || {
            if device.mount_point.is_some() {
                service.unmount(&device)?;
            }
            if power_off && device.can_power_off() {
                service.power_off(&device)?;
                return Ok(true);
            }
            Ok::<_, devices::DeviceError>(false)
        },
        move |ui, done| {
            let (words, is_error) = match done {
                Ok(true) => (
                    format!("\u{201c}{name}\u{201d} can be unplugged now."),
                    false,
                ),
                Ok(false) => (format!("\u{201c}{name}\u{201d} was unmounted."), false),
                Err(error) => (
                    format!("\u{201c}{name}\u{201d} could not be unmounted: {error}."),
                    true,
                ),
            };
            ui.say(words, is_error);
            let effects = ui.places.panel.set_busy(None);
            apply(ui, effects);
        },
    );
}

/// The panel: its rows, top to bottom.
pub fn view(s: &Ui) -> El {
    let t = &s.theme;
    let side = &s.places;
    let mut list = col()
        .key("places/rows")
        // Rows make room on `settle` (W-174e); a section is uncovered in
        // place meanwhile (W-192).
        .motion(crate::motion::settle())
        .w_full()
        .py(space::XS)
        .role("list")
        .label("Places");
    // A place being reordered lifts and follows the pointer; the rows it
    // passes step aside to show where it lands (W-174e).
    let lifted = side.lifted.map(|(from, dy)| {
        let height = side
            .panel
            .rows()
            .get(from)
            .and_then(|row| side.panel.view(row))
            .map_or(0.0, |view| row_height(&view));
        (from, dy, row_at(s, from, dy), height)
    });
    let mut section: Option<El> = None;
    let reduced = crate::prefs::with(|store| store.motion()).reduced;
    for (at, row) in side.panel.rows().iter().enumerate() {
        let ends = side.panel.ends_section(row);
        if ends && let Some(done) = section.take() {
            list = list.child(done);
        }
        if let Some(view) = side.panel.view(row) {
            let key = crate::target::place(row);
            let line = place_row(s, at, &view).key(key);
            let line = match lifted {
                Some((from, dy, _, _)) if from == at => line
                    .offset(0.0, dy)
                    .offset_motion(rune::Spring::NONE)
                    .opacity(0.8)
                    .border(1.0, t.border_accent),
                Some((from, _, to, height)) => {
                    let aside = if (from + 1..=to).contains(&at) {
                        -height
                    } else if (to..from).contains(&at) {
                        height
                    } else {
                        0.0
                    };
                    line.offset(0.0, aside)
                        .offset_motion(crate::motion::settle())
                }
                None if s.desktop.drop_on
                    == Some(crate::target::Target::Place(crate::target::place_id(row))) =>
                {
                    line.offset_motion(crate::motion::settle())
                        .border(1.0, t.border_accent)
                }
                None => line.offset_motion(crate::motion::settle()),
            };
            match section.take() {
                Some(open) => section = Some(open.child(line)),
                None => list = list.child(line),
            }
            if ends && view.kind != RowKind::Separator && !view.collapsed {
                section = Some(
                    col()
                        .key(format!("unfolded-{:x}", crate::target::place_id(row)))
                        .w_full()
                        .transition(crate::motion::unfold(reduced)),
                );
            }
        }
    }
    if let Some(done) = section {
        list = list.child(done);
    }
    if !side.panel.has_places() {
        list = list.child(
            el().key("no-devices").px(space::MD).py(space::SM).child(
                text(side.panel.devices_note())
                    .font(t.body())
                    .color(t.text_muted),
            ),
        );
    }
    let panel = col()
        .key("places")
        .role("group")
        .label("Places panel")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(t.chrome)
        .border_sides([0.0, 1.0, 0.0, 0.0], t.border)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        // A right-click below the rows: the panel's own menu.
        .on_secondary_press(|s: &mut Ui, p: rune::PointerPress, _| {
            s.keyboard_in_places = true;
            s.places.menu_at = (p.x, p.y);
            let effects = s.places.panel.open_menu(None).unwrap_or_default();
            apply(s, effects);
        })
        // A press below the rows takes the focus off every row (W-167).
        .on_press(|s: &mut Ui| {
            let effects = s.places.panel.focus_on(None);
            apply(s, effects);
        })
        .child(list);
    rune_kit::ScrollBar::scroll_bar_styled(panel, crate::widgets::scroll_bar(t))
}

/// The places panel and the Folders panel as a drawer over a narrow
/// window, below the toolbar, `height` high: a press beside it closes it.
pub fn drawer(s: &Ui, top: f32, height: f32) -> El {
    let t = &s.theme;
    row()
        .key("places-drawer")
        .absolute(0.0, top)
        .w_full()
        .h(height)
        .fill(t.scrim)
        .transition(crate::motion::scrim())
        .on_press(|s: &mut Ui| {
            s.places_drawer = None;
            s.keyboard_in_places = false;
        })
        .child(
            col()
                .w(s.places.width)
                .h_full()
                .min_h(0.0)
                .fill(t.chrome)
                .role("dialog")
                .label("Places")
                // A press on the drawer stays in it.
                .on_press(|_: &mut Ui| {})
                .child(view(s))
                .children(crate::folders::view(s)),
        )
}

/// One row: a place, a volume, a heading or a separator.
fn place_row(s: &Ui, at: usize, view: &RowView) -> El {
    let t = &s.theme;
    match view.kind {
        RowKind::Separator => {
            return el()
                .w_full()
                .h(size::PLACE_SEPARATOR)
                .center_y()
                .px(space::MD)
                .child(crate::widgets::divider(t));
        }
        RowKind::Heading | RowKind::Group => {
            let chevron = if view.collapsed {
                &icons::CHEVRON_RIGHT
            } else {
                &icons::CHEVRON_DOWN
            };
            // The chevron lines up with the places' icons, 16 px in.
            let mut heading = row()
                .w_full()
                .h(size::PLACE_ROW)
                .pl(space::LG)
                .pr(space::MD)
                .gap(space::XS)
                .center_y()
                .role("button")
                .label(view.title.clone())
                .on_press(move |s: &mut Ui| press(s, at, false));
            heading = row_handlers(heading, at)
                .child(icon(chevron, size::ICON_SMALL).color(t.text_muted))
                .child(match renamed(s, at) {
                    Some(field) => field,
                    None => text(view.title.to_uppercase())
                        .font(t.label())
                        .color(t.text_muted)
                        .grow(1.0),
                });
            if !view.detail.is_empty() {
                heading = heading.child(
                    text(view.detail.clone())
                        .font(t.label())
                        .color(t.text_muted),
                );
            }
            return heading;
        }
        RowKind::Device => return drive_row(s, at, view),
        RowKind::Place => {}
    }
    let glyph = icons::by_name(view.icon).unwrap_or(&icons::FOLDER);
    let ink = if view.current { t.on_selection } else { t.text };
    let mut name = col()
        .grow(1.0)
        .shrink()
        .gap(2.0)
        .child(match renamed(s, at) {
            Some(field) => field,
            None => text(view.title.clone())
                .font(t.body())
                .color(ink)
                .truncate(),
        });
    if view.usage >= 0.0 {
        let bar_ink = if view.nearly_full { t.danger } else { t.accent };
        name = name.child(
            el().w_full()
                .h(size::USAGE)
                .squircle(size::RADIUS)
                .fill(t.track)
                .child(
                    el().h_full()
                        .w_frac(view.usage as f32)
                        .squircle(size::RADIUS)
                        .fill(bar_ink)
                        .transition(crate::motion::fill_in()),
                ),
        );
    }
    if !view.figures.is_empty() {
        name = name.child(
            text(view.figures.clone())
                .font(t.label())
                .color(t.text_muted),
        );
    }
    let tall = view.usage >= 0.0 || !view.figures.is_empty();
    let height = if tall {
        size::DEVICE_CARD
    } else {
        size::PLACE_ROW
    };
    // The current place's 2 px royal-blue edge (DESIGN.md), 4 px inside
    // the fill, gliding to the next current place (W-174e).
    let edge = el()
        .pin(
            Some(space::XS),
            Some((height - size::ICON) / 2.),
            None,
            None,
        )
        .w(size::SELECTION_BAR)
        .h(size::ICON)
        .fill(if view.current {
            t.accent
        } else {
            Color::TRANSPARENT
        });
    let edge = if view.current {
        edge.matched("places/current").motion(crate::motion::snap())
    } else {
        edge
    };
    // The fill sits 8 px inside the panel; the whole row still takes
    // presses and drops. The icon starts 16 px from the panel's edge.
    let mut fill = row()
        .key("fill")
        .grow(1.0)
        .h_full()
        .pl(space::SM)
        .pr(space::XS)
        .gap(space::SM)
        .center_y()
        .squircle(size::RADIUS)
        .fill(if view.current {
            t.selection
        } else if view.focused && s.keyboard_in_places {
            t.current
        } else {
            Color::TRANSPARENT
        })
        .child(edge)
        .child(icon(glyph, size::PLACE_ICON).color(if view.current {
            t.on_selection
        } else {
            t.text_muted
        }))
        .child(name);
    if !view.current {
        fill = fill.group_fill(t.hover);
    }
    if view.ejectable {
        fill = fill.child(
            el().key("eject")
                .size(size::DRIVE_BUTTON, size::DRIVE_BUTTON)
                .center()
                .squircle(size::RADIUS)
                .role("button")
                .label(format!("Eject {}", view.title))
                .help(format!("Eject {}", view.title))
                .hover(t.hover)
                .on_press(move |s: &mut Ui| {
                    let mut effects = s.places.panel.focus_on(Some(at));
                    effects.extend(s.places.panel.run(PlacesCommand::Eject).unwrap_or_default());
                    apply(s, effects);
                })
                .child(icon(&icons::ARROW_UP_FROM_LINE, size::ICON).color(t.text_muted)),
        );
    }
    let line = row()
        .w_full()
        .h(height)
        .px(space::SM)
        .center_y()
        .hover_group()
        .role("listitem")
        .label(view.title.clone())
        .description(view.description.clone())
        .focus_selected(view.current)
        .on_press(move |s: &mut Ui| press(s, at, false))
        .on_middle_press(move |s: &mut Ui, _: &mut rune::Tx| press(s, at, true))
        .child(fill);
    let line = row_handlers(line, at);
    if view.hidden { line.dim(0.6) } else { line }
}

/// A press on the row at `at`: the panel takes the keyboard and opens it,
/// in a new tab with the middle button.
fn press(s: &mut Ui, at: usize, new_tab: bool) {
    s.keyboard_in_places = true;
    let effects = s.places.panel.activate(at, new_tab);
    apply(s, effects);
}

/// What every row does besides a press: a right-click opens its menu, a
/// drag moves it (onto a group, before a place).
fn row_handlers(line: El, at: usize) -> El {
    line.on_secondary_press(move |s: &mut Ui, p: rune::PointerPress, _| {
        s.keyboard_in_places = true;
        s.places.menu_at = (p.x, p.y);
        let effects = s.places.panel.open_menu(Some(at)).unwrap_or_default();
        apply(s, effects);
    })
    .on_drag(move |s: &mut Ui, drag, _| {
        s.places.lifted = (drag.phase == rune::Phase::Move).then_some((at, drag.dy));
        if drag.phase == rune::Phase::Up
            && !drag.cancelled()
            && drag.dy.abs() >= size::PLACE_ROW / 2.0
        {
            let to = row_at(s, at, drag.dy);
            if to != at {
                let effects = s.places.panel.drop_row(at, to);
                apply(s, effects);
            }
        }
    })
}

/// The row a drag from the row at `from` ends on, `dy` points down (up when
/// negative), from the rows' heights.
fn row_at(s: &Ui, from: usize, dy: f32) -> usize {
    let panel = &s.places.panel;
    let heights: Vec<f32> = panel
        .rows()
        .iter()
        .map(|row| panel.view(row).map_or(0.0, |view| row_height(&view)))
        .collect();
    let mut at = from;
    let mut left = dy.abs() - heights.get(from).copied().unwrap_or(0.0) / 2.0;
    while left > 0.0 {
        let next = if dy > 0.0 { at + 1 } else { at.wrapping_sub(1) };
        let Some(height) = heights.get(next) else {
            break;
        };
        at = next;
        left -= height;
    }
    at
}

/// How tall a row is drawn.
fn row_height(view: &RowView) -> f32 {
    match view.kind {
        RowKind::Separator => size::PLACE_SEPARATOR,
        RowKind::Heading | RowKind::Group | RowKind::Place => size::PLACE_ROW,
        RowKind::Device => {
            let above = if view.subheading.is_empty() {
                0.0
            } else {
                size::PLACE_ROW
            };
            above + drive_height(view, drive_style())
        }
    }
}

/// How drives are drawn, as Settings, Places chose (W-159).
fn drive_style() -> DriveStyle {
    crate::prefs::with(|store| store.settings().places().drive_style)
}

/// A drive's lines of figures under it: the compact style's, for the drive
/// whose folder is shown.
fn fact_lines(view: &RowView, style: DriveStyle) -> &[(String, String)] {
    if style == DriveStyle::Compact && view.current {
        &view.facts
    } else {
        &[]
    }
}

/// A drive row's height in `style`, its subheading aside.
fn drive_height(view: &RowView, style: DriveStyle) -> f32 {
    match style {
        DriveStyle::Bars => size::DEVICE_ROW,
        DriveStyle::Rings => size::DRIVE_RING_ROW,
        DriveStyle::Compact => {
            let facts = fact_lines(view, style).len();
            size::PLACE_ROW
                + if facts > 0 {
                    facts as f32 * type_size::LINE + space::SM
                } else {
                    0.0
                }
        }
    }
}

/// A drive, in the style Settings chose (W-148, W-159), as the Qt panel
/// draws it: bars (its name and what is free, a bar across, then the
/// filesystem and size), compact (one line with a small bar and the
/// percentage, the drive shown opening its figures under it) or rings (a
/// ring of the used space round its icon, its name and what is free); Mount
/// on a drive not mounted, Eject on a removable one; "Removable" over the
/// first removable drive.
fn drive_row(s: &Ui, at: usize, view: &RowView) -> El {
    let t = &s.theme;
    let style = drive_style();
    let ink = if view.current { t.on_selection } else { t.text };
    let quiet = if view.current {
        t.on_selection
    } else {
        t.text_muted
    };
    let glyph = icons::by_name(view.icon).unwrap_or(&icons::HARD_DRIVE);
    let name = || match renamed(s, at) {
        Some(field) => field,
        None => text(view.title.clone())
            .font(rune::TextStyle::new(type_size::BODY * t.text_scale, 600.0))
            .color(ink)
            .truncate()
            .grow(1.0)
            .shrink(),
    };
    let bar = |width: Option<f32>| {
        let track = el()
            .h(size::USAGE)
            .squircle(size::RADIUS)
            .fill(if view.usage >= 0.0 {
                t.track
            } else {
                Color::TRANSPARENT
            });
        let track = match width {
            Some(width) => track.w(width),
            None => track.w_full(),
        };
        if view.usage < 0.0 {
            return track;
        }
        track.child(
            el().h_full()
                .w_frac(view.usage.clamp(0.0, 1.0) as f32)
                .transition(crate::motion::fill_in())
                .squircle(size::RADIUS)
                .fill(if view.nearly_full {
                    t.danger
                } else {
                    t.activity
                }),
        )
    };
    let small = |words: String, colour: Color| text(words).font(t.small()).color(colour).truncate();
    let data = |words: String, colour: Color| text(words).font(t.small_data()).color(colour);
    let figures_ink = if view.nearly_full { t.danger } else { quiet };
    let content = match style {
        DriveStyle::Bars => {
            let mut top = row()
                .w_full()
                .h(type_size::LINE)
                .gap(space::SM)
                .center_y()
                .child(icon(glyph, size::PLACE_ICON).color(quiet))
                .child(name());
            if !view.figures.is_empty() {
                top = top.child(data(view.figures.clone(), figures_ink));
            }
            row()
                .w_full()
                .h_full()
                .gap(space::SM)
                .center_y()
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .child(top)
                        .child(el().w_full().py(space::XS).child(bar(None)))
                        .child(small(view.detail.clone(), quiet)),
                )
                .children(drive_buttons(s, at, view))
        }
        DriveStyle::Compact => {
            let mut line = row()
                .w_full()
                .h(size::PLACE_ROW)
                .gap(space::SM)
                .center_y()
                .child(icon(glyph, size::PLACE_ICON).color(quiet))
                .child(name());
            if view.usage >= 0.0 {
                line = line.child(bar(Some(size::COMPACT_BAR)));
            }
            if !view.percent.is_empty() {
                line = line.child(
                    row()
                        .min_w(size::COMPACT_PERCENT)
                        .justify_end()
                        .child(data(view.percent.clone(), figures_ink)),
                );
            } else if view.busy {
                line = line.child(small("Working\u{2026}".to_owned(), t.text_muted));
            }
            let mut column = col()
                .w_full()
                .child(line.children(drive_buttons(s, at, view)));
            for (label, value) in fact_lines(view, style) {
                column = column.child(
                    row()
                        .w_full()
                        .h(type_size::LINE)
                        .pl(size::PLACE_ICON + space::SM)
                        .gap(space::SM)
                        .center_y()
                        .child(small(label.clone(), quiet))
                        .child(row().grow(1.0).justify_end().child(data(
                            value.clone(),
                            if view.current { t.on_selection } else { t.text },
                        ))),
                );
            }
            column
        }
        DriveStyle::Rings => {
            let fill = if view.nearly_full {
                t.srgb.danger
            } else {
                t.srgb.activity
            };
            let used = (view.usage >= 0.0).then_some(view.usage);
            let mut ring = el()
                .size(size::PLACE_RING, size::PLACE_RING)
                .center()
                .child(icon(glyph, size::ICON_SMALL).color(quiet));
            if (used.is_some() || view.mountable)
                && let Some(icons) = s.icons.as_ref()
            {
                let image = icons.ring(used, t.srgb.track, fill, size::PLACE_RING, s.scale.get());
                ring = ring.pixels(image.pixels());
            }
            row()
                .w_full()
                .h_full()
                .gap(space::SM)
                .center_y()
                .child(ring)
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .child(row().w_full().h(type_size::LINE).center_y().child(name()))
                        .child(small(view.detail.clone(), quiet)),
                )
                .children(drive_buttons(s, at, view))
        }
    };
    let card = row()
        .w_full()
        .h(drive_height(view, style))
        .px(space::SM)
        .squircle(size::RADIUS)
        .fill(if view.current {
            t.selection
        } else if view.focused && s.keyboard_in_places {
            t.current
        } else {
            Color::TRANSPARENT
        })
        .hover(t.hover)
        .role("listitem")
        .label(view.title.clone())
        .description(view.description.clone())
        .focus_selected(view.current)
        .on_press(move |s: &mut Ui| press(s, at, false))
        .on_middle_press(move |s: &mut Ui, _: &mut rune::Tx| press(s, at, true))
        .child(content);
    let card = row_handlers(card, at);
    let mut drive = col().w_full().px(space::XS);
    if !view.subheading.is_empty() {
        drive = drive.child(
            row()
                .w_full()
                .h(size::PLACE_ROW)
                .px(space::SM)
                .center_y()
                .role("heading")
                .child(
                    text(view.subheading.to_uppercase())
                        .font(t.label())
                        .color(t.text_muted),
                ),
        );
    }
    drive.child(card)
}

/// Mount on a drive that is not mounted, Eject on a removable one.
fn drive_buttons(s: &Ui, at: usize, view: &RowView) -> Option<El> {
    let t = &s.theme;
    if view.mountable {
        let label = if view.locked { "Unlock" } else { "Mount" };
        return Some(
            row()
                .key("mount")
                .h(size::DRIVE_BUTTON)
                .px(space::SM)
                .center_y()
                .squircle(size::RADIUS)
                .border(1.0, t.border_strong)
                .hover(t.hover)
                .role("button")
                .label(label)
                .help(format!("{label} {} and open it", view.title))
                .on_press(move |s: &mut Ui| press(s, at, false))
                .child(text(label).font(t.small()).color(t.text)),
        );
    }
    view.ejectable.then(|| {
        el().key("eject")
            .size(size::DRIVE_BUTTON, size::DRIVE_BUTTON)
            .center()
            .squircle(size::RADIUS)
            .role("button")
            .label(format!("Eject {}", view.title))
            .help(format!("Eject {}", view.title))
            .hover(t.hover)
            .on_press(move |s: &mut Ui| {
                let mut effects = s.places.panel.focus_on(Some(at));
                effects.extend(s.places.panel.run(PlacesCommand::Eject).unwrap_or_default());
                apply(s, effects);
            })
            .child(icon(&icons::ARROW_UP_FROM_LINE, size::ICON).color(t.text_muted))
    })
}

/// The name field over the row at `at`, when its name is being edited:
/// Enter keeps the name, Escape puts it back.
fn renamed(s: &Ui, at: usize) -> Option<El> {
    let field = s.places.rename.as_ref()?;
    let row = s.places.panel.rows().get(at)?;
    if s.places.panel.renaming() != Some(row) {
        return None;
    }
    let t = &s.theme;
    Some(
        rune::text_input(field, t.body())
            .key(RENAME)
            .single_line()
            .grow(1.0)
            .color(t.text)
            .label("Name")
            .on_edit(|s: &mut Ui| match s.places.rename.as_mut() {
                Some(field) => field,
                None => &mut s.places.rename_spare,
            })
            .on_input_key(|s: &mut Ui, key: &rune::KeyEvent, _| match key.key {
                rune::Key::Enter => {
                    finish_rename(s, true);
                    true
                }
                rune::Key::Escape => {
                    finish_rename(s, false);
                    true
                }
                _ => false,
            }),
    )
}

/// The name field's key.
pub const RENAME: &str = "places/rename";

/// A place's name field the keyboard left keeps what was typed (W-214).
pub fn follow_rename(s: &mut Ui) -> bool {
    let left = s.places.rename.as_ref().is_some_and(|field| !field.focused);
    if left {
        finish_rename(s, true);
    }
    left
}

/// Ends editing a name: keeps what was typed when `apply_it`.
fn finish_rename(s: &mut Ui, apply_it: bool) {
    let typed = s
        .places
        .rename
        .take()
        .map(|field| field.text.clone())
        .unwrap_or_default();
    let effects = s.places.panel.finish_rename(&typed, apply_it);
    apply(s, effects);
}

/// Gives the panel the keyboard (Tab, Shift+Tab): the row it had, else
/// the current place, else the first row.
pub fn take_keyboard(s: &mut Ui) {
    s.keyboard_in_places = true;
    if s.places.panel.focused().is_none() {
        let rows = s.places.panel.rows();
        let current = rows
            .iter()
            .position(|row| s.places.panel.view(row).is_some_and(|view| view.current));
        let effects = s.places.panel.focus_on(current.or(Some(0)));
        apply(s, effects);
    }
}

/// Marks the place showing `folder` as current; true when that changed.
pub fn follow(ui: &mut Ui, folder: Option<PathBuf>) -> bool {
    ui.places.panel.set_current(folder)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::time::{Duration, Instant};

    use rune::{Env, Runtime};
    use rustphin_view::preferences::{Loaded, Store};

    use super::*;
    use crate::app::{self, Ui};

    /// A places file with two folders inside `root`.
    fn places_file(root: &Path) -> String {
        let bookmark = |path: &Path, title: &str, id: &str| {
            format!(
                r#" <bookmark href="file://{}">
  <title>{title}</title>
  <info>
   <metadata owner="http://freedesktop.org"><bookmark:icon name="folder"/></metadata>
   <metadata owner="http://www.kde.org"><ID>{id}</ID></metadata>
  </info>
 </bookmark>
"#,
                path.display()
            )
        };
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE xbel>
<xbel xmlns:bookmark="http://www.freedesktop.org/standards/desktop-bookmarks" xmlns:kdepriv="http://www.kde.org/kdepriv" xmlns:mime="http://www.freedesktop.org/standards/shared-mime-info">
{}{}</xbel>
"#,
            bookmark(&root.join("Music"), "Music", "1/0"),
            bookmark(&root.join("Projects"), "Projects", "2/0"),
        )
    }

    /// A headless window on `root/Projects` with a places panel over a
    /// fixture file.
    fn window() -> (tempfile::TempDir, Runtime<Ui>) {
        let dir = tempfile::tempdir().unwrap();
        for folder in ["Music", "Projects"] {
            std::fs::create_dir(dir.path().join(folder)).unwrap();
        }
        std::fs::write(dir.path().join("Music/song.ogg"), "x").unwrap();
        let places = dir.path().join("user-places.xbel");
        std::fs::write(&places, places_file(dir.path())).unwrap();
        let mut ui = Ui::with_store(dir.path().join("Projects"), Store::new(Loaded::default()));
        ui.places = PlacesSide::over(places, dir.path().join("place-groups.toml"));
        let mut rt = Runtime::new(
            ui,
            app::view,
            (1000.0, 600.0),
            Env {
                system_dark: true,
                scale: 1.0,
            },
        );
        rt.update(|s, _| app::setup(s, std::sync::Arc::new(|| {})));
        (dir, rt)
    }

    fn until(rt: &mut Runtime<Ui>, done: impl Fn(&Runtime<Ui>) -> bool) {
        let start = Instant::now();
        while !done(rt) {
            assert!(start.elapsed() < Duration::from_secs(5), "timed out");
            rt.update(|s, tx| {
                app::poll(s, 0.0, tx);
            });
            rt.frame(1.0 / 60.0);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn place(rt: &Runtime<Ui>, title: &str) -> Option<rune::ElementInfo> {
        rt.elements().into_iter().find(|e| {
            crate::target::unescaped(&e.path).contains("/place/")
                && e.role == "listitem"
                && !e.exiting
                && e.label.as_deref() == Some(title)
        })
    }

    #[test]
    fn the_shared_places_show_and_the_folder_shown_is_the_current_one() {
        let (_dir, mut rt) = window();
        until(&mut rt, |rt| {
            place(rt, "Music").is_some() && place(rt, "Projects").is_some()
        });
        until(&mut rt, |rt| {
            rt.state.places.panel.rows().iter().any(|row| {
                rt.state
                    .places
                    .panel
                    .view(row)
                    .is_some_and(|view| view.current && view.title == "Projects")
            })
        });
    }

    #[test]
    fn the_current_place_is_an_inset_fill_with_its_marker_inside() {
        let (_dir, mut rt) = window();
        until(&mut rt, |rt| {
            place(rt, "Projects").is_some()
                && rt.state.places.panel.rows().iter().any(|row| {
                    rt.state
                        .places
                        .panel
                        .view(row)
                        .is_some_and(|view| view.current && view.title == "Projects")
                })
        });
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let row = place(&rt, "Projects").unwrap();
        let elements = rt.elements();
        let inside = |e: &&rune::ElementInfo| e.path.starts_with(&row.path) && e.path != row.path;
        let fill = elements
            .iter()
            .filter(inside)
            .find(|e| e.key.as_deref() == Some("fill"))
            .unwrap();
        let [x, _, w, _] = row.rect;
        let [fx, _, fw, _] = fill.rect;
        assert_eq!((fx - x, x + w - (fx + fw)), (space::SM, space::SM));
        assert_eq!(fill.fill, rt.state.theme.selection);
        let marker = elements
            .iter()
            .filter(inside)
            .find(|e| e.fill == rt.state.theme.accent && e.rect[2] == size::SELECTION_BAR)
            .unwrap();
        assert_eq!(marker.rect[0] - fx, space::XS, "4 px inside the fill");
    }

    #[test]
    fn a_click_on_a_place_opens_its_folder() {
        let (dir, mut rt) = window();
        until(&mut rt, |rt| place(rt, "Music").is_some());
        let [x, y, w, h] = place(&rt, "Music").unwrap().rect;
        rt.pointer_down(x + w / 2.0, y + h / 2.0);
        rt.pointer_up(x + w / 2.0, y + h / 2.0);
        until(&mut rt, |rt| {
            rt.state.pane().location() == Some(dir.path().join("Music"))
        });
    }

    fn centre(rt: &mut Runtime<Ui>, title: &str) -> (f32, f32) {
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let [x, y, w, h] = place(rt, title)
            .unwrap_or_else(|| panic!("no place {title}"))
            .rect;
        (x + w / 2.0, y + h / 2.0)
    }

    fn key(rt: &mut Runtime<Ui>, key: rune::Key, mods: rune::Mods) {
        rt.update(|s, tx| {
            app::on_key(s, &rune::KeyEvent { key, mods }, tx);
        });
        rt.frame(1.0 / 60.0);
    }

    fn titles(rt: &Runtime<Ui>) -> Vec<String> {
        let panel = &rt.state.places.panel;
        panel
            .rows()
            .iter()
            .filter_map(|row| panel.view(row))
            .filter(|view| view.kind == RowKind::Place)
            .map(|view| view.title)
            .collect()
    }

    /// Runs the row labelled `label` of the open menu by a press.
    fn choose(rt: &mut Runtime<Ui>, label: &str) {
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let [x, y, _, h] = rt
            .elements()
            .into_iter()
            .find(|e| {
                e.role == "menuitem" && e.label.as_deref().is_some_and(|l| l.starts_with(label))
            })
            .unwrap_or_else(|| panic!("no {label} in the menu"))
            .rect;
        rt.pointer_down(x + 30.0, y + h / 2.0);
        rt.pointer_up(x + 30.0, y + h / 2.0);
        rt.frame(1.0 / 60.0);
    }

    /// A window with Music in the folded group Work, over the group Later
    /// with Projects.
    fn grouped() -> (tempfile::TempDir, Runtime<Ui>) {
        let (dir, mut rt) = window();
        let groups = dir.path().join("place-groups.toml");
        std::fs::write(
            &groups,
            r#"version = 2
[[groups]]
name = "Work"
collapsed = true
places = ["1/0"]
[[groups]]
name = "Later"
collapsed = false
places = ["2/0"]
"#,
        )
        .unwrap();
        rt.state.places = PlacesSide::over(dir.path().join("user-places.xbel"), groups);
        rt.update(|s, _| app::setup(s, std::sync::Arc::new(|| {})));
        until(&mut rt, |rt| {
            heading(rt, "Work").is_some() && place(rt, "Projects").is_some()
        });
        for _ in 0..120 {
            rt.frame(1.0 / 60.0);
        }
        (dir, rt)
    }

    fn heading(rt: &Runtime<Ui>, title: &str) -> Option<rune::ElementInfo> {
        rt.elements()
            .into_iter()
            .find(|e| e.role == "button" && !e.exiting && e.label.as_deref() == Some(title))
    }

    #[test]
    fn a_group_unfolds_in_place_and_only_what_is_below_moves_down() {
        let (_dir, mut rt) = grouped();
        // Left edges of every name drawn in the panel, those leaving too.
        let drawn = |rt: &Runtime<Ui>| -> Vec<(String, [f32; 4], f32)> {
            rt.elements()
                .into_iter()
                .filter(|e| crate::target::unescaped(&e.path).contains("places"))
                .filter_map(|e| Some((e.text?, e.rect, e.opacity)))
                .collect()
        };
        // Opening, then closing.
        for opening in [true, false] {
            let before = drawn(&rt);
            let [x, y, w, h] = heading(&rt, "Work").unwrap().rect;
            rt.pointer_down(x + w / 2.0, y + h / 2.0);
            rt.pointer_up(x + w / 2.0, y + h / 2.0);
            let mut frames = Vec::new();
            for _ in 0..120 {
                rt.frame(1.0 / 60.0);
                frames.push(drawn(&rt));
            }
            let after = frames.last().unwrap().clone();
            for (title, [x, y, ..], opacity) in frames.iter().flatten() {
                let ends = || {
                    after
                        .iter()
                        .chain(&before)
                        .filter(|(other, ..)| other == title)
                };
                assert!(
                    ends().any(|(_, at, _)| (at[0] - x).abs() < 1.0),
                    "{title} travels sideways, to {x}"
                );
                match title.as_str() {
                    "Music" => assert!(
                        ends().any(|(_, at, _)| (at[1] - y).abs() < 1.0),
                        "Music travels to {y} instead of appearing in place"
                    ),
                    "Projects" => assert!(*opacity > 0.99, "Projects is drawn anew"),
                    _ => {}
                }
            }
            let height = |drawn: &[(String, [f32; 4], f32)]| {
                drawn.iter().find(|(t, ..)| t == "LATER").unwrap().1[1]
            };
            let (from, to) = (height(&before), height(&after));
            assert_eq!(
                to - from,
                if opening { 1.0 } else { -1.0 } * size::PLACE_ROW
            );
            assert!(
                frames
                    .iter()
                    .any(|frame| (height(frame) - from).abs() > 1.0
                        && (height(frame) - to).abs() > 1.0),
                "what is below jumps"
            );
        }
    }

    #[test]
    fn under_reduced_motion_a_folded_section_is_gone_before_what_is_below_takes_its_room() {
        let (_dir, mut rt) = grouped();
        crate::prefs::with(|store| {
            store.update(|settings| {
                settings.set_animations(rustphin_view::motion::Animations::Reduced, 100);
            })
        });
        for folding in [false, true] {
            let [x, y, w, h] = heading(&rt, "Work").unwrap().rect;
            rt.pointer_down(x + w / 2.0, y + h / 2.0);
            rt.pointer_up(x + w / 2.0, y + h / 2.0);
            // Open, let it land, then fold.
            for _ in 0..if folding { 2 } else { 120 } {
                rt.frame(1.0 / 60.0);
            }
        }
        let over = rt
            .elements()
            .into_iter()
            .find(|e| {
                e.text.as_deref() == Some("Music")
                    && crate::target::unescaped(&e.path).contains("places")
            })
            .map_or(0.0, |e| e.opacity);
        assert!(over < 0.01, "Music is drawn over Later at {over}");
    }

    #[test]
    fn a_folder_dropped_on_a_place_joins_its_group() {
        let (dir, mut rt) = grouped();
        let art = dir.path().join("Art");
        std::fs::create_dir(&art).unwrap();
        let (x, y) = centre(&mut rt, "Projects");
        let picked = rt.element_at(x, y).unwrap().path().to_owned();
        rt.update(|s, _| {
            let dropped = crate::desktop::Dropped {
                paths: vec![art.clone()],
                at: (x, y),
                action: None,
                drag: None,
            };
            crate::pane_ops::drop_at(s, Some(&picked), dropped);
        });
        until(&mut rt, |rt| place(rt, "Art").is_some());
        let side = &rt.state.places.panel;
        let names: Vec<String> = side
            .rows()
            .iter()
            .filter_map(|row| side.view(row))
            .map(|view| view.title)
            .filter(|title| ["Work", "Later", "Projects", "Art"].contains(&title.as_str()))
            .collect();
        assert_eq!(names, ["Work", "Later", "Projects", "Art"]);
    }

    #[test]
    fn a_place_is_renamed_from_its_menu_in_the_shared_file() {
        let (dir, mut rt) = window();
        until(&mut rt, |rt| place(rt, "Music").is_some());
        let at = centre(&mut rt, "Music");
        rt.pointer_move(at.0, at.1);
        rt.secondary_down(at.0, at.1);
        rt.secondary_up(at.0, at.1);
        rt.frame(1.0 / 60.0);
        choose(&mut rt, "Rename");
        assert_eq!(
            rt.state.places.rename.as_ref().map(|f| f.text.as_str()),
            Some("Music")
        );
        rt.update(|s, _| s.places.rename.as_mut().unwrap().replace_text("Tunes"));
        rt.frame(1.0 / 60.0);
        rt.key(rune::KeyEvent {
            key: rune::Key::Enter,
            mods: rune::Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.places.rename.is_none());
        until(&mut rt, |rt| titles(rt).contains(&"Tunes".to_owned()));
        let saved = std::fs::read_to_string(dir.path().join("user-places.xbel")).unwrap();
        assert!(saved.contains("<title>Tunes</title>"), "{saved}");
    }

    /// W-214: a place's new name is kept when its field is left too.
    #[test]
    fn a_place_s_new_name_is_kept_when_its_field_is_left() {
        let (dir, mut rt) = window();
        until(&mut rt, |rt| place(rt, "Music").is_some());
        let at = centre(&mut rt, "Music");
        rt.pointer_move(at.0, at.1);
        rt.secondary_down(at.0, at.1);
        rt.secondary_up(at.0, at.1);
        rt.frame(1.0 / 60.0);
        choose(&mut rt, "Rename");
        rt.update(|s, _| s.places.rename.as_mut().unwrap().replace_text("Tunes"));
        rt.frame(1.0 / 60.0);
        rt.pointer_down(700.0, 500.0);
        rt.pointer_up(700.0, 500.0);
        rt.frame(1.0 / 60.0);
        until(&mut rt, |rt| titles(rt).contains(&"Tunes".to_owned()));
        assert!(rt.state.places.rename.is_none());
        let saved = std::fs::read_to_string(dir.path().join("user-places.xbel")).unwrap();
        assert!(saved.contains("<title>Tunes</title>"), "{saved}");
    }

    #[test]
    fn the_trash_s_menu_empties_the_home_trash_after_asking() {
        let (dir, mut rt) = window();
        let trash = dir.path().join("Trash");
        for part in ["files", "info"] {
            std::fs::create_dir_all(trash.join(part)).unwrap();
        }
        std::fs::write(trash.join("files/old.txt"), "x").unwrap();
        std::fs::write(
            trash.join("info/old.txt.trashinfo"),
            "[Trash Info]\nPath=/old.txt\nDeletionDate=2026-11-22T10:00:00\n",
        )
        .unwrap();
        crate::hub::install_for_tests(trash.clone());
        let file = dir.path().join("user-places.xbel");
        let bin = r#" <bookmark href="trash:/">
  <title>Bin</title>
  <info><metadata owner="http://www.kde.org"><ID>3/0</ID><isSystemItem>true</isSystemItem></metadata></info>
 </bookmark>
</xbel>"#;
        let places = places_file(dir.path()).replace("</xbel>", bin);
        std::fs::write(&file, places).unwrap();
        rt.state.places = PlacesSide::over(file, dir.path().join("place-groups.toml"));
        rt.update(|s, _| app::setup(s, std::sync::Arc::new(|| {})));
        until(&mut rt, |rt| place(rt, "Bin").is_some());
        let at = centre(&mut rt, "Bin");
        rt.pointer_move(at.0, at.1);
        rt.secondary_down(at.0, at.1);
        rt.secondary_up(at.0, at.1);
        rt.frame(1.0 / 60.0);
        choose(&mut rt, "Empty trash");
        until(&mut rt, |_| {
            crate::hub::with(|hub| hub.board.question(&jiff::tz::TimeZone::UTC).is_some())
        });
        assert!(trash.join("files/old.txt").exists(), "it asks first");
        rt.frame(1.0 / 60.0);
        rt.key(rune::KeyEvent {
            key: rune::Key::Enter,
            mods: rune::Mods::default(),
        });
        until(&mut rt, |_| {
            !trash.join("files/old.txt").exists() && !trash.join("info/old.txt.trashinfo").exists()
        });
    }

    /// The icon the place `title` shows.
    fn glyph_of(rt: &Runtime<Ui>, title: &str) -> &'static str {
        let panel = &rt.state.places.panel;
        panel
            .rows()
            .iter()
            .filter_map(|row| panel.view(row))
            .find(|view| view.title == title)
            .unwrap()
            .icon
    }

    fn change_icon(rt: &mut Runtime<Ui>, title: &str) {
        let at = centre(rt, title);
        rt.pointer_move(at.0, at.1);
        rt.secondary_down(at.0, at.1);
        rt.secondary_up(at.0, at.1);
        rt.frame(1.0 / 60.0);
        choose(rt, "Change icon");
        assert!(rt.state.place_icon.is_some(), "the picker opens");
        rt.update(|s, tx| {
            app::poll(s, 0.0, tx);
        });
        rt.frame(1.0 / 60.0);
        rt.settle_all();
        rt.frame(1.0 / 60.0);
    }

    fn press_key(rt: &mut Runtime<Ui>, key: rune::Key) {
        rt.key(rune::KeyEvent {
            key,
            mods: rune::Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        rt.settle_all();
        rt.frame(1.0 / 60.0);
    }

    /// Whether the picker's tile `icon` is inside the grid's viewport.
    fn in_view(rt: &Runtime<Ui>, icon: &str) -> bool {
        let rect = |key: &str| {
            rt.elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap()
                .rect
        };
        let [_, top, _, height] = rect("place-icon/grid");
        let [_, y, _, h] = rect(&format!("place-icon/icon/{icon}"));
        y >= top - 1.0 && y + h <= top + height + 1.0
    }

    /// W-209: Change icon, by the keys and by the pointer.
    #[test]
    fn a_place_s_icon_is_changed_from_its_menu_and_kept() {
        let (dir, mut rt) = window();
        until(&mut rt, |rt| place(rt, "Music").is_some());
        let usual = glyph_of(&rt, "Music");
        let offered: Vec<_> = rustphin_view::place_icons::all().collect();

        change_icon(&mut rt, "Music");
        press_key(&mut rt, rune::Key::Right);
        press_key(&mut rt, rune::Key::Right);
        press_key(&mut rt, rune::Key::Escape);
        assert!(rt.state.place_icon.is_none(), "Escape cancels");
        assert_eq!(glyph_of(&rt, "Music"), usual);

        // The keys, down to the last row, which scrolls into view.
        change_icon(&mut rt, "Music");
        for _ in 0..10 {
            press_key(&mut rt, rune::Key::Down);
        }
        assert!(in_view(&rt, offered[90]), "the keys' choice is scrolled to");
        press_key(&mut rt, rune::Key::Enter);
        assert_eq!(glyph_of(&rt, "Music"), offered[90]);
        let groups = dir.path().join("place-groups.toml");
        until(&mut rt, |_| {
            std::fs::read_to_string(&groups).is_ok_and(|text| text.contains(offered[90]))
        });

        // Opened again it shows that choice; a double click takes another.
        change_icon(&mut rt, "Music");
        assert!(in_view(&rt, offered[90]), "it opens on the choice");
        press_key(&mut rt, rune::Key::Up);
        let key = format!("place-icon/icon/{}", offered[80]);
        let [x, y, w, h] = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key.as_str()))
            .unwrap()
            .rect;
        for _ in 0..2 {
            rt.pointer_down(x + w / 2.0, y + h / 2.0);
            rt.pointer_up(x + w / 2.0, y + h / 2.0);
            rt.frame(1.0 / 60.0);
        }
        assert!(rt.state.place_icon.is_none(), "a double click applies");
        assert_eq!(glyph_of(&rt, "Music"), offered[80]);

        change_icon(&mut rt, "Music");
        let (x, y) = rt.find("place-icon/default").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        press_key(&mut rt, rune::Key::Enter);
        assert_eq!(glyph_of(&rt, "Music"), usual, "the default again");
    }

    #[test]
    fn the_picker_opens_scrolled_to_the_icon_chosen() {
        let (_dir, mut rt) = window();
        until(&mut rt, |rt| place(rt, "Music").is_some());
        let last = rustphin_view::place_icons::all().last().unwrap();
        rt.update(|s, _| {
            let id = s.places.panel.places()[0].id.clone();
            let effects = s.places.panel.set_icon(&id, Some(last));
            apply(s, effects);
        });
        change_icon(&mut rt, "Music");
        assert!(in_view(&rt, last));
    }

    /// W-209: each window saved its own copy of the groups' file, so an
    /// icon chosen in one was undone by the next change made in another.
    #[test]
    fn an_icon_chosen_in_one_window_shows_in_the_other() {
        let (dir, mut rt) = window();
        until(&mut rt, |rt| place(rt, "Music").is_some());
        let mut ui = Ui::with_store(dir.path().join("Projects"), Store::new(Loaded::default()));
        ui.places = PlacesSide::over(
            dir.path().join("user-places.xbel"),
            dir.path().join("place-groups.toml"),
        );
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut other = Runtime::new(ui, app::view, (1000.0, 600.0), env);
        other.update(|s, _| app::setup(s, std::sync::Arc::new(|| {})));
        until(&mut other, |other| place(other, "Music").is_some());

        change_icon(&mut rt, "Music");
        press_key(&mut rt, rune::Key::Right);
        press_key(&mut rt, rune::Key::Enter);
        let chosen = glyph_of(&rt, "Music");
        until(&mut other, |other| glyph_of(other, "Music") == chosen);
    }

    #[test]
    fn a_network_folder_added_from_the_empty_space_shows_under_remote() {
        let (dir, mut rt) = window();
        until(&mut rt, |rt| place(rt, "Projects").is_some());
        // Below the last place: the panel's empty space.
        let at = centre(&mut rt, "Projects");
        let at = (at.0, at.1 + 120.0);
        rt.pointer_move(at.0, at.1);
        rt.secondary_down(at.0, at.1);
        rt.secondary_up(at.0, at.1);
        rt.frame(1.0 / 60.0);
        choose(&mut rt, "Add network folder");
        rt.update(|s, tx| {
            app::poll(s, 0.0, tx);
        });
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        assert!(rt.state.dialogs.open.is_some(), "the dialog opens");
        rt.paste("sftp://me:hunter2@host/srv");
        // The name field, by a click.
        let [x, y, w, h] = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(crate::op_dialogs::Field::PlaceName.key()))
            .unwrap()
            .rect;
        rt.pointer_down(x + w / 2.0, y + h / 2.0);
        rt.pointer_up(x + w / 2.0, y + h / 2.0);
        rt.frame(1.0 / 60.0);
        rt.paste("Lab");
        rt.frame(1.0 / 60.0);
        press_key(&mut rt, rune::Key::Enter);
        until(&mut rt, |rt| place(rt, "Lab").is_some());
        assert!(rt.state.dialogs.open.is_none());
        let file = std::fs::read_to_string(dir.path().join("user-places.xbel")).unwrap();
        assert!(file.contains(r#"href="sftp://me@host/srv""#), "{file}");
        assert!(!file.contains("hunter2"));
    }

    #[test]
    fn a_place_offers_its_folder_s_properties() {
        let (dir, mut rt) = window();
        until(&mut rt, |rt| place(rt, "Music").is_some());
        let at = centre(&mut rt, "Music");
        rt.pointer_move(at.0, at.1);
        rt.secondary_down(at.0, at.1);
        rt.secondary_up(at.0, at.1);
        rt.frame(1.0 / 60.0);
        choose(&mut rt, "Properties");
        assert_eq!(
            rt.state.launched,
            vec![crate::launch::Launch::Properties(dir.path().join("Music"))]
        );
    }

    #[test]
    fn the_panel_s_keys_move_and_open_and_tab_goes_round_with_the_list() {
        let (dir, mut rt) = window();
        until(&mut rt, |rt| place(rt, "Projects").is_some());
        let none = rune::Mods::default();
        // Tab from the list gives the panel the keyboard, on the current place.
        key(&mut rt, rune::Key::Tab, none);
        assert!(rt.state.keyboard_in_places);
        key(&mut rt, rune::Key::Up, none);
        key(&mut rt, rune::Key::Enter, none);
        until(&mut rt, |rt| {
            rt.state.pane().location() == Some(dir.path().join("Music"))
        });
        // Tab again goes back to the list.
        key(&mut rt, rune::Key::Tab, none);
        assert!(!rt.state.keyboard_in_places);
        // F9 hides the panel; Tab then stays in the list.
        key(&mut rt, rune::Key::Function(9), none);
        assert!(place(&rt, "Music").is_none());
        key(&mut rt, rune::Key::Tab, none);
        assert!(!rt.state.keyboard_in_places);
    }

    #[test]
    fn a_middle_click_opens_a_place_in_a_tab_behind() {
        let (dir, mut rt) = window();
        until(&mut rt, |rt| place(rt, "Music").is_some());
        let (x, y) = centre(&mut rt, "Music");
        rt.pointer_move(x, y);
        rt.button_down(x, y, rune::PointerButton::Middle);
        rt.button_up(x, y, rune::PointerButton::Middle);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.tabs.workspace().len(), 2);
        assert_eq!(
            rt.state.tabs.workspace().active_index(),
            0,
            "the tab opens behind"
        );
        let second = rt.state.tabs.workspace().tab(1).unwrap().key();
        until(&mut rt, |rt| {
            rt.state
                .tabs
                .at(crate::tabs::At {
                    tab: second,
                    side: 0,
                })
                .location()
                == Some(dir.path().join("Music"))
        });
    }

    #[test]
    fn dragging_a_place_onto_another_puts_it_before_and_ctrl_shift_d_adds_the_folder() {
        let (dir, mut rt) = window();
        until(&mut rt, |rt| titles(rt).len() == 2);
        assert_eq!(titles(&rt), vec!["Music", "Projects"]);
        let (_, music_y) = centre(&mut rt, "Music");
        let (x, y) = centre(&mut rt, "Projects");
        rt.pointer_down(x, y);
        for step in 1..=8 {
            rt.pointer_move(x, y - step as f32 * 5.0);
            rt.frame(1.0 / 60.0);
        }
        // Lifted: Projects follows the pointer, dimmed; Music steps down
        // to show where it lands.
        rt.settle_all();
        let music = rect_of(&rt, "Music");
        let projects = rect_of(&rt, "Projects");
        assert!((projects.0 - (y - 40.0)).abs() < 1.0, "{projects:?} at {y}");
        assert!(projects.1 < 1.0, "dimmed");
        assert!(music.0 > music_y + 10.0, "Music stepped down: {music:?}");
        rt.pointer_up(x, y - 40.0);
        rt.frame(1.0 / 60.0);
        until(&mut rt, |rt| titles(rt) == vec!["Projects", "Music"]);
        rt.settle_all();
        assert!(rt.state.places.lifted.is_none());
        // Ctrl+Shift+D adds the folder shown, from Music.
        rt.update(|s, _| s.pane_mut().open(dir.path().join("Music/")));
        std::fs::create_dir(dir.path().join("Music/Live")).unwrap();
        rt.update(|s, _| s.pane_mut().open(dir.path().join("Music/Live")));
        until(&mut rt, |rt| {
            rt.state.pane().location() == Some(dir.path().join("Music/Live"))
        });
        let ctrl_shift = rune::Mods {
            ctrl: true,
            cmd: true,
            shift: true,
            ..rune::Mods::default()
        };
        key(&mut rt, rune::Key::Command('d'), ctrl_shift);
        until(&mut rt, |rt| titles(rt).contains(&"Live".to_owned()));
    }

    /// The centre height and opacity of the place row named `title`.
    fn rect_of(rt: &Runtime<Ui>, title: &str) -> (f32, f32) {
        let row = place(rt, title).unwrap();
        (row.rect[1] + row.rect[3] / 2.0, row.opacity)
    }

    fn drives(rt: &mut Runtime<Ui>, root: &Path) {
        let device = |id: &str, label: &str, mounted: bool, removable: bool| Device {
            id: id.to_owned(),
            label: Some(label.to_owned()),
            mount_point: mounted.then(|| root.join(label)),
            size: 1_000_000_000,
            removable,
            power_off: None,
            filesystem: Some("ext4".to_owned()),
            encrypted: false,
            container: None,
            locked: false,
            details: Default::default(),
        };
        let devices = vec![
            device("/dev/a", "Data", true, false),
            device("/dev/b", "Stick", false, true),
        ];
        let usage = HashMap::from([("/dev/a".to_owned(), (1_000_000_000, 50_000_000))]);
        rt.update(|s, _| {
            let effects = s.places.panel.set_devices(devices, usage);
            apply(s, effects);
        });
        rt.frame(1.0 / 60.0);
    }

    fn set_style(rt: &mut Runtime<Ui>, style: DriveStyle) {
        rt.update(|_, _| {
            crate::prefs::with(|store| {
                store.update(|settings| {
                    let choice = settings.places();
                    settings.set_places(rustphin_view::settings::PlacesChoice {
                        drive_style: style,
                        ..choice
                    });
                })
            });
        });
        rt.settle_all();
        rt.frame(1.0 / 60.0);
    }

    fn has(rt: &Runtime<Ui>, role: &str, label: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.role == role && e.label.as_deref() == Some(label))
    }

    fn shows_text(rt: &Runtime<Ui>, words: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref() == Some(words))
    }

    /// A device service with one locked volume, whose passphrase is "sesame".
    struct Vault(std::path::PathBuf);

    impl Devices for Vault {
        fn list(&self) -> Result<Vec<Device>, devices::DeviceError> {
            Ok(Vec::new())
        }
        fn mount(&self, _: &Device) -> Result<std::path::PathBuf, devices::DeviceError> {
            panic!("it is locked")
        }
        fn unlock(
            &self,
            _: &Device,
            passphrase: &str,
        ) -> Result<std::path::PathBuf, devices::DeviceError> {
            match passphrase {
                "sesame" => Ok(self.0.clone()),
                _ => Err(devices::DeviceError::WrongPassphrase),
            }
        }
        fn unmount(&self, _: &Device) -> Result<(), devices::DeviceError> {
            Ok(())
        }
        fn power_off(&self, _: &Device) -> Result<(), devices::DeviceError> {
            Ok(())
        }
        fn watch(&self, _: Box<dyn Fn() + Send>) -> Result<(), devices::DeviceError> {
            Ok(())
        }
    }

    /// I-04: an encrypted drive had to be unlocked in another application.
    #[test]
    fn a_locked_drive_asks_for_its_passphrase_until_it_is_right() {
        let (dir, mut rt) = window();
        until(&mut rt, |rt| place(rt, "Music").is_some());
        drives(&mut rt, dir.path());
        let opened = dir.path().join("Music");
        rt.update(|s, _| {
            s.places.devices = std::sync::Arc::new(Vault(opened.clone()));
            let mut vault = s.places.panel.device("/dev/b").unwrap().clone();
            vault.locked = true;
            vault.encrypted = true;
            let effects = s.places.panel.set_devices(vec![vault], HashMap::new());
            apply(s, effects);
        });
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        assert!(has(&rt, "button", "Unlock") && !has(&rt, "button", "Mount"));
        let button = rt
            .elements()
            .into_iter()
            .find(|e| e.role == "button" && e.label.as_deref() == Some("Unlock"))
            .unwrap();
        let [x, y, w, h] = button.rect;
        rt.pointer_move(x + w / 2.0, y + h / 2.0);
        rt.pointer_down(x + w / 2.0, y + h / 2.0);
        rt.pointer_up(x + w / 2.0, y + h / 2.0);
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let enter = |rt: &mut Runtime<Ui>, words: &str| {
            for letter in words.chars() {
                rt.key(rune::KeyEvent {
                    key: rune::Key::Text(letter.to_string()),
                    mods: rune::Mods::default(),
                });
                rt.frame(1.0 / 60.0);
            }
            rt.key(rune::KeyEvent {
                key: rune::Key::Enter,
                mods: rune::Mods::default(),
            });
            rt.frame(1.0 / 60.0);
        };
        enter(&mut rt, "open");
        until(&mut rt, |rt| {
            shows_text(rt, "Not unlocked: the passphrase is not right.")
        });
        enter(&mut rt, "sesame");
        until(&mut rt, |rt| {
            rt.state.pane().location().as_ref() == Some(&opened)
        });
        assert!(rt.state.dialogs.open.is_none());
    }

    #[test]
    fn drives_show_in_the_style_settings_chose_with_mount_and_a_removable_heading() {
        let (dir, mut rt) = window();
        until(&mut rt, |rt| place(rt, "Music").is_some());
        drives(&mut rt, dir.path());
        assert!(place(&rt, "Data").is_some() && place(&rt, "Stick").is_some());
        // The unmounted stick has Mount, under "Removable".
        assert!(has(&rt, "button", "Mount"));
        assert!(shows_text(&rt, "REMOVABLE"));
        // Bars: what is free beside the name.
        let free = rt.state.places.panel.rows().iter().find_map(|row| {
            rt.state
                .places
                .panel
                .view(row)
                .filter(|v| v.title == "Data")
                .map(|v| v.figures)
        });
        assert!(
            free.as_ref()
                .is_some_and(|f| !f.is_empty() && shows_text(&rt, f))
        );
        // Compact: the percentage.
        set_style(&mut rt, DriveStyle::Compact);
        let percent = rt.state.places.panel.rows().iter().find_map(|row| {
            rt.state
                .places
                .panel
                .view(row)
                .filter(|v| v.title == "Data")
                .map(|v| v.percent)
        });
        assert!(
            percent
                .as_ref()
                .is_some_and(|p| !p.is_empty() && shows_text(&rt, p)),
            "{percent:?}"
        );
        // Rings: rows of the ring's height.
        set_style(&mut rt, DriveStyle::Rings);
        let [_, _, _, h] = place(&rt, "Data").unwrap().rect;
        assert!((h - size::DRIVE_RING_ROW).abs() < 0.5, "{h}");
    }
}

#[cfg(test)]
mod ordered_tests {
    /// Two saves of the place groups, the second finishing first: the
    /// first, older one must not land over it.
    #[test]
    fn an_older_write_never_lands_over_a_newer_one() {
        let saves = super::Ordered::new();
        let (first, second) = (saves.ask(), saves.ask());
        let landed = std::cell::RefCell::new(Vec::new());
        assert!(saves.write(second, || landed.borrow_mut().push("second")));
        assert!(!saves.write(first, || landed.borrow_mut().push("first")));
        assert_eq!(*landed.borrow(), ["second"]);
    }
}
