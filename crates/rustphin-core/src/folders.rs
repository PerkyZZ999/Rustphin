//! Folders' sizes (W-189, R-025): what is asked of whatever walks them, one
//! listing's totals, and the totals remembered for the run. The walk itself
//! is the platform's; the core reaches it through [`FolderWalker`], as it
//! reaches the trash through `Trash`.

use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

/// What is inside a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FolderTotal {
    /// The bytes of the files inside, hidden ones included: a file with
    /// several hard links once, a symbolic link as its own length.
    pub bytes: u64,
    /// Entries found, folders included.
    pub items: u64,
    /// Entries that could not be read, so are missing from `bytes`.
    pub unreadable: u64,
    /// Entries directly inside, once the folder's own listing is read
    /// (the Items column, W-241); 0 until then.
    pub direct: u64,
}

/// How far one folder's count is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderCount {
    /// Still running: the total so far.
    Counting(FolderTotal),
    /// Finished.
    Counted(FolderTotal),
    /// Not a folder this can count: gone, unreadable itself, or on a
    /// filesystem left alone (D-046).
    NotCounted,
}

/// What a count tells, each folder by the number it was given with.
pub type Found<'a> = dyn FnMut(&[(u32, FolderCount)]) + 'a;

/// Counts folders' contents, many at once.
pub trait FolderWalker: Send + Sync {
    /// Counts every folder `next` gives until it has no more, and returns
    /// when all are told or `cancelled` says to stop.
    ///
    /// `next` is asked from several threads, each time a folder can be
    /// started, so that its order can follow what is in view; its number is
    /// what `found` is told. `found` and `cancelled` are called on the
    /// caller's thread. A running total comes once a folder has taken a
    /// tenth of a second, then at most five times a second.
    fn count(
        &self,
        next: &(dyn Fn() -> Option<(u32, PathBuf)> + Sync),
        cancelled: &dyn Fn() -> bool,
        found: &mut Found<'_>,
    );
}

/// Entries whose totals are kept together.
const CHUNK: usize = 256;
/// Folders whose totals are remembered (D-046).
const REMEMBERED: usize = 100_000;
/// A folder that keeps changing is counted again no more often than this,
/// nor than a hundred times as long as counting it takes (W-194): a log
/// written in the home had every folder below walked each few seconds.
const REST: Duration = Duration::from_secs(30);

/// The totals of one listing's folders, by entry. A copy shares what did
/// not change, so each update the view is sent costs little.
#[derive(Debug, Clone, Default)]
pub struct FolderTotals {
    listing: u64,
    chunks: Vec<Option<Arc<[Option<FolderCount>; CHUNK]>>>,
}

impl FolderTotals {
    pub(crate) fn of(listing: u64) -> Self {
        Self {
            listing,
            chunks: Vec::new(),
        }
    }

    /// The listing these are of ([`crate::Snapshot::listing`]): entry
    /// numbers mean nothing in another.
    pub fn listing(&self) -> u64 {
        self.listing
    }

    /// The total of the entry with this id; `None` while it waits, and for
    /// what is not a folder.
    pub fn get(&self, id: u32) -> Option<FolderCount> {
        let id = id as usize;
        self.chunks.get(id / CHUNK)?.as_ref()?[id % CHUNK]
    }

    pub(crate) fn set(&mut self, id: u32, count: FolderCount) {
        let id = id as usize;
        if self.chunks.len() <= id / CHUNK {
            self.chunks.resize(id / CHUNK + 1, None);
        }
        let chunk = self.chunks[id / CHUNK].get_or_insert_with(|| Arc::new([None; CHUNK]));
        Arc::make_mut(chunk)[id % CHUNK] = Some(count);
    }

    /// Whether the entry's count is over, with a total or without.
    pub(crate) fn is_known(&self, id: u32) -> bool {
        matches!(
            self.get(id),
            Some(FolderCount::Counted(_) | FolderCount::NotCounted)
        )
    }
}

#[derive(Debug, Default)]
struct Remembered {
    counts: HashMap<Arc<Path>, FolderCount>,
    oldest: VecDeque<Arc<Path>>,
}

/// What counts folders for every model of the process, and the totals it
/// found in this run. Nothing is saved (D-046).
pub struct FolderSizer {
    walker: Arc<dyn FolderWalker>,
    remembered: Mutex<Remembered>,
    capacity: usize,
    rest: Duration,
}

impl FolderSizer {
    /// Counts through `walker`.
    pub fn new(walker: Arc<dyn FolderWalker>) -> Self {
        Self::with_limits(walker, REMEMBERED, REST)
    }

    pub(crate) fn with_limits(
        walker: Arc<dyn FolderWalker>,
        capacity: usize,
        rest: Duration,
    ) -> Self {
        Self {
            walker,
            remembered: Mutex::default(),
            capacity,
            rest,
        }
    }

    pub(crate) fn walker(&self) -> &dyn FolderWalker {
        &*self.walker
    }

    pub(crate) fn rest(&self) -> Duration {
        self.rest
    }

    fn remembered(&self) -> MutexGuard<'_, Remembered> {
        // Both halves change together, so a poisoned lock is still usable.
        self.remembered
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The last finished count of the folder at `path`.
    pub(crate) fn recall(&self, path: &Path) -> Option<FolderCount> {
        self.remembered().counts.get(path).copied()
    }

    /// Remembers a finished count, forgetting the first learnt when full.
    pub(crate) fn remember(&self, path: PathBuf, count: FolderCount) {
        let mut remembered = self.remembered();
        if let Some(kept) = remembered.counts.get_mut(path.as_path()) {
            *kept = count;
            return;
        }
        if remembered.oldest.len() >= self.capacity
            && let Some(first) = remembered.oldest.pop_front()
        {
            remembered.counts.remove(&first);
        }
        let path: Arc<Path> = path.into();
        remembered.oldest.push_back(Arc::clone(&path));
        remembered.counts.insert(path, count);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoWalk;

    impl FolderWalker for NoWalk {
        fn count(
            &self,
            _: &(dyn Fn() -> Option<(u32, PathBuf)> + Sync),
            _: &dyn Fn() -> bool,
            _: &mut Found<'_>,
        ) {
        }
    }

    fn bytes(bytes: u64) -> FolderCount {
        FolderCount::Counted(FolderTotal {
            bytes,
            ..FolderTotal::default()
        })
    }

    #[test]
    fn what_is_remembered_is_bounded_and_the_first_learnt_goes_first() {
        let sizer = FolderSizer::with_limits(Arc::new(NoWalk), 2, REST);
        for (path, size) in [("/a", 1), ("/b", 2), ("/a", 3), ("/c", 4)] {
            sizer.remember(path.into(), bytes(size));
        }
        assert_eq!(sizer.recall(Path::new("/a")), None);
        assert_eq!(sizer.recall(Path::new("/b")), Some(bytes(2)));
        assert_eq!(sizer.recall(Path::new("/c")), Some(bytes(4)));
    }

    #[test]
    fn a_copy_keeps_its_totals_while_the_original_goes_on() {
        let mut totals = FolderTotals::of(7);
        totals.set(1000, bytes(1));
        let sent = totals.clone();
        totals.set(1000, bytes(2));
        totals.set(3, bytes(3));
        assert_eq!((sent.get(1000), sent.get(3)), (Some(bytes(1)), None));
        assert_eq!(
            (totals.get(1000), totals.get(3)),
            (Some(bytes(2)), Some(bytes(3)))
        );
        assert_eq!((totals.get(4000), totals.listing()), (None, 7));
    }
}
