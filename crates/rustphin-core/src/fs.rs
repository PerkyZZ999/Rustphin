//! The filesystem as the core sees it, behind a trait so tests can substitute it.

use std::{
    collections::HashMap,
    ffi::OsStr,
    fs,
    io::{self, Read, Write},
    ops::ControlFlow,
    os::unix::{
        ffi::OsStrExt as _,
        fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    },
    path::{Path, PathBuf},
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, Ordering},
    },
};

use crate::{CHUNK_LEN, Chunk, EntryKind};

/// One directory entry as returned by a listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawEntry {
    /// File name as raw bytes.
    pub name: Vec<u8>,
    /// Kind, without following symbolic links.
    pub kind: EntryKind,
}

/// Details of an entry that cost a separate system call to learn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Metadata {
    /// When it was made, in seconds since the Unix epoch, or
    /// [`UNKNOWN_TIME`] where the filesystem does not record it.
    pub created: i64,
    /// Last access, in seconds since the Unix epoch, or [`UNKNOWN_TIME`].
    pub accessed: i64,
    /// Permission bits, or [`UNKNOWN_ID`].
    pub mode: u32,
    /// The owner's number, or [`UNKNOWN_ID`].
    pub uid: u32,
    /// The group's number, or [`UNKNOWN_ID`].
    pub gid: u32,
    /// Size in bytes. For a symbolic link, the size of what it points to.
    pub size: u64,
    /// Last modification, in seconds since the Unix epoch.
    pub modified: i64,
}

/// A time that is not known. Not an `Option`: there are three for each of
/// 500,000 entries (R-101).
pub const UNKNOWN_TIME: i64 = i64::MIN;
/// An account number or a mode that is not known; `(uid_t)-1` is no account.
pub const UNKNOWN_ID: u32 = u32::MAX;

impl Default for Metadata {
    /// Nothing known.
    fn default() -> Self {
        Self {
            created: UNKNOWN_TIME,
            accessed: UNKNOWN_TIME,
            mode: UNKNOWN_ID,
            uid: UNKNOWN_ID,
            gid: UNKNOWN_ID,
            size: 0,
            modified: 0,
        }
    }
}

impl Metadata {
    /// What `read` says of an entry of `size` bytes.
    fn of(read: &fs::Metadata, size: u64) -> Self {
        Self {
            created: read
                .created()
                .ok()
                .and_then(|made| made.duration_since(std::time::UNIX_EPOCH).ok())
                .and_then(|since| i64::try_from(since.as_secs()).ok())
                .unwrap_or(UNKNOWN_TIME),
            accessed: read.atime(),
            mode: crate::permission_bits(read.mode()),
            uid: read.uid(),
            gid: read.gid(),
            size,
            modified: read.mtime(),
        }
    }
}

/// What an entry is right now, without following symbolic links. Two readings
/// that compare equal mean the entry has not been replaced or rewritten in
/// between, as far as the filesystem can tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileInfo {
    /// Kind of the entry itself; a symbolic link reports [`EntryKind::Symlink`].
    pub kind: EntryKind,
    /// Size in bytes.
    pub size: u64,
    /// Last modification, in nanoseconds since the Unix epoch.
    pub modified_ns: i128,
    /// Device the entry lives on.
    pub device: u64,
    /// Inode number.
    pub inode: u64,
    /// Permission bits.
    pub mode: u32,
}

impl From<&fs::Metadata> for FileInfo {
    fn from(metadata: &fs::Metadata) -> Self {
        let file_type = metadata.file_type();
        Self {
            kind: if file_type.is_dir() {
                EntryKind::Directory
            } else if file_type.is_file() {
                EntryKind::File
            } else if file_type.is_symlink() {
                EntryKind::Symlink
            } else {
                EntryKind::Other
            },
            size: metadata.len(),
            modified_ns: i128::from(metadata.mtime()) * 1_000_000_000
                + i128::from(metadata.mtime_nsec()),
            device: metadata.dev(),
            inode: metadata.ino(),
            mode: metadata.mode() & 0o7777,
        }
    }
}

/// Bytes copied per step of [`Fs::copy_file`]; progress is reported, and
/// cancellation checked, once per step.
pub const COPY_STEP: usize = 4 * 1024 * 1024;

/// A file open for reading with seeking: an archive being read.
pub trait ReadSeek: io::Read + io::Seek + Send {}
impl<T: io::Read + io::Seek + Send> ReadSeek for T {}

/// A new file being written: an archive being made, or an entry being
/// extracted.
pub trait NewFile: io::Write + io::Seek + Send {
    /// Syncs the content to the disk; the file is complete after this.
    fn finish(self: Box<Self>) -> io::Result<()>;

    /// Sets the file's modification time, in nanoseconds since the Unix epoch,
    /// while the descriptor is still open. Returns [`io::ErrorKind::Unsupported`]
    /// when this file cannot update times directly.
    fn set_modified(&mut self, _modified_ns: i128) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Finishes writing without forcing an `fsync` barrier, for files staged
    /// inside a hidden temporary folder published atomically afterwards.
    fn finish_unsynced(self: Box<Self>) -> io::Result<()> {
        self.finish()
    }
}

impl NewFile for fs::File {
    fn finish(self: Box<Self>) -> io::Result<()> {
        self.sync_all()
    }

    fn set_modified(&mut self, modified_ns: i128) -> io::Result<()> {
        let times = modification_times(modified_ns);
        Ok(rustix::fs::futimens(&*self, &times)?)
    }

    fn finish_unsynced(self: Box<Self>) -> io::Result<()> {
        Ok(())
    }
}

/// Lock-free handle for creating regular files directly inside one open
/// directory descriptor without path traversal or cache locking.
pub trait DirSink: Send + Sync {
    /// Creates a new regular file `name` inside this directory, writes `data`,
    /// and applies `modified` (seconds since Unix epoch) without forcing `fsync`.
    fn write_new_file_unsynced(
        &self,
        name: &[u8],
        mode: u32,
        modified: Option<i64>,
        data: &[u8],
    ) -> io::Result<()>;
}

/// Fast relative file writer bound to a staged extraction root directory,
/// caching open directory descriptors so parallel extraction threads issue
/// single-component `openat` syscalls instead of walking deep absolute paths.
pub trait DirWriter: Send + Sync {
    /// Creates a new regular file `name` directly under `rel_parent` (relative
    /// to the writer's root, which must already exist), writes `data`, and
    /// applies `modified` (seconds since Unix epoch) without forcing `fsync`.
    fn write_new_file_unsynced(
        &self,
        rel_parent: &Path,
        name: &[u8],
        mode: u32,
        modified: Option<i64>,
        data: &[u8],
    ) -> io::Result<()>;

    /// Opens a lock-free handle for creating files directly inside `rel_parent`
    /// (relative to the writer's root). Returns `Ok(None)` when the writer has no
    /// direct sink or wants the caller to use [`Self::write_new_file_unsynced`].
    fn open_dir_sink(&self, _rel_parent: &Path) -> io::Result<Option<Arc<dyn DirSink>>> {
        Ok(None)
    }
}

/// Positional reader for concurrent random-access reads of a regular file
/// without sharing a seek cursor or reopening descriptors on every worker.
pub trait Pread: Send + Sync {
    /// Total byte length of the regular file.
    fn len(&self) -> u64;

    /// Whether the file is empty.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Reads up to `buf.len()` bytes starting at `offset`, returning how many
    /// bytes were read (`0` at or past EOF).
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize>;

