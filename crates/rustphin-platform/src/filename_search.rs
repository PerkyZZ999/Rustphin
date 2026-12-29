//! A cancellable search on one local filesystem, by filename, contents, type,
//! size and age.

use std::{
    ffi::{CStr, OsStr, OsString},
    fs::File,
    io,
    mem::MaybeUninit,
    os::{
        fd::{AsFd, BorrowedFd},
        unix::ffi::OsStrExt,
    },
    path::{Path, PathBuf},
    sync::{
        Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread,
    time::Duration,
};

use rustix::{
    fs::{AtFlags, FileType, Mode, OFlags, RawDir, StatxFlags},
    io::Errno,
};
use rustphin_core::NameFilter;

use crate::{
    content_search::{Contents, Line},
    tree_size::{local_filesystem, open_below},
};

/// One result, with the exact parent and name needed to reveal it.
pub struct Hit {
    /// Absolute parent folder.
    pub parent: PathBuf,
    /// Unmodified filename bytes.
    pub name: OsString,
    /// Where the file holds the text, when its contents were searched.
    pub line: Option<Line>,
}

/// Whether an entry with this name, a folder or not, is of the type wanted.
pub type OfType<'a> = &'a (dyn Fn(&[u8], bool) -> bool + Sync);

/// What an entry must be to match. Everything given must hold.
#[derive(Default)]
pub struct Query<'a> {
    /// Its name.
    pub name: Option<NameFilter>,
    /// Text in it, which only a regular file can hold.
    pub contents: Option<Contents>,
    /// Its type, told by its name.
    pub of_type: Option<OfType<'a>>,
    /// Its size in bytes, which only a regular file has.
    pub size: Option<std::ops::RangeInclusive<u64>>,
    /// Modified at this time or later, in seconds since 1970.
    pub since: Option<i64>,
    /// Tags that it has, in lower case: each in part or in full.
    pub tags: Vec<String>,
    /// The least stars that it has, 1 to 5.
    pub stars: Option<u8>,
}

/// The entry matches, with the line that holds the text, if one was asked
/// for.
struct Matched(Option<Line>);

