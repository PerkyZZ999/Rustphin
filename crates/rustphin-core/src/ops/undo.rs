//! Undoing what an operation did, from its record of changes.

use std::{
    io,
    path::{Path, PathBuf},
};

use super::{Change, Controller, Engine, Node, Placed, Progress, Request, Trash, shown};
use crate::{EntryKind, Fs};

/// Why an operation cannot be undone, or why undoing it stopped.
#[derive(Debug, thiserror::Error)]
pub enum UndoError {
    /// The operation replaced a file; its previous content no longer exists.
    #[error("it replaced \u{201c}{}\u{201d}, and the replaced file's content is gone", shown(.0))]
    Replaced(PathBuf),
    /// The operation deleted something for good.
    #[error("\u{201c}{}\u{201d} was deleted for good", shown(.0))]
    Deleted(PathBuf),
    /// A move left part of the source behind.
    #[error("\u{201c}{}\u{201d} was only partly moved; move the rest by hand", shown(.0))]
    PartlyMoved(PathBuf),
    /// An entry the operation made or moved was modified afterwards.
    #[error("\u{201c}{}\u{201d} has changed since", shown(.0))]
    Changed(PathBuf),
    /// An entry the operation made or moved is gone.
    #[error("\u{201c}{}\u{201d} is no longer there", shown(.0))]
    Missing(PathBuf),
    /// Something now occupies the place an entry has to go back to.
    #[error("something else is now at \u{201c}{}\u{201d}", shown(.0))]
    Occupied(PathBuf),
    /// The filesystem or the trash refused.
    #[error("\u{201c}{}\u{201d}: {source}", shown(path))]
    Io {
        /// What was being accessed.
        path: PathBuf,
        /// The underlying error.
        source: io::Error,
    },
}

/// An undo that did not go through.
#[derive(Debug)]
pub struct UndoFailure {
    /// What stood in the way.
    pub error: UndoError,
    /// The changes still in effect, in their original order. Equal to the
    /// whole record when nothing was undone.
    pub remaining: Vec<Change>,
}

/// The entries an undo of `changes` leaves as they are: what was replaced
/// or deleted for good, a move that stopped half-way, and what was moved
/// onto a replaced entry's name (moving it back would leave nothing there).
pub fn kept(changes: &[Change]) -> Vec<PathBuf> {
    changes
        .iter()
        .filter_map(|change| match change {
            Change::Replaced { path } | Change::Deleted { path } => Some(path.clone()),
            Change::PartlyMoved { from, .. } => Some(from.clone()),
            _ => None,
        })
        .collect()
}

/// Whether an undo of `changes` would revert anything.
pub fn undoable(changes: &[Change]) -> bool {
    let kept: std::collections::HashSet<PathBuf> = kept(changes).into_iter().collect();
    changes.iter().any(|change| !is_kept(change, &kept))
}

/// Whether undo leaves `change` in effect, `kept` being [`kept`]'s paths.
fn is_kept(change: &Change, kept: &std::collections::HashSet<PathBuf>) -> bool {
    match change {
        Change::Moved { to, .. } => kept.contains(to),
        _ => !change.is_reversible(),
    }
}

/// Reverts `changes`, newest first, except what cannot be reverted
/// ([`kept`]), which stays as it is.
///
/// Every change is checked before the first one is reverted: if an affected
/// entry was modified, removed or its old place taken, nothing is touched and
/// the error says which. Copies are undone by trashing them, never by deleting.
/// When nothing at all can be reverted, the error says why.
pub fn undo(
    fs: &dyn Fs,
    trash: &dyn Trash,
    changes: &[Change],
    controller: &mut dyn Controller,
) -> Result<(), UndoFailure> {
    let unchanged = |error| UndoFailure {
        error,
        remaining: changes.to_vec(),
    };
    let kept: std::collections::HashSet<PathBuf> = kept(changes).into_iter().collect();
    let reverted = |change: &&Change| !is_kept(change, &kept);
    // Nothing to revert: the first irreversible change says why.
    if let Some(error) = changes
        .iter()
        .all(|change| !reverted(&change))
        .then(|| changes.iter().find_map(irreversible))
        .flatten()
    {
        return Err(unchanged(error));
    }
    changes
        .iter()
        .filter(reverted)
        .try_for_each(|change| check(fs, change))
        .map_err(unchanged)?;

    let mut engine = Engine {
        fs,
        trash,
        // Undo never reads an archive.
        foreign: &crate::archive::NoForeignReader,
        controller,
        changes: Vec::new(),
        skipped: Vec::new(),
        progress: Progress::default(),
        for_all: None,
        left_out: Default::default(),
        namesakes: Default::default(),
        bare: std::sync::Arc::default(),
    };
    for (index, change) in changes.iter().enumerate().rev() {
        if !reverted(&change) {
            continue;
        }
        if let Err(error) = revert(&mut engine, change) {
            return Err(UndoFailure {
                error,
                remaining: changes[..=index].to_vec(),
            });
        }
    }
    Ok(())
}