    /// Reads exactly `buf.len()` bytes starting at `offset`, retrying
    /// [`io::ErrorKind::Interrupted`] and failing with
    /// [`io::ErrorKind::UnexpectedEof`] on a short read.
    fn read_exact_at(&self, mut offset: u64, mut buf: &mut [u8]) -> io::Result<()> {
        while !buf.is_empty() {
            match self.read_at(offset, buf) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "failed to fill whole buffer",
                    ));
                }
                Ok(n) => {
                    offset = offset.saturating_add(n as u64);
                    buf = &mut buf[n..];
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

/// Batch metadata reader bound to an open directory descriptor, so detail
/// loading avoids per-entry `PathBuf` allocations and full path traversal.
pub trait DirMetadata: Send + Sync {
    /// Reads metadata for the direct child `name` whose listed kind was `kind`,
    /// matching [`Fs::metadata`] semantics (following symlinks, reporting `0 B`
    /// for dangling symlinks).
    fn metadata_of(&self, name: &[u8], kind: EntryKind) -> io::Result<Metadata>;
}

/// Fast file copier for temporary staging folders, caching open directory
/// descriptors and skipping per-file `fsync` barriers so the caller can issue
/// one [`Fs::sync_filesystem`] call after staging a batch of files.
pub trait StagedCopier: Send + Sync {
    /// Copies the regular file `from` to the new file `to`, preserving its
    /// permission bits and nanosecond modification time, verifying on the open
    /// destination handle that its length equals `expected_size`, and returning
    /// the destination's [`FileInfo`].
    ///
    /// Does not call `sync_all` on `to`. Fails with
    /// [`io::ErrorKind::AlreadyExists`] when `to` exists and with
    /// [`io::ErrorKind::Interrupted`] when `progress` returns
    /// [`ControlFlow::Break`]. After any error `to` may exist with partial
    /// content; the caller removes it.
    fn copy_file_staged(
        &self,
        from: &Path,
        to: &Path,
        expected_size: u64,
        progress: &mut dyn FnMut(u64) -> ControlFlow<()>,
    ) -> io::Result<FileInfo>;
}

/// One direct child name (as raw bytes) paired with its `lstat`-equivalent
/// [`FileInfo`], returned by [`Fs::read_dir_info`].
pub type DirEntryInfo = (Vec<u8>, FileInfo);

/// Result of [`Fs::remove_leaves_in_dir`].
#[derive(Debug)]
pub struct RemovedLeaves {
    /// Number of entries actually removed.
    pub removed: usize,
    /// `(index, error)` pairs for entries that could not be removed.
    pub failed: Vec<(usize, io::Error)>,
    /// True when removal ended early because the caller's stop flag was set.
    pub stopped: bool,
}

/// Filesystem access used by the core.
///
/// The methods that change the filesystem are deliberately small steps, so a
/// test can make any one of them fail and inspect what is left behind. None of
/// them follows a symbolic link in the last path component, and none replaces
/// an existing entry except [`Fs::rename_over`].
///
/// A filesystem that cannot be changed keeps the default implementations of
/// the changing methods, which fail with [`io::ErrorKind::Unsupported`].
pub trait Fs: Send + Sync + 'static {
    /// Lists a directory. Entries arrive in filesystem order; "." and ".." are omitted.
    fn read_dir(
        &self,
        path: &Path,
    ) -> io::Result<Box<dyn Iterator<Item = io::Result<RawEntry>> + '_>>;

    /// Streams directory entries directly into [`Chunk`] buffers of up to
    /// [`CHUNK_LEN`] entries, invoking `on_chunk` for each completed chunk and
    /// stopping early if `should_stop()` becomes true. Returns the number of
    /// unreadable entries skipped.
    ///
    /// The default implementation reads through [`Self::read_dir`]. [`RealFs`]
    /// overrides this to write straight from `getdents64` into [`Chunk`] with
    /// zero per-entry heap allocations.
    fn read_dir_chunks(
        &self,
        path: &Path,
        should_stop: &dyn Fn() -> bool,
        on_chunk: &mut dyn FnMut(Chunk),
    ) -> io::Result<usize> {
        let entries = self.read_dir(path)?;
        let mut chunk = Chunk::default();
        let mut skipped = 0usize;
        for (count, entry) in entries.enumerate() {
            if count.is_multiple_of(512) && should_stop() {
                return Ok(skipped);
            }
            let Ok(entry) = entry else {
                skipped += 1;
                continue;
            };
            let container = match entry.kind {
                EntryKind::Directory => true,
                EntryKind::Symlink => self.is_dir(&path.join(OsStr::from_bytes(&entry.name))),
                EntryKind::File | EntryKind::Other => false,
            };
            chunk.push(&entry.name, entry.kind, container);
            if entry.kind == EntryKind::Symlink
                && let Ok(target) = self.read_link(&path.join(OsStr::from_bytes(&entry.name)))
                && let Some(target_name) = target.file_name()
            {
                chunk.set_link_target(target_name.as_bytes());
            }
            if chunk.len() == CHUNK_LEN {
                on_chunk(std::mem::replace(
                    &mut chunk,
                    Chunk::with_capacity(CHUNK_LEN),
                ));
            }
        }
        if !chunk.is_empty() && !should_stop() {
            on_chunk(chunk);
        }
        Ok(skipped)
    }

    /// Whether `path`, following symbolic links, is a directory.
    fn is_dir(&self, path: &Path) -> bool;

    /// Reads the details of `path`, following symbolic links. A link whose
    /// target is missing reports the link itself.
    fn metadata(&self, path: &Path) -> io::Result<Metadata>;

    /// Optionally opens `path` for fast relative `statx`/`statat` metadata
    /// lookups during batch detail loading.
    fn open_dir_metadata(&self, _path: &Path) -> Option<Box<dyn DirMetadata>> {
        None
    }

    /// Optionally opens a staged extraction root for fast `openat`-based
    /// relative file writes across parallel worker threads.
    fn open_dir_writer(&self, _root: &Path) -> Option<Box<dyn DirWriter>> {
        None
    }

    /// Optionally opens a staged file copier that caches directory descriptors
    /// and defers durability to a single [`Self::sync_filesystem`] call.
    fn open_staged_copier(&self) -> Option<Box<dyn StagedCopier>> {
        None
    }

    /// Reads a directory's direct children together with their `lstat`-equivalent
    /// [`FileInfo`], without following symlinks. Returns `None` if this
    /// filesystem has no combined fast path.
    fn read_dir_info(&self, _path: &Path) -> Option<io::Result<Vec<DirEntryInfo>>> {
        None
    }

    /// Removes direct non-directory children `names` inside `dir` using a single
    /// open directory descriptor, stopping early if `stop` becomes true.
    /// Returns `None` if this filesystem has no batched unlink path.
    fn remove_leaves_in_dir(
        &self,
        _dir: &Path,
        _names: &[&[u8]],
        _stop: &AtomicBool,
    ) -> Option<io::Result<RemovedLeaves>> {
        None
    }

    /// Recursively removes `path` and everything beneath it using
    /// directory-relative syscalls without following symbolic links. Returns
    /// `true` if the fast path handled removal (ignoring errors, as temporary
    /// cleanup does), or `false` if the caller should fall back to its generic
    /// removal loop.
    fn remove_dir_all_fast(&self, _path: &Path) -> bool {
        false
    }

    /// Whether staged copies, tree scans and leaf deletions may run
    /// concurrently and defer durability to a single [`Self::sync_filesystem`]
    /// barrier before publication (D-011).
    fn supports_parallel_copy(&self) -> bool {
        false
    }

    /// Calls `on_change` whenever something directly inside the directory
    /// `path` is created, removed, renamed or modified, or the directory itself
    /// goes away. Calls may come in bursts and from any thread. Watching stops
    /// when the returned guard is dropped.
    fn watch(&self, path: &Path, on_change: Box<dyn Fn() + Send + Sync>) -> io::Result<WatchGuard>;

    /// Describes the entry at `path` itself.
    fn info(&self, _path: &Path) -> io::Result<FileInfo> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Creates a directory with the given permission bits. Fails with
    /// [`io::ErrorKind::AlreadyExists`] when something is there.
    fn create_dir(&self, _path: &Path, _mode: u32) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Creates an empty file. Fails with [`io::ErrorKind::AlreadyExists`]
    /// when something is there.
    fn create_file(&self, _path: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Copies the regular file `from` to the new file `to`, with its
    /// permission bits and modification time, syncing its content and attributes
    /// before returning success. This does not sync the containing directory.
    /// Fails with
    /// [`io::ErrorKind::AlreadyExists`] when `to` exists.
    ///
    /// `progress` is called with the number of bytes copied since its last
    /// call. When it breaks, copying stops with [`io::ErrorKind::Interrupted`].
    /// After any error `to` may exist with partial content; the caller removes it.
    fn copy_file(
        &self,
        _from: &Path,
        _to: &Path,
        _progress: &mut dyn FnMut(u64) -> ControlFlow<()>,
    ) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Reads where the symbolic link `path` points.
    fn read_link(&self, _path: &Path) -> io::Result<PathBuf> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Creates the symbolic link `link` pointing to `target`. Fails with
    /// [`io::ErrorKind::AlreadyExists`] when something is there.
    fn symlink(&self, _target: &Path, _link: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Renames `from` to `to` in one step. Fails with
    /// [`io::ErrorKind::AlreadyExists`] when `to` exists and with
    /// [`io::ErrorKind::CrossesDevices`] when they are on different filesystems.
    fn rename_new(&self, _from: &Path, _to: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Renames `from` to `to` in one step, replacing `to` if it exists.
    fn rename_over(&self, _from: &Path, _to: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Removes a file, symbolic link or other non-directory entry.
    fn remove_file(&self, _path: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Removes an empty directory.
    fn remove_dir(&self, _path: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Syncs a directory's metadata and entries, refusing a final-component link.
    /// Unsupported directory syncing is an error, not a successful durability claim.
    fn sync_directory(&self, _path: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Gives `path` the permission bits and modification time in `info`.
    /// For a directory, syncs it through a handle opened before changing modes.
    fn set_attributes(&self, _path: &Path, _info: &FileInfo) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// The extended attribute `name` of the entry itself, never of what a
    /// link points to. `None` when it has none, or the drive stores none.
    fn attribute(&self, _path: &Path, _name: &str) -> io::Result<Option<Vec<u8>>> {
        Ok(None)
    }

    /// Sets the extended attribute `name` of the entry, or removes it.
    fn set_attribute(&self, _path: &Path, _name: &str, _value: Option<&[u8]>) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Gives the copy `to` the extended attributes of the user and the access
    /// lists (ACLs) of `from`, such as Dolphin's tags. Returns false when some
    /// could not be kept, as on a drive that stores none; the copy is good all
    /// the same. Follows no link. What it sets is on the disk when it returns.
    fn keep_attributes(&self, _from: &Path, _to: &Path) -> bool {
        true
    }

    /// Sets a staged directory's permission bits and optional modification
    /// time (nanoseconds since Unix epoch) without forcing a per-directory
    /// `fsync` barrier.
    fn set_dir_attributes_unsynced(
        &self,
        path: &Path,
        mode: u32,
        modified_ns: Option<i128>,
    ) -> io::Result<()> {
        let info = self.info(path)?;
        self.set_attributes(
            path,
            &FileInfo {
                mode,
                modified_ns: modified_ns.unwrap_or(info.modified_ns),
                ..info
            },
        )
    }

    /// Ensures staged data on the filesystem holding `path` is durable on disk.
    fn sync_filesystem(&self, path: &Path) -> io::Result<()> {
        self.sync_directory(path)
    }

    /// Opens the regular file `path` for reading, with seeking.
    fn open_read(&self, _path: &Path) -> io::Result<Box<dyn ReadSeek>> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Optionally opens the regular file `path` for concurrent positional
    /// reads (`pread`) without sharing a seek cursor.
    fn open_pread(&self, _path: &Path) -> Option<io::Result<Arc<dyn Pread>>> {
        None
    }

    /// Creates the new file `path` with permission bits `mode` (less the
    /// umask) for writing. Fails with [`io::ErrorKind::AlreadyExists`] when
    /// something is there. Its content is on the disk only after
    /// [`NewFile::finish`]; after an error the caller removes it.
    fn create_new_file(&self, _path: &Path, _mode: u32) -> io::Result<Box<dyn NewFile>> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Bytes free for this user on the filesystem holding `path`.
    fn free_space(&self, _path: &Path) -> io::Result<u64> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// The bytes that the file at `path` holds on the disk: fewer than its
    /// size when it has holes.
    fn held(&self, path: &Path) -> io::Result<u64> {
        self.info(path).map(|info| info.size)
    }

    /// Whether `a` and `b` are on the same storage, so that a copy between
    /// them may share its blocks. Two subvolumes of one Btrfs are.
    fn same_storage(&self, a: &Path, b: &Path) -> bool {
        matches!((self.info(a), self.info(b)), (Ok(a), Ok(b)) if a.device == b.device)
    }

    /// Reads a whole small file, such as a trash record.
    fn read(&self, _path: &Path) -> io::Result<Vec<u8>> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Reads at most `limit` bytes of a regular file, refusing links and larger files.
    fn read_bounded(&self, _path: &Path, _limit: usize) -> io::Result<Vec<u8>> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Holds an exclusive advisory lock on a directory until the guard is dropped.
    /// Fails immediately if another batch operation holds the lock.
    fn lock_directory(&self, _path: &Path) -> io::Result<Box<dyn Send>> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Creates a private file `path` with `content` and syncs it. Fails with
    /// [`io::ErrorKind::AlreadyExists`] when something is there.
    fn write_new(&self, _path: &Path, _content: &[u8]) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// As [`Self::write_new`], but may leave the sync to one
    /// [`Self::sync_filesystem`] for many files.
    fn write_new_unsynced(&self, path: &Path, content: &[u8]) -> io::Result<()> {
        self.write_new(path, content)
    }

    /// Creates the file `path` with `content`, with the permissions any new
    /// file of the user gets, and syncs it. Fails with
    /// [`io::ErrorKind::AlreadyExists`] when something is there.
    fn create_file_with(&self, _path: &Path, _content: &[u8]) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Sets the permission bits of `path`. Other attributes are left as they are.
    fn set_mode(&self, _path: &Path, _mode: u32) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// The id of the group that owns `path` (following a link, as
    /// [`Fs::set_group`] does).
    fn group(&self, _path: &Path) -> io::Result<u32> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Gives `path` to the group with id `group`; the owner stays.
    fn set_group(&self, _path: &Path, _group: u32) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// Keeps a [`Fs::watch`] alive; dropping it ends the watch.
pub type WatchGuard = Box<dyn Send>;

/// The real filesystem.
#[derive(Debug, Clone, Copy, Default)]
pub struct RealFs;

/// The longest path that the kernel takes in one call, less room for the
/// start that [`reach`] puts before it.
const LONG_PATH: usize = 4000;

/// The most folders above an entry that a path may have. Below them, trees
/// are read and removed by recursion, which needs stack for each level.
const DEEPEST: usize = 2048;

/// A path that the kernel can take, with the open folder that it starts at.
struct Reached<'a> {
    path: std::borrow::Cow<'a, Path>,
    _start: Option<rustix::fd::OwnedFd>,
}

impl std::ops::Deref for Reached<'_> {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.path
    }
}

/// `path` as the kernel takes it. One of 4,096 bytes or more is refused, so
/// the folders on its way are opened in steps and the rest starts at the
/// last of them (F-23).
fn reach(path: &Path) -> io::Result<Reached<'_>> {
    use rustix::{
        fd::AsRawFd as _,
        fs::{CWD, Mode, OFlags, openat},
    };
    if path.as_os_str().len() < LONG_PATH || path.components().count() > DEEPEST {
        return Ok(Reached {
            path: path.into(),
            _start: None,
        });
    }
    let mut start: Option<rustix::fd::OwnedFd> = None;
    let mut rest = PathBuf::new();
    for part in path.components() {
        if rest.as_os_str().len() + part.as_os_str().len() >= LONG_PATH {
            let flags = OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC;
            start = Some(match &start {
                Some(from) => openat(from, &rest, flags, Mode::empty())?,
                None => openat(CWD, &rest, flags, Mode::empty())?,
            });
            rest = PathBuf::new();
        }
        rest.push(part);
    }
    let from = start.as_ref().map_or(0, |fd| fd.as_raw_fd());
    Ok(Reached {
        path: Path::new(&format!("/proc/self/fd/{from}"))
            .join(rest)
            .into(),
        _start: start,
    })
}

impl Fs for RealFs {
    fn read_dir(
        &self,
        path: &Path,
    ) -> io::Result<Box<dyn Iterator<Item = io::Result<RawEntry>> + '_>> {
        let path = &*reach(path)?;
        let dir_fd = rustix::fs::open(
            path,
            rustix::fs::OFlags::RDONLY
                | rustix::fs::OFlags::DIRECTORY
                | rustix::fs::OFlags::CLOEXEC,
            rustix::fs::Mode::empty(),
        )?;
        Ok(Box::new(FastReadDir::new(dir_fd)))
    }

    fn read_dir_chunks(
        &self,
        path: &Path,
        should_stop: &dyn Fn() -> bool,
        on_chunk: &mut dyn FnMut(Chunk),
    ) -> io::Result<usize> {
        use rustix::fs::{AtFlags, FileType, Mode, OFlags, RawDir, open, readlinkat, statat};
        let path = &*reach(path)?;

        let dir_fd = open(
            path,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )?;
        let mut buf: Vec<u8> = Vec::with_capacity(256 * 1024);
        let mut raw = RawDir::new(&dir_fd, buf.spare_capacity_mut());
        let mut chunk = Chunk::default();
        let mut skipped = 0usize;
        let mut link_buf = Vec::new();
        let mut count = 0usize;
        while let Some(entry) = raw.next() {
            if count.is_multiple_of(512) && should_stop() {
                return Ok(skipped);
            }
            count += 1;
            let Ok(entry) = entry else {
                skipped += 1;
                continue;
            };
            let c_name = entry.file_name();
            let bytes = c_name.to_bytes();
            if bytes == b"." || bytes == b".." {
                continue;
            }
            let kind = match entry.file_type() {
                FileType::Directory => EntryKind::Directory,
                FileType::RegularFile => EntryKind::File,
                FileType::Symlink => EntryKind::Symlink,
                FileType::Unknown => match statat(&dir_fd, c_name, AtFlags::SYMLINK_NOFOLLOW) {
                    Ok(st) => match FileType::from_raw_mode(st.st_mode) {
                        FileType::Directory => EntryKind::Directory,
                        FileType::RegularFile => EntryKind::File,
                        FileType::Symlink => EntryKind::Symlink,
                        _ => EntryKind::Other,
                    },
                    Err(_) => EntryKind::Other,
                },
                _ => EntryKind::Other,
            };
            let container = match kind {
                EntryKind::Directory => true,
                EntryKind::Symlink => statat(&dir_fd, c_name, AtFlags::empty())
                    .is_ok_and(|st| FileType::from_raw_mode(st.st_mode) == FileType::Directory),
                EntryKind::File | EntryKind::Other => false,
            };
            chunk.push(bytes, kind, container);
            if kind == EntryKind::Symlink {
                let reuse = std::mem::take(&mut link_buf);
                if let Ok(target) = readlinkat(&dir_fd, c_name, reuse) {
                    if let Some(target_name) =
                        Path::new(OsStr::from_bytes(target.as_bytes())).file_name()
                    {
                        chunk.set_link_target(target_name.as_bytes());
                    }
                    link_buf = target.into_bytes();
                }
            }
            if chunk.len() == CHUNK_LEN {
                on_chunk(std::mem::replace(
                    &mut chunk,
                    Chunk::with_capacity(CHUNK_LEN),
                ));
            }
        }
        if !chunk.is_empty() && !should_stop() {
            on_chunk(chunk);
        }
        Ok(skipped)
    }

    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn metadata(&self, path: &Path) -> io::Result<Metadata> {
        let path = &*reach(path)?;
        if let Ok(metadata) = fs::metadata(path) {
            return Ok(Metadata::of(&metadata, metadata.len()));
        }
        // A link whose target is missing has no size of its own to show;
        // Dolphin shows 0 B rather than the length of the link text.
        let link = fs::symlink_metadata(path)?;
        let size = if link.file_type().is_symlink() {
            0
        } else {
            link.len()
        };
        Ok(Metadata::of(&link, size))
    }

    fn open_dir_metadata(&self, path: &Path) -> Option<Box<dyn DirMetadata>> {
        let path = &*reach(path).ok()?;
        let dir_fd = rustix::fs::open(
            path,
            rustix::fs::OFlags::RDONLY
                | rustix::fs::OFlags::DIRECTORY
                | rustix::fs::OFlags::CLOEXEC,
            rustix::fs::Mode::empty(),
        )
        .ok()?;
        Some(Box::new(RealDirMetadata(dir_fd)))
    }

    fn open_dir_writer(&self, root: &Path) -> Option<Box<dyn DirWriter>> {
        let root_fd = rustix::fs::open(
            root,
            rustix::fs::OFlags::RDONLY
                | rustix::fs::OFlags::DIRECTORY
                | rustix::fs::OFlags::NOFOLLOW
                | rustix::fs::OFlags::CLOEXEC,
            rustix::fs::Mode::empty(),
        )
        .ok()?;
        let mut dirs = HashMap::new();
        dirs.insert(PathBuf::new(), Arc::new(root_fd));
        Some(Box::new(RealDirWriter {
            root: root.to_path_buf(),
            dirs: RwLock::new(dirs),
        }))
    }

    fn open_staged_copier(&self) -> Option<Box<dyn StagedCopier>> {
        Some(Box::new(RealStagedCopier::default()))
    }

    fn read_dir_info(&self, path: &Path) -> Option<io::Result<Vec<DirEntryInfo>>> {
        Some(reach(path).and_then(|path| read_dir_info_real(&path)))
    }

    fn remove_leaves_in_dir(
        &self,
        dir: &Path,
        names: &[&[u8]],
        stop: &AtomicBool,
    ) -> Option<io::Result<RemovedLeaves>> {
        Some(reach(dir).and_then(|dir| remove_leaves_in_dir_real(&dir, names, stop)))
    }

    fn remove_dir_all_fast(&self, path: &Path) -> bool {
        remove_dir_all_fast_real(path);
        true
    }

    fn supports_parallel_copy(&self) -> bool {
        true
    }

    fn watch(&self, path: &Path, on_change: Box<dyn Fn() + Send + Sync>) -> io::Result<WatchGuard> {
        use notify::{EventKind, RecursiveMode, Watcher as _};

        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                // Reads by this or any other program are not changes. An error (for
                // example a queue overflow) may hide changes, so it counts as one.
                if !matches!(
                    event,
                    Ok(notify::Event {
                        kind: EventKind::Access(_),
                        ..
                    })
                ) {
                    on_change();
                }
            })
            .map_err(io::Error::other)?;
        watcher
            .watch(path, RecursiveMode::NonRecursive)
            .map_err(io::Error::other)?;
        Ok(Box::new(watcher))
    }

    fn info(&self, path: &Path) -> io::Result<FileInfo> {
        let path = &*reach(path)?;
        fs::symlink_metadata(path).map(|metadata| FileInfo::from(&metadata))
    }

    fn create_dir(&self, path: &Path, mode: u32) -> io::Result<()> {
        let path = &*reach(path)?;
        fs::DirBuilder::new().mode(mode).create(path)
    }

    fn create_file(&self, path: &Path) -> io::Result<()> {
        let path = &*reach(path)?;
        fs::File::create_new(path).map(drop)
    }

    fn copy_file(
        &self,
        from: &Path,
        to: &Path,
        progress: &mut dyn FnMut(u64) -> ControlFlow<()>,
    ) -> io::Result<()> {
        copy_file_with_sync(from, to, progress, || Ok(()))
    }

    fn read_link(&self, path: &Path) -> io::Result<PathBuf> {
        let path = &*reach(path)?;
        fs::read_link(path)
    }

    fn symlink(&self, target: &Path, link: &Path) -> io::Result<()> {
        let link = &*reach(link)?;
        std::os::unix::fs::symlink(target, link)
    }

    fn rename_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        let from = &*reach(from)?;
        let to = &*reach(to)?;
        // Without kernel no-replace support, fail closed. A stat followed by
        // ordinary rename could overwrite an entry created between the calls.
        Ok(renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)?)
    }

    fn rename_over(&self, from: &Path, to: &Path) -> io::Result<()> {
        let from = &*reach(from)?;
        let to = &*reach(to)?;
        fs::rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        let path = &*reach(path)?;
        fs::remove_file(path)
    }

    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        let path = &*reach(path)?;
        fs::remove_dir(path)
    }

    fn set_mode(&self, path: &Path, mode: u32) -> io::Result<()> {
        let path = &*reach(path)?;
        fs::set_permissions(path, fs::Permissions::from_mode(mode & 0o7777))
    }

    fn group(&self, path: &Path) -> io::Result<u32> {
        Ok(fs::metadata(path)?.gid())
    }

    fn set_group(&self, path: &Path, group: u32) -> io::Result<()> {
        std::os::unix::fs::chown(path, None, Some(group))
    }

    fn sync_directory(&self, path: &Path) -> io::Result<()> {
        let path = &*reach(path)?;
        open_directory(path)?.sync_all()
    }

    fn attribute(&self, path: &Path, name: &str) -> io::Result<Option<Vec<u8>>> {
        use rustix::{fs::lgetxattr, io::Errno};
        let path = &*reach(path)?;
        // The most that Linux stores in one attribute.
        let mut value = vec![0; 64 * 1024];
        match lgetxattr(path, name, &mut value[..]) {
            Ok(size) => {
                value.truncate(size);
                Ok(Some(value))
            }
            Err(Errno::NODATA | Errno::OPNOTSUPP) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    fn set_attribute(&self, path: &Path, name: &str, value: Option<&[u8]>) -> io::Result<()> {
        use rustix::{fs, io::Errno};
        let path = &*reach(path)?;
        let done = match value {
            Some(value) => fs::lsetxattr(path, name, value, fs::XattrFlags::empty()),
            None => match fs::lremovexattr(path, name) {
                Err(Errno::NODATA) => Ok(()),
                done => done,
            },
        };
        done.map_err(|error| match error {
            Errno::OPNOTSUPP => io::Error::new(
                io::ErrorKind::Unsupported,
                "this drive does not store tags, ratings and comments",
            ),
            // The kernel says the same as for a missing permission.
            Errno::PERM
                if name.starts_with("user.")
                    && std::fs::symlink_metadata(path)
                        .is_ok_and(|meta| !meta.is_file() && !meta.is_dir()) =>
            {
                io::Error::new(
                    io::ErrorKind::Unsupported,
                    "only files and folders can have tags, ratings and comments",
                )
            }
            error => error.into(),
        })
    }

    fn keep_attributes(&self, from: &Path, to: &Path) -> bool {
        matches!((reach(from), reach(to)), (Ok(from), Ok(to)) if keep_attributes(&from, &to))
    }

    fn set_attributes(&self, path: &Path, info: &FileInfo) -> io::Result<()> {
        set_attributes_with_sync(path, info, || Ok(()))
    }

    fn set_dir_attributes_unsynced(
        &self,
        path: &Path,
        mode: u32,
        modified_ns: Option<i128>,
    ) -> io::Result<()> {
        let path = &*reach(path)?;
        let directory = open_directory(path)?;
        directory.set_permissions(fs::Permissions::from_mode(mode))?;
        if let Some(ns) = modified_ns {
            let times = modification_times(ns);
            rustix::fs::futimens(&directory, &times)?;
        }
        Ok(())
    }

    fn sync_filesystem(&self, path: &Path) -> io::Result<()> {
        let path = &*reach(path)?;
        let directory = open_directory(path)?;
        match rustix::fs::syncfs(&directory) {
            Ok(()) => Ok(()),
            Err(rustix::io::Errno::NOSYS | rustix::io::Errno::OPNOTSUPP) => directory.sync_all(),
            Err(error) => Err(error.into()),
        }
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        fs::read(path)
    }

    fn open_read(&self, path: &Path) -> io::Result<Box<dyn ReadSeek>> {
        let file = fs::File::open(path)?;
        if !file.metadata()?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a regular file",
            ));
        }
        Ok(Box::new(file))
    }

    fn open_pread(&self, path: &Path) -> Option<io::Result<Arc<dyn Pread>>> {
        let open = || -> io::Result<Arc<dyn Pread>> {
            let file = fs::File::open(path)?;
            let meta = file.metadata()?;
            if !meta.is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "not a regular file",
                ));
            }
            Ok(Arc::new(RealPread {
                file,
                len: meta.len(),
            }))
        };
        Some(open())
    }

    fn create_new_file(&self, path: &Path, mode: u32) -> io::Result<Box<dyn NewFile>> {
        let file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(path)?;
        Ok(Box::new(file))
    }

    fn free_space(&self, path: &Path) -> io::Result<u64> {
        let stats = rustix::fs::statvfs(path)?;
        Ok(stats.f_bavail.saturating_mul(stats.f_frsize))
    }

    fn held(&self, path: &Path) -> io::Result<u64> {
        let path = &*reach(path)?;
        Ok(fs::symlink_metadata(path)?.blocks() * 512)
    }

    fn same_storage(&self, a: &Path, b: &Path) -> bool {
        // Subvolumes have a device number each, but count the same blocks.
        let counts = |path: &Path| {
            let stats = rustix::fs::statvfs(path.parent().unwrap_or(path)).ok()?;
            Some((stats.f_blocks, stats.f_frsize))
        };
        let device = |path: &Path| fs::metadata(path).map(|meta| meta.dev());
        matches!((device(a), device(b)), (Ok(a), Ok(b)) if a == b)
            || counts(a).is_some_and(|of_a| counts(&b.join("x")) == Some(of_a))
    }

    fn read_bounded(&self, path: &Path, limit: usize) -> io::Result<Vec<u8>> {
        let flags = rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK;
        let file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(flags.bits() as i32)
            .open(path)?;
        if !file.metadata()?.is_file() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut bytes = Vec::new();
        file.take(limit.saturating_add(1) as u64)
            .read_to_end(&mut bytes)?;
        if bytes.len() > limit {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "recovery record is too large",
            ));
        }
        Ok(bytes)
    }

    /// A child process another thread is starting holds a copy of every
    /// open file, this lock with it, until it runs its program: a lock
    /// held for up to 100 ms is waited out before it counts as another
    /// batch's.
    fn lock_directory(&self, path: &Path) -> io::Result<Box<dyn Send>> {
        let directory = fs::File::open(path.join("."))?;
        let lock = || {
            rustix::fs::flock(
                &directory,
                rustix::fs::FlockOperation::NonBlockingLockExclusive,
            )
        };
        for _ in 0..50 {
            match lock() {
                Err(rustix::io::Errno::WOULDBLOCK) => {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
                result => {
                    return result
                        .map(|()| Box::new(directory) as Box<dyn Send>)
                        .map_err(Into::into);
                }
            }
        }
        lock()?;
        Ok(Box::new(directory))
    }

    fn write_new(&self, path: &Path, content: &[u8]) -> io::Result<()> {
        write_private(path, content)?.sync_all()
    }

    fn write_new_unsynced(&self, path: &Path, content: &[u8]) -> io::Result<()> {
        write_private(path, content).map(drop)
    }

    fn create_file_with(&self, path: &Path, content: &[u8]) -> io::Result<()> {
        // 0o666 less the umask, as for any file the user creates.
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)?;
        file.write_all(content)?;
        file.sync_all()
    }
}

