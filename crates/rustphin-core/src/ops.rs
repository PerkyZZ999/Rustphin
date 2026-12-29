//! The operation engine: the one place where the core changes the filesystem.
//!
//! Rules it keeps (decision D-011):
//!
//! - A copy is written under a temporary name in the destination directory and
//!   renamed into place when complete, so a cancelled, failed or killed copy
//!   never leaves a partial entry under the final name.
//! - A move between filesystems removes a source file only after its copy is in
//!   place and the source is unchanged since it was read.
//! - Nothing is replaced unless the [`Controller`] chose
//!   [`ConflictChoice::Overwrite`] for that entry in this operation.
//! - A request is checked in full before the first change is made.
//!
//! [`run`] is synchronous and blocks until the operation is over; callers run
//! it on a worker thread.

use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    io,
    ops::ControlFlow,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};

use crate::{EntryKind, FileInfo, Fs, archive::ForeignReader};

/// What a file created from a template starts with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Template {
    /// These bytes: a built-in template, or a picture that was pasted.
    Contents(std::sync::Arc<[u8]>),
    /// A copy of this file: one of the user's or the system's templates.
    File(PathBuf),
}

/// What to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Create the empty folder `name` in `parent`.
    CreateDir {
        /// Existing directory to create in.
        parent: PathBuf,
        /// Name of the new folder.
        name: OsString,
    },
    /// Create the empty file `name` in `parent`.
    CreateFile {
        /// Existing directory to create in.
        parent: PathBuf,
        /// Name of the new file.
        name: OsString,
    },
    /// Create the file `name` in `parent` from `template`, as Dolphin's
    /// "Create New" menu does. Written under a temporary name, then given
    /// its name; nothing is ever replaced.
    CreateFromTemplate {
        /// Existing directory to create in.
        parent: PathBuf,
        /// Name of the new file.
        name: OsString,
        /// What the file starts with.
        template: Template,
    },
    /// Give `path` the name `new_name` within the same directory.
    Rename {
        /// Entry to rename.
        path: PathBuf,
        /// Its new name.
        new_name: OsString,
    },
    /// Rename every pair inside one directory, or change nothing.
    ///
    /// Refused before the first change when a new name is unusable, two files
    /// would receive the same name, or a file that is not part of the plan
    /// already has a new name. A swap or a chain is applied through temporary
    /// names and remembered as one change, so undo puts every file back.
    RenameBatch {
        /// The directory that holds every file.
        directory: PathBuf,
        /// Current name, then the name it should have.
        pairs: Vec<(OsString, OsString)>,
    },
    /// Explicitly restore original names from an interrupted batch in one directory.
    RecoverRenameBatch {
        /// Directory holding the batch recovery record.
        directory: PathBuf,
    },
    /// Copy each of `sources`, with everything inside it, into the directory `into`.
    Copy {
        /// Entries to copy. Symbolic links are copied as links.
        sources: Vec<PathBuf>,
        /// Existing directory to copy into.
        into: PathBuf,
    },
    /// Copy each of `sources` beside itself as "name copy.ext", or the
    /// first free "name copy (n).ext" (D-021, Dolphin's Duplicate).
    Duplicate {
        /// Entries to duplicate, each in its own folder.
        sources: Vec<PathBuf>,
    },
    /// Make a symbolic link to each of `sources` in the directory `into`,
    /// under its own name, or the first free "Link to name" where that is
    /// taken ([`free_link_name`]). Nothing is ever replaced.
    Link {
        /// What the links lead to, as absolute paths. It need not exist.
        sources: Vec<PathBuf>,
        /// Existing directory to make the links in.
        into: PathBuf,
    },
    /// Move each of `sources` into the directory `into`.
    Move {
        /// Entries to move.
        sources: Vec<PathBuf>,
        /// Existing directory to move into.
        into: PathBuf,
    },
    /// Put each of `paths` in the trash, from where it can be restored.
    Trash {
        /// Entries to trash.
        paths: Vec<PathBuf>,
    },
    /// Bring each of `items` back from the trash to where it was.
    Restore {
        /// Entries in the trash.
        items: Vec<TrashedItem>,
    },
    /// Remove each of `paths` for good, with everything inside it. The caller
    /// must have had the user confirm exactly this; nothing can bring the
    /// entries back.
    Delete {
        /// Entries to delete. A symbolic link is removed, not what it points to.
        paths: Vec<PathBuf>,
    },
    /// Unpack `archive` into the directory `into` (W-111, D-032), laid out
    /// as `layout` says; with `trash_archive`, put the archive in the trash
    /// once everything was extracted.
    Extract {
        /// The archive.
        archive: PathBuf,
        /// Existing directory to extract into.
        into: PathBuf,
        /// Where the contents go.
        layout: Layout,
        /// Trash the archive afterwards.
        trash_archive: bool,
    },
    /// Unpack only the named members, keeping their paths inside a new folder.
    ExtractMembers {
        /// The archive shown in the browser.
        archive: PathBuf,
        /// Existing directory for the result.
        into: PathBuf,
        /// The entries the user chose. Selecting a folder includes its subtree.
        members: Vec<ArchiveMember>,
        /// Archive metadata from the open-file descriptor used for listing.
        expected: FileInfo,
    },
    /// Pack each of `sources`, with everything inside it, into the new
    /// archive `archive` (W-111). Nothing is ever replaced.
    Compress {
        /// Entries to pack, each under its own name.
        sources: Vec<PathBuf>,
        /// The archive to make; must not exist.
        archive: PathBuf,
        /// Its format.
        format: crate::archive::Format,
        /// How hard to compress.
        level: crate::archive::Level,
    },
    /// Give `path` these permission bits. Other attributes stay as they are.
    SetMode {
        /// The entry to change.
        path: PathBuf,
        /// Permission bits, including any special bits that should remain.
        mode: u32,
        /// Also everything in the folder `path` gets them (W-289), as
        /// [`crate::mode_inside`] says. Links are left alone.
        inside: bool,
    },
    /// Give each of several entries its own permission bits. Links and
    /// entries that fail are left out.
    SetModes {
        /// Each entry, and its new bits as in [`Self::SetMode`].
        modes: Vec<(PathBuf, u32)>,
    },
    /// Give each of `paths` these extended attributes, such as Dolphin's
    /// tags. Entries that fail are left out.
    SetAttributes {
        /// The entries to change.
        paths: Vec<PathBuf>,
        /// Each attribute's name, and its value or `None` to remove it.
        values: Vec<(&'static str, Option<Vec<u8>>)>,
    },
    /// Give `path` to another group (W-170); the owner stays.
    SetGroup {
        /// The entry to change.
        path: PathBuf,
        /// The group's id.
        group: u32,
        /// Also everything in the folder `path` gets it. Links are left alone.
        inside: bool,
    },
}

/// An entry that is in the trash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrashedItem {
    /// Where the entry was before it was trashed.
    pub original: PathBuf,
    /// Where its content is now.
    pub content: PathBuf,
    /// The trash's record of it.
    pub record: PathBuf,
}

/// The desktop's trash. Implemented by the platform layer.
pub trait Trash: Send + Sync {
    /// Moves `path` into the trash. Must not copy across filesystems or
    /// delete anything: when the entry cannot be moved to a trash on its own
    /// filesystem, it fails and the entry stays.
    fn trash(&self, path: &Path) -> io::Result<TrashedItem>;

    /// As [`Self::trash`] for each of `paths`, in order. A trash that syncs
    /// its records can sync them together here.
    fn trash_many(&self, paths: &[&Path]) -> Vec<io::Result<TrashedItem>> {
        paths.iter().map(|path| self.trash(path)).collect()
    }

    /// Moves `item` back to where it was. Fails with
    /// [`io::ErrorKind::AlreadyExists`] when something else is there now.
    fn restore(&self, item: &TrashedItem) -> io::Result<()>;
}

/// A system without a trash: trashing always fails.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoTrash;

impl Trash for NoTrash {
    fn trash(&self, _: &Path) -> io::Result<TrashedItem> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "no trash is available",
        ))
    }

    fn restore(&self, _: &TrashedItem) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "no trash is available",
        ))
    }
}

/// Why a request was refused before anything was changed.
#[derive(Debug, thiserror::Error)]
pub enum OpError {
    /// The name cannot be used for an entry.
    #[error("\u{201c}{}\u{201d} cannot be used as a name: {reason}", crate::display_name(name.as_bytes()))]
    InvalidName {
        /// The refused name.
        name: OsString,
        /// What is wrong with it.
        reason: &'static str,
    },
    /// Something already has the requested name.
    #[error("\u{201c}{}\u{201d} already exists", shown(.0))]
    AlreadyExists(PathBuf),
    /// A folder was to be copied or moved into itself or a folder inside it.
    #[error("\u{201c}{}\u{201d} cannot be put inside itself", shown(.0))]
    IntoItself(PathBuf),
    /// An entry was to be moved into the folder it is already in.
    #[error("\u{201c}{}\u{201d} is already in that folder", shown(.0))]
    AlreadyThere(PathBuf),
    /// Two of the entries to copy or move have the same name.
    #[error("two of the selected entries are named \u{201c}{}\u{201d}", crate::display_name(.0.as_bytes()))]
    DuplicateName(OsString),
    /// The destination is not a directory.
    #[error("\u{201c}{}\u{201d} is not a folder", shown(.0))]
    NotADirectory(PathBuf),
    /// A symbolic link's permissions or group were to change: the change
    /// would reach what it points to, and its undo could not put that back.
    #[error("\u{201c}{}\u{201d} is a link; change what it points to instead", shown(.0))]
    IsALink(PathBuf),
    /// Rustphin cannot open or make this kind of archive itself.
    #[error("\u{201c}{}\u{201d} is not an archive Rustphin can open", shown(.0))]
    NotAnArchive(PathBuf),
    /// None of the entries can be in an archive.
    #[error("\u{201c}{}\u{201d} would be empty: an archive cannot hold devices, pipes and sockets", shown(.0))]
    NothingToCompress(PathBuf),
    /// The selected members came from an earlier version of this archive.
    #[error("\u{201c}{}\u{201d} changed since it was listed. Reopen Browse Archive to choose its members again", shown(.0))]
    ArchiveChanged(PathBuf),
    /// The archive is damaged or not what it claims to be.
    #[error("\u{201c}{}\u{201d} is damaged: {reason}", shown(path))]
    Damaged {
        /// The archive.
        path: PathBuf,
        /// What the reader found.
        reason: String,
    },
    /// The password was wrong every time it was asked for.
    #[error("the password for \u{201c}{}\u{201d} was not right", shown(.0))]
    WrongPassword(PathBuf),
    /// The destination has less free than is needed.
    #[error("not enough free space in \u{201c}{}\u{201d}: {} needed, {} free", shown(path), amount(*needed), amount(*free))]
    NotEnoughSpace {
        /// The destination.
        path: PathBuf,
        /// Bytes to write.
        needed: u64,
        /// Bytes free.
        free: u64,
    },
    /// The filesystem refused.
    #[error("\u{201c}{}\u{201d}: {source}", shown(path))]
    Io {
        /// What was being accessed.
        path: PathBuf,
        /// The underlying error.
        source: io::Error,
    },
}

/// The name of `path` for a message, or all of a path without a name.
fn shown(path: &Path) -> std::borrow::Cow<'_, str> {
    crate::display_name(path.file_name().unwrap_or(path.as_os_str()).as_bytes())
}

/// `bytes` in the largest binary unit that keeps it at 1 or more.
fn amount(bytes: u64) -> String {
    let mut value = bytes as f64;
    for unit in ["B", "KiB", "MiB", "GiB"] {
        if value < 1024.0 {
            let places = usize::from(unit != "B");
            return format!("{value:.places$} {unit}");
        }
        value /= 1024.0;
    }
    format!("{value:.1} TiB")
}

