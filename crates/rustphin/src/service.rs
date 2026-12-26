//! One Rustphin per session on RUNE (W-110, D-031): a windowless app that
//! owns the bus name, opens the folders of each launch handed to it and of
//! other applications' requests (`FileManager1`), and ends with the last
//! window unless Settings keeps it running (background mode).

use std::path::PathBuf;

use rune::{App, AppHandle, AppSpec, Cx, El, Tx, WindowOptions, WindowSpec, el, open_window};
use rustphin_platform::instance::{Instance, Request};

use crate::{app, desktop, theme};

/// The bus name Rustphin serves later launches on.
pub const BUS_NAME: &str = rustphin_platform::instance::NAME;

/// A folder to show, and the names to select in it once it is listed.
type Shown = (PathBuf, Vec<Vec<u8>>);

/// The service's state: the open windows, newest last, and whether the
/// process outlives the last one.
#[derive(Default)]
pub struct Service {
    windows: Vec<(u64, AppHandle<app::Ui>)>,
    next_key: u64,
    keep_running: bool,
    /// Whether this process serves later launches.
    serves: bool,
    /// Its own handle, given to each window so it can say it closed.
    handle: Option<AppHandle<Service>>,
}

impl Service {
    /// A launch's folders: new tabs in the newest window when Settings say
    /// so, else a window on each; none opens the home folder, and a plain
    /// launch with no window open restores the saved tabs.
    fn open(&mut self, folders: Vec<PathBuf>, home: PathBuf, activation: Option<String>) {
        let in_tabs = !folders.is_empty() && in_tabs();
        let shown = folders.into_iter().map(|folder| (folder, Vec::new()));
        self.show(shown.collect(), home, activation, in_tabs);
    }

    /// Shows each of `shown`, as tabs of the newest window when `in_tabs`
    /// and one is open, else a window on each; the first window opened, or
    /// the one taking the tabs, takes the activation token.
    fn show(
        &mut self,
        shown: Vec<Shown>,
        home: PathBuf,
        activation: Option<String>,
        in_tabs: bool,
    ) {
        // shortcut: the newest window stands for the last active one (RUNE
        // does not say which has the focus); track focus if users notice.
        if in_tabs && let Some((_, window)) = self.windows.last() {
            window.update(move |ui: &mut app::Ui, _| {
                for (folder, select) in shown {
                    ui.open_tab(folder, select);
                }
            });
            if let Some(token) = activation {
                window.activate(token);
            }
            return;
        }
        let restore = shown.is_empty() && self.windows.is_empty();
        let shown = if shown.is_empty() {
            vec![(home, Vec::new())]
        } else {
            shown
        };
        let mut token = activation;
        for (folder, select) in shown {
            let service = self.handle.clone();
            let handle = self.open_window(if restore {
                app::Ui::restoring(folder, service)
            } else {
                app::Ui::new(folder, service)
            });
            if !select.is_empty() {
                handle.update(move |ui: &mut app::Ui, _| {
                    ui.pane_mut().state_mut().select_on_arrival(select);
                });
            }
            if let Some(token) = token.take() {
                handle.activate(token);
            }
        }
    }

    /// Opens a window on `ui`, the newest from now on.
    fn open_window(&mut self, mut ui: app::Ui) -> AppHandle<app::Ui> {
        self.next_key += 1;
        let key = self.next_key;
        ui.window_key = key;
        let (app, handle) = document(ui);
        open_window(WindowSpec::from_app(format!("window-{key}"), app));
        self.windows.push((key, handle.clone()));
        handle
    }

    /// Opens a window on `tab`, moved out of another window.
    pub fn open_tab(&mut self, tab: rustphin_view::workspace::TabStart) {
        let home = rustphin_platform::xdg::home().unwrap_or_else(|| PathBuf::from("/"));
        let ui = app::Ui::with_tab(tab, home, self.handle.clone());
        self.open_window(ui);
    }

    /// Another application asked to show these folders with names selected
    /// (`FileManager1.ShowItems` and `ShowFolders`): as a launch, but the
    /// folders after the first join its window.
    fn file_manager_show(&mut self, mut shown: Vec<Shown>, home: PathBuf, activation: String) {
        if shown.is_empty() {
            return;
        }
        let activation = Some(activation).filter(|token| !token.is_empty());
        let tabs = in_tabs();
        let rest = shown.split_off(1);
        self.show(shown, home.clone(), activation, tabs);
        self.show(rest, home, None, true);
    }