/// Fast `getdents64`-backed directory iterator using a single 128 KiB buffer,
/// eliminating `std::fs::read_dir`'s per-entry `DirEntry` / `PathBuf` churn.
struct FastReadDir {
    fd: rustix::fd::OwnedFd,
    buf: Vec<u8>,
    pending: std::collections::VecDeque<RawEntry>,
    done: bool,
}

impl FastReadDir {
    fn new(fd: rustix::fd::OwnedFd) -> Self {
        Self {
            fd,
            buf: Vec::with_capacity(128 * 1024),
            pending: std::collections::VecDeque::with_capacity(2048),
            done: false,
        }
    }

    fn refill(&mut self) -> io::Result<()> {
        let mut raw = rustix::fs::RawDir::new(&self.fd, self.buf.spare_capacity_mut());
        let mut any = false;
        while let Some(entry) = raw.next() {
            any = true;
            let entry = entry?;
            let bytes = entry.file_name().to_bytes();
            if bytes != b"." && bytes != b".." {
                let kind = match entry.file_type() {
                    rustix::fs::FileType::Directory => EntryKind::Directory,
                    rustix::fs::FileType::RegularFile => EntryKind::File,
                    rustix::fs::FileType::Symlink => EntryKind::Symlink,
                    rustix::fs::FileType::Unknown => {
                        // Filesystems without d_type: fall back to relative lstat.
                        match rustix::fs::statat(
                            &self.fd,
                            entry.file_name(),
                            rustix::fs::AtFlags::SYMLINK_NOFOLLOW,
                        ) {
                            Ok(st) => match rustix::fs::FileType::from_raw_mode(st.st_mode) {
                                rustix::fs::FileType::Directory => EntryKind::Directory,
                                rustix::fs::FileType::RegularFile => EntryKind::File,
                                rustix::fs::FileType::Symlink => EntryKind::Symlink,
                                _ => EntryKind::Other,
                            },
                            Err(_) => EntryKind::Other,
                        }
                    }
                    _ => EntryKind::Other,
                };
                self.pending.push_back(RawEntry {
                    name: bytes.to_vec(),
                    kind,
                });
            }
            // Stop after one getdents64 batch so the caller can stream first
            // entries without waiting for the entire directory to be read.
            if raw.is_buffer_empty() {
                break;
            }
        }
        if !any {
            self.done = true;
        }
        Ok(())
    }
}