fn io_error(path: &Path) -> impl FnOnce(io::Error) -> UndoError + '_ {
    move |source| UndoError::Io {
        path: path.to_owned(),
        source,
    }
}

/// Whether `now` can be taken for the entry `then` recorded, unmodified.
///
/// A file must have the same size, modification time and permissions. Its
/// inode is not compared: an entry that an earlier undo brought back from
/// another filesystem is a new inode with the same content and times.
///
/// A folder only has to still be a folder. Its modification time moves
/// whenever something is created or removed directly inside it, which later
/// operations and their undo do legitimately. That is safe because reverting
/// a folder never deletes: a created folder is removed only if empty, a moved
/// one goes back with all it holds, a copied one goes to the trash.
fn same_entry(then: &crate::FileInfo, now: &crate::FileInfo) -> bool {
    match then.kind {
        EntryKind::Directory => now.kind == EntryKind::Directory,
        // A link's own times are those of its creation, not of its target.
        EntryKind::Symlink => (now.kind, now.size) == (EntryKind::Symlink, then.size),
        _ => {
            (then.kind, then.size, then.modified_ns, then.mode)
                == (now.kind, now.size, now.modified_ns, now.mode)
        }
    }
}

/// Fails unless `path` is as `expected` recorded it (see [`same_entry`]).
fn expect_unchanged(fs: &dyn Fs, path: &Path, expected: &crate::FileInfo) -> Result<(), UndoError> {
    match fs.info(path) {
        Ok(info) if same_entry(expected, &info) => Ok(()),
        Ok(_) => Err(UndoError::Changed(path.to_owned())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            Err(UndoError::Missing(path.to_owned()))
        }
        Err(error) => Err(io_error(path)(error)),
    }
}

/// Fails unless nothing is at `path`.
fn expect_free(fs: &dyn Fs, path: &Path) -> Result<(), UndoError> {
    match fs.info(path) {
        Ok(_) => Err(UndoError::Occupied(path.to_owned())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(io_error(path)(error)),
    }
}

/// Why `change` can never be reverted, when it cannot.
fn irreversible(change: &Change) -> Option<UndoError> {
    match change {
        Change::Replaced { path } => Some(UndoError::Replaced(path.clone())),
        Change::Deleted { path } => Some(UndoError::Deleted(path.clone())),
        Change::PartlyMoved { from, .. } => Some(UndoError::PartlyMoved(from.clone())),
        _ => None,
    }
}

fn check(fs: &dyn Fs, change: &Change) -> Result<(), UndoError> {
    match change {
        Change::Created { path, info } | Change::Copied { to: path, info } => {
            expect_unchanged(fs, path, info)
        }
        Change::Moved { from, to, info } => {
            expect_unchanged(fs, to, info)?;
            expect_free(fs, from)
        }
        Change::BatchRenamed { items } => {
            for item in items {
                expect_unchanged(fs, &item.to, &item.info)?;
            }
            let targets: std::collections::HashSet<&Path> =
                items.iter().map(|item| item.to.as_path()).collect();
            for item in items {
                super::batch::source_is_available(fs, &item.from, &targets)?;
            }
            Ok(())
        }
        Change::Trashed { item } => {
            fs.info(&item.content).map_err(|error| {
                if error.kind() == io::ErrorKind::NotFound {
                    UndoError::Missing(item.content.clone())
                } else {
                    io_error(&item.content)(error)
                }
            })?;
            expect_free(fs, &item.original)
        }
        Change::ModeSet { path, info, .. } | Change::GroupSet { path, info, .. } => {
            match fs.info(path) {
                // The change closed the folder it is in, which is undone
                // first; [`revert`] looks at this one again after that.
                Err(error) if error.kind() == io::ErrorKind::PermissionDenied => Ok(()),
                _ => expect_unchanged(fs, path, info),
            }
        }
        // Another tag may have been set since.
        Change::AttributeSet {
            path, name, value, ..
        } => match fs.attribute(path, name) {
            Ok(now) if now == *value => Ok(()),
            Ok(_) => Err(UndoError::Changed(path.clone())),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Err(UndoError::Missing(path.clone()))
            }
            Err(error) => Err(io_error(path)(error)),
        },
        Change::RemovedEmptyDir { path, .. } => expect_free(fs, path),
        Change::Restored { original } => match fs.info(original) {
            Ok(_) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Err(UndoError::Missing(original.clone()))
            }
            Err(error) => Err(io_error(original)(error)),
        },
        Change::Replaced { .. } | Change::Deleted { .. } | Change::PartlyMoved { .. } => {
            Err(irreversible(change).unwrap_or(UndoError::PartlyMoved(PathBuf::new())))
        }
    }
}

