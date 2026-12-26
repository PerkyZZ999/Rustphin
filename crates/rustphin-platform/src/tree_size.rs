//! The walk behind folders' sizes (W-189, D-046, docs/history/plans.md).
//!
//! Threads of the count's own share the folders being counted, each taking
//! the next piece of the folder served least, so small folders finish while
//! a large one runs. A folder with many files hands them over in batches:
//! otherwise one flat folder of 500,000 files keeps to one thread.
//!
//! Nothing below a folder is reached through a symbolic link or a mount
//! point: each folder is opened from the counted one's own descriptor with
//! `openat2`, so a link put in a folder's place cannot divert the walk and
//! a bind mount cannot make it endless.

use std::{
    collections::HashSet,
    ffi::CStr,
    mem::MaybeUninit,
    os::fd::{AsFd, BorrowedFd, OwnedFd},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use rustix::{
    fs::{AtFlags, FileType, Mode, OFlags, RawDir, ResolveFlags, StatxFlags},
    io::Errno,
};
use rustphin_core::{FolderCount, FolderTotal, FolderWalker, Found};

/// Files read by one thread at a time.
const BATCH: usize = 1024;
/// Folders counted at once. Each holds one descriptor.
const AT_ONCE: usize = 32;
/// Threads at most: 8 saturates NVMe and dcache walks while halving thread
/// spawn and buffer overhead on small folder trees.
const THREADS: usize = 8;
/// The buffer a listing is read into.
const LISTING: usize = 64 * 1024;
/// What `stx_blocks` counts in, whatever the filesystem's own block size.
pub(crate) const BLOCK: u64 = 512;
/// A path no longer than this is opened in one step (`PATH_MAX` is 4,096).
const STEP: usize = 3072;
/// How often the caller is asked whether to stop.
const TICK: Duration = Duration::from_millis(10);
/// A count shows its running total once it has taken this long…
const SHOWN_AFTER: Duration = Duration::from_millis(100);
/// …and then this often.
const SHOWN_EVERY: Duration = Duration::from_millis(200);

/// Filesystems whose folders keep the dash: remote ones, FUSE, those the
/// kernel makes up, and automount points, which opening would mount.
const LEFT_ALONE: [u32; 21] = [
    0x6969,      // NFS
    0x517b,      // SMB
    0xfe53_4d42, // SMB 2
    0xff53_4d42, // CIFS
    0x6573_5546, // FUSE
    0x0102_1997, // 9P
    0x5346_414f, // AFS
    0x6b41_4653, // kernel AFS
    0x7375_7245, // Coda
    0x00c3_6400, // Ceph
    0x9fa0,      // proc
    0x6265_6572, // sysfs
    0x6462_6720, // debugfs
    0x7472_6163, // tracefs
    0x0027_e0eb, // cgroup
    0x6367_7270, // cgroup 2
    0x7363_6673, // securityfs
    0x1cd1,      // devpts
    0x0187,      // autofs
    0x0bd0_0bd0, // Lustre
    0x4750_4653, // GPFS
];

/// How a count runs.
#[derive(Debug, Clone, Copy)]
pub struct TreeWalker {
    /// Runs only when the processor has nothing else to do.
    idle: bool,
    /// Leaves the filesystems of [`LEFT_ALONE`] uncounted.
    local_only: bool,
    /// Adds up the blocks on the disk, those of folders too, in place of the
    /// sizes, and counts a file with several links once in the whole walk.
    allocated: bool,
}

impl TreeWalker {
    /// For the Size column: out of the way, and local disks only (D-046).
    pub fn for_column() -> Self {
        Self {
            idle: true,
            local_only: true,
            allocated: false,
        }
    }

    /// For Properties, which someone waits on: any filesystem.
    pub fn for_properties() -> Self {
        Self {
            idle: false,
            local_only: false,
            allocated: false,
        }
    }

    /// For Disk Usage (W-276), which someone waits on: space on local disks.
    pub(crate) fn for_disk_usage() -> Self {
        Self {
            idle: false,
            local_only: true,
            allocated: true,
        }
    }
}

/// One folder being counted.
struct Root {
    id: u32,
    fd: OwnedFd,
    started: Instant,
    bytes: AtomicU64,
    items: AtomicU64,
    unreadable: AtomicU64,
    /// Entries in the folder itself, once its listing is read.
    direct: AtomicU64,
    /// It could not be listed itself.
    refused: AtomicBool,
    /// The files with several links met so far.
    linked: Mutex<Linked>,
}

/// Files with several links, by device and inode.
pub(crate) type Linked = HashSet<(u32, u32, u64)>;

impl Root {
    fn total(&self) -> FolderTotal {
        FolderTotal {
            bytes: self.bytes.load(Ordering::Relaxed),
            items: self.items.load(Ordering::Relaxed),
            unreadable: self.unreadable.load(Ordering::Relaxed),
            direct: self.direct.load(Ordering::Relaxed),
        }
    }
}

enum Job {
    /// A folder to list, by its path below the root; empty for the root.
    Folder(Vec<u8>),
    /// Files of the folder at `path`, their names each ending in a NUL.
    Files {
        dir: Arc<OwnedFd>,
        path: Arc<[u8]>,
        names: Vec<u8>,
    },
}

struct Active {
    root: Arc<Root>,
    jobs: Vec<Job>,
    running: usize,
    served: u64,
    told: Option<Instant>,
}

#[derive(Default)]
struct Queue {
    active: Vec<Active>,
    /// Roots being opened, not yet in `active`.
    opening: usize,
    /// `next` has no more.
    exhausted: bool,
}

struct Walk<'a> {
    how: TreeWalker,
    next: &'a (dyn Fn() -> Option<(u32, PathBuf)> + Sync),
    queue: Mutex<Queue>,
    work: Condvar,
    stop: AtomicBool,
    /// The files with several links that the whole walk has met, when it
    /// counts them once ([`TreeWalker::allocated`]).
    linked: Mutex<Linked>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Nothing that runs under these locks can leave its value half-changed.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl FolderWalker for TreeWalker {
    fn count(
        &self,
        next: &(dyn Fn() -> Option<(u32, PathBuf)> + Sync),
        cancelled: &dyn Fn() -> bool,
        found: &mut Found<'_>,
    ) {
        self.walk(Linked::new(), next, cancelled, found);
    }
}

impl TreeWalker {
    /// [`FolderWalker::count`], where the files `linked` have been counted.
    pub(crate) fn walk(
        &self,
        linked: Linked,
        next: &(dyn Fn() -> Option<(u32, PathBuf)> + Sync),
        cancelled: &dyn Fn() -> bool,
        found: &mut Found<'_>,
    ) {
        let (finished, results) = flume::unbounded();
        let walk = Walk {
            how: *self,
            next,
            queue: Mutex::default(),
            work: Condvar::new(),
            stop: AtomicBool::new(false),
            linked: Mutex::new(linked),
        };
        let threads = thread::available_parallelism()
            .map_or(1, usize::from)
            .min(THREADS);
        let walk_ref = &walk;
        thread::scope(|scope| {
            let workers: Vec<_> = (0..threads)
                .filter_map(|index| {
                    let tx = finished.clone();
                    thread::Builder::new()
                        .name(format!("rustphin-size-{index}"))
                        .spawn_scoped(scope, move || walk_ref.work(tx))
                        // The others do its share.
                        .ok()
                })
                .collect();
            // Drop the template sender so `results.recv_timeout(TICK)` wakes
            // immediately with `Disconnected` once all workers exit instead of
            // sleeping out the full 10 ms tick.
            drop(finished);
            let mut told = Vec::new();
            loop {
                if cancelled() {
                    break;
                }
                let mut disconnected = false;
                match results.recv_timeout(TICK) {
                    Ok(result) => told.push(result),
                    Err(flume::RecvTimeoutError::Timeout) => {}
                    Err(flume::RecvTimeoutError::Disconnected) => disconnected = true,
                }
                told.extend(results.try_iter());
                let over = disconnected || workers.iter().all(|worker| worker.is_finished());
                if !over {
                    walk.running_totals(&mut told);
                }
                if !told.is_empty() {
                    found(&told);
                    told.clear();
                }
                if over {
                    break;
                }
            }
            walk.stop.store(true, Ordering::Relaxed);
            // Under the lock, so no worker misses it between looking and waiting.
            let _queue = lock(&walk.queue);
            walk.work.notify_all();
        });
    }
}

impl Walk<'_> {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// One thread: starts folders while few are being counted, else works
    /// on the one served least.
    fn work(&self, finished: flume::Sender<(u32, FolderCount)>) {
        if self.how.idle {
            run_when_idle();
        }
        let mut buffer = vec![MaybeUninit::<u8>::uninit(); LISTING];
        let mut queue = lock(&self.queue);
        while !self.stopped() {
            if !queue.exhausted && queue.active.len() + queue.opening < AT_ONCE {
                queue.opening += 1;
                drop(queue);
                let asked = (self.next)();
                let opened = asked.as_ref().map(|(id, path)| self.root(*id, path));
                queue = lock(&self.queue);
                queue.opening -= 1;
                match (asked, opened) {
                    (Some(_), Some(Some(root))) => queue.active.push(Active {
                        root: Arc::new(root),
                        jobs: vec![Job::Folder(Vec::new())],
                        running: 0,
                        served: 0,
                        told: None,
                    }),
                    (Some((id, _)), _) => {
                        let _ = finished.send((id, FolderCount::NotCounted));
                    }
                    (None, _) => queue.exhausted = true,
                }
                self.work.notify_all();
                continue;
            }
            let least = queue
                .active
                .iter_mut()
                .filter(|active| !active.jobs.is_empty())
                .min_by_key(|active| active.served);
            let Some(active) = least else {
                if queue.exhausted && queue.opening == 0 && queue.active.is_empty() {
                    self.work.notify_all();
                    return;
                }
                queue = self
                    .work
                    .wait(queue)
                    .unwrap_or_else(PoisonError::into_inner);
                continue;
            };
            let Some(job) = active.jobs.pop() else {
                continue;
            };
            active.running += 1;
            active.served += 1;
            let root = Arc::clone(&active.root);
            drop(queue);
            match job {
                Job::Folder(path) => self.list(&root, path, &mut buffer),
                Job::Files { dir, path, names } => self.files(&root, dir.as_fd(), &path, &names),
            }
            queue = lock(&self.queue);
            let Some(at) = queue
                .active
                .iter()
                .position(|active| Arc::ptr_eq(&active.root, &root))
            else {
                continue;
            };
            queue.active[at].running -= 1;
            if queue.active[at].running == 0 && queue.active[at].jobs.is_empty() {
                queue.active.swap_remove(at);
                if !self.stopped() {
                    let count = if root.refused.load(Ordering::Relaxed) {
                        FolderCount::NotCounted
                    } else {
                        FolderCount::Counted(root.total())
                    };
                    let _ = finished.send((root.id, count));
                }
                self.work.notify_all();
            }
        }
    }

    /// Opens a folder to count, without reading it or mounting anything.
    fn root(&self, id: u32, path: &Path) -> Option<Root> {
        let fd = rustix::fs::open(
            path,
            OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .ok()?;
        let stat = rustix::fs::fstat(&fd).ok()?;
        if !FileType::from_raw_mode(stat.st_mode).is_dir() {
            return None;
        }
        if self.how.local_only && !local_filesystem(fd.as_fd()).ok()? {
            return None;
        }
        Some(Root {
            id,
            fd,
            started: Instant::now(),
            bytes: AtomicU64::new(0),
            items: AtomicU64::new(0),
            unreadable: AtomicU64::new(0),
            direct: AtomicU64::new(0),
            refused: AtomicBool::new(false),
            linked: Mutex::default(),
        })
    }

    fn hand_over(&self, root: &Arc<Root>, jobs: impl IntoIterator<Item = Job>) {
        let mut queue = lock(&self.queue);
        if let Some(active) = queue
            .active
            .iter_mut()
            .find(|active| Arc::ptr_eq(&active.root, root))
        {
            let before = active.jobs.len();
            active.jobs.extend(jobs);
            match active.jobs.len() - before {
                0 => {}
                1 => self.work.notify_one(),
                _ => self.work.notify_all(),
            }
        }
    }

    /// Lists the folder at `path` below `root`.
    fn list(&self, root: &Arc<Root>, path: Vec<u8>, buffer: &mut [MaybeUninit<u8>]) {
        let dir = match open_below(root.fd.as_fd(), &path) {
            Ok(dir) => Arc::new(dir),
            Err(error) => {
                if path.is_empty() {
                    root.refused.store(true, Ordering::Relaxed);
                } else if !matches!(
                    error,
                    // Mounted there, or no longer a folder of this one.
                    Errno::XDEV | Errno::NOENT | Errno::NOTDIR | Errno::LOOP
                ) {
                    root.unreadable.fetch_add(1, Ordering::Relaxed);
                }
                return;
            }
        };
        if self.how.allocated
            && let Ok(stat) = rustix::fs::statx(&dir, c"", AtFlags::EMPTY_PATH, StatxFlags::BLOCKS)
        {
            root.bytes
                .fetch_add(stat.stx_blocks * BLOCK, Ordering::Relaxed);
        }
        let path: Arc<[u8]> = path.into();
        let mut folders = Vec::new();
        let mut names = Vec::new();
        let mut named = 0;
        let mut local_items: u64 = 0;
        let mut direct: u64 = 0;
        let mut entries = RawDir::new(&dir, buffer);
        while let Some(entry) = entries.next() {
            if self.stopped() {
                return;
            }
            let Ok(entry) = entry else {
                root.unreadable.fetch_add(1, Ordering::Relaxed);
                break;
            };
            let name = entry.file_name().to_bytes();
            if name == b"." || name == b".." {
                continue;
            }
            local_items += 1;
            direct += 1;
            match entry.file_type() {
                FileType::Directory => folders.push(Job::Folder(below(&path, name))),
                FileType::RegularFile | FileType::Symlink | FileType::Unknown => {
                    names.extend_from_slice(entry.file_name().to_bytes_with_nul());
                    named += 1;
                    if named == BATCH {
                        named = 0;
                        root.items.fetch_add(local_items, Ordering::Relaxed);
                        local_items = 0;
                        // With the folders met so far, for the others to start on.
                        folders.push(Job::Files {
                            dir: Arc::clone(&dir),
                            path: Arc::clone(&path),
                            names: std::mem::take(&mut names),
                        });
                        self.hand_over(root, folders.drain(..));
                    }
                }
                // Devices, pipes and sockets hold no bytes.
                _ => {}
            }
        }
        if local_items > 0 {
            root.items.fetch_add(local_items, Ordering::Relaxed);
        }
        if path.is_empty() {
            root.direct.store(direct, Ordering::Relaxed);
        }
        if !folders.is_empty() {
            self.hand_over(root, folders);
        }
        self.files(root, dir.as_fd(), &path, &names);
    }

    /// Adds up the files `names` of the folder at `path`.
    fn files(&self, root: &Arc<Root>, dir: BorrowedFd<'_>, path: &[u8], names: &[u8]) {
        let measure = if self.how.allocated {
            StatxFlags::BLOCKS
        } else {
            StatxFlags::SIZE
        };
        let wanted = StatxFlags::TYPE | measure | StatxFlags::NLINK | StatxFlags::INO;
        let linked = if self.how.allocated {
            &self.linked
        } else {
            &root.linked
        };
        let how = AtFlags::SYMLINK_NOFOLLOW | AtFlags::STATX_DONT_SYNC | AtFlags::NO_AUTOMOUNT;
        let mut bytes = 0;
        let mut rest = names;
        while let Ok(name) = CStr::from_bytes_until_nul(rest) {
            if self.stopped() {
                return;
            }
            rest = &rest[name.to_bytes_with_nul().len()..];
            let stat = match rustix::fs::statx(dir, name, how, wanted) {
                Ok(stat) => stat,
                // It went away meanwhile.
                Err(Errno::NOENT) => continue,
                Err(_) => {
                    root.unreadable.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
            };
            match FileType::from_raw_mode(stat.stx_mode.into()) {
                // A filesystem whose listing tells no types.
                FileType::Directory => {
                    self.hand_over(root, [Job::Folder(below(path, name.to_bytes()))]);
                }
                FileType::RegularFile | FileType::Symlink => {
                    let counts = stat.stx_nlink < 2
                        || lock(linked).insert((
                            stat.stx_dev_major,
                            stat.stx_dev_minor,
                            stat.stx_ino,
                        ));
                    if counts {
                        bytes += if self.how.allocated {
                            stat.stx_blocks * BLOCK
                        } else {
                            stat.stx_size
                        };
                    }
                }
                _ => {}
            }
        }
        if bytes > 0 {
            root.bytes.fetch_add(bytes, Ordering::Relaxed);
        }
    }

    /// The running totals due to be told.
    fn running_totals(&self, told: &mut Vec<(u32, FolderCount)>) {
        let now = Instant::now();
        for active in &mut lock(&self.queue).active {
            let due = match active.told {
                Some(last) => now - last >= SHOWN_EVERY,
                None => now.saturating_duration_since(active.root.started) >= SHOWN_AFTER,
            };
            if due {
                active.told = Some(now);
                told.push((active.root.id, FolderCount::Counting(active.root.total())));
            }
        }
    }
}

/// The path of `name` in the folder at `path`.
fn below(path: &[u8], name: &[u8]) -> Vec<u8> {
    let mut joined = Vec::with_capacity(path.len() + 1 + name.len());
    if !path.is_empty() {
        joined.extend_from_slice(path);
        joined.push(b'/');
    }
    joined.extend_from_slice(name);
    joined
}

/// Opens the folder at `path` below `root` for listing: no symbolic link on
/// the way, no other mount, and any depth.
pub(crate) fn open_below(root: BorrowedFd<'_>, path: &[u8]) -> rustix::io::Result<OwnedFd> {
    let open = |from: BorrowedFd<'_>, path: &[u8], flags: OFlags| {
        rustix::fs::openat2(
            from,
            path,
            flags | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
            ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
        )
    };
    let mut rest = path;
    let mut step: Option<OwnedFd> = None;
    // A name is at most 255 bytes, so a slash is always near enough.
    while rest.len() > STEP
        && let Some(cut) = rest[..STEP].iter().rposition(|&byte| byte == b'/')
    {
        let from = step.as_ref().map_or(root, |fd| fd.as_fd());
        step = Some(open(from, &rest[..cut], OFlags::PATH)?);
        rest = &rest[cut + 1..];
    }
    let from = step.as_ref().map_or(root, |fd| fd.as_fd());
    let last = if rest.is_empty() { &b"."[..] } else { rest };
    open(from, last, OFlags::RDONLY)
}

/// Checks the filesystem behind an already-open descriptor without traversing it.
pub(crate) fn local_filesystem(fd: BorrowedFd<'_>) -> rustix::io::Result<bool> {
    // The kernel's magic numbers are 32 bits, whatever `f_type`'s width.
    Ok(!LEFT_ALONE.contains(&(rustix::fs::fstatfs(fd)?.f_type as u32)))
}

/// Puts the calling thread in the idle class.
fn run_when_idle() {
    let priority = libc::sched_param { sched_priority: 0 };
    // SAFETY: the parameter outlives the call, and id 0 is this thread only.
    // Refused, the thread counts at the usual priority.
    let _ = unsafe { libc::sched_setscheduler(0, libc::SCHED_IDLE, &priority) };
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::{
        collections::HashMap,
        ffi::OsStr,
        fs,
        os::unix::{
            ffi::OsStrExt,
            fs::{PermissionsExt, symlink},
        },
        sync::atomic::AtomicUsize,
    };

    use super::*;

    /// Every folder of `paths`, counted as the Size column does.
    fn counted(paths: &[PathBuf]) -> HashMap<u32, FolderCount> {
        let at = AtomicUsize::new(0);
        let next = || {
            let at = at.fetch_add(1, Ordering::Relaxed);
            paths.get(at).map(|path| (at as u32, path.clone()))
        };
        let mut last = HashMap::new();
        TreeWalker::for_column().count(&next, &|| false, &mut |found| {
            for &(id, count) in found {
                assert!(
                    !matches!(last.get(&id), Some(FolderCount::Counted(_))),
                    "nothing follows a folder's total"
                );
                last.insert(id, count);
            }
        });
        last
    }

    fn total(path: &Path) -> FolderTotal {
        match counted(&[path.to_owned()])[&0] {
            FolderCount::Counted(total) => total,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn each_of_many_folders_gets_its_own_total() {
        let dir = tempfile::tempdir().unwrap();
        // More than are counted at once, the empty one included.
        let paths: Vec<PathBuf> = (0..AT_ONCE * 4)
            .map(|n| {
                let folder = dir.path().join(n.to_string());
                fs::create_dir_all(folder.join(".hidden/inner")).unwrap();
                fs::write(folder.join(".hidden/inner/file"), vec![0; n]).unwrap();
                folder
            })
            .collect();
        let found = counted(&paths);
        assert_eq!(found.len(), paths.len());
        for n in 0..paths.len() {
            let expected = FolderTotal {
                bytes: n as u64,
                items: 3,
                unreadable: 0,
                direct: 1,
            };
            assert_eq!(found[&(n as u32)], FolderCount::Counted(expected), "{n}");
        }
        assert!(counted(&[]).is_empty());
    }

    #[test]
    fn a_folder_of_many_files_loses_none_between_its_batches() {
        let dir = tempfile::tempdir().unwrap();
        let files = BATCH * 3 + 7;
        for n in 0..files {
            fs::write(dir.path().join(format!("f{n}")), [b'x'; 2]).unwrap();
        }
        fs::create_dir(dir.path().join("inner")).unwrap();
        fs::write(dir.path().join("inner/file"), b"abc").unwrap();
        let expected = FolderTotal {
            bytes: files as u64 * 2 + 3,
            items: files as u64 + 2,
            unreadable: 0,
            direct: files as u64 + 1,
        };
        assert_eq!(total(dir.path()), expected);
    }

    #[test]
    fn a_hard_link_counts_once_in_each_folder_and_a_link_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let (one, two) = (dir.path().join("one"), dir.path().join("two"));
        fs::create_dir_all(one.join("inner")).unwrap();
        fs::create_dir(&two).unwrap();
        fs::write(one.join("file"), [0; 1000]).unwrap();
        fs::hard_link(one.join("file"), one.join("inner/again")).unwrap();
        fs::hard_link(one.join("file"), two.join("again")).unwrap();
        symlink("../../two", one.join("inner/to-two")).unwrap();
        // As `du --apparent-size`: a link is its own length.
        assert_eq!(total(&one).bytes, 1000 + "../../two".len() as u64);
        assert_eq!(total(&two).bytes, 1000);
    }

    #[test]
    fn names_that_are_not_utf_8_are_counted() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join(OsStr::from_bytes(b"caf\xe9"));
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join(OsStr::from_bytes(b"\xff\xfe")), b"12345").unwrap();
        assert_eq!(total(dir.path()).bytes, 5);
        assert_eq!(total(&folder).bytes, 5);
    }

    #[test]
    fn a_tree_deeper_than_a_path_can_be_is_counted_to_the_bottom() {
        let dir = tempfile::tempdir().unwrap();
        let name = "d".repeat(200);
        let mut at = rustix::fs::open(
            dir.path(),
            OFlags::RDONLY | OFlags::DIRECTORY,
            Mode::empty(),
        )
        .unwrap();
        for _ in 0..50 {
            rustix::fs::mkdirat(&at, &name, Mode::RWXU).unwrap();
            at = rustix::fs::openat(
                &at,
                &name,
                OFlags::RDONLY | OFlags::DIRECTORY,
                Mode::empty(),
            )
            .unwrap();
        }
        let file = rustix::fs::openat(
            &at,
            "file",
            OFlags::WRONLY | OFlags::CREATE,
            Mode::RUSR | Mode::WUSR,
        )
        .unwrap();
        rustix::io::write(&file, b"bottom").unwrap();
        let expected = FolderTotal {
            bytes: 6,
            items: 51,
            unreadable: 0,
            direct: 1,
        };
        assert_eq!(total(dir.path()), expected);
    }

    #[test]
    fn what_cannot_be_read_is_said_and_a_closed_folder_itself_is_not_counted() {
        if rustix::process::geteuid().is_root() {
            return; // Root reads closed folders.
        }
        let dir = tempfile::tempdir().unwrap();
        let closed = dir.path().join("closed");
        fs::create_dir(&closed).unwrap();
        fs::write(dir.path().join("seen"), b"abc").unwrap();
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
        let around = total(dir.path());
        let itself = counted(std::slice::from_ref(&closed))[&0];
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!((around.bytes, around.unreadable), (3, 1));
        assert_eq!(itself, FolderCount::NotCounted);
    }

    #[test]
    fn what_is_not_a_local_folder_is_not_counted() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("file"), b"abc").unwrap();
        symlink(dir.path(), dir.path().join("link")).unwrap();
        let found = counted(&[
            dir.path().join("file"),
            dir.path().join("link"),
            dir.path().join("missing"),
            PathBuf::from("/proc"),
        ]);
        assert_eq!(found.len(), 4);
        for (id, count) in found {
            assert_eq!(count, FolderCount::NotCounted, "{id}");
        }
    }

    #[test]
    fn neither_a_mount_nor_a_link_below_a_folder_is_entered() {
        let top = rustix::fs::open("/", OFlags::PATH, Mode::empty()).unwrap();
        // Only what is mounted on it makes /proc another mount.
        assert_eq!(open_below(top.as_fd(), b"proc").unwrap_err(), Errno::XDEV);
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("real/inner")).unwrap();
        symlink("real", dir.path().join("swapped")).unwrap();
        let root = rustix::fs::open(dir.path(), OFlags::PATH, Mode::empty()).unwrap();
        assert!(open_below(root.as_fd(), b"real/inner").is_ok());
        for (path, refused) in [
            (&b"swapped"[..], Errno::NOTDIR),
            (b"swapped/inner", Errno::LOOP),
        ] {
            assert_eq!(open_below(root.as_fd(), path).unwrap_err(), refused);
        }
    }

    #[test]
    fn a_cancelled_count_stops_though_there_is_always_another_folder() {
        let dir = tempfile::tempdir().unwrap();
        for n in 0..3 {
            fs::write(dir.path().join(n.to_string()), b"x").unwrap();
        }
        // Without end: only cancelling returns.
        let next = || Some((0, dir.path().to_owned()));
        let told = std::cell::Cell::new(0);
        TreeWalker::for_column().count(&next, &|| told.get() > 0, &mut |found| {
            told.set(told.get() + found.len());
        });
        assert!(told.get() > 0);
    }

    #[test]
    fn batched_listing_reports_exact_item_and_byte_totals_across_batch_boundary() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("sub");
        fs::create_dir(&sub).unwrap();
        let file_count = BATCH + 50;
        for i in 0..file_count {
            fs::write(dir.path().join(format!("f-{i}")), b"ab").unwrap();
        }
        fs::write(sub.join("nested"), b"12345").unwrap();

        let got = total(dir.path());
        // `file_count` files + 1 subdirectory + 1 nested file
        assert_eq!(got.items, (file_count + 2) as u64);
        assert_eq!(got.bytes, (file_count as u64) * 2 + 5);
        assert_eq!(got.unreadable, 0);
    }
}