    /// Another application asked for the Properties of `paths`: they open
    /// over the newest window, or over a new one on the home folder.
    fn file_manager_properties(&mut self, paths: Vec<PathBuf>, home: PathBuf, activation: String) {
        if paths.is_empty() {
            return;
        }
        let activation = Some(activation).filter(|token| !token.is_empty());
        if self.windows.is_empty() {
            self.show(vec![(home.clone(), Vec::new())], home, activation, false);
        } else if let (Some((_, window)), Some(token)) = (self.windows.last(), activation) {
            window.activate(token);
        }
        if let Some((_, window)) = self.windows.last() {
            window.update(move |ui: &mut app::Ui, _| {
                for path in paths {
                    crate::properties::open(ui, path);
                }
            });
        }
    }

    /// Settings changed: keep running after the last window as they say.
    pub fn follow_keep_running(&mut self) {
        let setting = crate::prefs::with(|store| store.settings().keep_running());
        self.keep_running = keeps_running(self.serves, setting);
    }

    /// The window `key` closed: the process ends with the last one unless
    /// it keeps running.
    pub fn closed(&mut self, key: u64, tx: &mut Tx) {
        if self.last_closed(key) {
            tx.quit();
        }
    }

    /// Forgets the window `key`; true when the process should end now.
    fn last_closed(&mut self, key: u64) -> bool {
        crate::hub::window_focus(key, false);
        self.windows.retain(|(open, _)| *open != key);
        self.windows.is_empty() && !self.keep_running
    }
}

/// Whether Settings send other applications' folders to tabs.
fn in_tabs() -> bool {
    crate::prefs::with(|store| store.settings().shown_folders())
        == rustphin_view::settings::ShownIn::Tab
}

/// Runs one document window on `folder` alone, for RUNE's own tools
/// (`--snap`, `--tree`, `--script`), which never open the service's windows.
///
/// `RUSTPHIN_RUNE_TOOLS_WINDOW=settings` gives them the Settings window
/// instead, and `=properties` the Properties of `folder`: the windows a
/// script cannot open from the main one.
pub fn run_tools(folder: PathBuf, rune_args: Vec<String>) {
    match std::env::var("RUSTPHIN_RUNE_TOOLS_WINDOW").as_deref() {
        Ok("settings") => crate::settings_window::run_tools(rune_args),
        Ok("properties") => crate::properties::run_tools(folder, rune_args),
        _ => {
            let (app, _) = document(app::Ui::new(folder, None));
            app.args(rune_args).run();
        }
    }
}

/// The app of a document window on `ui`, and its handle.
fn document(ui: app::Ui) -> (App<app::Ui>, AppHandle<app::Ui>) {
    let own_title_bar = ui.own_title_bar();
    let key = ui.window_key;
    // New windows open at the size the last one closed at (W-155).
    let kept = crate::prefs::with(|store| store.window_size());
    let spec = AppSpec::<app::Ui> {
        fonts: theme::FONTS,
        families: theme::FAMILIES,
        setup: Some(app::setup),
        poll: Some(app::poll),
        on_key: Some(app::on_key),
        min_size: Some((480.0, 360.0)),
        ..AppSpec::new(
            "Rustphin",
            (kept.width as f32, kept.height as f32),
            app::Ui::placeholder,
            app::view,
        )
    };
    let app = App::new(spec).init(move || ui).maximized(kept.maximised);
    let handle = app.handle();
    let hooks = handle.clone();
    let app = app
        .window_options({
            let mut options = WindowOptions::default();
            options.transparent = true;
            options.borderless = own_title_bar;
            options
        })
        .on_window(move |window| desktop::on_window(&hooks, window))
        .on_window_focus(move |event| crate::hub::window_focus(key, event.focused()))
        .on_close(app::closing)
        .on_frame_drawn(crate::measure::drawn);
    (app, handle)
}

fn view(_: &Service, _: &mut Cx<Service>) -> El {
    el()
}