fn revert(engine: &mut Engine<'_>, change: &Change) -> Result<(), UndoError> {
    let fs = engine.fs;
    match change {
        Change::Created { path, info } => {
            // Checked again: an earlier step of this undo may have taken time.
            expect_unchanged(fs, path, info)?;
            // Removing a folder fails if anything is in it, so nothing made
            // since can be lost.
            if info.kind == EntryKind::Directory {
                fs.remove_dir(path)
            } else {
                fs.remove_file(path)
            }
            .map_err(io_error(path))
        }
        Change::Copied { to, info } => {
            expect_unchanged(fs, to, info)?;
            engine.trash.trash(to).map(drop).map_err(io_error(to))
        }
        Change::BatchRenamed { items } => super::batch::revert_batch(fs, items, engine.controller),
        Change::Moved { from, to, info } => {
            expect_unchanged(fs, to, info)?;
            let node = Node {
                path: to.clone(),
                info: *info,
                children: Vec::new(),
                unreadable: None,
            };
            match engine.move_entry(&node, from, false) {
                Ok(Ok(Placed::Done)) => Ok(()),
                Ok(Ok(Placed::NameTaken)) => Err(UndoError::Occupied(from.clone())),
                Ok(Ok(Placed::LeftOut)) => Err(UndoError::PartlyMoved(to.clone())),
                Ok(Err(error)) => Err(io_error(to)(error)),
                Err(_) => Err(io_error(to)(io::ErrorKind::Interrupted.into())),
            }
        }
        Change::Trashed { item } => engine.trash.restore(item).map_err(|error| {
            if error.kind() == io::ErrorKind::AlreadyExists {
                UndoError::Occupied(item.original.clone())
            } else {
                io_error(&item.original)(error)
            }
        }),
        Change::ModeSet {
            path,
            previous,
            info,
        } => {
            expect_unchanged(fs, path, info)?;
            fs.set_mode(path, *previous).map_err(io_error(path))
        }
        Change::GroupSet {
            path,
            previous,
            info,
        } => {
            expect_unchanged(fs, path, info)?;
            fs.set_group(path, *previous).map_err(io_error(path))
        }
        Change::AttributeSet {
            path,
            name,
            previous,
            ..
        } => {
            check(fs, change)?;
            fs.set_attribute(path, name, previous.as_deref())
                .map_err(io_error(path))
        }
        Change::RemovedEmptyDir { path, mode } => {
            fs.create_dir(path, *mode).map_err(io_error(path))
        }
        // Back into the trash, under a new record.
        Change::Restored { original } => engine
            .trash
            .trash(original)
            .map(drop)
            .map_err(io_error(original)),
        Change::Replaced { .. } | Change::Deleted { .. } | Change::PartlyMoved { .. } => {
            Err(irreversible(change).unwrap_or(UndoError::PartlyMoved(PathBuf::new())))
        }
    }
}

/// One finished operation that can be offered for undo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    /// What was asked for, to describe the undo to the user.
    pub request: Request,
    /// What it changed.
    pub changes: Vec<Change>,
}

/// The operations of this session that can still be undone, oldest first.
#[derive(Debug, Default)]
pub struct History {
    records: Vec<Record>,
}

impl History {
    /// Operations remembered; older ones are forgotten.
    pub const LIMIT: usize = 100;

    /// Remembers an operation. One with nothing an undo could revert is
    /// not remembered: it would only stand in the way of undoing what came
    /// before.
    pub fn push(&mut self, request: Request, changes: Vec<Change>) {
        if !undoable(&changes) {
            return;
        }
        if self.records.len() == Self::LIMIT {
            self.records.remove(0);
        }
        self.records.push(Record { request, changes });
    }

    /// How many operations can be undone.
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// Whether there is nothing to undo.
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// The operation the next undo would revert.
    pub fn last(&self) -> Option<&Record> {
        self.records.last()
    }

    /// Reverts the most recent operation. Returns `None` when there is none.
    ///
    /// On success the operation is forgotten and returned. When the undo is
    /// refused the operation stays; when it stops half-way, what is still in
    /// effect stays, so a later undo can finish the job.
    pub fn undo_last(
        &mut self,
        fs: &dyn Fs,
        trash: &dyn Trash,
        controller: &mut dyn Controller,
    ) -> Option<Result<Record, UndoError>> {
        let record = self.records.pop()?;
        Some(match undo(fs, trash, &record.changes, controller) {
            Ok(()) => Ok(record),
            Err(failure) => {
                if !failure.remaining.is_empty() {
                    self.records.push(Record {
                        request: record.request,
                        changes: failure.remaining,
                    });
                }
                Err(failure.error)
            }
        })
    }
}