impl Query<'_> {
    /// Whether the entry `name` of `folder` matches, the cheapest questions
    /// first. An error is an entry that could not be read to tell.
    fn matches(
        &self,
        folder: BorrowedFd<'_>,
        name: &CStr,
        kind: FileType,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<Option<Matched>> {
        let bytes = name.to_bytes();
        let regular = kind == FileType::RegularFile;
        if (self.size.is_some() || self.contents.is_some()) && !regular
            || self.name.as_ref().is_some_and(|name| !name.matches(bytes))
            || self
                .of_type
                .is_some_and(|of_type| !of_type(bytes, kind.is_dir()))
        {
            return Ok(None);
        }
        if self.size.is_some() || self.since.is_some() {
            let stat = rustix::fs::statx(
                folder,
                name,
                AtFlags::SYMLINK_NOFOLLOW | AtFlags::NO_AUTOMOUNT | AtFlags::STATX_DONT_SYNC,
                StatxFlags::SIZE | StatxFlags::MTIME,
            )?;
            if self
                .size
                .as_ref()
                .is_some_and(|size| !size.contains(&stat.stx_size))
                || self
                    .since
                    .is_some_and(|since| stat.stx_mtime.tv_sec < since)
            {
                return Ok(None);
            }
        }
        if !self.tags.is_empty() || self.stars.is_some() {
            use std::os::fd::AsRawFd as _;
            let path = format!("/proc/self/fd/{}", folder.as_raw_fd());
            let marks = crate::marks::read(&Path::new(&path).join(OsStr::from_bytes(bytes)));
            let has = |wanted: &String| {
                marks
                    .tags
                    .iter()
                    .any(|tag| tag.to_lowercase().contains(wanted))
            };
            if !self.tags.iter().all(has)
                || self
                    .stars
                    .is_some_and(|stars| marks.rating.div_ceil(2) < stars)
            {
                return Ok(None);
            }
        }
        let Some(contents) = &self.contents else {
            return Ok(Some(Matched(None)));
        };
        // Checked again once open: the name can point to a pipe by now.
        let file = File::from(rustix::fs::openat(
            folder,
            name,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )?);
        if !file.metadata()?.is_file() {
            return Ok(None);
        }
        let line = contents.find(file, cancelled)?;
        Ok(line.map(|line| Matched(Some(line))))
    }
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

/// Caps recursion depth on deep directory trees.
const MAX_DEPTH: usize = 128;
/// Read buffer size for each worker's `getdents64` (`RawDir`) loop.
const LISTING_BYTES: usize = 64 * 1024;
/// Maximum scoped worker threads for subdirectory traversal.
const MAX_WORKERS: usize = 8;

struct WorkQueue {
    dirs: Vec<(Vec<u8>, usize)>,
    active: usize,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn join_rel(parent: &[u8], name: &[u8]) -> Vec<u8> {
    let mut joined = Vec::with_capacity(parent.len() + 1 + name.len());
    joined.extend_from_slice(parent);
    joined.push(b'/');
    joined.extend_from_slice(name);
    joined
}

/// Visits up to `limit` matching files and folders, calling `found` as
/// each is read. Hidden entries and their subtrees are omitted. Symlinks can
/// match by name, but only real directories on the root mount are entered.
/// Call off the UI thread. Cancellation is checked between directory entries
/// and delivered hits.
pub fn walk(
    root: &Path,
    query: &Query<'_>,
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
    let Ok(root_dir_fd) = open_below(root_fd.as_fd(), b"") else {
        return End::Unavailable;
    };

    // Phase 1: scan depth 1 on the calling thread so flat or small folders
    // avoid thread-spawn and channel overhead.
    let mut buf = vec![MaybeUninit::<u8>::uninit(); LISTING_BYTES];
    let mut reported = 0usize;
    let mut partial = false;
    let mut initial_dirs: Vec<(Vec<u8>, usize)> = Vec::new();
    {
        let mut raw = RawDir::new(&root_dir_fd, &mut buf);
        while let Some(item) = raw.next() {
            if cancelled() {
                return End::Cancelled;
            }
            let Ok(entry) = item else {
                return End::Unavailable;
            };
            let name = entry.file_name();
            let bytes = name.to_bytes();
            if bytes.starts_with(b".") {
                continue;
            }
            let kind = if entry.file_type() == FileType::Unknown {
                let stat = rustix::fs::statx(
                    &root_dir_fd,
                    name,
                    AtFlags::SYMLINK_NOFOLLOW | AtFlags::NO_AUTOMOUNT | AtFlags::STATX_DONT_SYNC,
                    StatxFlags::TYPE,
                );
                match stat {
                    Ok(stat) => FileType::from_raw_mode(stat.stx_mode.into()),
                    Err(Errno::NOENT) => continue,
                    Err(_) => {
                        partial = true;
                        continue;
                    }
                }
            } else {
                entry.file_type()
            };
            let matched = query
                .matches(root_dir_fd.as_fd(), name, kind, &cancelled)
                .unwrap_or_else(|error| {
                    partial |= error.kind() != io::ErrorKind::NotFound;
                    None
                });
            if let Some(Matched(line)) = matched {
                if reported == limit {
                    return End::Limited;
                }
                reported += 1;
                found(Hit {
                    parent: root.to_owned(),
                    name: OsStr::from_bytes(bytes).to_owned(),
                    line,
                });
                if cancelled() {
                    return End::Cancelled;
                }
            }
            if kind.is_dir() {
                if 1 < MAX_DEPTH {
                    initial_dirs.push((bytes.to_vec(), 2));
                } else {
                    partial = true;
                }
            }
        }
    }
    drop(root_dir_fd);

    if initial_dirs.is_empty() {
        return if partial { End::Partial } else { End::Complete };
    }

    // Phase 2: work-stealing parallel walk for subdirectories. Do not cap by
    // `initial_dirs.len()` because a single top-level folder can branch into
    // thousands of subdirectories below depth 1.
    let workers = thread::available_parallelism()
        .map_or(1, usize::from)
        .clamp(1, MAX_WORKERS);
    let queue = Mutex::new(WorkQueue {
        dirs: initial_dirs,
        active: 0,
    });
    let condvar = Condvar::new();
    let stop = AtomicBool::new(false);
    let partial_flag = AtomicBool::new(partial);
    let (hits_tx, hits_rx) = flume::bounded::<Hit>(256);

    let outcome = thread::scope(|scope| {
        let root_fd_ref = root_fd.as_fd();
        let queue_ref = &queue;
        let condvar_ref = &condvar;
        let stop_ref = &stop;
        let partial_ref = &partial_flag;

        let mut spawned = 0usize;
        for index in 0..workers {
            let tx = hits_tx.clone();
            let res = thread::Builder::new()
                .name(format!("rustphin-search-{index}"))
                .spawn_scoped(scope, move || {
                    let mut worker_buf = vec![MaybeUninit::<u8>::uninit(); LISTING_BYTES];
                    let mut subdirs: Vec<(Vec<u8>, usize)> = Vec::new();
                    loop {
                        let (rel_bytes, depth) = {
                            let mut state = lock(queue_ref);
                            loop {
                                if stop_ref.load(Relaxed) {
                                    return;
                                }
                                if let Some(item) = state.dirs.pop() {
                                    state.active += 1;
                                    break item;
                                }
                                if state.active == 0 {
                                    return;
                                }
                                state = condvar_ref
                                    .wait(state)
                                    .unwrap_or_else(PoisonError::into_inner);
                            }
                        };

                        subdirs.clear();
                        match open_below(root_fd_ref, &rel_bytes) {
                            Ok(dir_fd) => {
                                let mut parent: Option<PathBuf> = None;
                                let mut raw = RawDir::new(&dir_fd, &mut worker_buf);
                                let mut seen = 0u64;
                                while let Some(item) = raw.next() {
                                    if seen & 63 == 0 && stop_ref.load(Relaxed) {
                                        break;
                                    }
                                    seen = seen.wrapping_add(1);
                                    let Ok(entry) = item else {
                                        partial_ref.store(true, Relaxed);
                                        break;
                                    };
                                    let name = entry.file_name();
                                    let bytes = name.to_bytes();
                                    if bytes.starts_with(b".") {
                                        continue;
                                    }
                                    let kind = if entry.file_type() == FileType::Unknown {
                                        let stat = rustix::fs::statx(
                                            &dir_fd,
                                            name,
                                            AtFlags::SYMLINK_NOFOLLOW
                                                | AtFlags::NO_AUTOMOUNT
                                                | AtFlags::STATX_DONT_SYNC,
                                            StatxFlags::TYPE,
                                        );
                                        match stat {
                                            Ok(stat) => {
                                                FileType::from_raw_mode(stat.stx_mode.into())
                                            }
                                            Err(Errno::NOENT) => continue,
                                            Err(_) => {
                                                partial_ref.store(true, Relaxed);
                                                continue;
                                            }
                                        }
                                    } else {
                                        entry.file_type()
                                    };
                                    let matched = query
                                        .matches(dir_fd.as_fd(), name, kind, || {
                                            stop_ref.load(Relaxed)
                                        })
                                        .unwrap_or_else(|error| {
                                            if error.kind() != io::ErrorKind::NotFound {
                                                partial_ref.store(true, Relaxed);
                                            }
                                            None
                                        });
                                    if let Some(Matched(line)) = matched {
                                        let parent_path = parent
                                            .get_or_insert_with(|| {
                                                root.join(OsStr::from_bytes(&rel_bytes))
                                            })
                                            .clone();
                                        let hit = Hit {
                                            parent: parent_path,
                                            name: OsStr::from_bytes(bytes).to_owned(),
                                            line,
                                        };
                                        if stop_ref.load(Relaxed) || tx.send(hit).is_err() {
                                            stop_ref.store(true, Relaxed);
                                            break;
                                        }
                                    }
                                    if kind.is_dir() {
                                        if depth < MAX_DEPTH {
                                            subdirs.push((join_rel(&rel_bytes, bytes), depth + 1));
                                            if subdirs.len() >= 32 {
                                                let mut state = lock(queue_ref);
                                                if stop_ref.load(Relaxed) {
                                                    break;
                                                }
                                                state.dirs.append(&mut subdirs);
                                                condvar_ref.notify_all();
                                            }
                                        } else {
                                            partial_ref.store(true, Relaxed);
                                        }
                                    }
                                }
                            }
                            Err(Errno::XDEV | Errno::LOOP | Errno::NOENT | Errno::NOTDIR) => {}
                            Err(_) => {
                                partial_ref.store(true, Relaxed);
                            }
                        }

                        let mut state = lock(queue_ref);
                        let pushed = subdirs.len();
                        if pushed > 0 && !stop_ref.load(Relaxed) {
                            state.dirs.append(&mut subdirs);
                        } else {
                            subdirs.clear();
                        }
                        state.active -= 1;
                        if stop_ref.load(Relaxed) || (state.dirs.is_empty() && state.active == 0) {
                            condvar_ref.notify_all();
                        } else if pushed == 1 {
                            condvar_ref.notify_one();
                        } else if pushed > 1 {
                            condvar_ref.notify_all();
                        }
                    }
                });
            if res.is_ok() {
                spawned += 1;
            }
        }
        // Drop the template sender so `hits_rx` disconnects as soon as all workers exit.
        drop(hits_tx);
        if spawned == 0 {
            return Some(End::Unavailable);
        }

        let mut early: Option<End> = None;
        let mut deliver = |hit: Hit| -> Option<End> {
            if cancelled() {
                return Some(End::Cancelled);
            }
            if reported == limit {
                return Some(End::Limited);
            }
            reported += 1;
            found(hit);
            if cancelled() {
                return Some(End::Cancelled);
            }
            None
        };

        loop {
            if cancelled() {
                early = Some(End::Cancelled);
                break;
            }
            match hits_rx.recv_timeout(Duration::from_millis(2)) {
                Ok(hit) => {
                    if let Some(end) = deliver(hit) {
                        early = Some(end);
                        break;
                    }
                    let mut disconnected = false;
                    loop {
                        match hits_rx.try_recv() {
                            Ok(hit) => {
                                if let Some(end) = deliver(hit) {
                                    early = Some(end);
                                    break;
                                }
                            }
                            Err(flume::TryRecvError::Empty) => break,
                            Err(flume::TryRecvError::Disconnected) => {
                                disconnected = true;
                                break;
                            }
                        }
                    }
                    if early.is_some() || disconnected {
                        break;
                    }
                }
                Err(flume::RecvTimeoutError::Timeout) => {}
                Err(flume::RecvTimeoutError::Disconnected) => break,
            }
        }

        if early.is_some() {
            stop_ref.store(true, Relaxed);
            // Lock briefly while notifying so no worker sleeps past `stop`.
            let _state = lock(queue_ref);
            condvar_ref.notify_all();
        }
        drop(hits_rx);
        early
    });

    if let Some(end) = outcome {
        return end;
    }
    if cancelled() {
        End::Cancelled
    } else if partial_flag.load(Relaxed) {
        End::Partial
    } else {
        End::Complete
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::{
        cell::Cell,
        collections::BTreeSet,
        fs,
        os::unix::fs::{PermissionsExt, symlink},
    };

    use super::*;

    fn named(name: &str) -> Query<'static> {
        Query {
            name: NameFilter::new(name),
            ..Query::default()
        }
    }

    #[test]
    fn contents_type_size_and_age_narrow_a_search_at_every_depth() {
        let root = tempfile::tempdir().unwrap();
        let deep = root.path().join("a/b");
        fs::create_dir_all(&deep).unwrap();
        fs::write(root.path().join("top.txt"), "x\nthe Needle\n").unwrap();
        fs::write(deep.join("low.txt"), "needle").unwrap();
        fs::write(deep.join("low.log"), "needle, and more of it").unwrap();
        fs::write(deep.join("needle.txt"), "nothing").unwrap();
        symlink(deep.join("low.txt"), root.path().join("link.txt")).unwrap();
        let find = |query: &Query<'_>| {
            let mut hits = BTreeSet::new();
            let end = walk(
                root.path(),
                query,
                20,
                || false,
                |hit| {
                    let line = hit.line.map(|line| line.number);
                    hits.insert((hit.name.into_string().unwrap(), line));
                },
            );
            assert_eq!(end, End::Complete);
            hits
        };
        let expect = |names: &[(&str, Option<u64>)]| {
            names
                .iter()
                .map(|(name, line)| ((*name).to_owned(), *line))
                .collect::<BTreeSet<_>>()
        };
        let contents = || Contents::new("needle");
        let mut query = Query {
            contents: contents(),
            ..Query::default()
        };
        assert_eq!(
            find(&query),
            expect(&[
                ("low.log", Some(1)),
                ("low.txt", Some(1)),
                ("top.txt", Some(2))
            ]),
        );
        let text = |name: &[u8], folder: bool| !folder && name.ends_with(b".txt");
        query.of_type = Some(&text);
        assert_eq!(
            find(&query),
            expect(&[("low.txt", Some(1)), ("top.txt", Some(2))])
        );
        query.size = Some(0..=6);
        assert_eq!(find(&query), expect(&[("low.txt", Some(1))]));
        query.contents = None;
        assert_eq!(find(&query), expect(&[("low.txt", None)]));
        let old = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
        File::options()
            .write(true)
            .open(deep.join("low.txt"))
            .unwrap()
            .set_modified(old)
            .unwrap();
        query.since = Some(1_000);
        assert_eq!(find(&query), expect(&[("low.txt", None)]));
        query.since = Some(1_001);
        assert_eq!(find(&query), expect(&[]));
        let folders = |_: &[u8], folder: bool| folder;
        let query = Query {
            of_type: Some(&folders),
            ..Query::default()
        };
        assert_eq!(find(&query), expect(&[("a", None), ("b", None)]));
    }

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
        let query = named("needle");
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
        let query = named("match");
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
        let query = named("match");
        let mut hits = Vec::new();

        let end = walk(root.path(), &query, 1, || false, |hit| hits.push(hit.name));

        assert_eq!(end, End::Limited);
        assert_eq!(hits.len(), 1);
    }

    #[test]
    fn filename_search_parallel_walk_matches_nested_dirs_files_and_symlinks_only() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("hit-outside.txt"), []).unwrap();

        let mut expected = BTreeSet::new();
        for branch in 0..12 {
            let bdir = root.path().join(format!("branch_{branch:02}"));
            let deep = bdir.join("level2/level3");
            fs::create_dir_all(&deep).unwrap();
            let hidden = bdir.join(".secret");
            fs::create_dir(&hidden).unwrap();
            fs::write(hidden.join("hit-hidden.txt"), []).unwrap();
            if branch % 3 == 0 {
                let hit_dir = deep.join(format!("hit-dir-{branch}"));
                fs::create_dir(&hit_dir).unwrap();
                expected.insert(hit_dir);
            }
            let hit_file = deep.join(format!("hit-file-{branch}.dat"));
            fs::write(&hit_file, []).unwrap();
            expected.insert(hit_file);
            let link = bdir.join(format!("hit-link-{branch}"));
            symlink(outside.path(), &link).unwrap();
            expected.insert(link);
            // Non-matching noise files alongside matches.
            for n in 0..10 {
                fs::write(deep.join(format!("noise-{n}.txt")), []).unwrap();
            }
        }

        let query = named("hit-");
        let mut found = BTreeSet::new();
        let end = walk(
            root.path(),
            &query,
            100,
            || false,
            |hit| {
                found.insert(hit.parent.join(hit.name));
            },
        );
        assert_eq!(end, End::Complete);
        assert_eq!(found, expected);
    }

    #[test]
    fn filename_search_parallel_respects_limit_and_mid_walk_cancellation() {
        let root = tempfile::tempdir().unwrap();
        for branch in 0..8 {
            let dir = root.path().join(format!("b{branch}"));
            fs::create_dir_all(dir.join("sub")).unwrap();
            for n in 0..5 {
                fs::write(dir.join(format!("sub/target-{branch}-{n}")), []).unwrap();
            }
        }
        let query = named("target-");

        let mut limited = Vec::new();
        let end = walk(
            root.path(),
            &query,
            7,
            || false,
            |hit| limited.push(hit.parent.join(hit.name)),
        );
        assert_eq!(end, End::Limited);
        assert_eq!(limited.len(), 7);

        let cancel = Cell::new(false);
        let mut cancelled_hits = Vec::new();
        let end = walk(
            root.path(),
            &query,
            100,
            || cancel.get(),
            |hit| {
                cancelled_hits.push(hit.parent.join(hit.name));
                if cancelled_hits.len() == 3 {
                    cancel.set(true);
                }
            },
        );
        assert_eq!(end, End::Cancelled);
        assert_eq!(cancelled_hits.len(), 3);
    }

    #[test]
    fn filename_search_reports_partial_for_unreadable_child_and_excessive_depth() {
        // Depth > MAX_DEPTH returns End::Partial.
        let deep_root = tempfile::tempdir().unwrap();
        let mut dir_fd = rustix::fs::open(
            deep_root.path(),
            OFlags::RDONLY | OFlags::DIRECTORY,
            Mode::empty(),
        )
        .unwrap();
        for _ in 0..=MAX_DEPTH {
            rustix::fs::mkdirat(&dir_fd, "d", Mode::RWXU).unwrap();
            dir_fd = rustix::fs::openat(
                &dir_fd,
                "d",
                OFlags::RDONLY | OFlags::DIRECTORY,
                Mode::empty(),
            )
            .unwrap();
        }
        let query = named("never-matches");
        assert_eq!(
            walk(deep_root.path(), &query, 10, || false, |_| {}),
            End::Partial
        );

        // Unreadable subdirectory returns End::Partial (skip for root).
        if rustix::process::geteuid().is_root() {
            return;
        }
        let perm_root = tempfile::tempdir().unwrap();
        let parent = perm_root.path().join("parent");
        let closed = parent.join("closed");
        fs::create_dir_all(&closed).unwrap();
        fs::write(parent.join("ok-match.txt"), []).unwrap();
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
        let query = named("ok-match");
        let mut hits = Vec::new();
        let end = walk(
            perm_root.path(),
            &query,
            10,
            || false,
            |hit| hits.push(hit.name),
        );
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(end, End::Partial);
        assert_eq!(hits, [OsString::from("ok-match.txt")]);
    }
}