/// Runs the service until it quits: `instance` (when this process owns the
/// bus name) hands it later launches; `first` is this launch's folders, or
/// `None` for a start in the background.
pub fn run(
    instance: Option<Instance>,
    first: Option<Vec<PathBuf>>,
    activation: Option<String>,
    rune_args: Vec<String>,
) {
    let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from);
    let settings_keep =
        rustphin_view::preferences::Store::new(rustphin_view::preferences::Loaded::read())
            .settings()
            .keep_running();
    let serves = instance.is_some();
    let keep_running = keeps_running(serves, settings_keep);
    let root = App::new(AppSpec::new("Rustphin", (1.0, 1.0), Service::default, view))
        .windowless()
        .args(rune_args);
    let handle = root.handle();
    let own = handle.clone();
    handle.update(move |s: &mut Service, _| {
        s.keep_running = keep_running;
        s.serves = serves;
        s.handle = Some(own);
    });
    if let Some(folders) = first {
        let home = home.clone();
        handle.update(move |s: &mut Service, _| s.open(folders, home, activation));
    }
    if let Some(instance) = &instance {
        let requests = instance.receiver();
        let handle = handle.clone();
        let home = home.clone();
        let spawned = std::thread::Builder::new()
            .name("rustphin-launches".into())
            .spawn(move || {
                while let Ok(request) = requests.recv() {
                    let home = home.clone();
                    match request {
                        Request::Open {
                            folders,
                            activation,
                        } => {
                            handle.update(move |s: &mut Service, _| {
                                s.open(folders, home, activation)
                            });
                        }
                        Request::Quit => handle.quit(),
                    }
                }
            });
        if let Err(error) = spawned {
            eprintln!("rustphin: later launches will not be served: {error}");
        }
    }
    // Other applications' "show this file" requests, only in the process
    // that serves later launches.
    let file_manager = instance
        .as_ref()
        .and_then(|_| rustphin_platform::file_manager::ServiceHandle::session());
    if let Some(service) = &file_manager {
        let calls = service.receiver();
        let spawned = std::thread::Builder::new()
            .name("rustphin-file-manager".into())
            .spawn(move || {
                while let Ok(call) = calls.recv() {
                    let home = home.clone();
                    handle.update(move |s: &mut Service, _| answer(s, call, home));
                }
            });
        if let Err(error) = spawned {
            eprintln!("rustphin: requests to show files will not be served: {error}");
        }
    }
    root.run();
    drop(file_manager);
    drop(instance);
}

/// What another application asked through `FileManager1`.
fn answer(s: &mut Service, call: rustphin_platform::file_manager::Call, home: PathBuf) {
    use rustphin_platform::file_manager::Call;
    use std::os::unix::ffi::OsStringExt;
    match call {
        Call::Show { shown, activation } => {
            let shown = shown
                .into_iter()
                .map(|shown| {
                    let select = shown.select.into_iter().map(OsStringExt::into_vec);
                    (shown.folder, select.collect())
                })
                .collect();
            s.file_manager_show(shown, home, activation);
        }
        Call::Properties { paths, activation } => {
            s.file_manager_properties(paths, home, activation);
        }
    }
}

/// Whether closing the last window leaves the process running: only for the
/// process that serves later launches, and when Settings allows it.
fn keeps_running(owns_name: bool, setting: bool) -> bool {
    owns_name && setting
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_serving_process_keeps_running_and_only_when_allowed() {
        assert!(keeps_running(true, true));
        assert!(!keeps_running(true, false));
        assert!(!keeps_running(false, true));
    }

    /// A stand-in for an open window's handle.
    fn open_window(key: u64) -> (u64, AppHandle<app::Ui>) {
        let spec = AppSpec::new("test", (1.0, 1.0), app::Ui::placeholder, app::view);
        (key, App::new(spec).handle())
    }

    #[test]
    fn closing_the_last_window_ends_rustphin_unless_it_keeps_running() {
        let mut service = Service {
            windows: vec![open_window(1), open_window(2)],
            ..Service::default()
        };
        assert!(!service.last_closed(2), "one window is still open");
        assert!(!service.last_closed(2), "a window closes once");
        assert!(service.last_closed(1));

        let mut background = Service {
            windows: vec![open_window(1)],
            keep_running: true,
            ..Service::default()
        };
        assert!(!background.last_closed(1), "background mode keeps it");
    }
}
