//! What the window starts outside itself: a terminal in a folder (W-173e),
//! and with W-173g the files and applications. Real windows start them on
//! a thread of their own; a test window only notes them, so tests never
//! start anything on the user's desktop.

use std::path::PathBuf;

use rustphin_platform::remote::RemoteAddress;

use crate::app::Ui;

/// Something to start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Launch {
    /// The active window minimised, by KWin: RUNE leaves a borderless one
    /// as it is (W-198).
    Minimise,
    /// The terminal Settings or KDE name, in this folder.
    Terminal(PathBuf),
    /// A remote folder, mounted by kio-fuse, opened in the active pane or
    /// a tab behind.
    Remote {
        /// Its address.
        address: RemoteAddress,
        /// In a new tab.
        new_tab: bool,
    },
    /// A restored tab's remote folder, mounted then shown in its pane.
    RemotePane {
        /// The pane.
        at: crate::tabs::At,
        /// Its address.
        address: RemoteAddress,
    },
    /// The Properties of an entry, in a window of its own.
    Properties(PathBuf),
    /// The Settings window, or the one open brought forward.
    Settings,
    /// The same, at this page.
    SettingsPage(rustphin_view::settings_form::Page),
    /// A file handed to an application: its type's default, or the one
    /// with this desktop id (Open with).
    Open {
        /// The file.
        path: PathBuf,
        /// The application chosen, if any.
        app: Option<String>,
    },
    /// The application `app` becomes the default for the type `mime`, in
    /// the user's `mimeapps.list`.
    Default {
        /// The type.
        mime: String,
        /// The application's desktop id.
        app: String,
    },
    /// A service menu's action run on the files (S15).
    Service {
        /// The action's id.
        id: String,
        /// The files.
        files: Vec<PathBuf>,
    },
    /// A program or an application shortcut run, after asking.
    Run {
        /// The file.
        path: PathBuf,
        /// A program, not a shortcut.
        program: bool,
    },
}

/// Starts `what`, or notes it in a test window; says why when it cannot.
pub fn launch(s: &mut Ui, what: Launch) {
    if !s.launches() {
        s.launched.push(what);
        return;
    }
    match what {
        Launch::Minimise => s.poster().spawn(
            "rustphin-minimise",
            rustphin_platform::window_menu::minimise,
            |_, asked| {
                if let Err(error) = asked {
                    crate::hub::say(format!("The window could not be minimised: {error}."), true);
                }
            },
        ),
        Launch::Remote { address, new_tab } => crate::remote::open(s, address, new_tab),
        Launch::RemotePane { at, address } => crate::remote::open_in(s, at, address),
        Launch::Properties(path) => crate::properties::open_window(s, path),
        Launch::Settings => crate::settings_window::open_window(s, None),
        Launch::SettingsPage(page) => crate::settings_window::open_window(s, Some(page)),
        Launch::Open { path, app } => s.poster().spawn(
            "rustphin-open",
            move || match app {
                Some(id) => rustphin_platform::apps::open_with(&id, &path),
                None => rustphin_platform::apps::open_with_default(&path),
            },
            said,
        ),
        Launch::Default { mime, app } => s.poster().spawn(
            "rustphin-default-app",
            move || {
                rustphin_platform::xdg::config_home()
                    .ok_or_else(|| std::io::Error::other("no configuration folder"))
                    .and_then(|home| rustphin_platform::apps::set_default(&home, &mime, &app))
            },
            |_, written| {
                if let Err(error) = written {
                    crate::hub::say(
                        format!("The choice could not be kept: {error}. Choose the application again in System Settings, Default Applications."),
                        true,
                    );
                }
            },
        ),
        Launch::Service { id, files } => s.poster().spawn(
            "rustphin-service-action",
            move || match crate::services::get()
                .and_then(|found| found.menus.action(&id).cloned())
            {
                Some(action) => action.launch(&files),
                None => Err(rustphin_platform::apps::LaunchError::Message(
                    "That action is no longer installed. Open the menu again.".to_owned(),
                )),
            },
            said,
        ),
        Launch::Run { path, program } => s.poster().spawn(
            "rustphin-run",
            move || {
                if program {
                    rustphin_platform::apps::run_program(&path)
                } else {
                    rustphin_platform::apps::run_desktop(&path)
                }
            },
            said,
        ),
        Launch::Terminal(folder) => {
            let command =
                crate::prefs::with(|store| store.settings().terminal().map(str::to_owned));
            s.poster().spawn(
                "rustphin-terminal",
                move || {
                    rustphin_platform::terminal::open_in(
                        &folder,
                        command.as_deref(),
                        rustphin_platform::xdg::config_home(),
                    )
                },
                |ui, opened| {
                    if let Err(error) = opened {
                        ui.say(format!("The terminal could not be opened: {error}."), true);
                    }
                },
            );
        }
    }
}

/// Says why an application could not be started.
fn said(_: &mut Ui, result: Result<(), rustphin_platform::apps::LaunchError>) {
    if let Err(error) = result {
        crate::hub::say(error.to_string(), true);
    }
}
