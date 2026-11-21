//! The places panel on RUNE (W-173e): KDE's shared places, Rustphin's own
//! groups (D-008) and the volumes, drawn from `rustphin_view::places_panel`.
//! The panel decides everything and returns `Effect`s; this adapter reads and
//! writes the files and asks UDisks2 on worker threads, posting the answers
//! back to the window (`post`), as the Qt app's `places.rs` does.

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
    metrics::{size, space},
    places_panel::{Effect, Opening, PlacesEdit, PlacesPanel, RowKind, RowView, device_name},
    saved_file::SavedFile,
};

use crate::{app::Ui, icons, post::Poster, theme::Theme};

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
        Self {
            panel: PlacesPanel::new(choice, xdg::home()),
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
            if let Some(issue) = issue {
                ui.say(issue.notice(SavedFile::Groups), true);
            }
            if let Some(groups) = groups {
                let effects = ui.places.panel.set_groups(groups);
                apply(ui, effects);
            }
        },
    );
}

fn save_groups(ui: &Ui) {
    if !ui.places.groups_file.may_save() {
        return;
    }
    let Some(path) = ui.places.groups_path.clone() else {
        return;
    };
    let text = ui.places.panel.groups().to_toml();
    let _ = std::thread::Builder::new()
        .name("rustphin-groups-save".into())
        .spawn(move || {
            if let Err(error) = config::write_atomic(&path, text.as_bytes()) {
                eprintln!("rustphin: could not save the place groups: {error}");
            }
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
            Effect::SaveGroups => save_groups(ui),
            Effect::EditPlaces(edit) => edit_places(ui, edit),
            Effect::Open {
                opening,
                new_tab: _,
            } => open(ui, opening),
            Effect::Mount(device) => mount(ui, device, false),
            Effect::Unmount(device) => remove(ui, device, false),
            Effect::SafelyRemove(device) => remove(ui, device, true),
            Effect::Say(words) => ui.say(words, false),
            // The name field, the menu, copying, a drive's Properties and the
            // hidden places setting come with W-173e's next steps.
            Effect::Rename(_)
            | Effect::Menu(_)
            | Effect::CopyLocation(_)
            | Effect::DriveProperties(_)
            | Effect::ShowHidden(_) => {}
        }
    }
}

fn open(ui: &mut Ui, opening: Opening) {
    match opening {
        Opening::Folder(path) => ui.pane_mut().open(path),
        Opening::Mount(device) => mount(ui, *device, true),
        Opening::Trash => {
            if let Some(trash) = xdg::data_home().map(|home| home.join("Trash/files")) {
                ui.pane_mut().open(trash);
            }
        }
        Opening::Remote(_) | Opening::NetworkFolder(_) => ui.say(
            "Remote folders open in the RUNE build once W-173e's remote step is done.".to_owned(),
            false,
        ),
    }
}

/// Mounts `device`, then opens it when `then_open`, or says it was mounted.
fn mount(ui: &mut Ui, device: Device, then_open: bool) {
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
        .w_full()
        .py(space::XS)
        .role("list")
        .label("Places");
    for (at, row) in side.panel.rows().iter().enumerate() {
        if let Some(view) = side.panel.view(row) {
            list = list.child(place_row(t, at, &view));
        }
    }
    if !side.panel.has_places() {
        list = list.child(
            el().px(space::MD).py(space::SM).child(
                text(side.panel.devices_note())
                    .font(t.body())
                    .color(t.text_muted),
            ),
        );
    }
    col()
        .key("places")
        .w(side.width)
        .h_full()
        .min_h(0.0)
        .fill(t.chrome)
        .border_sides([0.0, 1.0, 0.0, 0.0], t.border)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        // A press below the rows takes the focus off every row (W-167).
        .on_press(|s: &mut Ui| {
            let effects = s.places.panel.focus_on(None);
            apply(s, effects);
        })
        .child(list)
}

/// One row: a place, a volume, a heading or a separator.
fn place_row(t: &Theme, at: usize, view: &RowView) -> El {
    match view.kind {
        RowKind::Separator => {
            return el()
                .w_full()
                .h(size::PLACE_SEPARATOR)
                .center_y()
                .px(space::MD)
                .child(el().w_full().h(size::HAIRLINE).fill(t.border));
        }
        RowKind::Heading | RowKind::Group => {
            let chevron = if view.collapsed {
                &icons::CHEVRON_RIGHT
            } else {
                &icons::CHEVRON_DOWN
            };
            let mut heading = row()
                .key(format!("places/{at}"))
                .w_full()
                .h(size::PLACE_ROW)
                .px(space::MD)
                .gap(space::XS)
                .center_y()
                .role("button")
                .label(view.title.clone())
                .on_press(move |s: &mut Ui| {
                    let effects = s.places.panel.activate(at, false);
                    apply(s, effects);
                })
                .child(icon(chevron, size::ICON_SMALL).color(t.text_muted))
                .child(
                    text(view.title.to_uppercase())
                        .font(t.label())
                        .color(t.text_muted)
                        .grow(1.0),
                );
            if !view.detail.is_empty() {
                heading = heading.child(
                    text(view.detail.clone())
                        .font(t.label())
                        .color(t.text_muted),
                );
            }
            return heading;
        }
        RowKind::Place | RowKind::Device => {}
    }
    let glyph = icons::by_name(view.icon).unwrap_or(&icons::FOLDER);
    let ink = if view.current { t.on_selection } else { t.text };
    let mut name = col().grow(1.0).shrink().gap(2.0).child(
        text(view.title.clone())
            .font(t.body())
            .color(ink)
            .truncate(),
    );
    if view.usage >= 0.0 {
        let bar_ink = if view.nearly_full { t.danger } else { t.accent };
        name = name.child(
            el().w_full()
                .h(size::USAGE)
                .radius(size::RADIUS)
                .fill(t.track)
                .child(
                    el().h_full()
                        .w_frac(view.usage as f32)
                        .radius(size::RADIUS)
                        .fill(bar_ink),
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
    let mut line = row()
        .key(format!("places/{at}"))
        .w_full()
        .h(if tall {
            size::DEVICE_CARD
        } else {
            size::PLACE_ROW
        })
        .px(space::MD)
        .gap(space::SM)
        .center_y()
        .fill(if view.current {
            t.selection
        } else {
            Color::TRANSPARENT
        })
        .hover(t.hover)
        .role("listitem")
        .label(view.title.clone())
        .description(view.description.clone())
        .focus_selected(view.current)
        .on_press(move |s: &mut Ui| {
            let effects = s.places.panel.activate(at, false);
            apply(s, effects);
        })
        // The current place's 2 px royal-blue edge (DESIGN.md).
        .child(
            el().w(size::SELECTION_BAR)
                .h(size::ICON)
                .fill(if view.current {
                    t.accent
                } else {
                    Color::TRANSPARENT
                }),
        )
        .child(icon(glyph, size::PLACE_ICON).color(if view.current {
            t.on_selection
        } else {
            t.text_muted
        }))
        .child(name);
    if view.ejectable {
        line = line.child(
            el().key(format!("places/{at}/eject"))
                .size(size::DRIVE_BUTTON, size::DRIVE_BUTTON)
                .center()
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
    if view.hidden { line.dim(0.6) } else { line }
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
            e.path.contains("places/") && e.role == "listitem" && e.label.as_deref() == Some(title)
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
}