impl Iterator for FastReadDir {
    type Item = io::Result<RawEntry>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(item) = self.pending.pop_front() {
                return Some(Ok(item));
            }
            if self.done {
                return None;
            }
            if let Err(error) = self.refill() {
                self.done = true;
                return Some(Err(error));
            }
        }
    }
}

struct RealDirWriter {
    root: PathBuf,
    dirs: RwLock<HashMap<PathBuf, Arc<rustix::fd::OwnedFd>>>,
}

impl RealDirWriter {
    fn dir_fd(&self, rel_parent: &Path) -> io::Result<Arc<rustix::fd::OwnedFd>> {
        {
            let guard = self.dirs.read().unwrap_or_else(|e| e.into_inner());
            if let Some(fd) = guard.get(rel_parent) {
                return Ok(Arc::clone(fd));
            }
        }
        let full = if rel_parent.as_os_str().is_empty() {
            self.root.clone()
        } else {
            self.root.join(rel_parent)
        };
        let opened = Arc::new(rustix::fs::open(
            &full,
            rustix::fs::OFlags::RDONLY
                | rustix::fs::OFlags::DIRECTORY
                | rustix::fs::OFlags::NOFOLLOW
                | rustix::fs::OFlags::CLOEXEC,
            rustix::fs::Mode::empty(),
        )?);
        let mut guard = self.dirs.write().unwrap_or_else(|e| e.into_inner());
        // Bound cached directory descriptors to avoid hitting RLIMIT_NOFILE on
        // archives with thousands of directories.
        if guard.len() >= 256 {
            guard.clear();
        }
        let entry = guard
            .entry(rel_parent.to_path_buf())
            .or_insert_with(|| Arc::clone(&opened));
        Ok(Arc::clone(entry))
    }

