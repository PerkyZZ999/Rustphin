//! Remote folders through kio-fuse (D-004, W-080, W-173e), as the Qt build
//! opens them: kio-fuse on the session bus mounts the address and the pane
//! browses the local folder it returns; mounting waits on the network and
//! perhaps a password prompt, so it runs on a worker behind a
//! "Connecting…" notice. A test window only notes the request (`launch`),
//! so tests never reach the session's kio-fuse.

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    sync::Arc,
};

use rustphin_platform::remote::{KioFuse, RemoteAddress};
use rustphin_view::remote::failure;

use crate::app::Ui;

thread_local! {
    static FOLDERS: RefCell<Option<Arc<KioFuse>>> = const { RefCell::new(None) };
}

fn folders() -> Arc<KioFuse> {
    FOLDERS.with(|folders| {
        Arc::clone(
            folders
                .borrow_mut()
                .get_or_insert_with(|| Arc::new(KioFuse::session())),
        )
    })
}

/// The remote address a kio-fuse path belongs to, if it is one (from the
/// mounts this process made; no call to the bus).
pub fn address_of(path: &Path) -> Option<String> {
    folders().remote_address_of(path)
}

/// The mount a path is under, and its remote address.
pub fn root_of(path: &Path) -> Option<(PathBuf, String)> {
    folders().mount_root_of(path)
}

/// Mounts `address`, then opens it in the pane active when it was asked
/// for (another may be active by the time the mount answers), or in a tab
/// behind when `new_tab`; says why when it cannot.
pub fn open(s: &mut Ui, address: RemoteAddress, new_tab: bool) {
    let shown = address.to_string();
    let at = s.tabs.active_at();
    let ticket = crate::hub::say_until_withdrawn(format!("Connecting to {shown}\u{2026}"));
    let folders = folders();
    s.poster().spawn(
        "rustphin-remote",
        move || folders.mount(&address),
        move |ui, mounted| match mounted {
            Ok(path) => {
                crate::hub::withdraw(ticket);
                if new_tab {
                    ui.tabs.open(path, false);
                } else {
                    ui.tabs.at_mut(at).open(path);
                }
            }
            Err(error) => {
                crate::hub::withdraw(ticket);
                ui.say(failure(&shown, &error), true);
            }
        },
    );
}

/// Mounts `address`, then starts the pane `at` on it (a restored tab);
/// says why when it cannot, and the pane opens home instead.
pub fn open_in(s: &mut Ui, at: crate::tabs::At, address: RemoteAddress) {
    let shown = address.to_string();
    let folders = folders();
    s.poster().spawn(
        "rustphin-remote",
        move || folders.mount(&address),
        move |ui, mounted| match mounted {
            Ok(path) => ui.tabs.start_pane(at, path),
            Err(error) => {
                ui.say(failure(&shown, &error), true);
                let home = rustphin_platform::xdg::home().unwrap_or_else(|| PathBuf::from("/"));
                ui.tabs.start_pane(at, home);
            }
        },
    );
}
