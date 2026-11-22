//! The open tabs remembered between runs on RUNE (W-173h), as the Qt app's
//! `tabs.rs` keeps them: the start window of a plain launch restores
//! `session.toml` (or opens what Settings, When Rustphin starts, says) and
//! saves it as its tabs change, on another thread through
//! `rustphin_view::session`, which keeps a damaged or newer file as it is
//! for the run. Test windows never read or write it.

use std::path::{Path, PathBuf};

use rustphin_platform::remote::RemoteAddress;
use rustphin_view::{
    session::{self, Session, SessionSaves},
    workspace::TabStart,
};

/// The start window's saved session and its queue of saves.
pub struct Keeper {
    saved: Session,
    saves: SessionSaves,
    file: PathBuf,
}

/// Where the session is kept: `session.toml` in Rustphin's state folder.
pub fn file() -> Option<PathBuf> {
    rustphin_platform::config::state_dir().map(|dir| dir.join("session.toml"))
}

/// The tabs a start window opens on `home`, the keeper that saves them
/// (none when the saved file must be kept as it is), and what to say about
/// the saved file.
pub fn restore(
    home: &Path,
    file: Option<PathBuf>,
) -> (Vec<TabStart>, usize, Option<Keeper>, Option<&'static str>) {
    let starts = crate::prefs::with(|store| session::start_folders(store.settings(), home));
    let saved = file
        .as_deref()
        .map_or(Ok(None), rustphin_platform::config::read);
    let restored = session::restore(saved, &starts);
    let notice = restored.issue.as_ref().map(session::SessionError::notice);
    let keeper = file.filter(|_| restored.can_save()).map(|file| Keeper {
        saved: restored.session.clone(),
        saves: SessionSaves::default(),
        file,
    });
    let tabs = restored.session.tabs.iter().map(TabStart::from).collect();
    (tabs, restored.session.active, keeper, notice)
}

/// The remote address of a folder under a kio-fuse mount.
fn remote_of(path: &Path) -> Option<RemoteAddress> {
    crate::remote::address_of(path).and_then(|text| RemoteAddress::parse(&text))
}

impl Keeper {
    /// Saves the tabs of `workspace` when they changed, on another thread.
    pub fn keep(&mut self, workspace: &rustphin_view::workspace::Workspace) {
        let session = workspace.session(remote_of);
        if session == self.saved || session.tabs.is_empty() {
            return;
        }
        let path = self.file.clone();
        let save = match self.saves.prepare(session.clone()) {
            Ok(save) => save,
            Err(error) => return eprintln!("rustphin: could not queue the session save: {error}"),
        };
        self.saved = session;
        let spawned = std::thread::Builder::new()
            .name("rustphin-session".into())
            .spawn(move || {
                if let Err(error) = save.write(&path) {
                    eprintln!(
                        "rustphin: could not save the session in {}: {error}",
                        path.display()
                    );
                }
            });
        if let Err(error) = spawned {
            eprintln!("rustphin: the session was not saved: {error}");
        }
    }
}