    fn create_and_write(
        dir_fd: &rustix::fd::OwnedFd,
        c_name: &std::ffi::CStr,
        mode: u32,
        modified: Option<i64>,
        data: &[u8],
    ) -> io::Result<()> {
        use rustix::fs::{Mode, OFlags, openat};
        let fd = openat(
            dir_fd,
            c_name,
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC,
            Mode::from_raw_mode(mode),
        )?;
        let mut file = fs::File::from(fd);
        if !data.is_empty() {
            file.write_all(data)?;
        }
        if let Some(seconds) = modified {
            let times = modification_times(i128::from(seconds) * 1_000_000_000);
            let _ = rustix::fs::futimens(&file, &times);
        }
        Ok(())
    }
}

/// Zero-allocation stack `CStr` helper for valid Linux filenames (`NAME_MAX = 255`).
fn with_cstr<T>(name: &[u8], f: impl FnOnce(&std::ffi::CStr) -> io::Result<T>) -> io::Result<T> {
    if name.len() < 64 {
        let mut stack = [0u8; 64];
        stack[..name.len()].copy_from_slice(name);
        if let Ok(c_name) = std::ffi::CStr::from_bytes_with_nul(&stack[..=name.len()]) {
            return f(c_name);
        }
    } else if name.len() < 256 {
        let mut stack = [0u8; 256];
        stack[..name.len()].copy_from_slice(name);
        if let Ok(c_name) = std::ffi::CStr::from_bytes_with_nul(&stack[..=name.len()]) {
            return f(c_name);
        }
    }
    let c_name =
        std::ffi::CString::new(name).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    f(&c_name)
}

const STAGED_DIR_CACHE_LIMIT: usize = 128;

struct CachedDir {
    fd: Arc<rustix::fd::OwnedFd>,
    device: u64,
}

#[derive(Default)]
struct RealStagedCopier {
    dirs: RwLock<HashMap<PathBuf, CachedDir>>,
    ficlone_disabled: AtomicBool,
}

impl RealStagedCopier {
    fn dir_fd(&self, dir: &Path) -> io::Result<(Arc<rustix::fd::OwnedFd>, u64)> {
        {
            let guard = self.dirs.read().unwrap_or_else(|e| e.into_inner());
            if let Some(entry) = guard.get(dir) {
                return Ok((Arc::clone(&entry.fd), entry.device));
            }
        }
        let open_path = if dir.as_os_str().is_empty() {
            Path::new(".")
        } else {
            dir
        };
        let fd = Arc::new(rustix::fs::open(
            &*reach(open_path)?,
            rustix::fs::OFlags::RDONLY
                | rustix::fs::OFlags::DIRECTORY
                | rustix::fs::OFlags::CLOEXEC,
            rustix::fs::Mode::empty(),
        )?);
        let device = rustix::fs::fstat(&fd)?.st_dev;
        let mut guard = self.dirs.write().unwrap_or_else(|e| e.into_inner());
        if guard.len() >= STAGED_DIR_CACHE_LIMIT {
            guard.clear();
        }
        let entry = guard.entry(dir.to_path_buf()).or_insert_with(|| CachedDir {
            fd: Arc::clone(&fd),
            device,
        });
        Ok((Arc::clone(&entry.fd), entry.device))
    }
}

impl StagedCopier for RealStagedCopier {
    fn copy_file_staged(
        &self,
        from: &Path,
        to: &Path,
        expected_size: u64,
        progress: &mut dyn FnMut(u64) -> ControlFlow<()>,
    ) -> io::Result<FileInfo> {
        use rustix::fs::{Mode, OFlags, futimens, openat};

        let src_parent = from
            .parent()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "source has no parent"))?;
        let src_name = from.file_name().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "source has no file name")
        })?;
        let dst_parent = to.parent().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "destination has no parent")
        })?;
        let dst_name = to.file_name().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "destination has no file name")
        })?;

        let (src_dir_fd, _) = self.dir_fd(src_parent)?;
        let (dst_dir_fd, dst_dev) = self.dir_fd(dst_parent)?;
        // `NONBLOCK` prevents blocking if a FIFO is passed; it is ignored on regular files.
        let src_fd = with_cstr(src_name.as_bytes(), |c_name| {
            openat(
                &src_dir_fd,
                c_name,
                OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
                Mode::empty(),
            )
            .map_err(Into::into)
        })?;
        let mut source = fs::File::from(src_fd);
        let source_meta = source.metadata()?;
        if !source_meta.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a regular file",
            ));
        }
        let mode = source_meta.mode() & 0o7777;
        let dst_fd = with_cstr(dst_name.as_bytes(), |c_name| {
            openat(
                &dst_dir_fd,
                c_name,
                OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC,
                Mode::from_raw_mode(mode),
            )
            .map_err(Into::into)
        })?;
        let mut target = fs::File::from(dst_fd);
        let src_mtime_ns =
            i128::from(source_meta.mtime()) * 1_000_000_000 + i128::from(source_meta.mtime_nsec());
        copy_contents_with_hints(
            &mut source,
            &mut target,
            source_meta.len(),
            source_meta.dev() == dst_dev,
            Some(&self.ficlone_disabled),
            progress,
        )?;
        // The mode given at creation is reduced by the umask; set it exactly.
        target.set_permissions(fs::Permissions::from_mode(mode))?;
        futimens(&target, &modification_times(src_mtime_ns))?;
        let target_meta = target.metadata()?;
        let size = target_meta.len();
        if size != expected_size {
            return Err(io::Error::other(format!(
                "the copy has {size} bytes but the original had {expected_size}; it changed while being copied"
            )));
        }
        Ok(FileInfo::from(&target_meta))
    }
}

