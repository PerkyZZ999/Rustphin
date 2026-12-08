//! Compress and extract (W-111, D-032) as engine operations.
//!
//! Extraction unpacks into a hidden temporary folder inside the destination,
//! checking every entry ([`archive::entry_path`], [`archive::link_stays_inside`]);
//! a failure, a wrong password or Stop removes that folder, so nothing half
//! extracted ever shows. Only then is the result given its place, with the
//! usual conflict question, and recorded as copied, so Undo trashes it.
//!
//! Every format, the libarchive and 7-Zip routes included, comes through
//! the same visit in `Engine::unpack`. No link in the result leads outside
//! the destination, whatever the order of the entries (W-133): a link's
//! target may climb only with leading `..` parts, and every folder that
//! holds an entry is made as a real folder, never followed through a link.
//! Compression writes a temporary file beside the archive and renames it
//! into place when complete.

use std::{
    cell::Cell,
    collections::{BTreeMap, HashSet},
    ffi::OsStr,
    io::{self, BufWriter, Read, Write as _},
    ops::ControlFlow,
    os::unix::ffi::OsStrExt as _,
    path::{Path, PathBuf},
    sync::{
        Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use super::{
    Change, Conflict, ConflictChoice, Engine, OpError, Progress, Skipped, file_name, io_error,
    temp_name, validate_name,
};
use crate::{
    EntryKind, FileInfo,
    archive::{self, EntryData, Format, Kind, Level, ReadError, Source},
};

/// How Extract lays out what it unpacks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// As Ark's "Extract here": a single top-level folder or file lands as
    /// it is; anything else goes into a new folder named after the archive.
    Here,
    /// Always into a new folder named after the archive.
    NewFolder,
}

/// A selected archive entry. Folder selections include members beneath them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveMember {
    /// Relative path of the selected entry, using the archive's original bytes.
    pub path: PathBuf,
    /// The selected entry is a folder, possibly implied by its descendants.
    pub directory: bool,
}

struct Selection {
    paths: BTreeMap<PathBuf, bool>,
    expected: FileInfo,
}

impl Selection {
    fn new(archive: &Path, members: &[ArchiveMember], expected: FileInfo) -> Result<Self, OpError> {
        let mut paths = BTreeMap::new();
        for member in members {
            let path =
                archive::entry_path(member.path.as_os_str().as_bytes()).map_err(|reason| {
                    OpError::InvalidName {
                        name: member.path.as_os_str().to_owned(),
                        reason,
                    }
                })?;
            if let Some(directory) = paths.insert(path, member.directory)
                && directory != member.directory
            {
                return Err(OpError::DuplicateName(member.path.as_os_str().to_owned()));
            }
        }
        if paths.is_empty() {
            return Err(OpError::Damaged {
                path: archive.to_owned(),
                reason: "no archive members were selected".to_owned(),
            });
        }
        Ok(Self { paths, expected })
    }

    fn includes<'a>(&'a self, path: &Path, kind: &Kind, unseen: &mut HashSet<&'a Path>) -> bool {
        let mut included = false;
        for (depth, parent) in path.ancestors().enumerate() {
            if let Some((selected, directory)) = self.paths.get_key_value(parent) {
                let matches = if depth == 0 {
                    *directory == (*kind == Kind::Directory)
                } else {
                    *directory
                };
                if matches {
                    unseen.remove(selected.as_path());
                    included = true;
                }
            }
        }
        included
    }
}

/// How many times a wrong password is asked for again.
const PASSWORD_TRIES: u32 = 3;
/// Bytes copied per step while extracting; progress and Stop are checked
/// once per step.
const CHUNK: usize = 128 * 1024;
/// Buffer size for archive compression reads and writes.
const IO_BUFFER: usize = 256 * 1024;
/// Minimum entries or uncompressed bytes before ZIP extraction fans out across
/// worker threads.
const PARALLEL_ZIP_MIN_ENTRIES: u64 = 16;
const PARALLEL_ZIP_MIN_BYTES: u64 = 2 * 1024 * 1024;
/// Streaming TAR/Foreign writer pipeline bounds (max ~16 MiB queued in RAM).
const PIPELINE_MIN_FILES: usize = 16;
const PIPELINE_FILE_MAX: usize = 256 * 1024;
const PIPELINE_QUEUE: usize = 64;
const PIPELINE_WRITERS: usize = 4;
/// Errors that stop an extraction rather than leave one entry out: the
/// disk or the quota is full.
const FULL: [i32; 2] = [28, 122];

/// How unpacking into the temporary folder ended.
enum Unpacked {
    /// Everything was read; the archive's own top-level names.
    Done(HashSet<Vec<u8>>),
    Stopped,
    Failed(ReadError),
    NoSpace {
        needed: u64,
        free: u64,
    },
}