/// An entry to copy or move would land on an existing one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    /// The entry being copied or moved.
    pub source: PathBuf,
    /// The existing entry with the same name in the destination.
    pub target: PathBuf,
    /// The entry being copied or moved, as last read.
    pub source_info: FileInfo,
    /// The existing entry, as last read.
    pub target_info: FileInfo,
    /// Where [`ConflictChoice::KeepBoth`] would put the entry: the first
    /// free `name (1).ext`, `name (2).ext`… beside the existing one.
    pub keep_both: PathBuf,
    /// Whether [`ConflictChoice::Overwrite`] is possible: file over file
    /// replaces it, folder into folder merges the contents. A file cannot
    /// replace a folder nor a folder a file.
    pub can_overwrite: bool,
}

/// How to settle a [`Conflict`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictChoice {
    /// Leave the existing entry; do not copy or move this one.
    Skip,
    /// Replace the existing file, or merge into the existing folder.
    Overwrite,
    /// Keep the existing entry and give the new one a free name.
    KeepBoth,
    /// Stop the whole operation. What was done so far stays.
    Cancel,
}

/// A [`Controller`]'s answer to a [`Conflict`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Resolution {
    /// What to do with this entry.
    pub choice: ConflictChoice,
    /// Use the same choice for later conflicts in this operation without asking.
    pub apply_to_all: bool,
}

/// One entry could not be processed.
#[derive(Debug)]
pub struct Failure {
    /// The entry that failed.
    pub path: PathBuf,
    /// Why.
    pub error: io::Error,
}

/// A [`Controller`]'s answer to a [`Failure`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recovery {
    /// Leave this entry out and continue.
    Skip,
    /// Try the same entry again.
    Retry,
    /// Stop the whole operation. What was done so far stays.
    Cancel,
}

/// How far an operation is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Progress {
    /// Entries finished, counting files, links and folders.
    pub items_done: u64,
    /// Entries known to be part of the operation.
    pub items_total: u64,
    /// Bytes of file content copied.
    pub bytes_done: u64,
    /// Bytes of file content known to need copying.
    pub bytes_total: u64,
    /// The entry being worked on.
    pub current: PathBuf,
}

/// The side of an operation that decides and observes: the user interface, or
/// a script in tests. Called on the thread that runs the operation.
pub trait Controller {
    /// Called after every finished entry and every copy step.
    fn progress(&mut self, progress: &Progress);
    /// Whether the operation should stop at the next safe point.
    fn cancelled(&self) -> bool;
    /// The gate that the operation's other threads pass between files and
    /// copy steps. The operation's own thread waits in [`Self::cancelled`].
    fn gate(&self) -> Gate {
        Gate::default()
    }
    /// Decides what happens to an entry whose name is taken.
    fn conflict(&mut self, conflict: &Conflict) -> Resolution;
    /// Decides what happens after an entry failed.
    fn failure(&mut self, failure: &Failure) -> Recovery;
    /// Asks for the password of the encrypted `archive`; `wrong` when the
    /// one given before was not right. `None` stops the operation. Without
    /// an answer, encrypted archives are not opened.
    fn password(&mut self, _archive: &Path, _wrong: bool) -> Option<String> {
        None
    }
}

/// One file in a [`Change::BatchRenamed`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchRename {
    /// Where the file was.
    pub from: PathBuf,
    /// Where the file is.
    pub to: PathBuf,
    /// The file at `to` right after the rename.
    pub info: FileInfo,
}

/// One change an operation made, in the order they happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// A new empty folder or file.
    Created {
        /// The new entry.
        path: PathBuf,
        /// The new entry right after creation.
        info: FileInfo,
    },
    /// An entry got a new name or place.
    Moved {
        /// Where it was.
        from: PathBuf,
        /// Where it is now.
        to: PathBuf,
        /// The entry at `to` right after the move.
        info: FileInfo,
    },
    /// Several renames that were applied together, including swaps.
    BatchRenamed {
        /// Each file's old path, its path now, and the entry there.
        items: Vec<BatchRename>,
    },
    /// A new copy.
    Copied {
        /// The copy.
        to: PathBuf,
        /// The copy right after it was put in place.
        info: FileInfo,
    },
    /// An existing file was replaced by explicit choice. Its previous content
    /// is gone, so the operation cannot be undone past this point.
    Replaced {
        /// The replaced file.
        path: PathBuf,
    },
    /// A move between filesystems that left part of the source behind: some
    /// entries are at `to`, the rest still at `from`. It cannot be undone
    /// automatically.
    PartlyMoved {
        /// The source, which still holds what could not be moved.
        from: PathBuf,
        /// The destination, which holds what was moved.
        to: PathBuf,
    },
    /// An entry was put in the trash.
    Trashed {
        /// Where it went.
        item: TrashedItem,
    },
    /// An entry was brought back from the trash.
    Restored {
        /// Where it is again.
        original: PathBuf,
    },
    /// An entry was removed for good by explicit choice. The operation cannot
    /// be undone past this point.
    Deleted {
        /// The removed entry.
        path: PathBuf,
    },
    /// Permission bits were changed.
    ModeSet {
        /// The entry.
        path: PathBuf,
        /// The bits before the change, so it can be undone.
        previous: u32,
        /// The entry right after the change.
        info: FileInfo,
    },
    /// The owning group was changed.
    GroupSet {
        /// The entry.
        path: PathBuf,
        /// The group before the change, so it can be undone.
        previous: u32,
        /// The entry right after the change.
        info: FileInfo,
    },
    /// An extended attribute was set or removed.
    AttributeSet {
        /// The entry.
        path: PathBuf,
        /// The attribute's name.
        name: &'static str,
        /// Its value before the change, so it can be undone.
        previous: Option<Vec<u8>>,
        /// Its value right after the change.
        value: Option<Vec<u8>>,
    },
    /// A folder that was empty after its contents were merged into another
    /// folder by a move, and was removed.
    RemovedEmptyDir {
        /// The removed folder.
        path: PathBuf,
        /// Its permission bits.
        mode: u32,
    },
}

impl Change {
    /// Whether this change can be reverted. Replacing a file, deleting for
    /// good and a move that stopped half-way cannot.
    pub fn is_reversible(&self) -> bool {
        !matches!(
            self,
            Self::Replaced { .. } | Self::Deleted { .. } | Self::PartlyMoved { .. }
        )
    }
}

/// An entry that was left out, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    /// The entry.
    pub path: PathBuf,
    /// A short reason for the user.
    pub reason: String,
}

/// How an operation ended.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    /// False when the operation was cancelled before it finished.
    pub completed: bool,
    /// Every change made, in order. Present even when cancelled.
    pub changes: Vec<Change>,
    /// Entries left out by choice or after a failure.
    pub skipped: Vec<Skipped>,
    /// Entries copied or moved without all their extended attributes and
    /// access lists, because the destination does not store them.
    pub bare: usize,
}

/// Runs `request` to its end. Returns `Err` when the request is refused
/// before any change; afterwards problems with single entries go to the
/// controller and the result is an [`Outcome`].
pub fn run(
    fs: &dyn Fs,
    trash: &dyn Trash,
    foreign: &dyn ForeignReader,
    request: &Request,
    controller: &mut dyn Controller,
) -> Result<Outcome, OpError> {
    let mut engine = Engine {
        fs,
        trash,
        foreign,
        controller,
        changes: Vec::new(),
        skipped: Vec::new(),
        progress: Progress::default(),
        for_all: None,
        left_out: HashSet::new(),
        namesakes: HashSet::new(),
        bare: Arc::default(),
    };
    let completed = match request {
        Request::CreateDir { parent, name } => {
            engine.create(parent, name, EntryKind::Directory)?;
            true
        }
        Request::CreateFile { parent, name } => {
            engine.create(parent, name, EntryKind::File)?;
            true
        }
        Request::CreateFromTemplate {
            parent,
            name,
            template,
        } => {
            engine.create_from_template(parent, name, template)?;
            true
        }
        Request::Rename { path, new_name } => {
            engine.rename(path, new_name)?;
            true
        }
        Request::RenameBatch { directory, pairs } => engine.rename_batch(directory, pairs)?,
        Request::RecoverRenameBatch { directory } => match recover_rename_batch(fs, directory) {
            Ok(count) => {
                engine.progress.items_total = count as u64;
                engine.progress.items_done = count as u64;
                engine.controller.progress(&engine.progress);
                true
            }
            Err(error) => {
                engine.skipped.push(Skipped {
                    path: directory.clone(),
                    reason: format!("Recovery could not finish: {error}. Nothing was replaced. Keep any recovery record and temporary entries, resolve the problem, then retry recovery."),
                });
                false
            }
        },
        Request::Copy { sources, into } => {
            let plan = engine.plan_transfer(sources, into, false)?;
            engine.controller.progress(&engine.progress);
            engine.transfer(plan, into, false).is_ok()
        }
        Request::Duplicate { sources } => {
            let mut plans = Vec::new();
            for source in sources {
                let parent = source
                    .parent()
                    .ok_or_else(|| OpError::NotADirectory(source.clone()))?;
                plans.push(engine.plan_transfer(std::slice::from_ref(source), parent, false)?);
            }
            engine.controller.progress(&engine.progress);
            engine.duplicate(plans.into_iter().flatten()).is_ok()
        }
        Request::Link { sources, into } => engine.link_all(sources, into)?.is_ok(),
        Request::Move { sources, into } => {
            let plan = engine.plan_transfer(sources, into, true)?;
            engine.controller.progress(&engine.progress);
            engine.transfer(plan, into, true).is_ok()
        }
        Request::Trash { paths } => {
            let plan = engine.plan_removal(paths, false)?;
            engine.controller.progress(&engine.progress);
            engine.trash_all(plan).is_ok()
        }
        Request::Restore { items } => {
            engine.progress.items_total = items.len() as u64;
            engine.controller.progress(&engine.progress);
            engine.restore_all(items).is_ok()
        }
        Request::Delete { paths } => {
            let plan = engine.plan_removal(paths, true)?;
            engine.controller.progress(&engine.progress);
            engine.delete_all(plan).is_ok()
        }
        Request::SetMode { path, mode, inside } => {
            engine.set_attribute(path, Attribute::Mode(*mode), *inside)?
        }
        Request::SetModes { modes } => {
            engine.progress.items_total = modes.len() as u64;
            engine.controller.progress(&engine.progress);
            engine.set_modes(modes).is_ok()
        }
        Request::SetAttributes { paths, values } => {
            engine.progress.items_total = paths.len() as u64;
            engine.controller.progress(&engine.progress);
            engine.set_attributes(paths, values).is_ok()
        }
        Request::SetGroup {
            path,
            group,
            inside,
        } => engine.set_attribute(path, Attribute::Group(*group), *inside)?,
        Request::Extract {
            archive,
            into,
            layout,
            trash_archive,
        } => engine.extract(archive, into, *layout, *trash_archive)?,
        Request::ExtractMembers {
            archive,
            into,
            members,
            expected,
        } => engine.extract_members(archive, into, members, *expected)?,
        Request::Compress {
            sources,
            archive,
            format,
            level,
        } => engine.compress(sources, archive, *format, *level)?,
    };
    Ok(Outcome {
        completed,
        changes: engine.changes,
        skipped: engine.skipped,
        bare: engine.bare.load(Ordering::Relaxed),
    })
}

/// Checks that `name` can name a single entry.
pub fn validate_name(name: &OsStr) -> Result<(), OpError> {
    let bytes = name.as_bytes();
    let reason = if bytes.is_empty() {
        "a name cannot be empty"
    } else if bytes == b"." || bytes == b".." {
        "this name is reserved"
    } else if bytes.contains(&b'/') {
        "a name cannot contain \"/\""
    } else if bytes.contains(&0) {
        "a name cannot contain a null character"
    } else if bytes.len() > 255 {
        "a name cannot be longer than 255 bytes"
    } else {
        return Ok(());
    };
    Err(OpError::InvalidName {
        name: name.to_owned(),
        reason,
    })
}

/// Prefix of temporary operation entries. A prefix alone never authorises
/// cleanup: batch-rename entries can hold the only copy of an original file.
pub const TEMP_PREFIX: &str = ".rustphin-part-";

/// Recovery record in the directory whose entries a batch rename changes.
pub const RENAME_JOURNAL: &str = ".rustphin-rename-journal";