fn read_dir_info_real(path: &Path) -> io::Result<Vec<DirEntryInfo>> {
    use rustix::fs::{AtFlags, FileType, Mode, OFlags, RawDir, StatxFlags, makedev, open, statx};

    let dir_fd = open(
        path,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    let mut buf: Vec<u8> = Vec::with_capacity(128 * 1024);
    let mut raw = RawDir::new(&dir_fd, buf.spare_capacity_mut());
    let mut entries = Vec::new();
    while let Some(entry) = raw.next() {
        let entry = entry?;
        let c_name = entry.file_name();
        let bytes = c_name.to_bytes();
        if bytes == b"." || bytes == b".." {
            continue;
        }
        let st = statx(
            &dir_fd,
            c_name,
            AtFlags::SYMLINK_NOFOLLOW | AtFlags::NO_AUTOMOUNT,
            StatxFlags::BASIC_STATS,
        )?;
        let kind = match FileType::from_raw_mode(u32::from(st.stx_mode)) {
            FileType::Directory => EntryKind::Directory,
            FileType::RegularFile => EntryKind::File,
            FileType::Symlink => EntryKind::Symlink,
            _ => EntryKind::Other,
        };
        let info = FileInfo {
            kind,
            size: st.stx_size,
            modified_ns: i128::from(st.stx_mtime.tv_sec) * 1_000_000_000
                + i128::from(st.stx_mtime.tv_nsec),
            device: makedev(st.stx_dev_major, st.stx_dev_minor),
            inode: st.stx_ino,
            mode: u32::from(st.stx_mode) & 0o7777,
        };
        entries.push((bytes.to_vec(), info));
    }
    Ok(entries)
}

fn remove_leaves_in_dir_real(
    dir: &Path,
    names: &[&[u8]],
    stop: &AtomicBool,
) -> io::Result<RemovedLeaves> {
    use rustix::fs::{AtFlags, Mode, OFlags, open, unlinkat};

    let dir_fd = open(
        dir,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    if names.len() >= 64 {
        use rayon::prelude::*;
        let chunk_size = names
            .len()
            .div_ceil(rayon::current_num_threads().max(1))
            .max(32);
        let parts: Vec<RemovedLeaves> = names
            .par_chunks(chunk_size)
            .enumerate()
            .map(|(chunk_idx, chunk)| {
                let base = chunk_idx * chunk_size;
                let mut removed = 0usize;
                let mut failed = Vec::new();
                let mut stopped = false;
                for (offset, name) in chunk.iter().enumerate() {
                    if offset.is_multiple_of(32) && stop.load(Ordering::Relaxed) {
                        stopped = true;
                        break;
                    }
                    let res = with_cstr(name, |c_name| {
                        unlinkat(&dir_fd, c_name, AtFlags::empty()).map_err(Into::into)
                    });
                    match res {
                        Ok(()) => removed += 1,
                        Err(error) => failed.push((base + offset, error)),
                    }
                }
                RemovedLeaves {
                    removed,
                    failed,
                    stopped,
                }
            })
            .collect();
        let mut removed = 0usize;
        let mut failed = Vec::new();
        let mut stopped = false;
        for part in parts {
            removed += part.removed;
            failed.extend(part.failed);
            stopped |= part.stopped;
        }
        failed.sort_by_key(|(idx, _)| *idx);
        return Ok(RemovedLeaves {
            removed,
            failed,
            stopped,
        });
    }
    let mut removed = 0usize;
    let mut failed = Vec::new();
    let mut stopped = false;
    for (idx, name) in names.iter().enumerate() {
        if idx.is_multiple_of(32) && stop.load(Ordering::Relaxed) {
            stopped = true;
            break;
        }
        let res = with_cstr(name, |c_name| {
            unlinkat(&dir_fd, c_name, AtFlags::empty()).map_err(Into::into)
        });
        match res {
            Ok(()) => removed += 1,
            Err(error) => failed.push((idx, error)),
        }
    }
    Ok(RemovedLeaves {
        removed,
        failed,
        stopped,
    })
}

fn remove_dir_all_fast_real(path: &Path) {
    use rustix::fs::{AtFlags, FileType, Mode, OFlags, RawDir, open, statat, unlinkat};

    fn remove_entry(path: &Path) {
        let dir_fd = match open(
            path,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        ) {
            Ok(fd) => fd,
            Err(rustix::io::Errno::NOTDIR | rustix::io::Errno::LOOP) => {
                let _ = fs::remove_file(path);
                return;
            }
            Err(_) => {
                let _ = fs::remove_dir(path);
                return;
            }
        };
        // Collect entries before unlinking so directory mutation cannot cause
        // `getdents64` to skip siblings on any filesystem.
        let mut leaves: Vec<Vec<u8>> = Vec::new();
        let mut subdirs: Vec<Vec<u8>> = Vec::new();
        {
            let mut buf: Vec<u8> = Vec::with_capacity(64 * 1024);
            let mut raw = RawDir::new(&dir_fd, buf.spare_capacity_mut());
            while let Some(entry) = raw.next() {
                let Ok(entry) = entry else {
                    break;
                };
                let c_name = entry.file_name();
                let bytes = c_name.to_bytes();
                if bytes == b"." || bytes == b".." {
                    continue;
                }
                let is_dir = match entry.file_type() {
                    FileType::Directory => true,
                    FileType::Unknown => statat(&dir_fd, c_name, AtFlags::SYMLINK_NOFOLLOW)
                        .is_ok_and(|st| FileType::from_raw_mode(st.st_mode) == FileType::Directory),
                    _ => false,
                };
                if is_dir {
                    subdirs.push(bytes.to_vec());
                } else {
                    leaves.push(bytes.to_vec());
                }
            }
        }
        for name in leaves {
            let _ = with_cstr(&name, |c_name| {
                unlinkat(&dir_fd, c_name, AtFlags::empty()).map_err(Into::into)
            });
        }
        let mut non_empty_subdirs = Vec::new();
        for name in subdirs {
            let removed = with_cstr(&name, |c_name| {
                unlinkat(&dir_fd, c_name, AtFlags::REMOVEDIR).map_err(Into::into)
            });
            if removed.is_err() {
                non_empty_subdirs.push(name);
            }
        }
        // Close `dir_fd` before recursing so deep trees keep O(1) open descriptors.
        drop(dir_fd);
        for sub in non_empty_subdirs {
            remove_entry(&path.join(OsStr::from_bytes(&sub)));
        }
        let _ = fs::remove_dir(path);
    }

    remove_entry(path);
}

struct RealPread {
    file: fs::File,
    len: u64,
}

impl Pread for RealPread {
    fn len(&self) -> u64 {
        self.len
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        std::os::unix::fs::FileExt::read_at(&self.file, buf, offset)
    }
}

struct RealDirSink(Arc<rustix::fd::OwnedFd>);

impl DirSink for RealDirSink {
    fn write_new_file_unsynced(
        &self,
        name: &[u8],
        mode: u32,
        modified: Option<i64>,
        data: &[u8],
    ) -> io::Result<()> {
        with_cstr(name, |c_name| {
            RealDirWriter::create_and_write(&self.0, c_name, mode, modified, data)
        })
    }
}

impl DirWriter for RealDirWriter {
    fn write_new_file_unsynced(
        &self,
        rel_parent: &Path,
        name: &[u8],
        mode: u32,
        modified: Option<i64>,
        data: &[u8],
    ) -> io::Result<()> {
        let dir_fd = self.dir_fd(rel_parent)?;
        with_cstr(name, |c_name| {
            Self::create_and_write(&dir_fd, c_name, mode, modified, data)
        })
    }

    fn open_dir_sink(&self, rel_parent: &Path) -> io::Result<Option<Arc<dyn DirSink>>> {
        Ok(Some(Arc::new(RealDirSink(self.dir_fd(rel_parent)?))))
    }
}

struct RealDirMetadata(rustix::fd::OwnedFd);

impl RealDirMetadata {
    fn statx_cstr(
        &self,
        name: &std::ffi::CStr,
        flags: rustix::fs::AtFlags,
    ) -> io::Result<rustix::fs::Statx> {
        use rustix::fs::StatxFlags;
        let mask = StatxFlags::BASIC_STATS | StatxFlags::BTIME;
        Ok(rustix::fs::statx(&self.0, name, flags, mask)?)
    }

    fn metadata_from_statx(st: &rustix::fs::Statx, size: u64) -> Metadata {
        let created = if (st.stx_mask & rustix::fs::StatxFlags::BTIME.bits()) != 0
            && st.stx_btime.tv_sec >= 0
        {
            st.stx_btime.tv_sec
        } else {
            UNKNOWN_TIME
        };
        Metadata {
            created,
            accessed: st.stx_atime.tv_sec,
            mode: crate::permission_bits(u32::from(st.stx_mode)),
            uid: st.stx_uid,
            gid: st.stx_gid,
            size,
            modified: st.stx_mtime.tv_sec,
        }
    }

    fn stat_cstr(&self, c_name: &std::ffi::CStr, kind: EntryKind) -> io::Result<Metadata> {
        use rustix::fs::{AtFlags, FileType};
        // Fast path for non-symlinks: avoid link traversal and automounts; if
        // the entry turned into a symlink meanwhile, re-stat following it.
        if !matches!(kind, EntryKind::Symlink | EntryKind::Other) {
            let st = self.statx_cstr(c_name, AtFlags::SYMLINK_NOFOLLOW | AtFlags::NO_AUTOMOUNT)?;
            if FileType::from_raw_mode(u32::from(st.stx_mode)) != FileType::Symlink {
                return Ok(Self::metadata_from_statx(&st, st.stx_size));
            }
        }
        if let Ok(st) = self.statx_cstr(c_name, AtFlags::NO_AUTOMOUNT) {
            return Ok(Self::metadata_from_statx(&st, st.stx_size));
        }
        let st = self.statx_cstr(c_name, AtFlags::SYMLINK_NOFOLLOW | AtFlags::NO_AUTOMOUNT)?;
        let size = if FileType::from_raw_mode(u32::from(st.stx_mode)) == FileType::Symlink {
            0
        } else {
            st.stx_size
        };
        Ok(Self::metadata_from_statx(&st, size))
    }
}

impl DirMetadata for RealDirMetadata {
    fn metadata_of(&self, name: &[u8], kind: EntryKind) -> io::Result<Metadata> {
        with_cstr(name, |c_name| self.stat_cstr(c_name, kind))
    }
}

fn open_directory(path: &Path) -> io::Result<fs::File> {
    let flags = rustix::fs::OFlags::DIRECTORY | rustix::fs::OFlags::NOFOLLOW;
    fs::OpenOptions::new()
        .read(true)
        .custom_flags(flags.bits() as i32)
        .open(path)
}

fn modification_times(modified_ns: i128) -> rustix::fs::Timestamps {
    rustix::fs::Timestamps {
        last_access: rustix::fs::Timespec {
            tv_sec: 0,
            tv_nsec: rustix::fs::UTIME_OMIT,
        },
        last_modification: rustix::fs::Timespec {
            tv_sec: modified_ns.div_euclid(1_000_000_000) as i64,
            tv_nsec: modified_ns.rem_euclid(1_000_000_000) as _,
        },
    }
}

pub(crate) fn set_attributes_with_sync(
    path: &Path,
    info: &FileInfo,
    before_sync: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    use rustix::fs::{AtFlags, CWD, futimens, utimensat};
    let path = &*reach(path)?;
    let times = modification_times(info.modified_ns);
    if info.kind == EntryKind::Directory {
        let directory = open_directory(path)?;
        directory.set_permissions(fs::Permissions::from_mode(info.mode))?;
        futimens(&directory, &times)?;
        before_sync()?;
        directory.sync_all()
    } else {
        fs::set_permissions(path, fs::Permissions::from_mode(info.mode))?;
        Ok(utimensat(CWD, path, &times, AtFlags::empty())?)
    }
}

/// Creates the file `path`, for the user only, with `content`.
fn write_private(path: &Path, content: &[u8]) -> io::Result<fs::File> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(content)?;
    Ok(file)
}

/// The access lists, which the kernel keeps beside the user's own attributes.
const ACCESS_LISTS: [&[u8]; 2] = [b"system.posix_acl_access", b"system.posix_acl_default"];

/// [`Fs::keep_attributes`] on the real filesystem. Attributes of the system,
/// such as capabilities and security labels, are not the user's to copy.
fn keep_attributes(from: &Path, to: &Path) -> bool {
    use rustix::{fs, io::Errno};
    // Twice at most: the list can grow between the two calls.
    let mut names = Vec::new();
    for _ in 0..2 {
        match fs::llistxattr_query(from) {
            Ok(0) | Err(Errno::OPNOTSUPP | Errno::NOSYS) => return true,
            Ok(size) => names.resize(size, 0),
            Err(_) => return false,
        }
        match fs::llistxattr(from, &mut names[..]) {
            Ok(size) => {
                names.truncate(size);
                break;
            }
            Err(Errno::RANGE) => names.clear(),
            Err(_) => return false,
        }
    }
    let mut wanted = names
        .split(|&byte| byte == 0)
        .filter(|name| name.starts_with(b"user.") || ACCESS_LISTS.contains(name))
        .peekable();
    if wanted.peek().is_none() {
        return true;
    }
    // The user's attributes need the write permission, which a copy of a
    // read-only file lacks. The access list sets the mode again itself.
    let mode = std::fs::symlink_metadata(to).map(|meta| meta.mode() & 0o7777);
    let locked = mode.as_ref().is_ok_and(|mode| mode & 0o200 == 0);
    let set_mode = |mode| std::fs::set_permissions(to, std::fs::Permissions::from_mode(mode));
    if let (true, Ok(mode)) = (locked, &mode) {
        let _ = set_mode(mode | 0o200);
    }
    let mut kept = true;
    for name in wanted {
        let value = fs::lgetxattr_query(from, name).and_then(|size| {
            let mut value = vec![0; size];
            let size = fs::lgetxattr(from, name, &mut value[..])?;
            value.truncate(size);
            Ok(value)
        });
        kept &= value
            .and_then(|value| fs::lsetxattr(to, name, &value, fs::XattrFlags::empty()))
            .is_ok();
    }
    if let (true, Ok(mode)) = (locked, mode) {
        kept &= set_mode(mode).is_ok();
    }
    // A move across drives removes the original next.
    std::fs::File::open(to)
        .and_then(|file| file.sync_all())
        .is_ok()
        && kept
}

/// Copies through the same open destination, with an injectable sync boundary.
pub(crate) fn copy_file_with_sync(
    from: &Path,
    to: &Path,
    progress: &mut dyn FnMut(u64) -> ControlFlow<()>,
    before_sync: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let (from, to) = (&*reach(from)?, &*reach(to)?);
    let mut source = fs::File::open(from)?;
    let metadata = source.metadata()?;
    if !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a regular file",
        ));
    }
    let mut target = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(metadata.mode() & 0o7777)
        .open(to)?;
    copy_contents(&mut source, &mut target, metadata.len(), progress)?;
    // The mode given at creation is reduced by the umask; set it exactly.
    target.set_permissions(fs::Permissions::from_mode(metadata.mode() & 0o7777))?;
    target.set_modified(metadata.modified()?)?;
    before_sync()
        .and_then(|()| target.sync_all())
        .map_err(|error| {
            io::Error::new(error.kind(), format!("could not sync copied file: {error}"))
        })
}

