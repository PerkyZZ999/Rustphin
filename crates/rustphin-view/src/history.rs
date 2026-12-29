//! The palette's recent folders, saved in the state directory, read and
//! written on a thread of their own (W-080c, W-114e), free of any toolkit.

use std::sync::Arc;

use rustphin_core::RecentLocations;
use rustphin_platform::config;
use serde::{Deserialize, Serialize};

use crate::location::Location;

/// Recently visited locations, newest first.
pub type Recent = RecentLocations<Location>;

const VERSION: u32 = 1;

#[derive(Default, Serialize, Deserialize)]
struct SavedHistory {
    version: u32,
    locations: Vec<String>,
}

/// Why saved history was not used.
#[derive(Debug, PartialEq, Eq)]
pub enum ReadError {
    /// It could not be read as history.
    Damaged,
    /// A newer Rustphin wrote it.
    NewerVersion,
}

// Version 1 readers before W-080c skip remote addresses as unknown entries.
/// Reads saved history; only `file://` and remote addresses are kept.
pub fn decode(text: &str) -> Result<Recent, ReadError> {
    let decoded = crate::saved_file::decode::<SavedHistory>(Ok(Some(text.to_owned())), VERSION);
    // A newer history is not read at all: its entries may mean otherwise.
    let saved = match (decoded.value, decoded.issue) {
        (_, Some(crate::saved_file::FileIssue::NewerVersion(_))) => {
            return Err(ReadError::NewerVersion);
        }
        (Some(saved), None) => saved,
        _ => return Err(ReadError::Damaged),
    };
    Ok(RecentLocations::from_paths(
        saved
            .locations
            .iter()
            // Only URIs: this file never held bare paths.
            .filter(|value| !value.starts_with('/'))
            .filter_map(|value| Location::from_saved(value)),
    ))
}

/// The history as saved.
pub fn encode(history: &Recent) -> Result<String, toml::ser::Error> {
    toml::to_string(&SavedHistory {
        version: VERSION,
        locations: history.paths().iter().map(Location::to_saved).collect(),
    })
}

/// The saved recent folders, newest first, at most `limit`, read directly
/// from disk (call off the UI thread). Damaged or missing history gives none.
pub fn saved_locations(limit: usize) -> Vec<Location> {
    config::state_dir()
        .map(|dir| dir.join("recent-locations.toml"))
        .and_then(|path| config::read(&path).ok().flatten())
        .and_then(|text| decode(&text).ok())
        .map(|recent| recent.paths().iter().take(limit).cloned().collect())
        .unwrap_or_default()
}

/// Recent folders checked for interrupted batch renames at start, besides
/// the saved tabs (D-020).
pub const RECENT_FOLDERS_CHECKED: usize = 200;

/// The local folders a batch rename may have been interrupted in: the
/// saved tabs first, then the recent folders, each once.
pub fn recovery_candidates(
    session: &crate::session::Session,
    recent: Vec<Location>,
) -> Vec<std::path::PathBuf> {
    let mut folders: Vec<std::path::PathBuf> = Vec::new();
    let tabs = session
        .tabs
        .iter()
        .flat_map(|tab| tab.panes.iter().cloned());
    for location in tabs.chain(recent) {
        if let Location::Folder(path) = location
            && !folders.contains(&path)
        {
            folders.push(path);
        }
    }
    folders
}

/// What an earlier Rustphin left behind when it was ended.
#[derive(Debug, Default)]
pub struct Interrupted {
    /// The folders where a batch rename left its journal (D-020).
    pub renames: Vec<std::path::PathBuf>,
    /// The unfinished copies (F-04).
    pub copies: Vec<std::path::PathBuf>,
}

