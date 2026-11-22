//! Folders' sizes (W-189, R-025): what is asked of whatever walks them.
//! The walk itself is the platform's; the core reaches it through
//! [`FolderWalker`], as it reaches the trash through `Trash`.

use std::path::PathBuf;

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