/// Copies `len` bytes of file content: by sharing extents where the filesystem
/// can (reflink), else inside the kernel (`copy_file_range`), else by reading
/// and writing.
fn copy_contents(
    source: &mut fs::File,
    target: &mut fs::File,
    len: u64,
    progress: &mut dyn FnMut(u64) -> ControlFlow<()>,
) -> io::Result<()> {
    copy_contents_with_hints(source, target, len, true, None, progress)
}

/// Copies `len` bytes using optional `same_device` and `ficlone_disabled` hints
/// so staged batch copies avoid repeated `ENOSYS`/`EOPNOTSUPP` `FICLONE` ioctls.
fn copy_contents_with_hints(
    source: &mut fs::File,
    target: &mut fs::File,
    len: u64,
    same_device: bool,
    ficlone_disabled: Option<&AtomicBool>,
    progress: &mut dyn FnMut(u64) -> ControlFlow<()>,
) -> io::Result<()> {
    let mut report = |bytes: u64| match progress(bytes) {
        ControlFlow::Continue(()) => Ok(()),
        ControlFlow::Break(()) => Err(io::Error::from(io::ErrorKind::Interrupted)),
    };
    let try_ficlone = len > 0
        && same_device
        && !ficlone_disabled.is_some_and(|flag| flag.load(Ordering::Relaxed));
    if try_ficlone {
        match rustix::fs::ioctl_ficlone(&*target, &*source) {
            Ok(()) => return report(len),
            Err(
                rustix::io::Errno::OPNOTSUPP | rustix::io::Errno::NOTTY | rustix::io::Errno::INVAL,
            ) => {
                if let Some(flag) = ficlone_disabled {
                    flag.store(true, Ordering::Relaxed);
                }
            }
            // Do not disable permanently on `EXDEV` or transient errors.
            Err(_) => {}
        }
    }
    let mut copied = 0;
    let mut fallback = false;
    loop {
        let step = if copied < len {
            COPY_STEP.min(usize::try_from(len - copied).unwrap_or(COPY_STEP))
        } else {
            // Check for any tail growth without allocating a fallback buffer.
            COPY_STEP
        };
        match rustix::fs::copy_file_range(&*source, None, &*target, None, step) {
            Ok(0) => break,
            Ok(bytes) => {
                copied += bytes as u64;
                report(bytes as u64)?;
            }
            // Not supported between these two files. Nothing was copied by
            // this call, so reading and writing continues from the same place.
            Err(
                rustix::io::Errno::XDEV
                | rustix::io::Errno::INVAL
                | rustix::io::Errno::NOSYS
                | rustix::io::Errno::OPNOTSUPP,
            ) => {
                fallback = true;
                break;
            }
            Err(error) => return Err(error.into()),
        }
    }
    if !fallback {
        return Ok(());
    }
    let mut buffer = vec![0; 256 * 1024];
    loop {
        let bytes = match source.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        target.write_all(&buffer[..bytes])?;
        report(bytes as u64)?;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_link_shows_its_target_size_and_a_broken_link_none() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("plain.txt"), b"twelve bytes").unwrap();
        std::os::unix::fs::symlink("plain.txt", dir.path().join("link")).unwrap();
        std::os::unix::fs::symlink("missing-target", dir.path().join("broken")).unwrap();

        assert_eq!(RealFs.metadata(&dir.path().join("link")).unwrap().size, 12);
        assert_eq!(RealFs.metadata(&dir.path().join("broken")).unwrap().size, 0);
        assert!(RealFs.metadata(&dir.path().join("absent")).is_err());
    }

    #[test]
    fn details_tell_the_permissions_owner_and_times_of_an_entry() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file");
        let file = std::fs::File::create(&path).unwrap();
        file.set_permissions(std::fs::Permissions::from_mode(0o751))
            .unwrap();
        let at = |seconds| std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds);
        file.set_times(
            std::fs::FileTimes::new()
                .set_modified(at(1_600_000_000))
                .set_accessed(at(1_700_000_000)),
        )
        .unwrap();
        let expected = std::fs::metadata(&path).unwrap();
        let read = RealFs.metadata(&path).unwrap();
        assert_eq!(read.mode, 0o751, "without the file's type");
        assert_eq!((read.uid, read.gid), (expected.uid(), expected.gid()));
        assert_eq!(read.modified, 1_600_000_000);
        assert_eq!(read.accessed, 1_700_000_000);
        match expected.created() {
            // Made now, not when it was last modified.
            Ok(_) => assert!(read.created > 1_700_000_000, "{}", read.created),
            Err(_) => assert_eq!(read.created, UNKNOWN_TIME),
        }
    }

    fn kind_of(result: io::Result<Vec<u8>>) -> io::ErrorKind {
        result.unwrap_err().kind()
    }

    #[test]
    fn a_bounded_read_takes_a_file_up_to_its_limit() {
        let dir = tempfile::tempdir().unwrap();
        let record = dir.path().join("record");
        std::fs::write(&record, b"12345").unwrap();

        assert_eq!(RealFs.read_bounded(&record, 5).unwrap(), b"12345");
        assert_eq!(
            kind_of(RealFs.read_bounded(&record, 4)),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn a_bounded_read_never_follows_a_link() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("record"), b"12345").unwrap();
        std::os::unix::fs::symlink("record", dir.path().join("link")).unwrap();

        let error = RealFs
            .read_bounded(&dir.path().join("link"), 5)
            .unwrap_err();

        assert_eq!(
            error.raw_os_error(),
            Some(rustix::io::Errno::LOOP.raw_os_error()),
            "{error}"
        );
    }

    #[test]
    fn a_bounded_read_refuses_what_is_not_a_file_without_waiting() {
        let dir = tempfile::tempdir().unwrap();
        let pipe = dir.path().join("pipe");
        rustix::fs::mknodat(
            rustix::fs::CWD,
            &pipe,
            rustix::fs::FileType::Fifo,
            rustix::fs::Mode::from_raw_mode(0o600),
            0,
        )
        .unwrap();

        // Opening a pipe for reading would wait for a writer.
        assert_eq!(
            kind_of(RealFs.read_bounded(&pipe, 5)),
            io::ErrorKind::InvalidData
        );
        assert_eq!(
            kind_of(RealFs.read_bounded(dir.path(), 5)),
            io::ErrorKind::InvalidData
        );
    }

    /// A lock held for a moment (a child process another thread is
    /// starting holds a copy of every open file until it runs its program)
    /// is waited out, not taken for another batch.
    #[test]
    fn a_lock_held_for_a_moment_is_waited_out() {
        let dir = tempfile::tempdir().unwrap();
        let held = RealFs.lock_directory(dir.path()).unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(20));
            drop(held);
        });

        let taken = RealFs.lock_directory(dir.path()).map(drop);

        release.join().unwrap();
        assert!(taken.is_ok(), "{taken:?}");
    }

    #[test]
    fn a_locked_directory_refuses_a_second_lock_until_released() {
        let dir = tempfile::tempdir().unwrap();
        let held = RealFs.lock_directory(dir.path()).unwrap();

        let second = RealFs.lock_directory(dir.path()).map(drop);
        drop(held);
        let after = RealFs.lock_directory(dir.path()).map(drop);

        assert_eq!(second.unwrap_err().kind(), io::ErrorKind::WouldBlock);
        assert!(after.is_ok(), "{after:?}");
    }

    #[test]
    fn dir_metadata_matches_path_metadata_for_files_dirs_and_links() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("alpha.txt");
        let sub = dir.path().join("subdir");
        let hidden = dir.path().join(".hidden");
        let good_link = dir.path().join("good-link");
        let dir_link = dir.path().join("dir-link");
        let broken_link = dir.path().join("broken-link");

        std::fs::write(&file, b"hello world!").unwrap();
        std::fs::create_dir(&sub).unwrap();
        std::fs::write(&hidden, b"secret").unwrap();
        std::os::unix::fs::symlink(&file, &good_link).unwrap();
        std::os::unix::fs::symlink(&sub, &dir_link).unwrap();
        std::os::unix::fs::symlink("does-not-exist", &broken_link).unwrap();

        let dm = RealFs.open_dir_metadata(dir.path()).unwrap();

        for (name, kind) in [
            ("alpha.txt", EntryKind::File),
            ("subdir", EntryKind::Directory),
            (".hidden", EntryKind::File),
            ("good-link", EntryKind::Symlink),
            // Simulate a TOCTOU race where a previously-regular entry became a symlink.
            ("good-link", EntryKind::File),
            ("dir-link", EntryKind::Symlink),
            ("broken-link", EntryKind::Symlink),
            ("broken-link", EntryKind::File),
        ] {
            let expected = RealFs.metadata(&dir.path().join(name)).unwrap();
            let actual = dm.metadata_of(name.as_bytes(), kind).unwrap();
            assert_eq!(actual, expected, "mismatch for {name} as {kind:?}");
        }
        assert_eq!(
            dm.metadata_of(b"broken-link", EntryKind::Symlink)
                .unwrap()
                .size,
            0
        );
        assert_eq!(
            dm.metadata_of(b"missing", EntryKind::File)
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
    }

    #[test]
    fn fast_read_dir_lists_every_entry_and_skips_dot_entries() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("file.txt"), b"x").unwrap();
        std::fs::write(dir.path().join(".dotfile"), b"y").unwrap();
        std::fs::create_dir(dir.path().join("folder")).unwrap();
        std::os::unix::fs::symlink("file.txt", dir.path().join("link")).unwrap();

        let mut entries: Vec<(Vec<u8>, EntryKind)> = RealFs
            .read_dir(dir.path())
            .unwrap()
            .map(|r| {
                let e = r.unwrap();
                (e.name, e.kind)
            })
            .collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0));

        assert_eq!(
            entries,
            vec![
                (b".dotfile".to_vec(), EntryKind::File),
                (b"file.txt".to_vec(), EntryKind::File),
                (b"folder".to_vec(), EntryKind::Directory),
                (b"link".to_vec(), EntryKind::Symlink),
            ]
        );
    }

    #[test]
    fn read_dir_info_matches_info_bit_for_bit_across_kinds_modes_and_raw_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("exec.bin");
        let sub = dir.path().join("subdir");
        let link = dir.path().join("sym");
        let broken = dir.path().join("dangling");
        let raw_name = OsStr::from_bytes(b"bad-\xff-name");
        let raw_path = dir.path().join(raw_name);

        fs::write(&file, b"payload-123").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o751)).unwrap();
        let mtime_ns: i128 = 1_650_000_000_123_456_789;
        rustix::fs::utimensat(
            rustix::fs::CWD,
            &file,
            &modification_times(mtime_ns),
            rustix::fs::AtFlags::SYMLINK_NOFOLLOW,
        )
        .unwrap();
        fs::create_dir(&sub).unwrap();
        fs::set_permissions(&sub, fs::Permissions::from_mode(0o750)).unwrap();
        std::os::unix::fs::symlink(&file, &link).unwrap();
        std::os::unix::fs::symlink("missing", &broken).unwrap();
        fs::write(&raw_path, b"raw").unwrap();

        let entries = RealFs.read_dir_info(dir.path()).unwrap().unwrap();
        let by_name: HashMap<Vec<u8>, FileInfo> = entries.into_iter().collect();
        assert_eq!(by_name.len(), 5);

        for name in [
            b"exec.bin".as_slice(),
            b"subdir",
            b"sym",
            b"dangling",
            b"bad-\xff-name",
        ] {
            let expected = RealFs
                .info(&dir.path().join(OsStr::from_bytes(name)))
                .unwrap();
            let actual = by_name.get(name).copied().unwrap();
            assert_eq!(actual, expected, "mismatch for {:?}", name);
        }
        assert_eq!(by_name[b"exec.bin".as_slice()].modified_ns, mtime_ns);
    }

    #[test]
    fn staged_copier_preserves_content_mode_nanosecond_mtime_and_raw_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let src_dir = dir.path().join("src");
        let dst_dir = dir.path().join("dst");
        fs::create_dir(&src_dir).unwrap();
        fs::create_dir(&dst_dir).unwrap();

        let raw_name = OsStr::from_bytes(b"copy-\xfe\xff.dat");
        let src = src_dir.join(raw_name);
        let dst = dst_dir.join(raw_name);
        let payload = b"staged copy content 0123456789";
        fs::write(&src, payload).unwrap();
        fs::set_permissions(&src, fs::Permissions::from_mode(0o775)).unwrap();
        let mtime_ns: i128 = 1_612_345_678_987_654_321;
        rustix::fs::utimensat(
            rustix::fs::CWD,
            &src,
            &modification_times(mtime_ns),
            rustix::fs::AtFlags::SYMLINK_NOFOLLOW,
        )
        .unwrap();

        let copier = RealFs.open_staged_copier().unwrap();
        let mut reported = 0u64;
        let info = copier
            .copy_file_staged(&src, &dst, payload.len() as u64, &mut |n| {
                reported += n;
                ControlFlow::Continue(())
            })
            .unwrap();

        assert_eq!(reported, payload.len() as u64);
        assert_eq!(fs::read(&dst).unwrap(), payload);
        assert_eq!(info, RealFs.info(&dst).unwrap());
        assert_eq!(info.mode, 0o775);
        assert_eq!(info.modified_ns, mtime_ns);
    }

    #[test]
    fn staged_copier_rejects_size_mismatch_existing_dest_and_non_regular_sources() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("source.bin");
        let dst = dir.path().join("dest.bin");
        let sub = dir.path().join("subdir");
        let fifo = dir.path().join("pipe");
        fs::write(&src, b"12345").unwrap();
        fs::create_dir(&sub).unwrap();
        rustix::fs::mknodat(
            rustix::fs::CWD,
            &fifo,
            rustix::fs::FileType::Fifo,
            rustix::fs::Mode::from_raw_mode(0o600),
            0,
        )
        .unwrap();

        let copier = RealFs.open_staged_copier().unwrap();
        let mismatch = copier
            .copy_file_staged(&src, &dst, 99, &mut |_| ControlFlow::Continue(()))
            .unwrap_err();
        assert_eq!(mismatch.kind(), io::ErrorKind::Other);
        assert!(mismatch.to_string().contains("99"));

        // `dst` already exists now from the partial/mismatched write: must fail with AlreadyExists.
        let exists = copier
            .copy_file_staged(&src, &dst, 5, &mut |_| ControlFlow::Continue(()))
            .unwrap_err();
        assert_eq!(exists.kind(), io::ErrorKind::AlreadyExists);

        let dir_err = copier
            .copy_file_staged(&sub, &dir.path().join("out-dir"), 0, &mut |_| {
                ControlFlow::Continue(())
            })
            .unwrap_err();
        assert_eq!(dir_err.kind(), io::ErrorKind::InvalidInput);

        let fifo_err = copier
            .copy_file_staged(&fifo, &dir.path().join("out-fifo"), 0, &mut |_| {
                ControlFlow::Continue(())
            })
            .unwrap_err();
        assert_eq!(fifo_err.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn remove_leaves_in_dir_handles_parallel_batch_errors_and_stop() {
        let dir = tempfile::tempdir().unwrap();
        let mut owned_names = Vec::new();
        for i in 0..80 {
            let name = format!("leaf_{i:03}");
            fs::write(dir.path().join(&name), b"x").unwrap();
            owned_names.push(name);
        }
        fs::create_dir(dir.path().join("keep_dir")).unwrap();
        owned_names.push("keep_dir".to_owned());
        let refs: Vec<&[u8]> = owned_names.iter().map(String::as_bytes).collect();

        let stop = AtomicBool::new(false);
        let res = RealFs
            .remove_leaves_in_dir(dir.path(), &refs, &stop)
            .unwrap()
            .unwrap();
        assert!(!res.stopped);
        assert_eq!(res.removed, 80);
        assert_eq!(res.failed.len(), 1);
        assert_eq!(res.failed[0].0, 80);
        assert!(dir.path().join("keep_dir").is_dir());

        fs::write(dir.path().join("untouched"), b"y").unwrap();
        let stop_now = AtomicBool::new(true);
        let stopped = RealFs
            .remove_leaves_in_dir(dir.path(), &[b"untouched".as_slice()], &stop_now)
            .unwrap()
            .unwrap();
        assert!(stopped.stopped);
        assert_eq!(stopped.removed, 0);
        assert!(dir.path().join("untouched").exists());
    }

    #[test]
    fn remove_dir_all_fast_deletes_tree_without_following_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside");
        let target = dir.path().join("temp-root");
        fs::create_dir_all(outside.join("nested")).unwrap();
        fs::write(outside.join("nested/keep.txt"), b"safe").unwrap();
        fs::create_dir_all(target.join("a/b/c")).unwrap();
        fs::create_dir_all(target.join("empty")).unwrap();
        fs::write(target.join("a/file.txt"), b"gone").unwrap();
        std::os::unix::fs::symlink(&outside, target.join("a/link_out")).unwrap();

        assert!(RealFs.remove_dir_all_fast(&target));
        assert!(!target.exists());
        assert_eq!(fs::read(outside.join("nested/keep.txt")).unwrap(), b"safe");
    }

    #[test]
    fn sync_filesystem_fails_for_missing_path_and_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        let link = dir.path().join("link");
        fs::create_dir(&real).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();

        assert!(RealFs.sync_filesystem(&dir.path().join("missing")).is_err());
        assert!(RealFs.sync_filesystem(&link).is_err());
    }

    #[test]
    fn dir_sink_and_pread_work_and_refuse_non_regular_files() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("sub");
        fs::create_dir(&sub).unwrap();
        let writer = RealFs.open_dir_writer(dir.path()).unwrap();
        let sink = writer.open_dir_sink(Path::new("sub")).unwrap().unwrap();
        let payload = b"lock-free-dir-sink-0123456789";
        sink.write_new_file_unsynced(b"created.bin", 0o640, Some(1_700_000_123), payload)
            .unwrap();
        let dup = sink
            .write_new_file_unsynced(b"created.bin", 0o640, None, b"dup")
            .unwrap_err();
        assert_eq!(dup.kind(), io::ErrorKind::AlreadyExists);

        let created = sub.join("created.bin");
        assert_eq!(fs::read(&created).unwrap(), payload);
        assert_eq!(
            RealFs.info(&created).unwrap().modified_ns,
            1_700_000_123_000_000_000
        );

        let pread = RealFs.open_pread(&created).unwrap().unwrap();
        assert_eq!(pread.len(), payload.len() as u64);
        assert!(!pread.is_empty());
        let mut slice = [0u8; 8];
        pread.read_exact_at(10, &mut slice).unwrap();
        assert_eq!(&slice, &payload[10..18]);
        let short = pread
            .read_exact_at(payload.len() as u64 - 2, &mut slice)
            .unwrap_err();
        assert_eq!(short.kind(), io::ErrorKind::UnexpectedEof);

        let dir_err = RealFs.open_pread(&sub).unwrap().err().unwrap();
        assert_eq!(dir_err.kind(), io::ErrorKind::InvalidInput);
    }
}