impl Engine<'_> {
    pub(super) fn extract_members(
        &mut self,
        archive: &Path,
        into: &Path,
        members: &[ArchiveMember],
        expected: FileInfo,
    ) -> Result<bool, OpError> {
        let selection = Selection::new(archive, members, expected)?;
        self.extract_with_selection(archive, into, Layout::NewFolder, false, Some(&selection))
    }

    fn check_selected_archive(
        &self,
        path: &Path,
        selection: Option<&Selection>,
    ) -> Result<(), OpError> {
        let Some(selection) = selection else {
            return Ok(());
        };
        match self.fs.info(path) {
            Ok(info) if info.kind == EntryKind::Symlink => Err(OpError::IsALink(path.to_owned())),
            Ok(info) if info.kind == EntryKind::File && info == selection.expected => Ok(()),
            Ok(_) => Err(OpError::ArchiveChanged(path.to_owned())),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Err(OpError::ArchiveChanged(path.to_owned()))
            }
            Err(error) => Err(io_error(path)(error)),
        }
    }

    /// The format of `path`, judged by its name and first bytes.
    fn archive_format(&self, path: &Path) -> Result<Format, OpError> {
        let mut head = vec![0; 512];
        let mut reader = self.fs.open_read(path).map_err(io_error(path))?;
        let mut filled = 0;
        while filled < head.len() {
            match reader.read(&mut head[filled..]) {
                Ok(0) => break,
                Ok(read) => filled += read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(io_error(path)(error)),
            }
        }
        head.truncate(filled);
        let name = file_name(path)?;
        archive::detect(name.as_bytes(), &head)
            .or_else(|| self.foreign.reads_any().then_some(Format::Foreign))
            .ok_or_else(|| OpError::NotAnArchive(path.to_owned()))
    }

    /// Removes the temporary folder `path` and everything in it. Failures
    /// are ignored: it is hidden, and its name marks it as Rustphin's.
    fn remove_temp(&self, path: &Path) {
        let Ok(info) = self.fs.info(path) else {
            return;
        };
        if info.kind == EntryKind::Directory {
            if let Ok(entries) = self.fs.read_dir(path) {
                let names: Vec<_> = entries.flatten().map(|entry| entry.name).collect();
                for name in names {
                    self.remove_temp(&path.join(OsStr::from_bytes(&name)));
                }
            }
            let _ = self.fs.remove_dir(path);
        } else {
            let _ = self.fs.remove_file(path);
        }
    }

    /// Unpacks `archive` (W-111).
    pub(super) fn extract(
        &mut self,
        archive: &Path,
        into: &Path,
        layout: Layout,
        trash_archive: bool,
    ) -> Result<bool, OpError> {
        self.extract_with_selection(archive, into, layout, trash_archive, None)
    }

    fn extract_with_selection(
        &mut self,
        archive: &Path,
        into: &Path,
        layout: Layout,
        trash_archive: bool,
        selection: Option<&Selection>,
    ) -> Result<bool, OpError> {
        let into_info = self.fs.info(into).map_err(io_error(into))?;
        if into_info.kind != EntryKind::Directory && !self.fs.is_dir(into) {
            return Err(OpError::NotADirectory(into.to_owned()));
        }
        self.check_selected_archive(archive, selection)?;
        let format = self.archive_format(archive)?;
        let free = self.fs.free_space(into).ok();
        let mut password: Option<String> = None;
        let mut tries = 0;
        let (temp, tops) = loop {
            self.check_selected_archive(archive, selection)?;
            let temp = into.join(temp_name());
            self.fs.create_dir(&temp, 0o700).map_err(io_error(&temp))?;
            let unpacked = self.unpack(
                archive,
                format,
                into,
                &temp,
                password.as_deref(),
                free,
                selection,
            );
            if let Unpacked::Done(tops) = unpacked {
                break (temp, tops);
            }
            self.remove_temp(&temp);
            self.skipped.clear();
            match unpacked {
                Unpacked::Done(_) | Unpacked::Stopped => return Ok(false),
                Unpacked::NoSpace { needed, free } => {
                    return Err(OpError::NotEnoughSpace {
                        path: into.to_owned(),
                        needed,
                        free,
                    });
                }
                Unpacked::Failed(ReadError::NeedsPassword | ReadError::WrongPassword)
                    if tries < PASSWORD_TRIES =>
                {
                    match self.controller.password(archive, password.is_some()) {
                        Some(given) => {
                            password = Some(given);
                            tries += 1;
                        }
                        None => return Ok(false),
                    }
                }
                Unpacked::Failed(ReadError::NeedsPassword | ReadError::WrongPassword) => {
                    return Err(OpError::WrongPassword(archive.to_owned()));
                }
                Unpacked::Failed(ReadError::Damaged(reason)) => {
                    return Err(OpError::Damaged {
                        path: archive.to_owned(),
                        reason,
                    });
                }
                Unpacked::Failed(ReadError::Io(error)) => return Err(io_error(into)(error)),
            }
        };
        if let Err(error) = self.check_selected_archive(archive, selection) {
            self.remove_temp(&temp);
            return Err(error);
        }
        let completed = self.publish(archive, &temp, into, layout, tops.len());
        if selection.is_some() && completed.is_err() {
            self.remove_temp(&temp);
        }
        let completed = completed?;
        if completed && trash_archive && self.skipped.is_empty() {
            // Entries were staged without per-file fsync; make the filesystem
            // durable once before moving the original archive to the trash.
            let _ = self.fs.sync_filesystem(into);
            match self.trash.trash(archive) {
                Ok(item) => self.changes.push(Change::Trashed { item }),
                Err(error) => self.skipped.push(Skipped {
                    path: archive.to_owned(),
                    reason: format!("it was extracted but could not go to the trash: {error}"),
                }),
            }
        }
        Ok(completed)
    }

    /// Stages the requested archive entries into `temp`.
    #[allow(clippy::too_many_arguments)]
    fn unpack(
        &mut self,
        archive: &Path,
        format: Format,
        into: &Path,
        temp: &Path,
        password: Option<&str>,
        free: Option<u64>,
        selection: Option<&Selection>,
    ) -> Unpacked {
        let source = match self.fs.open_read(archive) {
            Ok(source) => source,
            Err(error) => return Unpacked::Failed(ReadError::Io(error)),
        };
        self.progress = Progress {
            current: archive.to_owned(),
            ..Progress::default()
        };
        self.controller.progress(&self.progress);

        if selection.is_none()
            && format == Format::Zip
            && password.is_none()
            && archive::archive_threads() > 1
        {
            if let Some(result) = self.try_unpack_zip_parallel(archive, temp, source, free) {
                return result;
            }
            // Re-open because `try_unpack_zip_parallel` inspected the archive
            // and declined the parallel path (small, encrypted or duplicate).
            let source = match self.fs.open_read(archive) {
                Ok(source) => source,
                Err(error) => return Unpacked::Failed(ReadError::Io(error)),
            };
            return self.unpack_sequential_or_pipelined(
                archive, format, into, temp, source, password, free, selection,
            );
        }

        self.unpack_sequential_or_pipelined(
            archive, format, into, temp, source, password, free, selection,
        )
    }

    /// Parallel ZIP extraction fast path. Returns `None` without touching
    /// `temp` if the archive is small, encrypted, or has colliding paths so
    /// the caller falls back cleanly to the sequential path.
    fn try_unpack_zip_parallel(
        &mut self,
        archive: &Path,
        temp: &Path,
        source: Box<dyn crate::ReadSeek>,
        free: Option<u64>,
    ) -> Option<Unpacked> {
        let mut initial = match archive::ZipWorker::open(source) {
            Ok(worker) => worker,
            Err(error) => return Some(Unpacked::Failed(error)),
        };
        let count = initial.len();
        if count == 0 || initial.has_duplicate_names() {
            return None;
        }
        let mut metas = Vec::with_capacity(count);
        let mut total_bytes = 0u64;
        for index in 0..count {
            let meta = match initial.entry_meta(index) {
                Ok(meta) => meta,
                Err(error) => return Some(Unpacked::Failed(error)),
            };
            if meta.encrypted {
                return None;
            }
            total_bytes = total_bytes.saturating_add(meta.size);
            metas.push(meta);
        }
        if let Some(free) = free
            && total_bytes > free
        {
            return Some(Unpacked::NoSpace {
                needed: total_bytes,
                free,
            });
        }
        if (count as u64) < PARALLEL_ZIP_MIN_ENTRIES && total_bytes < PARALLEL_ZIP_MIN_BYTES {
            return None;
        }

        // Pre-validate normalized paths for collisions before touching disk:
        // duplicate normalized paths (e.g. `./a` and `a`) or file/dir clashes
        // stay on the sequential "later entry wins" path.
        let mut seen_paths: HashSet<PathBuf> = HashSet::with_capacity(count);
        let mut parsed: Vec<Result<PathBuf, &'static str>> = Vec::with_capacity(count);
        for meta in &metas {
            let rel = archive::entry_path(&meta.name);
            if let Ok(ref relative) = rel {
                if !meta.is_dir && !seen_paths.insert(relative.clone()) {
                    return None;
                }
                if meta.is_dir && seen_paths.contains(relative) {
                    return None;
                }
                if meta.is_dir {
                    seen_paths.insert(relative.clone());
                }
            }
            parsed.push(rel);
        }

        self.progress.items_total = count as u64;
        self.progress.bytes_total = total_bytes;
        self.controller.progress(&self.progress);

        let mut made: HashSet<PathBuf> = HashSet::new();
        let mut last_parent = PathBuf::new();
        let mut tops: HashSet<Vec<u8>> = HashSet::new();
        let mut folders: Vec<(PathBuf, Option<u32>, Option<i64>)> = Vec::new();
        struct ZipJob {
            index: usize,
            shown: PathBuf,
            path: PathBuf,
            mode: u32,
        }
        let mut jobs: Vec<ZipJob> = Vec::with_capacity(count);

        for (index, (meta, rel)) in metas.into_iter().zip(parsed).enumerate() {
            if self.controller.cancelled() {
                return Some(Unpacked::Stopped);
            }
            let shown = archive.join(OsStr::from_bytes(&meta.name));
            let relative = match rel {
                Ok(relative) => {
                    if let Some(top) = relative.components().next() {
                        let bytes = top.as_os_str().as_bytes();
                        if !tops.contains(bytes) {
                            tops.insert(bytes.to_vec());
                        }
                    }
                    relative
                }
                Err(reason) => {
                    self.skipped.push(Skipped {
                        path: shown,
                        reason: format!("it was left out because {reason}"),
                    });
                    self.finished(1);
                    continue;
                }
            };
            let path = temp.join(&relative);
            if meta.is_dir {
                let modified = initial
                    .read_dir_modified(index)
                    .ok()
                    .flatten()
                    .or(meta.modified);
                match self.make_folders(temp, &relative, &mut made, &mut last_parent) {
                    Ok(()) => folders.push((path, meta.mode, modified)),
                    Err(error)
                        if error
                            .raw_os_error()
                            .is_some_and(|code| FULL.contains(&code)) =>
                    {
                        return Some(Unpacked::Failed(ReadError::Io(error)));
                    }
                    Err(error) => {
                        self.skipped.push(Skipped {
                            path: shown,
                            reason: format!("it could not be written: {error}"),
                        });
                    }
                }
                self.finished(1);
            } else if meta.is_symlink {
                let target = match initial.read_symlink_target(index) {
                    Ok(target) => target,
                    Err(error) => return Some(Unpacked::Failed(error)),
                };
                if archive::link_stays_inside(&relative, &target) {
                    match self
                        .make_parents(temp, &relative, &mut made, &mut last_parent)
                        .and_then(|()| {
                            self.fs
                                .symlink(Path::new(OsStr::from_bytes(&target)), &path)
                        }) {
                        Ok(()) => {}
                        Err(error)
                            if error
                                .raw_os_error()
                                .is_some_and(|code| FULL.contains(&code)) =>
                        {
                            return Some(Unpacked::Failed(ReadError::Io(error)));
                        }
                        Err(error) => {
                            self.skipped.push(Skipped {
                                path: shown,
                                reason: format!("it could not be written: {error}"),
                            });
                        }
                    }
                } else {
                    self.skipped.push(Skipped {
                        path: shown,
                        reason: "it was left out because its link points outside the folder".into(),
                    });
                }
                self.finished(1);
            } else if meta.is_special {
                self.skipped.push(Skipped {
                    path: shown,
                    reason: "it was left out because it is a device, a pipe or a hard link".into(),
                });
                self.finished(1);
            } else {
                match self.make_parents(temp, &relative, &mut made, &mut last_parent) {
                    Ok(()) => {
                        let mode = (meta.mode.unwrap_or(0o644) & 0o777) | 0o600;
                        jobs.push(ZipJob {
                            index,
                            shown,
                            path,
                            mode,
                        });
                    }
                    Err(error)
                        if error
                            .raw_os_error()
                            .is_some_and(|code| FULL.contains(&code)) =>
                    {
                        return Some(Unpacked::Failed(ReadError::Io(error)));
                    }
                    Err(error) => {
                        self.skipped.push(Skipped {
                            path: shown,
                            reason: format!("it could not be written: {error}"),
                        });
                        self.finished(1);
                    }
                }
            }
        }

        if !jobs.is_empty() {
            let worker_count = (archive::archive_threads() as usize).min(jobs.len());
            let chunk_len = jobs.len().div_ceil(worker_count);
            let stop = AtomicBool::new(false);
            let fatal: Mutex<Option<ReadError>> = Mutex::new(None);
            let skipped: Mutex<Vec<Skipped>> = Mutex::new(Vec::new());
            let (prog_tx, prog_rx) = flume::bounded::<(u64, u64, Option<PathBuf>)>(128);
            let fs = self.fs;
            let stop_ref = &stop;
            let fatal_ref = &fatal;
            let skipped_ref = &skipped;
            let mut initial_slot = Some(initial);

            std::thread::scope(|scope| {
                for (worker_id, slice) in jobs.chunks(chunk_len).enumerate() {
                    let tx = prog_tx.clone();
                    let preopened = if worker_id == 0 {
                        initial_slot.take()
                    } else {
                        None
                    };
                    scope.spawn(move || {
                        let mut worker = match preopened {
                            Some(w) => w,
                            None => match fs
                                .open_read(archive)
                                .map_err(ReadError::Io)
                                .and_then(archive::ZipWorker::open)
                            {
                                Ok(w) => w,
                                Err(error) => {
                                    stop_ref.store(true, Ordering::Relaxed);
                                    let mut guard =
                                        fatal_ref.lock().unwrap_or_else(|e| e.into_inner());
                                    if guard.is_none() {
                                        *guard = Some(error);
                                    }
                                    return;
                                }
                            },
                        };
                        let mut buffer = vec![0u8; CHUNK];
                        let mut pending_bytes = 0u64;
                        let mut pending_items = 0u64;
                        let mut last_shown: Option<PathBuf> = None;
                        for job in slice {
                            if stop_ref.load(Ordering::Relaxed) {
                                break;
                            }
                            let mut entry_bytes = 0u64;
                            let res = worker.read_file_entry(job.index, |modified, content| {
                                write_stream_to_file(
                                    fs,
                                    &job.path,
                                    job.mode,
                                    modified,
                                    content,
                                    &mut buffer,
                                    stop_ref,
                                    &mut |n| {
                                        entry_bytes += n;
                                        if entry_bytes >= CHUNK as u64 {
                                            let _ = tx.try_send((entry_bytes, 0, None));
                                            entry_bytes = 0;
                                        }
                                    },
                                )
                            });
                            match res {
                                Ok(()) => {
                                    pending_bytes += entry_bytes;
                                    pending_items += 1;
                                    last_shown = Some(job.shown.clone());
                                    if pending_items >= 16 || pending_bytes >= CHUNK as u64 {
                                        let _ = tx.try_send((
                                            pending_bytes,
                                            pending_items,
                                            last_shown.take(),
                                        ));
                                        pending_bytes = 0;
                                        pending_items = 0;
                                    }
                                }
                                Err(ReadError::Io(error)) if archive::is_stopped(&error) => {
                                    break;
                                }
                                Err(ReadError::Io(error))
                                    if !error
                                        .raw_os_error()
                                        .is_some_and(|code| FULL.contains(&code)) =>
                                {
                                    skipped_ref.lock().unwrap_or_else(|e| e.into_inner()).push(
                                        Skipped {
                                            path: job.shown.clone(),
                                            reason: format!("it could not be written: {error}"),
                                        },
                                    );
                                    pending_items += 1;
                                }
                                Err(error) => {
                                    stop_ref.store(true, Ordering::Relaxed);
                                    let mut guard =
                                        fatal_ref.lock().unwrap_or_else(|e| e.into_inner());
                                    if guard.is_none() {
                                        *guard = Some(error);
                                    }
                                    break;
                                }
                            }
                        }
                        if pending_bytes > 0 || pending_items > 0 {
                            let _ = tx.send((pending_bytes, pending_items, last_shown));
                        }
                    });
                }
                drop(prog_tx);

                loop {
                    match prog_rx.recv_timeout(Duration::from_millis(20)) {
                        Ok((bytes, items, shown)) => {
                            self.progress.bytes_done =
                                self.progress.bytes_done.saturating_add(bytes).min(
                                    self.progress
                                        .bytes_total
                                        .max(self.progress.bytes_done + bytes),
                                );
                            self.progress.items_done =
                                self.progress.items_done.saturating_add(items);
                            if let Some(path) = shown {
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

            self.skipped
                .extend(skipped.into_inner().unwrap_or_else(|e| e.into_inner()));
            if let Some(error) = fatal.into_inner().unwrap_or_else(|e| e.into_inner()) {
                return Some(Unpacked::Failed(error));
            }
            if stop.load(Ordering::Relaxed) || self.controller.cancelled() {
                return Some(Unpacked::Stopped);
            }
        }

        // Folders get their own times and modes last: adding their
        // contents changed them. Deepest first.
        for (path, mode, modified) in folders.into_iter().rev() {
            let mode = (mode.unwrap_or(0o755) & 0o777) | 0o700;
            let modified_ns = modified.map(|seconds| i128::from(seconds) * 1_000_000_000);
            let _ = self
                .fs
                .set_dir_attributes_unsynced(&path, mode, modified_ns);
        }
        Some(Unpacked::Done(tops))
    }

    #[allow(clippy::too_many_arguments)]
    fn unpack_sequential_or_pipelined(
        &mut self,
        archive: &Path,
        format: Format,
        into: &Path,
        temp: &Path,
        source: Box<dyn crate::ReadSeek>,
        password: Option<&str>,
        free: Option<u64>,
        selection: Option<&Selection>,
    ) -> Unpacked {
        let declared = Cell::new(None);
        let short = Cell::new(None);
        let stopped = Cell::new(false);
        let mut made: HashSet<PathBuf> = HashSet::new();
        let mut last_parent = PathBuf::new();
        let mut buffer = vec![0u8; CHUNK];
        let mut tops: HashSet<Vec<u8>> = HashSet::new();
        let mut folders: Vec<(PathBuf, Option<u32>, Option<i64>)> = Vec::new();
        let mut unseen = selection.map(|selection| {
            selection
                .paths
                .keys()
                .map(PathBuf::as_path)
                .collect::<HashSet<_>>()
        });
        let mut selected_files = HashSet::new();

        // For streaming formats (TAR.*, Foreign), overlap CPU decompression
        // with parallel kernel file creation/writes via a bounded writer pool
        // once an archive has more than `PIPELINE_MIN_FILES` regular files.
        let use_pipeline = format != Format::Zip && archive::archive_threads() > 1;
        struct WriteJob {
            path: PathBuf,
            shown: PathBuf,
            mode: u32,
            modified: Option<i64>,
            data: Vec<u8>,
        }
        let writer_count = (archive::archive_threads() as usize).clamp(1, PIPELINE_WRITERS);
        let stop = AtomicBool::new(false);
        let in_flight = (Mutex::new(0usize), Condvar::new());
        let worker_fatal: Mutex<Option<io::Error>> = Mutex::new(None);
        let worker_skipped: Mutex<Vec<Skipped>> = Mutex::new(Vec::new());
        let (job_tx, job_rx) = flume::bounded::<WriteJob>(PIPELINE_QUEUE);
        let (buf_tx, buf_rx) = flume::bounded::<Vec<u8>>(PIPELINE_QUEUE + writer_count);
        let mut seen_paths: HashSet<PathBuf> = HashSet::new();
        let mut regular_files_seen = 0usize;

        let wait_idle = |in_flight: &(Mutex<usize>, Condvar)| {
            let mut guard = in_flight.0.lock().unwrap_or_else(|e| e.into_inner());
            while *guard > 0 {
                guard = in_flight.1.wait(guard).unwrap_or_else(|e| e.into_inner());
            }
        };

        let fs = self.fs;
        let stop_ref = &stop;
        let in_flight_ref = &in_flight;
        let fatal_ref = &worker_fatal;
        let skipped_ref = &worker_skipped;
        let read = std::thread::scope(|scope| {
            if use_pipeline {
                for _ in 0..writer_count {
                    let rx = job_rx.clone();
                    let recycle = buf_tx.clone();
                    scope.spawn(move || {
                        while let Ok(job) = rx.recv() {
                            if !stop_ref.load(Ordering::Relaxed) {
                                let res = write_bytes_to_file(
                                    fs,
                                    &job.path,
                                    job.mode,
                                    job.modified,
                                    &job.data,
                                );
                                match res {
                                    Ok(()) => {}
                                    Err(error)
                                        if error
                                            .raw_os_error()
                                            .is_some_and(|code| FULL.contains(&code)) =>
                                    {
                                        stop_ref.store(true, Ordering::Relaxed);
                                        let mut guard =
                                            fatal_ref.lock().unwrap_or_else(|e| e.into_inner());
                                        if guard.is_none() {
                                            *guard = Some(error);
                                        }
                                    }
                                    Err(error) => {
                                        skipped_ref.lock().unwrap_or_else(|e| e.into_inner()).push(
                                            Skipped {
                                                path: job.shown,
                                                reason: format!("it could not be written: {error}"),
                                            },
                                        );
                                    }
                                }
                            }
                            let mut buf = job.data;
                            buf.clear();
                            let _ = recycle.try_send(buf);
                            let mut guard =
                                in_flight_ref.0.lock().unwrap_or_else(|e| e.into_inner());
                            *guard = guard.saturating_sub(1);
                            if *guard == 0 {
                                in_flight_ref.1.notify_all();
                            }
                        }
                    });
                }
            }
            drop(job_rx);
            drop(buf_tx);

            let res = archive::read_entries_staged(
                format,
                archive,
                source,
                password,
                self.foreign,
                Some(into),
                &mut |items, bytes| {
                    if selection.is_some() {
                        return ControlFlow::Continue(());
                    }
                    declared.set(Some((items, bytes)));
                    match free {
                        Some(free) if bytes > free => {
                            short.set(Some((bytes, free)));
                            ControlFlow::Break(())
                        }
                        _ => ControlFlow::Continue(()),
                    }
                },
                &mut |header, data| {
                    if let Some((items, bytes)) = declared.take() {
                        self.progress.items_total = items;
                        self.progress.bytes_total = bytes;
                    }
                    if self.controller.cancelled() || stop_ref.load(Ordering::Relaxed) {
                        stopped.set(self.controller.cancelled());
                        stop_ref.store(true, Ordering::Relaxed);
                        return Ok(ControlFlow::Break(()));
                    }
                    let relative = match archive::entry_path(&header.name) {
                        Ok(relative) => {
                            if let Some(selection) = selection
                                && let Some(unseen) = &mut unseen
                            {
                                if !selection.includes(&relative, &header.kind, unseen) {
                                    return Ok(ControlFlow::Continue(()));
                                }
                                if header.kind != Kind::Directory
                                    && !selected_files.insert(relative.clone())
                                {
                                    return Err(io::Error::new(
                                        io::ErrorKind::InvalidData,
                                        "the archive repeats a selected member name",
                                    ));
                                }
                            }
                            // The layout follows the archive, not what could be written.
                            if let Some(top) = relative.components().next() {
                                let bytes = top.as_os_str().as_bytes();
                                if !tops.contains(bytes) {
                                    tops.insert(bytes.to_vec());
                                }
                            }
                            Some(relative)
                        }
                        Err(reason) => {
                            if selection.is_some() {
                                return Ok(ControlFlow::Continue(()));
                            }
                            self.skipped.push(Skipped {
                                path: archive.join(OsStr::from_bytes(&header.name)),
                                reason: format!("it was left out because {reason}"),
                            });
                            None
                        }
                    };
                    if let Some(relative) = relative {
                        let path = temp.join(&relative);
                        // Fast pipeline path for disjoint small streamed files.
                        if use_pipeline
                            && header.kind == Kind::File
                            && let EntryData::Stream(content) = data
                        {
                            regular_files_seen += 1;
                            if regular_files_seen >= PIPELINE_MIN_FILES
                                && header.size <= PIPELINE_FILE_MAX as u64
                                && !seen_paths.contains(&path)
                            {
                                let shown = archive.join(OsStr::from_bytes(&header.name));
                                self.progress.current = shown.clone();
                                match self.make_parents(
                                    temp,
                                    &relative,
                                    &mut made,
                                    &mut last_parent,
                                ) {
                                    Ok(()) => {
                                        let mut buf = buf_rx.try_recv().unwrap_or_else(|_| {
                                            Vec::with_capacity(
                                                (header.size as usize).min(PIPELINE_FILE_MAX),
                                            )
                                        });
                                        buf.clear();
                                        let mut overflowed = false;
                                        let mut read_err = None;
                                        loop {
                                            let read = match content.read(&mut buffer) {
                                                Ok(0) => break,
                                                Ok(read) => read,
                                                Err(error)
                                                    if error.kind()
                                                        == io::ErrorKind::Interrupted =>
                                                {
                                                    continue;
                                                }
                                                Err(error) => {
                                                    read_err = Some(error);
                                                    break;
                                                }
                                            };
                                            self.progress.bytes_done =
                                                self.progress
                                                    .bytes_done
                                                    .saturating_add(read as u64)
                                                    .min(self.progress.bytes_total.max(
                                                        self.progress.bytes_done + read as u64,
                                                    ));
                                            if buf.len() + read <= PIPELINE_FILE_MAX {
                                                buf.extend_from_slice(&buffer[..read]);
                                            } else {
                                                // Header understated size: finish this file inline.
                                                overflowed = true;
                                                let mode =
                                                    (header.mode.unwrap_or(0o644) & 0o777) | 0o600;
                                                wait_idle(in_flight_ref);
                                                let mut chained = io::Cursor::new(&buf[..]).chain(
                                                    io::Cursor::new(&buffer[..read])
                                                        .chain(&mut *content),
                                                );
                                                if let Err(error) = self.unpack_file_stream(
                                                    &path,
                                                    mode,
                                                    header.modified,
                                                    &mut chained,
                                                    &mut [0u8; 0],
                                                ) {
                                                    read_err = Some(error);
                                                }
                                                break;
                                            }
                                        }
                                        if let Some(error) = read_err {
                                            if archive::is_stopped(&error) {
                                                stopped.set(true);
                                                stop_ref.store(true, Ordering::Relaxed);
                                                return Ok(ControlFlow::Break(()));
                                            }
                                            if error
                                                .raw_os_error()
                                                .is_some_and(|code| FULL.contains(&code))
                                            {
                                                stop_ref.store(true, Ordering::Relaxed);
                                                return Err(error);
                                            }
                                            self.skipped.push(Skipped {
                                                path: shown,
                                                reason: format!("it could not be written: {error}"),
                                            });
                                        } else if !overflowed {
                                            seen_paths.insert(path.clone());
                                            let mode =
                                                (header.mode.unwrap_or(0o644) & 0o777) | 0o600;
                                            {
                                                let mut guard = in_flight_ref
                                                    .0
                                                    .lock()
                                                    .unwrap_or_else(|e| e.into_inner());
                                                *guard += 1;
                                            }
                                            if job_tx
                                                .send(WriteJob {
                                                    path,
                                                    shown,
                                                    mode,
                                                    modified: header.modified,
                                                    data: buf,
                                                })
                                                .is_err()
                                            {
                                                let mut guard = in_flight_ref
                                                    .0
                                                    .lock()
                                                    .unwrap_or_else(|e| e.into_inner());
                                                *guard = guard.saturating_sub(1);
                                            }
                                        }
                                        self.finished(1);
                                        return Ok(ControlFlow::Continue(()));
                                    }
                                    Err(error)
                                        if error
                                            .raw_os_error()
                                            .is_some_and(|code| FULL.contains(&code)) =>
                                    {
                                        stop_ref.store(true, Ordering::Relaxed);
                                        return Err(error);
                                    }
                                    Err(error) => {
                                        self.skipped.push(Skipped {
                                            path: shown,
                                            reason: format!("it could not be written: {error}"),
                                        });
                                        self.finished(1);
                                        return Ok(ControlFlow::Continue(()));
                                    }
                                }
                            }
                            // Large file or duplicate path: drain any in-flight writes first.
                            if use_pipeline && seen_paths.contains(&path) {
                                wait_idle(in_flight_ref);
                            }
                            seen_paths.insert(path.clone());
                            match self.unpack_entry(
                                archive,
                                temp,
                                &relative,
                                header,
                                EntryData::Stream(content),
                                &mut made,
                                &mut last_parent,
                                &mut buffer,
                                &mut folders,
                            ) {
                                Ok(()) => {}
                                Err(error) if archive::is_stopped(&error) => {
                                    stopped.set(true);
                                    stop_ref.store(true, Ordering::Relaxed);
                                    return Ok(ControlFlow::Break(()));
                                }
                                Err(error) => {
                                    stop_ref.store(true, Ordering::Relaxed);
                                    return Err(error);
                                }
                            }
                        } else {
                            if use_pipeline && seen_paths.contains(&path) {
                                wait_idle(in_flight_ref);
                            }
                            seen_paths.insert(path);
                            match self.unpack_entry(
                                archive,
                                temp,
                                &relative,
                                header,
                                data,
                                &mut made,
                                &mut last_parent,
                                &mut buffer,
                                &mut folders,
                            ) {
                                Ok(()) => {}
                                Err(error) if archive::is_stopped(&error) => {
                                    stopped.set(true);
                                    stop_ref.store(true, Ordering::Relaxed);
                                    return Ok(ControlFlow::Break(()));
                                }
                                Err(error) => {
                                    stop_ref.store(true, Ordering::Relaxed);
                                    return Err(error);
                                }
                            }
                        }
                    }
                    self.finished(1);
                    Ok(ControlFlow::Continue(()))
                },
            );
            drop(job_tx);
            res
        });

        self.skipped.extend(
            worker_skipped
                .into_inner()
                .unwrap_or_else(|e| e.into_inner()),
        );
        if let Some(error) = worker_fatal.into_inner().unwrap_or_else(|e| e.into_inner()) {
            return Unpacked::Failed(ReadError::Io(error));
        }
        if let Some((needed, free)) = short.get() {
            return Unpacked::NoSpace { needed, free };
        }
        if stopped.get() {
            return Unpacked::Stopped;
        }
        if let Err(error) = read {
            return Unpacked::Failed(error);
        }
        if unseen.is_some_and(|unseen| !unseen.is_empty()) {
            return Unpacked::Failed(ReadError::Damaged(
                "one or more selected members are missing".to_owned(),
            ));
        }
        // Folders get their own times and modes last: adding their
        // contents changed them. Deepest first.
        for (path, mode, modified) in folders.into_iter().rev() {
            let mode = (mode.unwrap_or(0o755) & 0o777) | 0o700;
            let modified_ns = modified.map(|seconds| i128::from(seconds) * 1_000_000_000);
            let _ = self
                .fs
                .set_dir_attributes_unsynced(&path, mode, modified_ns);
        }
        Unpacked::Done(tops)
    }

    /// Writes one entry under `temp`. Errors that concern only this entry
    /// leave it out with a reason; a full disk and Stop end the extraction.
    #[allow(clippy::too_many_arguments)]
    fn unpack_entry(
        &mut self,
        archive: &Path,
        temp: &Path,
        relative: &Path,
        header: &archive::Header,
        data: EntryData<'_>,
        made: &mut HashSet<PathBuf>,
        last_parent: &mut PathBuf,
        buffer: &mut [u8],
        folders: &mut Vec<(PathBuf, Option<u32>, Option<i64>)>,
    ) -> io::Result<()> {
        let shown = archive.join(OsStr::from_bytes(&header.name));
        self.progress.current = shown.clone();
        let path = temp.join(relative);
        let written = match &header.kind {
            Kind::Directory => self
                .make_folders(temp, relative, made, last_parent)
                .map(|()| {
                    folders.push((path, header.mode, header.modified));
                }),
            Kind::File => self.unpack_file(
                temp,
                relative,
                &path,
                header,
                data,
                made,
                last_parent,
                buffer,
            ),
            Kind::Link(target) if archive::link_stays_inside(relative, target) => self
                .make_parents(temp, relative, made, last_parent)
                .and_then(|()| self.fs.symlink(Path::new(OsStr::from_bytes(target)), &path)),
            Kind::Link(_) => {
                self.skipped.push(Skipped {
                    path: shown,
                    reason: "it was left out because its link points outside the folder".into(),
                });
                return Ok(());
            }
            Kind::Special => {
                self.skipped.push(Skipped {
                    path: shown,
                    reason: "it was left out because it is a device, a pipe or a hard link".into(),
                });
                return Ok(());
            }
        };
        match written {
            Ok(()) => Ok(()),
            Err(error)
                if archive::is_stopped(&error)
                    || error
                        .raw_os_error()
                        .is_some_and(|code| FULL.contains(&code)) =>
            {
                Err(error)
            }
            Err(error) => {
                self.skipped.push(Skipped {
                    path: shown,
                    reason: format!("it could not be written: {error}"),
                });
                Ok(())
            }
        }
    }

    /// Makes the folders `relative` names under `temp`, those not made yet.
    fn make_folders(
        &self,
        temp: &Path,
        relative: &Path,
        made: &mut HashSet<PathBuf>,
        last_parent: &mut PathBuf,
    ) -> io::Result<()> {
        if last_parent.as_path() == relative {
            return Ok(());
        }
        let mut path = temp.to_path_buf();
        for part in relative.components() {
            path.push(part);
            if made.contains(&path) {
                continue;
            }
            // The temporary folder above is private; inside it, folders get
            // the user's usual rights (0777 less the umask).
            match self.fs.create_dir(&path, 0o777) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    if self.fs.info(&path)?.kind != EntryKind::Directory {
                        return Err(io::Error::new(
                            io::ErrorKind::AlreadyExists,
                            "a file of the same name is in the way",
                        ));
                    }
                }
                Err(error) => return Err(error),
            }
            made.insert(path.clone());
        }
        last_parent.clear();
        last_parent.push(relative);
        Ok(())
    }

    /// Makes the folders that hold `relative`.
    fn make_parents(
        &self,
        temp: &Path,
        relative: &Path,
        made: &mut HashSet<PathBuf>,
        last_parent: &mut PathBuf,
    ) -> io::Result<()> {
        match relative
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            Some(parent) => self.make_folders(temp, parent, made, last_parent),
            None => Ok(()),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn unpack_file(
        &mut self,
        temp: &Path,
        relative: &Path,
        path: &Path,
        header: &archive::Header,
        data: EntryData<'_>,
        made: &mut HashSet<PathBuf>,
        last_parent: &mut PathBuf,
        buffer: &mut [u8],
    ) -> io::Result<()> {
        self.make_parents(temp, relative, made, last_parent)?;
        // Owner can always read and write; set-ID and sticky bits are dropped.
        let mode = (header.mode.unwrap_or(0o644) & 0o777) | 0o600;
        match data {
            EntryData::Staged(staged_path) => {
                // Zero-copy same-filesystem move from an external tool's
                // private staging folder; falls back to copying across devices.
                let moved = match self.fs.rename_new(staged_path, path) {
                    Ok(()) => Ok(true),
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                        if self.fs.info(path)?.kind == EntryKind::Directory {
                            return Err(io::Error::new(
                                io::ErrorKind::AlreadyExists,
                                "a folder of the same name is in the way",
                            ));
                        }
                        self.fs.remove_file(path)?;
                        match self.fs.rename_new(staged_path, path) {
                            Ok(()) => Ok(true),
                            Err(e)
                                if matches!(
                                    e.kind(),
                                    io::ErrorKind::CrossesDevices | io::ErrorKind::Unsupported
                                ) =>
                            {
                                Ok(false)
                            }
                            Err(e) => Err(e),
                        }
                    }
                    Err(error)
                        if matches!(
                            error.kind(),
                            io::ErrorKind::CrossesDevices | io::ErrorKind::Unsupported
                        ) =>
                    {
                        Ok(false)
                    }
                    Err(error) => Err(error),
                }?;
                if moved {
                    // Enforce owner r/w and strip any set-ID/sticky bits.
                    if header.mode != Some(mode) {
                        let _ = self.fs.set_mode(path, mode);
                    }
                    self.progress.bytes_done =
                        self.progress.bytes_done.saturating_add(header.size).min(
                            self.progress
                                .bytes_total
                                .max(self.progress.bytes_done + header.size),
                        );
                    self.controller.progress(&self.progress);
                    if self.controller.cancelled() {
                        return Err(io::Error::other(archive::Stopped));
                    }
                    return Ok(());
                }
                let mut file = std::fs::File::open(staged_path)?;
                self.unpack_file_stream(path, mode, header.modified, &mut file, buffer)
            }
            EntryData::Stream(content) => {
                self.unpack_file_stream(path, mode, header.modified, content, buffer)
            }
        }
    }

    fn unpack_file_stream(
        &mut self,
        path: &Path,
        mode: u32,
        modified: Option<i64>,
        content: &mut dyn Read,
        buffer: &mut [u8],
    ) -> io::Result<()> {
        let mut owned_buf;
        let buf = if buffer.is_empty() {
            owned_buf = vec![0u8; CHUNK];
            &mut owned_buf[..]
        } else {
            buffer
        };
        // Optimistically create the file directly; only check and replace if
        // an earlier archive entry already wrote the same name (as in tar).
        let mut out = match self.fs.create_new_file(path, mode) {
            Ok(out) => out,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                if self.fs.info(path)?.kind == EntryKind::Directory {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        "a folder of the same name is in the way",
                    ));
                }
                self.fs.remove_file(path)?;
                self.fs.create_new_file(path, mode)?
            }
            Err(error) => return Err(error),
        };
        loop {
            let read = match content.read(buf) {
                Ok(0) => break,
                Ok(read) => read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            };
            out.write_all(&buf[..read])?;
            self.progress.bytes_done = self.progress.bytes_done.saturating_add(read as u64).min(
                self.progress
                    .bytes_total
                    .max(self.progress.bytes_done + read as u64),
            );
            self.controller.progress(&self.progress);
            if self.controller.cancelled() {
                return Err(io::Error::other(archive::Stopped));
            }
        }
        finish_staged_file(self.fs, path, out, modified)
    }

    /// Gives what was unpacked in `temp` its place in `into`; `tops` is how
    /// many top-level names the archive holds.
    fn publish(
        &mut self,
        archive: &Path,
        temp: &Path,
        into: &Path,
        layout: Layout,
        tops: usize,
    ) -> Result<bool, OpError> {
        let top: Vec<Vec<u8>> = self
            .fs
            .read_dir(temp)
            .map_err(io_error(temp))?
            .filter_map(Result::ok)
            .map(|entry| entry.name)
            .collect();
        if top.is_empty() {
            self.remove_temp(temp);
            self.skipped.push(Skipped {
                path: archive.to_owned(),
                reason: "the archive holds nothing that could be extracted".into(),
            });
            return Ok(true);
        }
        let name = file_name(archive)?;
        let (from, mut target) = match (layout, top.as_slice()) {
            (Layout::Here, [only]) if tops == 1 => (
                temp.join(OsStr::from_bytes(only)),
                into.join(OsStr::from_bytes(only)),
            ),
            _ => {
                // The folder is Rustphin's own until now; give it ordinary rights.
                let _ = self.fs.set_mode(temp, 0o755);
                (
                    temp.to_path_buf(),
                    into.join(OsStr::from_bytes(archive::folder_stem(name.as_bytes()))),
                )
            }
        };
        let mut replace = false;
        loop {
            let target_info = match self.fs.info(&target) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => break,
                Err(error) => return Err(io_error(&target)(error)),
                Ok(info) => info,
            };
            let source_info = self.fs.info(&from).map_err(io_error(&from))?;
            let can_overwrite = source_info.kind != EntryKind::Directory
                && target_info.kind != EntryKind::Directory;
            let remembered = match self.for_all {
                Some(ConflictChoice::Overwrite) if !can_overwrite => None,
                choice => choice,
            };
            let choice = match remembered {
                Some(choice) => choice,
                None => {
                    let resolution = self.controller.conflict(&Conflict {
                        source: from.clone(),
                        target: target.clone(),
                        source_info,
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
                ConflictChoice::Cancel => {
                    self.remove_temp(temp);
                    return Ok(false);
                }
                ConflictChoice::Skip => {
                    self.remove_temp(temp);
                    self.skipped.push(Skipped {
                        path: target,
                        reason: "an entry with this name already exists".into(),
                    });
                    return Ok(true);
                }
                ConflictChoice::KeepBoth => target = self.free_name(&target),
                ConflictChoice::Overwrite if can_overwrite => {
                    replace = true;
                    break;
                }
                ConflictChoice::Overwrite => self.for_all = None,
            }
        }
        let placed = if replace {
            self.fs.rename_over(&from, &target)
        } else {
            self.fs.rename_new(&from, &target)
        };
        if let Err(error) = placed {
            self.remove_temp(temp);
            return Err(io_error(&target)(error));
        }
        if replace {
            self.changes.push(Change::Replaced {
                path: target.clone(),
            });
        }
        // The temporary folder goes first: an entry that landed but cannot
        // be read back is still reported, without leaving it behind.
        if from != temp {
            self.remove_temp(temp);
        }
        let info = self.fs.info(&target).map_err(io_error(&target))?;
        self.changes.push(Change::Copied {
            to: target.clone(),
            info,
        });
        let _ = self.fs.sync_directory(into);
        Ok(true)
    }

    /// Packs `sources` into the new archive `archive` (W-111).
    pub(super) fn compress(
        &mut self,
        sources: &[PathBuf],
        archive: &Path,
        format: Format,
        level: Level,
    ) -> Result<bool, OpError> {
        let name = file_name(archive)?;
        validate_name(name)?;
        if !format.writable() {
            return Err(OpError::NotAnArchive(archive.to_owned()));
        }
        let parent = archive
            .parent()
            .ok_or_else(|| OpError::NotADirectory(archive.to_owned()))?;
        if !self.fs.is_dir(parent) {
            return Err(OpError::NotADirectory(parent.to_owned()));
        }
        if self.fs.info(archive).is_ok() {
            return Err(OpError::AlreadyExists(archive.to_owned()));
        }
        let mut names: Vec<&OsStr> = Vec::new();
        let mut entries = Vec::new();
        for source in sources {
            let base = file_name(source)?;
            if names.contains(&base) {
                return Err(OpError::DuplicateName(base.to_owned()));
            }
            names.push(base);
            let node = self.scan(source.clone()).map_err(io_error(source))?;
            self.collect(&node, base.as_bytes().to_vec(), &mut entries);
        }
        self.progress = Progress {
            items_total: entries.len() as u64,
            bytes_total: entries.iter().map(|entry| entry.size).sum(),
            current: archive.to_owned(),
            ..Progress::default()
        };
        self.controller.progress(&self.progress);

        let temp = parent.join(temp_name());
        let out = self
            .fs
            .create_new_file(&temp, 0o666)
            .map_err(io_error(&temp))?;
        let mut buffered = BufWriter::with_capacity(IO_BUFFER, out);
        let fs = self.fs;
        let open = |path: &Path| -> io::Result<Box<dyn Read>> { Ok(fs.open_read(path)?) };
        let mut left_out: Vec<(PathBuf, &'static str)> = Vec::new();
        let written = archive::write_archive(
            format,
            level,
            &mut buffered,
            &entries,
            &open,
            &mut |bytes| {
                self.progress.bytes_done = self.progress.bytes_done.saturating_add(bytes);
                self.controller.progress(&self.progress);
                if self.controller.cancelled() {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            },
            &mut |entry, reason| left_out.push((entry.path.clone(), reason)),
        )
        .and_then(|()| {
            buffered
                .into_inner()
                .map_err(io::IntoInnerError::into_error)?
                .finish()
        });
        if let Err(error) = written {
            let _ = self.fs.remove_file(&temp);
            if archive::is_stopped(&error) {
                return Ok(false);
            }
            return Err(io_error(archive)(error));
        }
        for (path, reason) in left_out {
            self.skipped.push(Skipped {
                path,
                reason: format!("it was left out: {reason}"),
            });
        }
        if let Err(error) = self.fs.rename_new(&temp, archive) {
            let _ = self.fs.remove_file(&temp);
            return Err(io_error(archive)(error));
        }
        let _ = self.fs.sync_directory(parent);
        let info = self.fs.info(archive).map_err(io_error(archive))?;
        self.changes.push(Change::Copied {
            to: archive.to_owned(),
            info,
        });
        self.progress.items_done = self.progress.items_total;
        self.controller.progress(&self.progress);
        Ok(true)
    }

    /// Adds `node` and everything inside it to `entries`, named from `name`.
    fn collect(&mut self, node: &super::Node, name: Vec<u8>, entries: &mut Vec<Source>) {
        let kind = match node.info.kind {
            EntryKind::Directory => Kind::Directory,
            EntryKind::Symlink => match self.fs.read_link(&node.path) {
                Ok(target) => Kind::Link(target.as_os_str().as_bytes().to_vec()),
                Err(error) => {
                    self.skipped.push(Skipped {
                        path: node.path.clone(),
                        reason: format!("its link could not be read: {error}"),
                    });
                    return;
                }
            },
            EntryKind::File => Kind::File,
            _ => {
                self.skipped.push(Skipped {
                    path: node.path.clone(),
                    reason: "it was left out because it is not a file, folder or link".into(),
                });
                return;
            }
        };
        entries.push(Source {
            path: node.path.clone(),
            name: name.clone(),
            kind,
            mode: node.info.mode,
            modified: i64::try_from(node.info.modified_ns.div_euclid(1_000_000_000)).unwrap_or(0),
            size: if node.info.kind == EntryKind::File {
                node.info.size
            } else {
                0
            },
        });
        if let Some(kind) = node.unreadable {
            self.skipped.push(Skipped {
                path: node.path.clone(),
                reason: format!("its contents could not be read: {}", io::Error::from(kind)),
            });
        }
        for child in &node.children {
            let Some(child_name) = child.path.file_name() else {
                continue;
            };
            let mut path = name.clone();
            path.push(b'/');
            path.extend_from_slice(child_name.as_bytes());
            self.collect(child, path, entries);
        }
    }
}

fn finish_staged_file(
    fs: &dyn crate::Fs,
    path: &Path,
    mut out: Box<dyn crate::NewFile>,
    modified: Option<i64>,
) -> io::Result<()> {
    let mut fallback_mtime = None;
    if let Some(seconds) = modified {
        let ns = i128::from(seconds) * 1_000_000_000;
        match out.set_modified(ns) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::Unsupported => {
                fallback_mtime = Some(ns);
            }
            Err(error) => return Err(error),
        }
    }
    out.finish_unsynced()?;
    if let Some(modified_ns) = fallback_mtime {
        let info = fs.info(path)?;
        fs.set_attributes(
            path,
            &FileInfo {
                modified_ns,
                ..info
            },
        )?;
    }
    Ok(())
}

fn write_bytes_to_file(
    fs: &dyn crate::Fs,
    path: &Path,
    mode: u32,
    modified: Option<i64>,
    data: &[u8],
) -> io::Result<()> {
    let mut out = fs.create_new_file(path, mode)?;
    if !data.is_empty() {
        out.write_all(data)?;
    }
    finish_staged_file(fs, path, out, modified)
}

#[allow(clippy::too_many_arguments)]
fn write_stream_to_file(
    fs: &dyn crate::Fs,
    path: &Path,
    mode: u32,
    modified: Option<i64>,
    content: &mut dyn Read,
    buffer: &mut [u8],
    stop: &AtomicBool,
    on_bytes: &mut dyn FnMut(u64),
) -> io::Result<()> {
    let mut out = fs.create_new_file(path, mode)?;
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(io::Error::other(archive::Stopped));
        }
        let read = match content.read(buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        out.write_all(&buffer[..read])?;
        on_bytes(read as u64);
    }
    finish_staged_file(fs, path, out, modified)
}
