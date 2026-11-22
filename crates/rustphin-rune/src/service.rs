//! One Rustphin per session on RUNE (W-110, D-031): a windowless app that
//! owns the bus name, opens a window for each launch handed to it, and ends
//! with the last window unless Settings keeps it running (background mode).
//!
//! Until the switch (W-173i) the RUNE build serves its own bus name, so it
//! never answers launches meant for the maintainer's Qt Rustphin, and it does
//! not claim `FileManager1`.

use std::path::PathBuf;

use rune::{App, AppHandle, AppSpec, Cx, El, Tx, WindowOptions, WindowSpec, el, open_window};
use rustphin_platform::instance::{Instance, Request};

use crate::{app, desktop, theme};

/// The bus name the RUNE build serves later launches on.
pub const BUS_NAME: &str = "org.rustphin.RustphinRune";

/// The service's state: how many windows are open and whether the process
/// outlives the last one.
#[derive(Default)]
pub struct Service {
    windows: usize,
    next_key: u64,
    keep_running: bool,
    /// Whether this process serves later launches.
    serves: bool,
    /// Its own handle, given to each window so it can say it closed.
    handle: Option<AppHandle<Service>>,
}

impl Service {
    /// Opens a window on each of `folders`, or one on `home` when there are
    /// none; the first takes the launch's activation token.
    /// A plain launch with no window open restores the saved tabs.
    fn open(&mut self, folders: Vec<PathBuf>, home: PathBuf, activation: Option<String>) {
        let restore = folders.is_empty() && self.windows == 0;
        let folders = if folders.is_empty() {
            vec![home]
        } else {
            folders
        };
        let mut token = activation;
        for folder in folders {
            self.next_key += 1;
            let (spec, handle) = window(
                format!("window-{}", self.next_key),
                folder,
                restore,
                self.handle.clone(),
            );
            open_window(spec);
            self.windows += 1;
            if let Some(token) = token.take() {
                handle.activate(token);
            }
        }
    }

    /// Settings changed: keep running after the last window as they say.
    pub fn follow_keep_running(&mut self) {
        let setting = crate::prefs::with(|store| store.settings().keep_running());
        self.keep_running = keeps_running(self.serves, setting);
    }

    /// A window closed: the process ends with the last one unless it keeps
    /// running.
    pub fn closed(&mut self, tx: &mut Tx) {
        if self.last_closed() {
            tx.quit();
        }
    }

    /// Counts a window closing; true when the process should end now.
    fn last_closed(&mut self) -> bool {
        self.windows = self.windows.saturating_sub(1);
        self.windows == 0 && !self.keep_running
    }
}

/// A document window on `folder`, and the handle of its own app.
fn window(
    key: String,
    folder: PathBuf,
    restore: bool,
    service: Option<AppHandle<Service>>,
) -> (WindowSpec<app::Ui>, AppHandle<app::Ui>) {
    let (app, handle) = document(folder, restore, service);
    (WindowSpec::from_app(key, app), handle)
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
            let (app, _) = document(folder, false, None);
            app.args(rune_args).run();
        }
    }
}

/// The app of a document window on `folder`, and its handle.
fn document(
    folder: PathBuf,
    restore: bool,
    service: Option<AppHandle<Service>>,
) -> (App<app::Ui>, AppHandle<app::Ui>) {
    let ui = if restore {
        app::Ui::restoring(folder, service)
    } else {
        app::Ui::new(folder, service)
    };
    let own_title_bar = ui.own_title_bar();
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
        .window_options(WindowOptions {
            transparent: true,
            borderless: own_title_bar,
            ..Default::default()
        })
        .on_window(move |window| desktop::on_window(&hooks, window))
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
    root.run();
    drop(instance);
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

    #[test]
    fn closing_the_last_window_ends_rustphin_unless_it_keeps_running() {
        let mut service = Service {
            windows: 2,
            ..Service::default()
        };
        assert!(!service.last_closed(), "one window is still open");
        assert!(service.last_closed());

        let mut background = Service {
            windows: 1,
            keep_running: true,
            ..Service::default()
        };
        assert!(!background.last_closed(), "background mode keeps it");
    }
}