/// What an earlier Rustphin left in the saved tabs' and the recent folders,
/// read from disk (call off the UI thread). Nothing while another Rustphin
/// named `program` runs, which looks itself.
///
/// shortcut: a copy merged into a folder that was never opened is not
/// found; keep a list of running operations if users meet that.
pub fn interrupted(program: &str) -> Interrupted {
    if rustphin_platform::process::others_running(program) {
        tracing::info!("another Rustphin is running; rename recovery left to it");
        return Interrupted::default();
    }
    let session = config::state_dir()
        .map(|dir| dir.join("session.toml"))
        .and_then(|path| config::read(&path).ok().flatten())
        .and_then(|text| crate::session::Session::parse(&text).ok())
        .unwrap_or_default();
    let folders = recovery_candidates(&session, saved_locations(RECENT_FOLDERS_CHECKED));
    let fs = rustphin_core::RealFs;
    Interrupted {
        copies: folders
            .iter()
            .flat_map(|folder| rustphin_core::ops::unfinished_copies(&fs, folder))
            .collect(),
        renames: folders
            .into_iter()
            .filter(|folder| rustphin_core::ops::has_rename_journal(&fs, folder))
            .collect(),
    }
}

/// The operation that moves the unfinished `copies` to the trash, with what
/// its progress line and its lasting notice say.
pub fn clearing(
    copies: Vec<std::path::PathBuf>,
) -> (rustphin_core::ops::Request, crate::operation_board::Words) {
    let count = copies.len();
    let what = format!(
        "{} unfinished {}",
        crate::format::count(count),
        crate::format::plural(count, "copy", "copies")
    );
    tracing::warn!(count, "moving unfinished copies to the trash");
    (
        rustphin_core::ops::Request::Trash { paths: copies },
        crate::operation_board::Words {
            label: format!("Moving {what} to the trash"),
            done: format!(
                "moved {what} to the trash. Rustphin was ended while it copied; the originals are where they were"
            ),
            lasting: true,
        },
    )
}

/// The operation that puts back the original names in `directory`, with
/// what its progress line and its lasting notice say.
pub fn recovery(
    directory: std::path::PathBuf,
) -> (rustphin_core::ops::Request, crate::operation_board::Words) {
    let name = crate::operations::folder_name(&directory);
    tracing::warn!(folder = %directory.display(), "recovering an interrupted batch rename");
    (
        rustphin_core::ops::Request::RecoverRenameBatch { directory },
        crate::operation_board::Words {
            label: format!("Restoring original names in {name} after an interrupted rename"),
            done: format!("restored the original names in {name} after an interrupted rename"),
            lasting: true,
        },
    )
}

/// What the history worker is asked to do.
#[derive(Debug)]
pub enum HistoryCommand {
    /// A folder was visited.
    Visit(Location),
    /// Forget every folder.
    Clear,
}

/// Starts the worker that reads, changes and saves the history; it calls
/// `on_update` with every new state and a status for the palette, and
/// stops when the returned sender is dropped.
pub fn spawn(
    on_update: impl Fn(Arc<Recent>, Option<String>) + Send + 'static,
) -> flume::Sender<HistoryCommand> {
    let path = config::state_dir().map(|dir| dir.join("recent-locations.toml"));
    let (commands, receiver) = flume::unbounded();
    std::thread::spawn(move || {
        let mut history = Recent::default();
        let mut status = None;
        let mut writable = path.is_some();
        if let Some(path) = &path {
            match config::read(path) {
                Ok(Some(text)) => match decode(&text) {
                    Ok(saved) => history = saved,
                    Err(error) => {
                        writable = false;
                        status = Some(match error {
                            ReadError::Damaged => "Saved recent folders are damaged. Move the state file aside and restart to save history again.",
                            ReadError::NewerVersion => "Recent folders were saved by a newer Rustphin. Use that version to change the saved history.",
                        }.to_owned());
                    }
                },
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!(%error, "could not read recent folders");
                    writable = false;
                    status = Some("Recent folders could not be read. Check state-directory permissions and restart.".to_owned());
                }
            }
        } else {
            status = Some(
                "No state directory is available. Recent folders will last only for this run."
                    .to_owned(),
            );
        }
        on_update(Arc::new(history.clone()), status.clone());
        while let Ok(command) = receiver.recv() {
            let cleared = matches!(command, HistoryCommand::Clear);
            let changed = match command {
                HistoryCommand::Visit(path) => history.visit(path),
                HistoryCommand::Clear => {
                    history.clear();
                    true
                }
            };
            if !changed {
                continue;
            }
            if writable && let Some(path) = &path {
                let saved = encode(&history)
                    .map_err(|error| error.to_string())
                    .and_then(|text| {
                        config::write_atomic(path, text.as_bytes())
                            .map_err(|error| error.to_string())
                    });
                status = match saved {
                    Ok(()) if cleared => Some("Recent folders cleared.".to_owned()),
                    Ok(()) => None,
                    Err(error) => {
                        tracing::warn!(%error, "could not save recent folders");
                        Some("Recent folders could not be saved. Check state-directory permissions and try again.".to_owned())
                    }
                };
            }
            on_update(Arc::new(history.clone()), status.clone());
        }
    });
    commands
}