/// Restores an interrupted batch's original names after validating its record.
/// With no journal, syncs the directory without moving entries.
/// The caller must explicitly request this operation.
/// Changed or missing entries and occupied original names refuse recovery.
/// An I/O error during recovery can leave some entries staged; the record is
/// kept so recovery can be retried. If only the final cleanup sync fails, the
/// original names are restored and the record is already removed; retrying
/// syncs the directory. No existing entry is replaced.
pub fn recover_rename_batch(fs: &dyn Fs, directory: &Path) -> Result<usize, OpError> {
    batch::recover(fs, directory)
}

/// Whether `directory` holds the record of an unfinished batch rename, which
/// [`recover_rename_batch`] can restore (D-020: checked at startup).
/// Only a regular file counts: kio-fuse shows a folder for any name asked of
/// a phone's top folder.
pub fn has_rename_journal(fs: &dyn Fs, directory: &Path) -> bool {
    fs.info(&directory.join(RENAME_JOURNAL))
        .is_ok_and(|info| info.kind == EntryKind::File)
}

/// The operation was cancelled; unwind to the top.
struct Stop;

/// An entry to transfer, read before the first change.
struct Node {
    path: PathBuf,
    info: FileInfo,
    /// Contents of a directory.
    children: Vec<Node>,
    /// Why the contents of a directory could not be listed.
    unreadable: Option<io::ErrorKind>,
}

impl Node {
    fn count(&self) -> (u64, u64) {
        let own_bytes = if self.info.kind == EntryKind::File {
            self.info.size
        } else {
            0
        };
        self.children
            .iter()
            .map(Node::count)
            .fold((1, own_bytes), |(items, bytes), (i, b)| {
                (items + i, bytes + b)
            })
    }
}

/// What [`Engine::set_attribute`] changes.
#[derive(Clone, Copy)]
enum Attribute {
    Mode(u32),
    Group(u32),
}

struct Engine<'a> {
    fs: &'a dyn Fs,
    trash: &'a dyn Trash,
    /// Reads the archive formats Rustphin does not read itself (D-036).
    foreign: &'a dyn ForeignReader,
    controller: &'a mut dyn Controller,
    changes: Vec<Change>,
    skipped: Vec<Skipped>,
    progress: Progress,
    /// The conflict choice to reuse without asking.
    for_all: Option<ConflictChoice>,
    /// Source entries that were not transferred and so must stay.
    left_out: HashSet<PathBuf>,
    /// Entries of a request whose name an earlier one, from another folder,
    /// has too. They get a free name without a question.
    namesakes: HashSet<PathBuf>,
    /// [`Outcome::bare`], which the copying threads count too.
    bare: Arc<AtomicUsize>,
}

/// Gives the copy `to` what [`Fs::keep_attributes`] keeps, and counts it in
/// `bare` when something was lost.
fn keep(fs: &dyn Fs, from: &Path, to: &Path, bare: &AtomicUsize) {
    if !fs.keep_attributes(from, to) {
        bare.fetch_add(1, Ordering::Relaxed);
    }
}

/// Leaves `path` out of a request for `count` entries when it is no longer
/// there, so that the others still go (F-12). Any other error, or the only
/// entry gone, refuses the request.
fn gone(
    skipped: &mut Vec<Skipped>,
    path: &Path,
    error: io::Error,
    count: usize,
) -> Result<(), OpError> {
    if error.kind() != io::ErrorKind::NotFound || skipped.len() + 1 >= count {
        return Err(io_error(path)(error));
    }
    skipped.push(Skipped {
        path: path.to_owned(),
        reason: "it is no longer there".to_owned(),
    });
    Ok(())
}

fn io_error(path: &Path) -> impl FnOnce(io::Error) -> OpError + '_ {
    move |source| OpError::Io {
        path: path.to_owned(),
        source,
    }
}

fn file_name(path: &Path) -> Result<&OsStr, OpError> {
    path.file_name().ok_or_else(|| OpError::InvalidName {
        name: path.as_os_str().to_owned(),
        reason: "it has no name of its own",
    })
}

/// A name for a temporary entry, different on every call in this process.
fn temp_name() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!(
        "{TEMP_PREFIX}{}-{}-{}",
        machine(),
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

/// A short mark of this computer, made from its machine id. A shared folder
/// can hold the temporary entries of another computer.
fn machine() -> &'static str {
    static MARK: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    MARK.get_or_init(|| {
        let id = std::fs::read("/etc/machine-id").unwrap_or_default();
        // FNV-1a: the same in every version of Rustphin.
        let hash = id.iter().fold(0x811c_9dc5_u32, |hash, byte| {
            (hash ^ u32::from(*byte)).wrapping_mul(0x0100_0193)
        });
        format!("{hash:08x}")
    })
}

/// The unfinished copies in `directory` that a Rustphin on this computer
/// left when it was ended (F-04). They are never the only copy: an original
/// goes only after its copy has its own name. The entries of a batch rename
/// are not among them; [`recover_rename_batch`] is for those.
pub fn unfinished_copies(fs: &dyn Fs, directory: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs.read_dir(directory) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| {
            owner(&entry.name).is_some_and(|pid| !Path::new("/proc").join(pid).exists())
        })
        .map(|entry| directory.join(OsStr::from_bytes(&entry.name)))
        .collect()
}

/// The process of this computer that made the temporary entry `name`.
fn owner(name: &[u8]) -> Option<&str> {
    let rest = std::str::from_utf8(name).ok()?.strip_prefix(TEMP_PREFIX)?;
    let (pid, serial) = rest
        .strip_prefix(machine())?
        .strip_prefix('-')?
        .split_once('-')?;
    let number = |text: &str| text.parse::<u64>().is_ok();
    (number(pid) && number(serial)).then_some(pid)
}

/// The name of a duplicate, as Dolphin gives it: " copy" before the
/// extension, keeping a compound `.tar.*` extension whole. `a.txt` becomes
/// `a copy.txt`, `b.tar.gz` `b copy.tar.gz`, `.bashrc` and `notes` gain
/// " copy" at the end.
pub fn duplicate_name(name: &OsStr) -> OsString {
    with_suffix(name.as_bytes(), b" copy")
}

/// The name a duplicate of `name` is given beside it: [`duplicate_name`],
/// or when `is_taken` says that exists, the first free `a copy (1).txt`,
/// `a copy (2).txt`… The operation engine names duplicates with this, so a
/// view can tell which entries a duplicate will create.
pub fn free_duplicate_name(name: &OsStr, is_taken: impl Fn(&OsStr) -> bool) -> OsString {
    let first = duplicate_name(name);
    if !is_taken(&first) {
        return first;
    }
    (1..=u32::MAX)
        .map(|n| with_suffix(name.as_bytes(), format!(" copy ({n})").as_bytes()))
        .find(|candidate| !is_taken(candidate))
        .unwrap_or(first)
}

/// The name of a link to an entry named `name` in a folder: the same, or where
/// `is_taken` says that exists, "Link to a.txt", then "Link to a (1).txt"…
pub fn free_link_name(name: &OsStr, is_taken: impl Fn(&OsStr) -> bool) -> OsString {
    if !is_taken(name) {
        return name.to_owned();
    }
    let mut link = OsString::from("Link to ");
    link.push(name);
    if !is_taken(&link) {
        return link;
    }
    (1..=u32::MAX)
        .map(|n| numbered(&link, n))
        .find(|candidate| !is_taken(candidate))
        .unwrap_or(link)
}

/// `name` with `suffix` inserted before its extension; a compound `.tar.*`
/// extension stays whole and a leading dot is not an extension.
fn with_suffix(bytes: &[u8], suffix: &[u8]) -> OsString {
    let split = crate::rename::extension_start(bytes);
    let mut out = bytes[..split].to_vec();
    out.extend_from_slice(suffix);
    out.extend_from_slice(&bytes[split..]);
    OsString::from_vec(out)
}

/// `name` with ` (n)` before its extension: `a.txt` becomes `a (1).txt`.
fn numbered(name: &OsStr, n: u32) -> OsString {
    let bytes = name.as_bytes();
    let split = match bytes.iter().rposition(|&byte| byte == b'.') {
        Some(dot) if dot > 0 => dot,
        _ => bytes.len(),
    };
    let mut out = bytes[..split].to_vec();
    out.extend_from_slice(format!(" ({n})").as_bytes());
    out.extend_from_slice(&bytes[split..]);
    OsString::from_vec(out)
}

