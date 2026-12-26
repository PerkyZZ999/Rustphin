//! Headless core of the Rustphin file manager.
//!
//! Nothing in this crate depends on a UI toolkit, Wayland or D-Bus. Work runs on
//! worker threads owned by the crate and reaches consumers as immutable
//! [`Snapshot`]s over a channel.

pub mod archive;
mod details;
mod entry;
mod filter;
mod folders;
mod fs;
mod mode;
mod model;
pub mod ops;
mod recent;
mod rename;
mod search;
mod selection;
mod sort;

pub use entry::{CHUNK_LEN, Chunk, EntryKind, EntryStore, display_name};
pub use filter::NameFilter;
pub use folders::{FolderCount, FolderSizer, FolderTotal, FolderTotals, FolderWalker, Found};
pub use fs::{
    COPY_STEP, DirEntryInfo, DirMetadata, DirSink, FileInfo, Fs, Metadata, NewFile, Pread,
    RawEntry, ReadSeek, RealFs, RemovedLeaves, StagedCopier, UNKNOWN_ID, UNKNOWN_TIME, WatchGuard,
};
pub use mode::{
    combine_mode, execute_bit, has_bit, has_special, mode_inside, octal_mode, permission_bits,
    read_bit, symbolic_mode, with_bit, write_bit,
};
pub use model::{DirectoryModel, LoadError, ModelEvent, Snapshot, ViewOptions};
pub use recent::{RECENT_LOCATION_LIMIT, RecentKey, RecentLocations};
pub use rename::{CaseChange, NameProblem, Preview, PreviewRow, RenameRules};
pub use search::{MatchScore, SearchQuery};
pub use selection::Selection;
pub use sort::{SortKey, natural_cmp};