#[cfg(test)]
// A failed test setup should fail the test immediately.
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use rustphin_platform::remote::RemoteAddress;
    use std::{ffi::OsString, os::unix::ffi::OsStringExt as _, path::PathBuf};

    fn folder(path: &str) -> Location {
        Location::Folder(PathBuf::from(path))
    }

    #[test]
    fn unfinished_copies_go_to_the_trash_and_the_notice_says_why() {
        let copies = vec![std::path::PathBuf::from("/a/.rustphin-part-x")];
        let (request, words) = clearing(copies.clone());
        assert_eq!(
            request,
            rustphin_core::ops::Request::Trash { paths: copies }
        );
        assert!(
            words
                .done
                .starts_with("moved 1 unfinished copy to the trash")
        );
        assert!(words.done.contains("originals") && words.lasting);
    }

    #[test]
    fn a_recovery_names_its_folder_and_its_notice_lasts() {
        let (request, words) = recovery(std::path::PathBuf::from("/home/u/Photos"));
        assert_eq!(
            request,
            rustphin_core::ops::Request::RecoverRenameBatch {
                directory: std::path::PathBuf::from("/home/u/Photos")
            }
        );
        assert!(words.label.contains("Photos") && words.done.contains("Photos"));
        assert!(words.lasting);
    }

    #[test]
    fn saved_history_round_trips_raw_names_remote_folders_and_visit_order() {
        let bad = PathBuf::from(OsString::from_vec(b"/data/\xff\n%".to_vec()));
        let remote = Location::Remote(RemoteAddress::parse("sftp://me@host/srv/sub dir").unwrap());
        let history = Recent::from_paths([bad.into(), remote, folder("/data/Été")]);
        assert_eq!(decode(&encode(&history).unwrap()), Ok(history));
    }

    #[test]
    fn saved_history_rejects_other_hosts_relative_nul_bare_and_duplicate_locations() {
        let text = "version = 1\nlocations = ['sftp://host/x', 'file://remote/a', 'relative', '/bare', 'file:///a', 'file:///a', 'file:///b%00c']";
        assert_eq!(
            decode(text).unwrap().paths(),
            [
                Location::Remote(RemoteAddress::parse("sftp://host/x").unwrap()),
                folder("/a")
            ]
        );
    }

    #[test]
    fn saved_tabs_come_first_and_each_local_folder_once() {
        let session = crate::session::Session::new(
            vec![crate::session::SessionTab {
                panes: vec![
                    folder("/work"),
                    Location::Remote(RemoteAddress::parse("sftp://host/x").unwrap()),
                ],
                active_pane: 0,
            }],
            0,
        );
        let recent = vec![folder("/photos"), folder("/work"), folder("/music")];
        assert_eq!(
            recovery_candidates(&session, recent),
            [
                PathBuf::from("/work"),
                PathBuf::from("/photos"),
                PathBuf::from("/music")
            ]
        );
    }

    #[test]
    fn a_future_format_is_refused_so_it_cannot_be_overwritten() {
        assert_eq!(
            decode("version = 2\nlocations = []"),
            Err(ReadError::NewerVersion)
        );
    }

    #[test]
    fn damaged_history_is_reported_instead_of_silently_discarded() {
        assert_eq!(decode("locations = 7"), Err(ReadError::Damaged));
    }

    #[test]
    fn clearing_removes_every_path_from_the_saved_file() {
        let mut history = Recent::from_paths([folder("/private/folder")]);
        history.clear();
        let saved = encode(&history).unwrap();
        assert!(!saved.contains("private"));
        assert!(decode(&saved).unwrap().paths().is_empty());
    }
}
