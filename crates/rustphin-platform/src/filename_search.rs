//! A cancellable filename search on one local filesystem.

use std::{
    ffi::{OsStr, OsString},
    os::{fd::AsFd, unix::ffi::OsStrExt},
    path::{Path, PathBuf},
};

use rustix::{
    fs::{AtFlags, Dir, FileType, Mode, OFlags, StatxFlags},
    io::Errno,
};
use rustphin_core::NameFilter;

use crate::tree_size::{local_filesystem, open_below};

/// One result, with the exact parent and name needed to reveal it.
pub struct Hit {
    /// Absolute parent folder.
    pub parent: PathBuf,
    /// Unmodified filename bytes.
    pub name: OsString,
}

/// Why the search ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// All eligible directories were read.
    Complete,
    /// An additional match exceeded the requested result limit.
    Limited,
    /// Some descendants could not be read within the walk's bounds.
    Partial,
    /// The root uses a filesystem Rustphin does not search.
    Unsupported,
    /// The root could not be opened or read.
    Unavailable,
    /// The caller stopped this search.
    Cancelled,
}

/// Caps open directories without allocating a queue for wide trees.
const MAX_DEPTH: usize = 128;

/// Visits up to `limit` matching filenames and folders, calling `found` as
/// each is read. Hidden entries and their subtrees are omitted. Symlinks can
/// match by name, but only real directories on the root mount are entered.
/// Call off the UI thread. Cancellation is checked between directory entries.
pub fn walk(
    root: &Path,
    query: &NameFilter,
    limit: usize,
    cancelled: impl Fn() -> bool,
    mut found: impl FnMut(Hit),
) -> End {
    if cancelled() {
        return End::Cancelled;
    }
    let Ok(root_fd) = rustix::fs::open(
        root,
        OFlags::PATH | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    ) else {
        return End::Unavailable;
    };
    match local_filesystem(root_fd.as_fd()) {
        Ok(true) => {}
        Ok(false) => return End::Unsupported,
        Err(_) => return End::Unavailable,
    }
    let Ok(first) = open_below(root_fd.as_fd(), b"").and_then(Dir::new) else {
        return End::Unavailable;
    };
    let mut dirs = vec![first];
    let mut parent = root.to_owned();
    let mut reported = 0;
    let mut end = End::Complete;

    while !dirs.is_empty() {
        if cancelled() {
            return End::Cancelled;
        }
        let depth = dirs.len();
        let Some(dir) = dirs.last_mut() else { break };
        let entry = match dir.next() {
            Some(Ok(entry)) => entry,
            Some(Err(_)) if depth == 1 => return End::Unavailable,
            next => {
                if next.is_some() {
                    end = End::Partial;
                }
                dirs.pop();
                parent.pop();
                continue;
            }
        };
        let name = entry.file_name();
        let bytes = name.to_bytes();
        if bytes.starts_with(b".") {
            continue;
        }
        let Ok(fd) = dir.fd() else {
            return End::Partial;
        };
        let kind = if entry.file_type() == FileType::Unknown {
            let stat = rustix::fs::statx(
                fd,
                name,
                AtFlags::SYMLINK_NOFOLLOW | AtFlags::NO_AUTOMOUNT | AtFlags::STATX_DONT_SYNC,
                StatxFlags::TYPE,
            );
            match stat {
                Ok(stat) => FileType::from_raw_mode(stat.stx_mode.into()),
                Err(Errno::NOENT) => continue,
                Err(_) => {
                    end = End::Partial;
                    continue;
                }
            }
        } else {
            entry.file_type()
        };
        let child = if kind.is_dir() && depth < MAX_DEPTH {
            match open_below(fd, bytes).and_then(Dir::new) {
                Ok(child) => Some(child),
                // A mount point on another filesystem is not descended into,
                // but its own name can still match the query.
                Err(Errno::XDEV) => None,
                Err(Errno::LOOP | Errno::NOENT | Errno::NOTDIR) => continue,
                Err(_) => {
                    end = End::Partial;
                    None
                }
            }
        } else {
            if kind.is_dir() {
                end = End::Partial;
            }
            None
        };
        if query.matches(bytes) {
            if reported == limit {
                return End::Limited;
            }
            reported += 1;
            found(Hit {
                parent: parent.clone(),
                name: OsStr::from_bytes(bytes).to_owned(),
            });
        }
        if let Some(child) = child {
            parent.push(OsStr::from_bytes(bytes));
            dirs.push(child);
        }
    }
    end
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::{cell::Cell, fs, os::unix::fs::symlink};

    use super::*;

    #[test]
    fn filename_search_reaches_real_folders_but_skips_hidden_trees_and_directory_links() {
        let root = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let visible = root.path().join("visible");
        let hidden = root.path().join(".hidden");
        fs::create_dir(&visible).unwrap();
        fs::create_dir(&hidden).unwrap();
        fs::write(visible.join("Needle.txt"), []).unwrap();
        fs::write(hidden.join("hidden-needle.txt"), []).unwrap();
        fs::write(elsewhere.path().join("external-needle.txt"), []).unwrap();
        symlink(elsewhere.path(), root.path().join("link")).unwrap();
        let query = NameFilter::new("needle").unwrap();
        let mut matches = Vec::new();

        let end = walk(
            root.path(),
            &query,
            20,
            || false,
            |hit| matches.push(hit.parent.join(hit.name)),
        );

        assert_eq!(end, End::Complete);
        assert_eq!(matches, [visible.join("Needle.txt")]);
    }

    #[test]
    fn filename_search_stops_delivering_when_cancelled() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("match-a"), []).unwrap();
        fs::write(root.path().join("match-b"), []).unwrap();
        let query = NameFilter::new("match").unwrap();
        let cancelled = Cell::new(false);
        let mut hits = Vec::new();

        let end = walk(
            root.path(),
            &query,
            20,
            || cancelled.get(),
            |hit| {
                hits.push(hit.name);
                cancelled.set(true);
            },
        );

        assert_eq!(end, End::Cancelled);
        assert_eq!(hits.len(), 1);
    }

    #[test]
    fn filename_search_reports_when_more_results_exist_than_the_limit() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("match-a"), []).unwrap();
        fs::write(root.path().join("match-b"), []).unwrap();
        let query = NameFilter::new("match").unwrap();
        let mut hits = Vec::new();

        let end = walk(root.path(), &query, 1, || false, |hit| hits.push(hit.name));

        assert_eq!(end, End::Limited);
        assert_eq!(hits.len(), 1);
    }
}