impl Engine<'_> {
    fn create(&mut self, parent: &Path, name: &OsStr, kind: EntryKind) -> Result<(), OpError> {
        validate_name(name)?;
        let path = parent.join(name);
        let created = if kind == EntryKind::Directory {
            self.fs.create_dir(&path, 0o777)
        } else {
            self.fs.create_file(&path)
        };
        match created {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                return Err(OpError::AlreadyExists(path));
            }
            Err(error) => return Err(io_error(&path)(error)),
        }
        let info = self.fs.info(&path).map_err(io_error(&path))?;
        self.changes.push(Change::Created { path, info });
        Ok(())
    }

    /// Writes the template under a temporary name, then gives it `name`
    /// without replacing anything; a failure leaves nothing behind.
    fn create_from_template(
        &mut self,
        parent: &Path,
        name: &OsStr,
        template: &Template,
    ) -> Result<(), OpError> {
        validate_name(name)?;
        let path = parent.join(name);
        if self.fs.info(&path).is_ok() {
            return Err(OpError::AlreadyExists(path));
        }
        let temp = parent.join(temp_name());
        let written = match template {
            Template::Contents(content) => self.fs.create_file_with(&temp, content),
            // A copy is published only when it is whole, as other copies.
            Template::File(source) => self
                .fs
                .copy_file(source, &temp, &mut |_| ControlFlow::Continue(()))
                .and_then(|()| {
                    let (from, to) = (self.fs.info(source)?, self.fs.info(&temp)?);
                    if from.size == to.size {
                        Ok(())
                    } else {
                        Err(io::Error::other("the template changed while it was copied"))
                    }
                }),
        };
        if let Err(error) = written {
            let _ = self.fs.remove_file(&temp);
            return Err(match template {
                Template::File(source) if error.kind() == io::ErrorKind::NotFound => {
                    io_error(source)(error)
                }
                _ => io_error(&path)(error),
            });
        }
        match self.fs.rename_new(&temp, &path) {
            Ok(()) => {}
            Err(error) => {
                let _ = self.fs.remove_file(&temp);
                return Err(if error.kind() == io::ErrorKind::AlreadyExists {
                    OpError::AlreadyExists(path)
                } else {
                    io_error(&path)(error)
                });
            }
        }
        let info = self.fs.info(&path).map_err(io_error(&path))?;
        self.changes.push(Change::Created { path, info });
        Ok(())
    }

    /// Makes a link to each of `sources` in `into`.
    fn link_all(&mut self, sources: &[PathBuf], into: &Path) -> Result<Result<(), Stop>, OpError> {
        let into_info = self.fs.info(into).map_err(io_error(into))?;
        if into_info.kind != EntryKind::Directory && !self.fs.is_dir(into) {
            return Err(OpError::NotADirectory(into.to_owned()));
        }
        for source in sources {
            file_name(source)?;
        }
        self.progress.items_total = sources.len() as u64;
        self.controller.progress(&self.progress);
        Ok(sources.iter().try_for_each(|source| {
            self.checkpoint(source)?;
            let made = self.attempt(source, |engine| Ok(engine.link(source, into)))?;
            match made {
                Ok(change) => self.changes.push(change),
                Err(reason) => self.skipped.push(Skipped {
                    path: source.clone(),
                    reason,
                }),
            }
            self.finished(1);
            Ok(())
        }))
    }

    fn link(&self, source: &Path, into: &Path) -> io::Result<Change> {
        let name = source.file_name().unwrap_or_default();
        // Anything but "not found" counts as taken: never risk a clash.
        let path = into.join(free_link_name(name, |candidate| {
            !matches!(
                self.fs.info(&into.join(candidate)),
                Err(error) if error.kind() == io::ErrorKind::NotFound
            )
        }));
        self.fs.symlink(source, &path)?;
        let info = self.fs.info(&path)?;
        Ok(Change::Created { path, info })
    }

    /// Gives `path`, and everything in it when `inside`, its permission bits
    /// or its group; false when it was stopped.
    fn set_attribute(
        &mut self,
        path: &Path,
        attribute: Attribute,
        inside: bool,
    ) -> Result<bool, OpError> {
        let info = self.fs.info(path).map_err(io_error(path))?;
        if info.kind == EntryKind::Symlink {
            return Err(OpError::IsALink(path.to_owned()));
        }
        if !inside {
            self.set_one(path, attribute).map_err(io_error(path))?;
            return Ok(true);
        }
        let root = self.scan(path.to_owned()).map_err(io_error(path))?;
        self.progress.items_total = root.count().0;
        self.controller.progress(&self.progress);
        Ok(self.set_tree(root, attribute, attribute).is_ok())
    }

    /// Gives `node` the attribute `own`, and everything in it what follows
    /// from `given`.
    fn set_tree(&mut self, mut node: Node, own: Attribute, given: Attribute) -> Result<(), Stop> {
        self.checkpoint(&node.path)?;
        let folder = node.info.kind == EntryKind::Directory;
        // A folder that the change closes to its owner gets it after its
        // contents, which could not be reached any more. Any other gets it
        // before them: the change can be what opens it.
        let closes = folder && matches!(own, Attribute::Mode(mode) if mode & 0o500 != 0o500);
        if !closes {
            self.set_node(&node, own)?;
            if node.unreadable.is_some()
                && let Ok(opened) = self.scan(node.path.clone())
            {
                self.progress.items_total += opened.count().0.saturating_sub(1);
                node = opened;
            }
        }
        if let Some(kind) = node.unreadable {
            self.skipped.push(Skipped {
                path: node.path.clone(),
                reason: format!("what is in it could not be read: {}", io::Error::from(kind)),
            });
        }
        for child in std::mem::take(&mut node.children) {
            let own = match given {
                Attribute::Mode(mode) => Attribute::Mode(crate::mode_inside(
                    mode,
                    child.info.kind == EntryKind::Directory,
                    child.info.mode,
                )),
                group => group,
            };
            self.set_tree(child, own, given)?;
        }
        if closes {
            self.set_node(&node, own)?;
        }
        Ok(())
    }

    /// Gives the one entry `node` its attribute, asking after a failure.
    fn set_node(&mut self, node: &Node, attribute: Attribute) -> Result<(), Stop> {
        if node.info.kind != EntryKind::Symlink
            && let Err(reason) = self.attempt(&node.path, |engine| {
                Ok(engine.set_one(&node.path, attribute))
            })?
        {
            self.skipped.push(Skipped {
                path: node.path.clone(),
                reason,
            });
        }
        self.finished(1);
        Ok(())
    }

    /// Gives each entry its own permission bits.
    fn set_modes(&mut self, modes: &[(PathBuf, u32)]) -> Result<(), Stop> {
        for (path, mode) in modes {
            self.checkpoint(path)?;
            if let Err(reason) = self.attempt(path, |engine| Ok(engine.set_mode(path, *mode)))? {
                self.skipped.push(Skipped {
                    path: path.clone(),
                    reason,
                });
            }
            self.finished(1);
        }
        Ok(())
    }

    /// Gives each entry the extended attributes `values`.
    fn set_attributes(
        &mut self,
        paths: &[PathBuf],
        values: &[(&'static str, Option<Vec<u8>>)],
    ) -> Result<(), Stop> {
        let fs = self.fs;
        for path in paths {
            self.checkpoint(path)?;
            for (name, value) in values {
                let changed = self.attempt(path, |engine| {
                    let set = || -> io::Result<Option<Vec<u8>>> {
                        let previous = fs.attribute(path, name)?;
                        if previous != *value {
                            fs.set_attribute(path, name, value.as_deref())?;
                        }
                        Ok(previous)
                    };
                    let done = set();
                    if let Ok(previous) = &done
                        && previous != value
                    {
                        engine.changes.push(Change::AttributeSet {
                            path: path.clone(),
                            name,
                            previous: previous.clone(),
                            value: value.clone(),
                        });
                    }
                    Ok(done)
                })?;
                if let Err(reason) = changed {
                    self.skipped.push(Skipped {
                        path: path.clone(),
                        reason,
                    });
                    break;
                }
            }
            self.finished(1);
        }
        Ok(())
    }

    /// Changes one attribute of `path`, which is no link.
    fn set_one(&mut self, path: &Path, attribute: Attribute) -> io::Result<()> {
        match attribute {
            Attribute::Mode(mode) => self.set_mode(path, mode),
            Attribute::Group(group) => self.set_group(path, group),
        }
    }

    /// Sets permission bits. A mode that is already in place changes nothing.
    fn set_mode(&mut self, path: &Path, mode: u32) -> io::Result<()> {
        let mode = mode & 0o7777;
        let before = self.unlinked(path)?;
        if before.mode == mode {
            return Ok(());
        }
        self.fs.set_mode(path, mode)?;
        let info = self.fs.info(path).unwrap_or(FileInfo { mode, ..before });
        self.changes.push(Change::ModeSet {
            path: path.to_owned(),
            previous: before.mode,
            info,
        });
        Ok(())
    }

    /// The facts of `path`, refused when it is a link by now: a change would
    /// land on what it points to.
    fn unlinked(&self, path: &Path) -> io::Result<FileInfo> {
        let info = self.fs.info(path)?;
        if info.kind == EntryKind::Symlink {
            return Err(io::Error::other("it is a link"));
        }
        Ok(info)
    }

    /// Gives `path` to group `group`. The group it already has changes nothing.
    fn set_group(&mut self, path: &Path, group: u32) -> io::Result<()> {
        let before = self.unlinked(path)?;
        let previous = self.fs.group(path)?;
        if previous == group {
            return Ok(());
        }
        self.fs.set_group(path, group)?;
        let info = self.fs.info(path).unwrap_or(before);
        self.changes.push(Change::GroupSet {
            path: path.to_owned(),
            previous,
            info,
        });
        Ok(())
    }

    fn rename(&mut self, path: &Path, new_name: &OsStr) -> Result<(), OpError> {
        validate_name(new_name)?;
        let to = path.with_file_name(new_name);
        if to == path {
            return Ok(());
        }
        match self.fs.rename_new(path, &to) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                return Err(OpError::AlreadyExists(to));
            }
            Err(error) => return Err(io_error(path)(error)),
        }
        let info = self.fs.info(&to).map_err(io_error(&to))?;
        self.changes.push(Change::Moved {
            from: path.to_owned(),
            to,
            info,
        });
        Ok(())
    }

    /// Reads `path` and, for a directory, everything inside it.
    fn scan(&self, path: PathBuf) -> io::Result<Node> {
        let info = self.fs.info(&path)?;
        if self.fs.supports_parallel_copy() {
            Ok(scan_node_parallel(self.fs, path, info))
        } else {
            Ok(scan_node_sequential(self.fs, path, info))
        }
    }

    /// Checks a copy or move in full and reads what a copy has to transfer.
    fn plan_transfer(
        &mut self,
        sources: &[PathBuf],
        into: &Path,
        moving: bool,
    ) -> Result<Vec<Node>, OpError> {
        let into_info = self.fs.info(into).map_err(io_error(into))?;
        // A link to a directory is a fine destination; what matters is where it leads.
        if into_info.kind != EntryKind::Directory && !self.fs.is_dir(into) {
            return Err(OpError::NotADirectory(into.to_owned()));
        }
        let mut names: HashSet<&OsStr> = HashSet::with_capacity(sources.len());
        let mut given: HashSet<&PathBuf> = HashSet::with_capacity(sources.len());
        let mut plan = Vec::new();
        for source in sources {
            let name = file_name(source)?;
            if !names.insert(name) {
                if !given.insert(source) {
                    return Err(OpError::DuplicateName(name.to_owned()));
                }
                self.namesakes.insert(source.clone());
            }
            given.insert(source);
            if into.starts_with(source) {
                return Err(OpError::IntoItself(source.clone()));
            }
            if moving && source.parent() == Some(into) {
                return Err(OpError::AlreadyThere(source.clone()));
            }
            let node = if moving {
                // A move within a filesystem is one rename; the contents are
                // only read if it turns out to cross filesystems.
                self.fs.info(source).map(|info| Node {
                    info,
                    path: source.clone(),
                    children: Vec::new(),
                    unreadable: None,
                })
            } else {
                self.scan(source.clone())
            };
            let node = match node {
                Ok(node) => node,
                Err(error) => {
                    gone(&mut self.skipped, source, error, sources.len())?;
                    continue;
                }
            };
            // A rename moves no bytes; they are counted if the move turns out
            // to need a copy.
            let (items, bytes) = if moving { (1, 0) } else { node.count() };
            self.progress.items_total += items;
            self.progress.bytes_total += bytes;
            plan.push(node);
        }
        if !moving {
            self.fits(&plan, into)?;
        }
        Ok(plan)
    }

    /// Refuses to copy `nodes` into `into` when they do not fit there. A copy
    /// on the same storage can share its blocks and is never refused.
    fn fits(&self, nodes: &[Node], into: &Path) -> Result<(), OpError> {
        let Ok(free) = self.fs.free_space(into) else {
            return Ok(());
        };
        if nodes.iter().map(|node| node.count().1).sum::<u64>() <= free {
            return Ok(());
        }
        // The sizes say too much for files with holes: ask what they hold.
        let needed: u64 = nodes
            .iter()
            .filter(|node| !self.fs.same_storage(&node.path, into))
            .map(|node| self.held(node))
            .sum();
        if needed <= free {
            return Ok(());
        }
        Err(OpError::NotEnoughSpace {
            path: into.to_owned(),
            needed,
            free,
        })
    }

    /// The bytes that the files in `node` hold on the disk.
    fn held(&self, node: &Node) -> u64 {
        match node.info.kind {
            EntryKind::File => {
                let held = self.fs.held(&node.path).unwrap_or(node.info.size);
                held.min(node.info.size)
            }
            _ => node.children.iter().map(|child| self.held(child)).sum(),
        }
    }

    /// Checks a trash or delete request and reads what a delete has to remove.
    fn plan_removal(&mut self, paths: &[PathBuf], deep: bool) -> Result<Vec<Node>, OpError> {
        // Validate every name first, then build a set of all paths to skip
        // entries whose strict ancestor is already in the request in O(N * depth)
        // instead of O(N^2).
        for path in paths {
            file_name(path)?;
        }
        let all: HashSet<&Path> = paths.iter().map(PathBuf::as_path).collect();
        let mut plan = Vec::new();
        for path in paths {
            if path
                .ancestors()
                .skip(1)
                .any(|ancestor| all.contains(ancestor))
            {
                // Already covered by its folder, which is also in the request.
                continue;
            }
            let node = if deep {
                self.scan(path.clone())
            } else {
                self.fs.info(path).map(|info| Node {
                    info,
                    path: path.clone(),
                    children: Vec::new(),
                    unreadable: None,
                })
            };
            let node = match node {
                Ok(node) => node,
                Err(error) => {
                    gone(&mut self.skipped, path, error, paths.len())?;
                    continue;
                }
            };
            self.progress.items_total += node.count().0;
            plan.push(node);
        }
        Ok(plan)
    }

    fn trash_all(&mut self, plan: Vec<Node>) -> Result<(), Stop> {
        /// Entries between two looks at Cancel and Pause.
        const TOGETHER: usize = 500;
        let trash = self.trash;
        for nodes in plan.chunks(TOGETHER) {
            self.checkpoint(&nodes[0].path)?;
            let paths: Vec<&Path> = nodes.iter().map(|node| node.path.as_path()).collect();
            // All are recorded before any question, as all are in the trash.
            let mut failed = Vec::new();
            for (node, trashed) in nodes.iter().zip(trash.trash_many(&paths)) {
                match trashed {
                    Ok(item) => {
                        self.changes.push(Change::Trashed { item });
                        self.finished(1);
                    }
                    Err(error) => failed.push((node, error)),
                }
            }
            for (node, error) in failed {
                self.checkpoint(&node.path)?;
                let mut first = Some(error);
                let trashed = self.attempt(&node.path, |_| {
                    Ok(first.take().map_or_else(|| trash.trash(&node.path), Err))
                })?;
                match trashed {
                    Ok(item) => {
                        self.changes.push(Change::Trashed { item });
                        self.finished(1);
                    }
                    Err(reason) => self.skip(node, reason),
                }
            }
        }
        Ok(())
    }

    fn restore_all(&mut self, items: &[TrashedItem]) -> Result<(), Stop> {
        let trash = self.trash;
        for item in items {
            self.checkpoint(&item.original)?;
            let Some(item) = self.place_to_restore(item)? else {
                continue;
            };
            match self.attempt(&item.original, |_| Ok(trash.restore(&item)))? {
                Ok(()) => self.changes.push(Change::Restored {
                    original: item.original.clone(),
                }),
                Err(reason) => self.skipped.push(Skipped {
                    path: item.original.clone(),
                    reason,
                }),
            }
            self.finished(1);
        }
        Ok(())
    }

    /// `item` with the name it gets back: another one when its own is in use
    /// and the user keeps both (F-08). `None` leaves it in the trash. Nothing
    /// is ever replaced here.
    fn place_to_restore(&mut self, item: &TrashedItem) -> Result<Option<TrashedItem>, Stop> {
        let (Ok(target_info), Ok(source_info)) =
            (self.fs.info(&item.original), self.fs.info(&item.content))
        else {
            return Ok(Some(item.clone()));
        };
        let keep_both = self.free_name(&item.original);
        let choice = match self.for_all {
            Some(choice) => choice,
            None => {
                let resolution = self.controller.conflict(&Conflict {
                    source: item.content.clone(),
                    target: item.original.clone(),
                    source_info,
                    target_info,
                    keep_both: keep_both.clone(),
                    can_overwrite: false,
                });
                if resolution.apply_to_all {
                    self.for_all = Some(resolution.choice);
                }
                resolution.choice
            }
        };
        match choice {
            ConflictChoice::Cancel => Err(Stop),
            ConflictChoice::KeepBoth => Ok(Some(TrashedItem {
                original: keep_both,
                ..item.clone()
            })),
            ConflictChoice::Skip | ConflictChoice::Overwrite => {
                self.skipped.push(Skipped {
                    path: item.original.clone(),
                    reason: "an entry with this name already exists".to_owned(),
                });
                self.finished(1);
                Ok(None)
            }
        }
    }

    fn delete_all(&mut self, plan: Vec<Node>) -> Result<(), Stop> {
        for node in plan {
            if self.delete_tree(&node)? {
                self.changes.push(Change::Deleted {
                    path: node.path.clone(),
                });
            }
        }
        Ok(())
    }

    /// Removes `node` and everything inside it; says whether all of it went.
    fn delete_tree(&mut self, node: &Node) -> Result<bool, Stop> {
        self.checkpoint(&node.path)?;
        let fs = self.fs;
        let is_dir = node.info.kind == EntryKind::Directory;
        let mut emptied = true;
        if is_dir && fs.supports_parallel_copy() {
            let (dirs, leaves): (Vec<&Node>, Vec<&Node>) = node
                .children
                .iter()
                .partition(|child| child.info.kind == EntryKind::Directory);
            if leaves.len() >= 16 {
                for dir_child in dirs {
                    emptied &= self.delete_tree(dir_child)?;
                }
                // Batch by 4,096 leaves so huge flat directories still report
                // progress and respond to cancellation promptly.
                const DELETE_LEAF_CHUNK: usize = 4_096;
                let mut fallback_from: Option<usize> = None;
                for (chunk_idx, leaf_chunk) in leaves.chunks(DELETE_LEAF_CHUNK).enumerate() {
                    let base = chunk_idx * DELETE_LEAF_CHUNK;
                    let stop = AtomicBool::new(self.controller.cancelled());
                    if stop.load(Ordering::Relaxed) {
                        return Err(Stop);
                    }
                    let names: Vec<&[u8]> = leaf_chunk
                        .iter()
                        .map(|child| {
                            child
                                .path
                                .file_name()
                                .map(OsStr::as_bytes)
                                .unwrap_or_default()
                        })
                        .collect();
                    match fs.remove_leaves_in_dir(&node.path, &names, &stop) {
                        Some(Ok(result)) => {
                            if result.stopped || self.controller.cancelled() {
                                return Err(Stop);
                            }
                            if result.removed > 0 {
                                self.finished(result.removed as u64);
                            }
                            for (offset, first_error) in result.failed {
                                let child = leaf_chunk[offset];
                                self.checkpoint(&child.path)?;
                                let mut err = Some(first_error);
                                let removed = self.attempt(&child.path, |_| {
                                    if let Some(initial) = err.take() {
                                        return Ok(Err(initial));
                                    }
                                    Ok(fs.remove_file(&child.path))
                                })?;
                                if let Err(reason) = &removed {
                                    self.skipped.push(Skipped {
                                        path: child.path.clone(),
                                        reason: reason.clone(),
                                    });
                                    emptied = false;
                                }
                                self.finished(1);
                            }
                        }
                        Some(Err(_)) | None => {
                            fallback_from = Some(base);
                            break;
                        }
                    }
                }
                if let Some(start) = fallback_from {
                    for child in &leaves[start..] {
                        emptied &= self.delete_tree(child)?;
                    }
                }
            } else {
                for child in &node.children {
                    emptied &= self.delete_tree(child)?;
                }
            }
        } else {
            for child in &node.children {
                emptied &= self.delete_tree(child)?;
            }
        }
        if !emptied {
            // It still holds something that was kept, so it stays too; that
            // is not a second problem to report.
            self.finished(1);
            return Ok(false);
        }
        let removed = self.attempt(&node.path, |_| {
            Ok(match node.unreadable {
                Some(kind) => Err(kind.into()),
                None if is_dir => fs.remove_dir(&node.path),
                None => fs.remove_file(&node.path),
            })
        })?;
        if let Err(reason) = &removed {
            self.skipped.push(Skipped {
                path: node.path.clone(),
                reason: reason.clone(),
            });
        }
        self.finished(1);
        Ok(removed.is_ok())
    }

    /// Copies each planned entry beside itself under its duplicate name,
    /// or the first free numbered form of it.
    fn duplicate(&mut self, plan: impl Iterator<Item = Node>) -> Result<(), Stop> {
        for node in plan {
            let (Some(parent), Some(name)) = (node.path.parent(), node.path.file_name()) else {
                continue;
            };
            // Anything but "not found" counts as taken: never risk a clash.
            let target = parent.join(free_duplicate_name(name, |candidate| {
                !matches!(
                    self.fs.info(&parent.join(candidate)),
                    Err(error) if error.kind() == io::ErrorKind::NotFound
                )
            }));
            self.place_beside(node, target.clone(), false, Some(target))?;
        }
        Ok(())
    }

    fn transfer(&mut self, plan: Vec<Node>, into: &Path, moving: bool) -> Result<(), Stop> {
        if !moving && self.fs.supports_parallel_copy() {
            let dir_meta = self.fs.open_dir_metadata(into);
            let mut run: Vec<(Node, PathBuf)> = Vec::new();
            for node in plan {
                let Some(name) = node.path.file_name().map(OsStr::to_owned) else {
                    continue;
                };
                let target = into.join(&name);
                let target_missing = if node.info.kind == EntryKind::File && target != node.path {
                    match dir_meta.as_deref() {
                        Some(dm) => matches!(
                            dm.metadata_of(name.as_bytes(), EntryKind::File),
                            Err(error) if error.kind() == io::ErrorKind::NotFound
                        ),
                        None => matches!(
                            self.fs.info(&target),
                            Err(error) if error.kind() == io::ErrorKind::NotFound
                        ),
                    }
                } else {
                    false
                };
                if target_missing {
                    run.push((node, target));
                } else {
                    self.copy_file_run(std::mem::take(&mut run), into)?;
                    self.place(node, target, false)?;
                }
            }
            return self.copy_file_run(run, into);
        }
        for node in plan {
            let Some(name) = node.path.file_name().map(OsStr::to_owned) else {
                continue;
            };
            self.place(node, into.join(name), moving)?;
        }
        Ok(())
    }

    fn remove_temp_file(fs: &dyn Fs, path: &Path) {
        if let Err(error) = fs.remove_file(path)
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(path = %path.display(), %error, "partial copy left behind");
        }
    }

    /// Stages a contiguous run of non-conflicting top-level regular files in
    /// parallel, syncs the destination filesystem once, then publishes each
    /// staged file via `rename_new` (falling back to [`Self::place`] on conflicts
    /// or errors).
    fn copy_file_run(&mut self, run: Vec<(Node, PathBuf)>, into: &Path) -> Result<(), Stop> {
        if run.is_empty() {
            return Ok(());
        }
        if run.len() < 16 {
            for (node, target) in run {
                self.place(node, target, false)?;
            }
            return Ok(());
        }
        self.checkpoint(&run[0].0.path)?;
        let before = (self.progress.items_done, self.progress.bytes_done);
        let temps: Vec<PathBuf> = run.iter().map(|_| into.join(temp_name())).collect();
        let copier = self.fs.open_staged_copier();
        let copier_ref = copier.as_deref();
        let workers = run.len().min(rayon::current_num_threads().max(1));
        let next_idx = AtomicUsize::new(0);
        let stop = AtomicBool::new(false);
        let merged: Mutex<Vec<(usize, Result<FileInfo, io::Error>)>> =
            Mutex::new(Vec::with_capacity(run.len()));
        let (prog_tx, prog_rx) = flume::bounded::<(u64, u64, Option<PathBuf>)>(128);
        let fs = self.fs;
        let run_ref = &run;
        let temps_ref = &temps;
        let next_ref = &next_idx;
        let stop_ref = &stop;
        let merged_ref = &merged;
        let bare = Arc::clone(&self.bare);
        let bare = &*bare;

        let gate = &self.controller.gate();
        // Threads of its own, not the shared pool's: a paused copy keeps
        // them, and folders are listed on the pool.
        std::thread::scope(|scope| {
            for _ in 0..workers {
                let tx = prog_tx.clone();
                scope.spawn(move || {
                    let mut local: Vec<(usize, Result<FileInfo, io::Error>)> = Vec::new();
                    let mut pending_bytes = 0u64;
                    let mut pending_items = 0u64;
                    let mut last_path: Option<PathBuf> = None;
                    loop {
                        gate.pass();
                        if stop_ref.load(Ordering::Relaxed) {
                            break;
                        }
                        let idx = next_ref.fetch_add(1, Ordering::Relaxed);
                        let Some((node, _)) = run_ref.get(idx) else {
                            break;
                        };
                        let temp = &temps_ref[idx];
                        let mut entry_bytes = 0u64;
                        let copied = {
                            let mut progress_cb = |bytes: u64| {
                                entry_bytes += bytes;
                                if entry_bytes >= crate::COPY_STEP as u64 {
                                    let _ = tx.try_send((entry_bytes, 0, None));
                                    entry_bytes = 0;
                                }
                                gate.pass();
                                if stop_ref.load(Ordering::Relaxed) {
                                    ControlFlow::Break(())
                                } else {
                                    ControlFlow::Continue(())
                                }
                            };
                            if let Some(copier) = copier_ref {
                                copier.copy_file_staged(
                                    &node.path,
                                    temp,
                                    node.info.size,
                                    &mut progress_cb,
                                )
                            } else {
                                fs.copy_file(&node.path, temp, &mut progress_cb)
                                    .and_then(|()| {
                                        let info = fs.info(temp)?;
                                        if info.size == node.info.size {
                                            Ok(info)
                                        } else {
                                            Err(io::Error::other(format!(
                                                "the copy has {} bytes but the original had {}; it changed while being copied",
                                                info.size, node.info.size
                                            )))
                                        }
                                    })
                            }
                        };
                        match copied {
                            Ok(info) if !stop_ref.load(Ordering::Relaxed) => {
                                keep(fs, &node.path, temp, bare);
                                local.push((idx, Ok(info)));
                                pending_bytes += entry_bytes;
                                pending_items += 1;
                                if pending_items >= 8 || pending_bytes >= crate::COPY_STEP as u64 {
                                    last_path = Some(node.path.clone());
                                    let _ = tx.try_send((
                                        pending_bytes,
                                        pending_items,
                                        last_path.take(),
                                    ));
                                    pending_bytes = 0;
                                    pending_items = 0;
                                }
                            }
                            Err(error) if !stop_ref.load(Ordering::Relaxed) => {
                                Self::remove_temp_file(fs, temp);
                                local.push((idx, Err(error)));
                            }
                            _ => {
                                Self::remove_temp_file(fs, temp);
                                break;
                            }
                        }
                    }
                    if !local.is_empty() {
                        merged_ref
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .extend(local);
                    }
                    if pending_bytes > 0 || pending_items > 0 {
                        let _ = tx.send((pending_bytes, pending_items, last_path));
                    }
                });
            }
            drop(prog_tx);

            loop {
                match prog_rx.recv_timeout(Duration::from_millis(20)) {
                    Ok((bytes, items, path)) => {
                        self.progress.bytes_done = self.progress.bytes_done.saturating_add(bytes);
                        self.progress.items_done = self.progress.items_done.saturating_add(items);
                        if let Some(path) = path {
                            self.progress.current = path;
                        }
                        self.controller.progress(&self.progress);
                        if self.controller.cancelled() {
                            stop_ref.store(true, Ordering::Relaxed);
                        }
                    }
                    Err(flume::RecvTimeoutError::Timeout) => {
                        if self.controller.cancelled() {
                            stop_ref.store(true, Ordering::Relaxed);
                        }
                    }
                    Err(flume::RecvTimeoutError::Disconnected) => break,
                }
            }
        });

        let mut results = merged.into_inner().unwrap_or_else(|e| e.into_inner());
        results.sort_by_key(|(idx, _)| *idx);
        let mut staged: Vec<(usize, FileInfo)> = Vec::new();
        let mut failed: Vec<(usize, Option<io::Error>)> = Vec::new();
        let mut staged_bytes = 0u64;
        for (idx, outcome) in results {
            match outcome {
                Ok(info) => {
                    staged_bytes = staged_bytes.saturating_add(run[idx].0.info.size);
                    staged.push((idx, info));
                }
                Err(error) => failed.push((idx, Some(error))),
            }
        }
        // Reconcile progress strictly from succeeded staged files so retries or
        // skipped entries are never double-counted or short.
        self.progress.items_done = before.0 + staged.len() as u64;
        self.progress.bytes_done = before.1 + staged_bytes;

        if stop.load(Ordering::Relaxed) || self.controller.cancelled() {
            for (idx, _) in staged {
                Self::remove_temp_file(self.fs, &temps[idx]);
            }
            return Err(Stop);
        }

        let mut slots: Vec<Option<(Node, PathBuf)>> = run.into_iter().map(Some).collect();
        // Top-level `copy_file_run` never deletes sources and never replaces
        // existing targets (`rename_new` only), matching staged archive
        // extraction: every file's content, mode, mtime and size are verified
        // before atomic publication without stalling on a mount-wide `syncfs`.

        let mut staged_iter = staged.into_iter();
        while let Some((idx, info)) = staged_iter.next() {
            if self.controller.cancelled() {
                Self::remove_temp_file(self.fs, &temps[idx]);
                for (rest, _) in staged_iter {
                    Self::remove_temp_file(self.fs, &temps[rest]);
                }
                return Err(Stop);
            }
            let Some((_, ref target)) = slots[idx] else {
                Self::remove_temp_file(self.fs, &temps[idx]);
                continue;
            };
            match self.fs.rename_new(&temps[idx], target) {
                Ok(()) => {
                    self.changes.push(Change::Copied {
                        to: target.clone(),
                        info,
                    });
                }
                Err(error) => {
                    Self::remove_temp_file(self.fs, &temps[idx]);
                    self.progress.items_done = self.progress.items_done.saturating_sub(1);
                    if let Some((ref node, _)) = slots[idx] {
                        self.progress.bytes_done =
                            self.progress.bytes_done.saturating_sub(node.info.size);
                    }
                    let err = (error.kind() != io::ErrorKind::AlreadyExists).then_some(error);
                    failed.push((idx, err));
                }
            }
        }

        failed.sort_by_key(|(idx, _)| *idx);
        for (idx, initial_error) in failed {
            let Some((node, target)) = slots[idx].take() else {
                continue;
            };
            if let Some(error) = initial_error {
                self.checkpoint(&node.path)?;
                if let Some(reason) = self.ask(&node.path, error)? {
                    self.skip(&node, reason);
                    continue;
                }
            }
            self.place(node, target, false)?;
        }
        self.controller.progress(&self.progress);
        Ok(())
    }

    fn checkpoint(&mut self, current: &Path) -> Result<(), Stop> {
        if self.controller.cancelled() {
            return Err(Stop);
        }
        self.progress.current = current.to_owned();
        Ok(())
    }

    fn finished(&mut self, items: u64) {
        self.progress.items_done += items;
        self.controller.progress(&self.progress);
    }

    fn skip(&mut self, node: &Node, reason: impl Into<String>) {
        self.skipped.push(Skipped {
            path: node.path.clone(),
            reason: reason.into(),
        });
        let (items, bytes) = node.count();
        // Never past the total: a moved entry's bytes are only counted once
        // the move turns out to need a copy.
        self.progress.bytes_done =
            (self.progress.bytes_done + bytes).min(self.progress.bytes_total);
        self.finished(items);
    }

    /// Asks what to do about `error` on `path`. `None` means try again;
    /// otherwise the entry is to be left out, for the returned reason.
    fn ask(&mut self, path: &Path, error: io::Error) -> Result<Option<String>, Stop> {
        let failure = Failure {
            path: path.to_owned(),
            error,
        };
        match self.controller.failure(&failure) {
            Recovery::Retry => Ok(None),
            Recovery::Skip => Ok(Some(failure.error.to_string())),
            Recovery::Cancel => Err(Stop),
        }
    }

    /// Runs `action` until it succeeds or the controller gives up on it;
    /// `Err` carries the reason the entry is left out.
    fn attempt<T>(
        &mut self,
        path: &Path,
        mut action: impl FnMut(&mut Self) -> Result<io::Result<T>, Stop>,
    ) -> Result<Result<T, String>, Stop> {
        loop {
            match action(self)? {
                Ok(value) => return Ok(Ok(value)),
                Err(error) => {
                    if let Some(reason) = self.ask(path, error)? {
                        return Ok(Err(reason));
                    }
                }
            }
        }
    }

    /// Puts `node` at `target` in an existing directory, settling a name
    /// conflict first.
    fn place(&mut self, node: Node, target: PathBuf, moving: bool) -> Result<(), Stop> {
        // Never over the entry of the same name that just went there.
        let chosen = self.namesakes.contains(&node.path).then(|| target.clone());
        self.place_beside(node, target, moving, chosen)
    }

    /// As [`Self::place`]. With `chosen` the engine picked the name `target`
    /// itself, beside the name `chosen`: when another operation takes it
    /// first, the next free one does as well and nobody is asked (F-24).
    fn place_beside(
        &mut self,
        node: Node,
        mut target: PathBuf,
        moving: bool,
        mut chosen: Option<PathBuf>,
    ) -> Result<(), Stop> {
        self.checkpoint(&node.path)?;
        let mut replace = false;
        loop {
            let target_info = match self.fs.info(&target) {
                Ok(info) => info,
                Err(error) if error.kind() == io::ErrorKind::NotFound => break,
                Err(error) => {
                    self.skip(&node, error.to_string());
                    return Ok(());
                }
            };
            // A copy next to its source needs no question: there is nothing to
            // replace but the source itself.
            if target == node.path {
                chosen = Some(target.clone());
            }
            if let Some(name) = &chosen {
                target = self.free_name(name);
                continue;
            }
            let both_dirs =
                node.info.kind == EntryKind::Directory && target_info.kind == EntryKind::Directory;
            let can_overwrite = both_dirs
                || (node.info.kind != EntryKind::Directory
                    && target_info.kind != EntryKind::Directory);
            let remembered = match self.for_all {
                Some(ConflictChoice::Overwrite) if !can_overwrite => None,
                choice => choice,
            };
            let choice = match remembered {
                Some(choice) => choice,
                None => {
                    let resolution = self.controller.conflict(&Conflict {
                        source: node.path.clone(),
                        target: target.clone(),
                        source_info: node.info,
                        target_info,
                        keep_both: self.free_name(&target),
                        can_overwrite,
                    });
                    if resolution.apply_to_all {
                        self.for_all = Some(resolution.choice);
                    }
                    resolution.choice
                }
            };
            match choice {
                ConflictChoice::Cancel => return Err(Stop),
                ConflictChoice::Skip => {
                    self.skip(&node, "an entry with this name already exists");
                    return Ok(());
                }
                ConflictChoice::KeepBoth => {
                    let name = target;
                    target = self.free_name(&name);
                    chosen = Some(name);
                }
                ConflictChoice::Overwrite if both_dirs => {
                    return self.merge(node, &target, moving);
                }
                ConflictChoice::Overwrite if can_overwrite => {
                    replace = true;
                    break;
                }
                // Not possible for these two entries: forget it and ask again.
                ConflictChoice::Overwrite => self.for_all = None,
            }
        }

        loop {
            let placed = if moving {
                self.move_entry(&node, &target, replace)?
            } else {
                self.copy_entry(&node, &target, replace, replace)?
            };
            match placed {
                Ok(Placed::Done | Placed::LeftOut) => return Ok(()),
                // Something took the name in the meantime: settle it like any conflict.
                Ok(Placed::NameTaken) => return self.place_beside(node, target, moving, chosen),
                Err(error) => {
                    if let Some(reason) = self.ask(&node.path, error)? {
                        self.skip(&node, reason);
                        return Ok(());
                    }
                }
            }
        }
    }

    /// Moves or copies the contents of the directory `node` into the existing
    /// directory `target`.
    fn merge(&mut self, mut node: Node, target: &Path, moving: bool) -> Result<(), Stop> {
        if moving {
            // The contents were not read at planning time.
            match self.scan(node.path.clone()) {
                Ok(scanned) => {
                    let (items, _) = scanned.count();
                    self.progress.items_total += items - 1;
                    node = scanned;
                }
                Err(error) => {
                    self.skip(&node, error.to_string());
                    return Ok(());
                }
            }
        }
        if let Some(kind) = node.unreadable {
            self.skip(&node, io::Error::from(kind).to_string());
            return Ok(());
        }
        let children = std::mem::take(&mut node.children);
        for child in children {
            let Some(name) = child.path.file_name().map(OsStr::to_owned) else {
                continue;
            };
            self.place(child, target.join(name), moving)?;
        }
        // The source folder goes only if everything inside it was moved;
        // removing a folder that still has contents fails and it stays.
        if moving && self.fs.remove_dir(&node.path).is_ok() {
            self.changes.push(Change::RemovedEmptyDir {
                path: node.path.clone(),
                mode: node.info.mode,
            });
        }
        self.finished(1);
        Ok(())
    }

    /// The first of `name (1)`, `name (2)`, … that is free next to `taken`.
    fn free_name(&self, taken: &Path) -> PathBuf {
        let name = taken.file_name().unwrap_or_default();
        (1..)
            .map(|n| taken.with_file_name(numbered(name, n)))
            .find(|candidate| {
                matches!(self.fs.info(candidate), Err(error) if error.kind() == io::ErrorKind::NotFound)
            })
            .unwrap_or_else(|| taken.to_owned())
    }

    /// Copies `node` to `target` through a temporary name beside it.
    ///
    /// When `durable` is true (a cross-filesystem move that will delete the
    /// source, or an overwrite replacing an existing target), parallel tree
    /// copies issue a destination [`Fs::sync_filesystem`] barrier before
    /// publishing `temp`.
    fn copy_entry(
        &mut self,
        node: &Node,
        target: &Path,
        replace: bool,
        durable: bool,
    ) -> Result<io::Result<Placed>, Stop> {
        let temp = target.with_file_name(temp_name());
        let mut created = Vec::new();
        let before = (self.progress.items_done, self.progress.bytes_done);
        if let Err(Stop) = self.copy_tree(node, &temp, &mut created, durable) {
            self.discard(created);
            return Err(Stop);
        }
        if created.is_empty() {
            // The entry itself was left out; that is already recorded.
            return Ok(Ok(Placed::LeftOut));
        }
        let published = if replace {
            self.fs.rename_over(&temp, target).map(|()| Placed::Done)
        } else {
            match self.fs.rename_new(&temp, target) {
                Ok(()) => Ok(Placed::Done),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(Placed::NameTaken),
                Err(error) => Err(error),
            }
        };
        match published {
            Ok(Placed::Done) => {
                if replace {
                    self.changes.push(Change::Replaced {
                        path: target.to_owned(),
                    });
                } else if let Ok(info) = self.fs.info(target) {
                    self.changes.push(Change::Copied {
                        to: target.to_owned(),
                        info,
                    });
                }
            }
            _ => {
                // Not in place: remove the temporary copy and forget its progress.
                self.discard(created);
                (self.progress.items_done, self.progress.bytes_done) = before;
            }
        }
        Ok(published)
    }

    /// Removes temporary entries this operation created, newest first.
    fn discard(&mut self, created: Vec<(PathBuf, bool)>) {
        for (path, is_dir) in created.into_iter().rev() {
            let removed = if is_dir {
                self.fs.remove_dir(&path)
            } else {
                self.fs.remove_file(&path)
            };
            if let Err(error) = removed {
                tracing::warn!(path = %path.display(), %error, "temporary entry left behind");
            }
        }
    }

    /// Leaves `node` out of a copy after a failure.
    fn leave_out(&mut self, node: &Node, reason: String) {
        self.left_out.insert(node.path.clone());
        self.skip(node, reason);
    }

    /// Copies the content of the file `node` to the new file `to`. After a
    /// failure nothing is left at `to`.
    fn copy_file(&mut self, node: &Node, to: &Path) -> Result<io::Result<()>, Stop> {
        let fs = self.fs;
        let bytes_before = self.progress.bytes_done;
        let mut stopped = false;
        let copied = fs
            .copy_file(&node.path, to, &mut |bytes| {
                self.progress.bytes_done += bytes;
                self.controller.progress(&self.progress);
                if self.controller.cancelled() {
                    stopped = true;
                    return ControlFlow::Break(());
                }
                ControlFlow::Continue(())
            })
            .and_then(|()| {
                // The copy must be as long as the source was when it was read.
                let size = fs.info(to)?.size;
                if size == node.info.size {
                    Ok(())
                } else {
                    Err(io::Error::other(format!(
                        "the copy has {size} bytes but the original had {}; it changed while being copied",
                        node.info.size
                    )))
                }
            });
        if copied.is_err() || stopped {
            // Our own partial file. When nothing was created, nothing is removed:
            // the name is a fresh temporary one.
            if let Err(error) = fs.remove_file(to)
                && error.kind() != io::ErrorKind::NotFound
            {
                tracing::warn!(path = %to.display(), %error, "partial copy left behind");
            }
            self.progress.bytes_done = bytes_before;
        }
        if stopped {
            return Err(Stop);
        }
        if copied.is_ok() {
            keep(fs, &node.path, to, &self.bare);
        }
        Ok(copied)
    }

    /// Copies `node` and everything inside it to the new path `to`, recording
    /// each entry it creates. Entries that fail are offered to the controller
    /// and may be left out; the rest is still copied.
    fn copy_tree(
        &mut self,
        node: &Node,
        to: &Path,
        created: &mut Vec<(PathBuf, bool)>,
        durable: bool,
    ) -> Result<(), Stop> {
        if node.info.kind == EntryKind::Directory
            && self.fs.supports_parallel_copy()
            && node.count().0 >= 16
        {
            return self.copy_tree_parallel(node, to, created, durable);
        }
        self.copy_tree_sequential(node, to, created)
    }

    fn copy_tree_sequential(
        &mut self,
        node: &Node,
        to: &Path,
        created: &mut Vec<(PathBuf, bool)>,
    ) -> Result<(), Stop> {
        self.checkpoint(&node.path)?;
        let fs = self.fs;
        let made = match node.info.kind {
            EntryKind::File => self.attempt(&node.path, |engine| engine.copy_file(node, to))?,
            EntryKind::Symlink => self.attempt(&node.path, |_| {
                Ok(fs
                    .read_link(&node.path)
                    .and_then(|link| fs.symlink(&link, to)))
            })?,
            EntryKind::Directory => {
                // Writable by us while it is filled; its own mode comes last.
                self.attempt(&node.path, |_| {
                    Ok(match node.unreadable {
                        Some(kind) => Err(kind.into()),
                        None => fs.create_dir(to, 0o700),
                    })
                })?
            }
            EntryKind::Other => Err("devices, pipes and sockets cannot be copied".to_owned()),
        };
        if let Err(reason) = made {
            self.leave_out(node, reason);
            return Ok(());
        }
        let is_dir = node.info.kind == EntryKind::Directory;
        created.push((to.to_owned(), is_dir));
        if is_dir {
            for child in &node.children {
                if let Some(name) = child.path.file_name() {
                    self.copy_tree_sequential(child, &to.join(name), created)?;
                }
            }
            // Last, so that nothing made inside inherits the access list.
            keep(fs, &node.path, to, &self.bare);
            if let Err(reason) = self.attempt(to, |_| Ok(fs.set_attributes(to, &node.info)))? {
                // A directory whose entries/attributes could not be synced must
                // never authorise deletion of any part of its source tree.
                self.left_out.insert(node.path.clone());
                self.skipped.push(Skipped {
                    path: node.path.clone(),
                    reason: format!(
                        "folder copy could not be synced; its original tree was kept: {reason}"
                    ),
                });
            }
        }
        self.finished(1);
        Ok(())
    }

    /// Copies a directory tree inside its temporary staging folder with
    /// concurrent staged leaf copies and parallel deepest-first unsynced
    /// directory attribute updates. When `durable` is true (cross-filesystem
    /// move or overwrite), issues one [`Fs::sync_filesystem`] durability
    /// barrier before publication (D-011).
    fn copy_tree_parallel<'a>(
        &mut self,
        root: &'a Node,
        to: &Path,
        created: &mut Vec<(PathBuf, bool)>,
        durable: bool,
    ) -> Result<(), Stop> {
        let mut dirs_by_depth: Vec<Vec<(&'a Node, PathBuf)>> = Vec::new();
        let mut files: Vec<(&'a Node, PathBuf)> = Vec::new();
        self.prepare_parallel_copy_dirs(root, to, 0, created, &mut dirs_by_depth, &mut files)?;

        let fs = self.fs;
        if !files.is_empty() {
            let copier = fs.open_staged_copier();
            let copier_ref = copier.as_deref();
            let workers = files.len().min(rayon::current_num_threads().max(1));
            let next_idx = AtomicUsize::new(0);
            let stop = AtomicBool::new(false);
            let merged: Mutex<Vec<(usize, Result<(), io::Error>)>> =
                Mutex::new(Vec::with_capacity(files.len()));
            let (prog_tx, prog_rx) = flume::bounded::<(u64, u64, Option<PathBuf>)>(128);
            let files_ref = &files;
            let next_ref = &next_idx;
            let stop_ref = &stop;
            let merged_ref = &merged;
            let bare = Arc::clone(&self.bare);
            let bare = &*bare;

            let gate = &self.controller.gate();
            // As in `copy_file_run`: never on the shared pool.
            std::thread::scope(|scope| {
                for _ in 0..workers {
                    let tx = prog_tx.clone();
                    scope.spawn(move || {
                        let mut local: Vec<(usize, Result<(), io::Error>)> = Vec::new();
                        let mut pending_bytes = 0u64;
                        let mut pending_items = 0u64;
                        let mut last_path: Option<PathBuf> = None;
                        loop {
                            gate.pass();
                            if stop_ref.load(Ordering::Relaxed) {
                                break;
                            }
                            let idx = next_ref.fetch_add(1, Ordering::Relaxed);
                            let Some((node, dest)) = files_ref.get(idx) else {
                                break;
                            };
                            let mut entry_bytes = 0u64;
                            let copied = {
                                let mut progress_cb = |bytes: u64| {
                                    entry_bytes += bytes;
                                    if entry_bytes >= crate::COPY_STEP as u64 {
                                        let _ = tx.try_send((entry_bytes, 0, None));
                                        entry_bytes = 0;
                                    }
                                    gate.pass();
                                    if stop_ref.load(Ordering::Relaxed) {
                                        ControlFlow::Break(())
                                    } else {
                                        ControlFlow::Continue(())
                                    }
                                };
                                if let Some(copier) = copier_ref {
                                    copier
                                        .copy_file_staged(
                                            &node.path,
                                            dest,
                                            node.info.size,
                                            &mut progress_cb,
                                        )
                                        .map(|_| ())
                                } else {
                                    fs.copy_file(&node.path, dest, &mut progress_cb).and_then(
                                        |()| {
                                            let size = fs.info(dest)?.size;
                                            if size == node.info.size {
                                                Ok(())
                                            } else {
                                                Err(io::Error::other(format!(
                                                    "the copy has {size} bytes but the original had {}; it changed while being copied",
                                                    node.info.size
                                                )))
                                            }
                                        },
                                    )
                                }
                            };
                            match copied {
                                Ok(()) if !stop_ref.load(Ordering::Relaxed) => {
                                    keep(fs, &node.path, dest, bare);
                                    local.push((idx, Ok(())));
                                    pending_bytes += entry_bytes;
                                    pending_items += 1;
                                    if pending_items >= 8 || pending_bytes >= crate::COPY_STEP as u64
                                    {
                                        last_path = Some(node.path.clone());
                                        let _ = tx.try_send((
                                            pending_bytes,
                                            pending_items,
                                            last_path.take(),
                                        ));
                                        pending_bytes = 0;
                                        pending_items = 0;
                                    }
                                }
                                Err(error) if !stop_ref.load(Ordering::Relaxed) => {
                                    Self::remove_temp_file(fs, dest);
                                    local.push((idx, Err(error)));
                                }
                                _ => {
                                    Self::remove_temp_file(fs, dest);
                                    break;
                                }
                            }
                        }
                        if !local.is_empty() {
                            merged_ref
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .extend(local);
                        }
                        if pending_bytes > 0 || pending_items > 0 {
                            let _ = tx.send((pending_bytes, pending_items, last_path));
                        }
                    });
                }
                drop(prog_tx);

                loop {
                    match prog_rx.recv_timeout(Duration::from_millis(20)) {
                        Ok((bytes, items, path)) => {
                            self.progress.bytes_done =
                                self.progress.bytes_done.saturating_add(bytes);
                            self.progress.items_done =
                                self.progress.items_done.saturating_add(items);
                            if let Some(path) = path {
                                self.progress.current = path;
                            }
                            self.controller.progress(&self.progress);
                            if self.controller.cancelled() {
                                stop_ref.store(true, Ordering::Relaxed);
                            }
                        }
                        Err(flume::RecvTimeoutError::Timeout) => {
                            if self.controller.cancelled() {
                                stop_ref.store(true, Ordering::Relaxed);
                            }
                        }
                        Err(flume::RecvTimeoutError::Disconnected) => break,
                    }
                }
            });

            // Record every completed file in `created` (after all directories) so
            // cancellation or rename conflict cleans up files before folders.
            let mut results = merged.into_inner().unwrap_or_else(|e| e.into_inner());
            results.sort_by_key(|(idx, _)| *idx);
            let mut failed_indices = Vec::new();
            for (idx, outcome) in results {
                match outcome {
                    Ok(()) => {
                        created.push((files[idx].1.clone(), false));
                    }
                    Err(error) => {
                        failed_indices.push((idx, error));
                    }
                }
            }
            if stop.load(Ordering::Relaxed) || self.controller.cancelled() {
                return Err(Stop);
            }
            // Route any per-file failures through the normal interactive
            // retry/skip/cancel prompt on the main engine thread.
            for (idx, first_error) in failed_indices {
                let (node, dest) = &files[idx];
                self.checkpoint(&node.path)?;
                let mut err = Some(first_error);
                let recovered = self.attempt(&node.path, |engine| {
                    if let Some(initial) = err.take() {
                        return Ok(Err(initial));
                    }
                    engine.copy_file(node, dest)
                })?;
                match recovered {
                    Ok(()) => {
                        created.push((dest.clone(), false));
                        self.finished(1);
                    }
                    Err(reason) => self.leave_out(node, reason),
                }
            }
        }

        // Apply directory attributes strictly deepest-first without per-directory
        // fsyncs; one `sync_filesystem` barrier below makes the whole tree durable.
        for level in dirs_by_depth.into_iter().rev() {
            if self.controller.cancelled() {
                return Err(Stop);
            }
            for (dir_node, dest) in &level {
                keep(fs, &dir_node.path, dest, &self.bare);
            }
            let failures: Vec<(usize, io::Error)> = if level.len() >= 2 {
                use rayon::prelude::*;
                let mut list: Vec<(usize, io::Error)> = level
                    .par_iter()
                    .enumerate()
                    .filter_map(|(idx, (dir_node, dest))| {
                        fs.set_dir_attributes_unsynced(
                            dest,
                            dir_node.info.mode,
                            Some(dir_node.info.modified_ns),
                        )
                        .err()
                        .map(|error| (idx, error))
                    })
                    .collect();
                list.sort_by_key(|(idx, _)| *idx);
                list
            } else {
                let mut list = Vec::new();
                for (idx, (dir_node, dest)) in level.iter().enumerate() {
                    if let Err(error) = fs.set_dir_attributes_unsynced(
                        dest,
                        dir_node.info.mode,
                        Some(dir_node.info.modified_ns),
                    ) {
                        list.push((idx, error));
                    }
                }
                list
            };
            let succeeded = level.len() - failures.len();
            if succeeded > 0 {
                self.finished(succeeded as u64);
            }
            for (idx, first_error) in failures {
                let (dir_node, dest) = &level[idx];
                let mut err = Some(first_error);
                if let Err(reason) = self.attempt(dest, |_| {
                    if let Some(initial) = err.take() {
                        return Ok(Err(initial));
                    }
                    Ok(fs.set_dir_attributes_unsynced(
                        dest,
                        dir_node.info.mode,
                        Some(dir_node.info.modified_ns),
                    ))
                })? {
                    self.left_out.insert(dir_node.path.clone());
                    self.skipped.push(Skipped {
                        path: dir_node.path.clone(),
                        reason: format!(
                            "folder copy could not be synced; its original tree was kept: {reason}"
                        ),
                    });
                }
                self.finished(1);
            }
        }
        if durable && !created.is_empty() {
            // Sync the destination parent so even a read-only (`0o500`/`0o000`)
            // staged root directory can be made durable without `EACCES`.
            let sync_target = to.parent().unwrap_or(to);
            if let Err(reason) =
                self.attempt(sync_target, |_| Ok(fs.sync_filesystem(sync_target)))?
            {
                self.left_out.insert(root.path.clone());
                self.skipped.push(Skipped {
                    path: root.path.clone(),
                    reason: format!(
                        "folder copy could not be synced; its original tree was kept: {reason}"
                    ),
                });
            }
        }
        Ok(())
    }

    fn prepare_parallel_copy_dirs<'a>(
        &mut self,
        node: &'a Node,
        to: &Path,
        depth: usize,
        created: &mut Vec<(PathBuf, bool)>,
        dirs_by_depth: &mut Vec<Vec<(&'a Node, PathBuf)>>,
        files: &mut Vec<(&'a Node, PathBuf)>,
    ) -> Result<(), Stop> {
        self.checkpoint(&node.path)?;
        let fs = self.fs;
        match node.info.kind {
            EntryKind::Directory => {
                let made = self.attempt(&node.path, |_| {
                    Ok(match node.unreadable {
                        Some(kind) => Err(kind.into()),
                        None => fs.create_dir(to, 0o700),
                    })
                })?;
                if let Err(reason) = made {
                    self.leave_out(node, reason);
                    return Ok(());
                }
                created.push((to.to_owned(), true));
                if dirs_by_depth.len() <= depth {
                    dirs_by_depth.resize_with(depth + 1, Vec::new);
                }
                dirs_by_depth[depth].push((node, to.to_owned()));
                for child in &node.children {
                    if let Some(name) = child.path.file_name() {
                        self.prepare_parallel_copy_dirs(
                            child,
                            &to.join(name),
                            depth + 1,
                            created,
                            dirs_by_depth,
                            files,
                        )?;
                    }
                }
            }
            EntryKind::File => {
                files.push((node, to.to_owned()));
            }
            EntryKind::Symlink => {
                let made = self.attempt(&node.path, |_| {
                    Ok(fs
                        .read_link(&node.path)
                        .and_then(|link| fs.symlink(&link, to)))
                })?;
                match made {
                    Ok(()) => {
                        created.push((to.to_owned(), false));
                        self.finished(1);
                    }
                    Err(reason) => self.leave_out(node, reason),
                }
            }
            EntryKind::Other => {
                self.leave_out(
                    node,
                    "devices, pipes and sockets cannot be copied".to_owned(),
                );
            }
        }
        Ok(())
    }

    /// Moves `node` to `target`: by renaming, or across filesystems by copying
    /// and then removing the source.
    fn move_entry(
        &mut self,
        node: &Node,
        target: &Path,
        replace: bool,
    ) -> Result<io::Result<Placed>, Stop> {
        let renamed = if replace {
            self.fs.rename_over(&node.path, target)
        } else {
            self.fs.rename_new(&node.path, target)
        };
        match renamed {
            Ok(()) => {
                if replace {
                    self.changes.push(Change::Replaced {
                        path: target.to_owned(),
                    });
                }
                if let Ok(info) = self.fs.info(target) {
                    self.changes.push(Change::Moved {
                        from: node.path.clone(),
                        to: target.to_owned(),
                        info,
                    });
                }
                self.finished(1);
                return Ok(Ok(Placed::Done));
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && !replace => {
                return Ok(Ok(Placed::NameTaken));
            }
            Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {}
            Err(error) => return Ok(Err(error)),
        }

        // Another filesystem: copy everything, then remove the source.
        let scanned = match self.scan(node.path.clone()) {
            Ok(scanned) => scanned,
            Err(error) => return Ok(Err(error)),
        };
        let into = target.parent().unwrap_or_else(|| Path::new("."));
        if let Err(full) = self.fits(std::slice::from_ref(&scanned), into) {
            return Ok(Err(io::Error::new(io::ErrorKind::StorageFull, full)));
        }
        let (items, bytes) = scanned.count();
        self.progress.items_total += items - 1;
        self.progress.bytes_total += bytes;
        match self.copy_entry(&scanned, target, replace, true)? {
            Ok(Placed::Done) => {}
            other => {
                self.progress.items_total -= items - 1;
                self.progress.bytes_total -= bytes;
                return Ok(other);
            }
        }
        // Publication has happened. Retry only its sync, never the copy or
        // replacement: both visible copies must survive a late sync failure.
        let parent = target.parent().unwrap_or_else(|| Path::new("."));
        let fs = self.fs;
        if let Err(reason) = self.attempt(parent, |_| Ok(fs.sync_directory(parent)))? {
            self.skipped.push(Skipped {
                path: node.path.clone(),
                reason: format!("copy is visible, but its directory could not be synced; the original was kept: {reason}"),
            });
            return Ok(Ok(Placed::Done));
        }
        // In the record of changes it is a move, not a copy.
        self.changes
            .retain(|change| !matches!(change, Change::Copied { to, .. } if to == target));
        if self.remove_source(&scanned) {
            if let Ok(info) = self.fs.info(target) {
                self.changes.push(Change::Moved {
                    from: node.path.clone(),
                    to: target.to_owned(),
                    info,
                });
            }
            let parent = node.path.parent().unwrap_or_else(|| Path::new("."));
            if let Err(reason) = self.attempt(parent, |_| Ok(fs.sync_directory(parent)))? {
                self.skipped.push(Skipped {
                    path: node.path.clone(),
                    reason: format!(
                        "move is visible, but source removal could not be synced: {reason}"
                    ),
                });
            }
        } else {
            self.changes.push(Change::PartlyMoved {
                from: node.path.clone(),
                to: target.to_owned(),
            });
        }
        Ok(Ok(Placed::Done))
    }

    /// Removes a source tree whose copy is in place and says whether all of it
    /// went. An entry that was not copied, or that changed since it was read,
    /// is kept, and so are the folders above it.
    fn remove_source(&mut self, node: &Node) -> bool {
        if self.left_out.contains(&node.path) {
            return false;
        }
        let is_dir = node.info.kind == EntryKind::Directory;
        let mut children_gone = true;
        for child in &node.children {
            children_gone &= self.remove_source(child);
        }
        if !children_gone {
            return false;
        }
        let removed = match self.fs.info(&node.path) {
            Ok(info) if is_dir || info == node.info => {
                if is_dir {
                    self.fs.remove_dir(&node.path)
                } else {
                    self.fs.remove_file(&node.path)
                }
            }
            Ok(_) => Err(io::Error::other("it changed while it was being moved")),
            Err(error) => Err(error),
        };
        match removed {
            Ok(()) => true,
            Err(error) => {
                self.skipped.push(Skipped {
                    path: node.path.clone(),
                    reason: format!("copied, but the original was kept: {error}"),
                });
                false
            }
        }
    }
}

/// Sequentially scans a tree starting from an already-read `info`.
fn scan_node_sequential(fs: &dyn Fs, path: PathBuf, info: FileInfo) -> Node {
    let mut node = Node {
        path,
        info,
        children: Vec::new(),
        unreadable: None,
    };
    if info.kind != EntryKind::Directory {
        return node;
    }
    let listed = fs.read_dir(&node.path).and_then(|entries| {
        entries
            .map(|entry| {
                let child_path = node.path.join(OsStr::from_bytes(&entry?.name));
                let child_info = fs.info(&child_path)?;
                Ok(scan_node_sequential(fs, child_path, child_info))
            })
            .collect::<io::Result<Vec<_>>>()
    });
    match listed {
        Ok(children) => node.children = children,
        Err(error) => node.unreadable = Some(error.kind()),
    }
    node
}

/// Scans a tree using `Fs::read_dir_info` and parallel subdirectory recursion
/// when a directory has at least two direct child directories.
fn scan_node_parallel(fs: &dyn Fs, path: PathBuf, info: FileInfo) -> Node {
    if info.kind != EntryKind::Directory {
        return Node {
            path,
            info,
            children: Vec::new(),
            unreadable: None,
        };
    }
    let entries = match fs.read_dir_info(&path) {
        Some(Ok(entries)) => entries,
        Some(Err(error)) => {
            return Node {
                path,
                info,
                children: Vec::new(),
                unreadable: Some(error.kind()),
            };
        }
        None => return scan_node_sequential(fs, path, info),
    };
    let mut children: Vec<Node> = entries
        .into_iter()
        .map(|(name, child_info)| Node {
            path: path.join(OsStr::from_bytes(&name)),
            info: child_info,
            children: Vec::new(),
            unreadable: None,
        })
        .collect();
    let dir_count = children
        .iter()
        .filter(|child| child.info.kind == EntryKind::Directory)
        .count();
    if dir_count >= 2 {
        use rayon::prelude::*;
        children.par_iter_mut().for_each(|child| {
            if child.info.kind == EntryKind::Directory {
                let scanned = scan_node_parallel(fs, child.path.clone(), child.info);
                *child = scanned;
            }
        });
    } else {
        for child in &mut children {
            if child.info.kind == EntryKind::Directory {
                let scanned = scan_node_parallel(fs, child.path.clone(), child.info);
                *child = scanned;
            }
        }
    }
    Node {
        path,
        info,
        children,
        unreadable: None,
    }
}

/// Result of trying to put an entry under its final name.
enum Placed {
    Done,
    /// The name was taken between the check and the rename.
    NameTaken,
    /// The entry was left out after a failure, which is already recorded.
    LeftOut,
}

mod archive;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod archive_tests;
mod batch;
#[cfg(any(test, feature = "test-support"))]
pub mod faults;
mod pause;
mod undo;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod undo_tests;
mod worker;

pub use archive::{ArchiveMember, Layout};
pub use pause::{Gate, can_pause};
pub use undo::{History, Record, UndoError, UndoFailure, kept, undo, undoable};
pub use worker::{Finished, OpEvent, OpId, Operations, PROGRESS_INTERVAL};
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
