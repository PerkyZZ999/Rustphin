//! The directory model: navigation, background listing and published snapshots.

use std::{
    collections::{HashMap, HashSet},
    ffi::OsStr,
    io,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use rayon::prelude::*;

use crate::{
    CHUNK_LEN, EntryKind, EntryStore, FileInfo, FolderCount, FolderSizer, FolderTotals, Fs,
    Metadata, NameFilter, Selection, SortKey, WatchGuard,
    details::{Batch as DetailsBatch, Details},
    sort,
};

mod counting;

use counting::{Counted, Counting};

/// Entries whose details are read at a time, and the count after which the
/// first partial result is published; later ones follow at doubling counts.
const DETAILS_BATCH: usize = crate::details::BATCH;
/// How long to wait after a change notification before re-reading the
/// directory, so that a burst of changes causes one re-read.
const REFRESH_DELAY: Duration = Duration::from_millis(100);
/// After a re-read, wait this many times as long as it took before the next
/// one, so a huge directory under constant change is not read back to back.
const REFRESH_REST_FACTOR: u32 = 3;
/// How often, in entries, a running listing checks whether it was superseded.
const DETAILS_CANCEL_WORD_STRIDE: usize = 8;

/// Options that decide which entries are shown and in what order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewOptions {
    /// Show entries whose name starts with a dot.
    pub show_hidden: bool,
    /// List directories, and links to directories, before everything else.
    pub folders_first: bool,
    /// What to order entries by.
    pub sort: SortKey,
    /// Reverse the order. Folders stay first when `folders_first` is set.
    pub descending: bool,
    /// Load each entry's size and modification time even when the sort key
    /// does not need them, because the view shows them.
    pub details: bool,
    /// Show the entries in groups by the sort key, each under a heading.
    /// The order is the same; the view draws the headings.
    pub groups: bool,
}

impl ViewOptions {
    /// Whether these options need each entry's [`Metadata`].
    pub fn needs_details(&self) -> bool {
        self.details || self.sort.needs_details()
    }
}

impl Default for ViewOptions {
    fn default() -> Self {
        Self {
            show_hidden: false,
            folders_first: true,
            sort: SortKey::Name,
            descending: false,
            details: false,
            groups: false,
        }
    }
}

/// Why a directory could not be opened.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LoadError {
    /// The path does not exist.
    #[error("this location does not exist")]
    NotFound,
    /// The user may not read the directory.
    #[error("you do not have permission to open this location")]
    PermissionDenied,
    /// The path exists but is not a directory.
    #[error("this location is not a folder")]
    NotADirectory,
    /// Any other failure, with the system's description.
    #[error("this location could not be opened: {0}")]
    Io(String),
}

impl From<io::Error> for LoadError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::NotFound => Self::NotFound,
            io::ErrorKind::PermissionDenied => Self::PermissionDenied,
            io::ErrorKind::NotADirectory => Self::NotADirectory,
            _ => Self::Io(error.to_string()),
        }
    }
}

/// An immutable view of one directory: its visible entries in display order.
#[derive(Debug)]
pub struct Snapshot {
    path: PathBuf,
    generation: u64,
    loading: bool,
    options: ViewOptions,
    listing: u64,
    store: EntryStore,
    details: Option<Arc<Details>>,
    /// The folders' totals as they were when this was published.
    totals: Option<Arc<FolderTotals>>,
    order: Arc<[u32]>,
    /// The name filter applied, and how many rows there were before it.
    filter: Option<Arc<NameFilter>>,
    unfiltered: usize,
    /// Precomputed total byte size of non-container rows with known metadata,
    /// calculated off the UI thread when the snapshot is published.
    shown_size: Option<u64>,
}

impl Snapshot {
    /// The filter-bar filter applied to these rows, if any.
    pub fn filter(&self) -> Option<&NameFilter> {
        self.filter.as_deref()
    }

    /// Rows there would be without the name filter (hidden entries still
    /// count as the options decide).
    pub fn unfiltered_len(&self) -> usize {
        self.unfiltered
    }

    /// Identifies the listing this snapshot was built from. It stays the same
    /// while only the options change, and changes when the directory is read
    /// again; [`Self::entry_id`] values are comparable only within one listing.
    pub fn listing(&self) -> u64 {
        self.listing
    }

    /// A stable identifier of the entry shown in `row` within its listing.
    pub fn entry_id(&self, row: usize) -> u32 {
        self.order[row]
    }

    /// The first row at or after `from`, wrapping around, whose name starts
    /// with `prefix` without regard to ASCII case. Used for type-ahead.
    pub fn find_prefix(&self, prefix: &[u8], from: usize) -> Option<usize> {
        let len = self.len();
        if prefix.is_empty() || len == 0 {
            return None;
        }
        (0..len).map(|step| (from + step) % len).find(|&row| {
            self.name(row)
                .get(..prefix.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
        })
    }

    /// The row showing the entry with this id, if it is shown.
    pub fn row_of_entry(&self, id: u32) -> Option<usize> {
        self.order.iter().position(|&index| index == id)
    }

    /// The entry's size and modification time, once they have been loaded.
    /// `None` while they are loading, when the options do not ask for them, or
    /// when they could not be read.
    pub fn metadata(&self, row: usize) -> Option<Metadata> {
        self.details.as_ref()?.get(self.order[row])
    }

    /// The entry's metadata looked up directly by its listing entry id in O(1).
    pub fn metadata_by_id(&self, id: u32) -> Option<Metadata> {
        self.details.as_ref()?.get(id)
    }

    /// Whether the entry with listing entry id `id` is a container, in O(1).
    pub fn is_container_by_id(&self, id: u32) -> bool {
        (id as usize) < self.store.len() && self.store.is_container(id)
    }

    /// The total of the folder shown in `row` as it was when this was
    /// published. `newer` ([`ModelEvent::FolderSizes`]) is believed instead
    /// when it is of the same listing.
    pub fn folder_count(&self, row: usize, newer: Option<&FolderTotals>) -> Option<FolderCount> {
        newer
            .filter(|totals| totals.listing() == self.listing)
            .or(self.totals.as_deref())?
            .get(self.order[row])
    }

    /// The directory this snapshot shows.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The request this snapshot answers. Later requests have larger numbers.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Whether the listing is still running and more entries will follow.
    pub fn is_loading(&self) -> bool {
        self.loading
    }

    /// The options this snapshot was built with.
    pub fn options(&self) -> ViewOptions {
        self.options
    }

    /// Number of visible rows.
    #[inline]
    pub fn len(&self) -> usize {
        self.order.len()
    }

    /// Whether there are no visible rows.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// Total byte size of all shown non-container entries with known metadata,
    /// computed off the UI thread when this snapshot was built.
    pub fn shown_size(&self) -> Option<u64> {
        self.shown_size
    }

    /// Number of entries listed so far, including ones hidden by the options.
    pub fn total(&self) -> usize {
        self.store.len()
    }

    /// The raw file name shown in `row`.
    #[inline]
    pub fn name(&self, row: usize) -> &[u8] {
        self.store.name(self.order[row])
    }

    /// The kind of the entry shown in `row`.
    #[inline]
    pub fn kind(&self, row: usize) -> EntryKind {
        self.store.kind(self.order[row])
    }

    /// For a symbolic link in `row`: the file name it points to, so its
    /// type can be shown as the target's.
    pub fn link_target_name(&self, row: usize) -> Option<&[u8]> {
        self.store.link_target(self.order[row])
    }

    /// Whether the entry shown in `row` can be entered.
    #[inline]
    pub fn is_container(&self, row: usize) -> bool {
        self.store.is_container(self.order[row])
    }

    /// Whether the entry shown in `row` is hidden (its name starts with a
    /// dot); shown only while hidden entries are.
    #[inline]
    pub fn is_hidden(&self, row: usize) -> bool {
        self.store.is_hidden(self.order[row])
    }

    /// The full path of the entry shown in `row`.
    pub fn entry_path(&self, row: usize) -> PathBuf {
        self.path.join(OsStr::from_bytes(self.name(row)))
    }

    /// The row showing the entry called `name`, if it is visible.
    pub fn row_of(&self, name: &[u8]) -> Option<usize> {
        self.order
            .iter()
            .position(|&index| self.store.name(index) == name)
    }

    /// The rows showing each of `names`, in the same order, found in one
    /// pass over the rows: for many names at once, as after a paste, where
    /// asking [`row_of`](Self::row_of) for each would be quadratic.
    pub fn rows_of(&self, names: &[Vec<u8>]) -> Vec<Option<usize>> {
        let mut wanted: HashMap<&[u8], Vec<usize>> = HashMap::with_capacity(names.len());
        for (at, name) in names.iter().enumerate() {
            wanted.entry(name.as_slice()).or_default().push(at);
        }
        let mut found = vec![None; names.len()];
        for (row, &index) in self.order.iter().enumerate() {
            if let Some(places) = wanted.remove(self.store.name(index)) {
                for at in places {
                    found[at] = Some(row);
                }
                if wanted.is_empty() {
                    break;
                }
            }
        }
        found
    }

    /// Every name listed, shown or not, for many membership questions at
    /// once (see [`is_listed`](Self::is_listed)).
    pub fn listed_names(&self) -> HashSet<&[u8]> {
        (0..self.store.len())
            .filter_map(|index| u32::try_from(index).ok())
            .map(|index| self.store.name(index))
            .collect()
    }

    /// Whether an entry called `name` was listed, shown or not: hidden
    /// files and entries the name filter leaves out still take their name.
    pub fn is_listed(&self, name: &[u8]) -> bool {
        (0..self.store.len())
            .any(|index| u32::try_from(index).is_ok_and(|index| self.store.name(index) == name))
    }
}

/// What the model publishes to its consumer.
#[derive(Debug, Clone)]
pub enum ModelEvent {
    /// A new view of the directory being shown.
    Snapshot(Arc<Snapshot>),
    /// More folders' totals of the listing they name
    /// ([`DirectoryModel::set_folder_sizes`]). Rows do not move with these:
    /// a sort by size gets a snapshot of its own once all are in.
    FolderSizes(Arc<FolderTotals>),
    /// The directory being shown no longer exists; the model has moved to its
    /// nearest existing ancestor, whose snapshots follow.
    Moved {
        /// The request that shows the ancestor.
        generation: u64,
        /// The directory that went away.
        from: PathBuf,
    },
    /// A request to open `path` failed. The model stays at `path`, so the
    /// consumer can say so in place and Back returns to where it was.
    Failed {
        /// The failed request.
        generation: u64,
        /// The directory that could not be opened.
        path: PathBuf,
        /// Why.
        error: LoadError,
    },
}

#[derive(Debug, Clone, Default)]
struct History {
    entries: Vec<PathBuf>,
    position: usize,
}

impl History {
    fn current(&self) -> Option<&PathBuf> {
        self.entries.get(self.position)
    }
}

struct Complete {
    generation: u64,
    path: PathBuf,
    listing: u64,
    store: EntryStore,
    details: Option<Arc<Details>>,
    name_index: Option<Arc<sort::NameIndex>>,
}

/// A listing on its way to being published.
struct Listing {
    id: u64,
    store: EntryStore,
    details: Option<Arc<Details>>,
    name_index: Option<Arc<sort::NameIndex>>,
}

struct Shared {
    fs: Arc<dyn Fs>,
    events: flume::Sender<ModelEvent>,
    /// The process's CPU pool, shared by every model.
    pool: Arc<rayon::ThreadPool>,
    generation: AtomicU64,
    history: Mutex<History>,
    complete: Mutex<Option<Complete>>,
    /// The options of the latest request, for re-reads the model starts itself.
    options: Mutex<ViewOptions>,
    /// The name filter of the latest request, for re-reads.
    filter: Mutex<Option<Arc<NameFilter>>>,
    /// The directory being watched for changes, and what keeps the watch alive.
    watch: Mutex<Option<(PathBuf, WatchGuard)>>,
    /// Wakes the thread that re-reads the directory after a change.
    changed: flume::Sender<()>,
    /// A change arrived while no finished listing could be refreshed.
    dirty: AtomicBool,
    /// The counting of the folders shown.
    counting: Counting,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // No guarded section can leave these values half-updated, so a poisoned lock is still usable.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    fn is_current(&self, generation: u64) -> bool {
        self.generation.load(Ordering::Acquire) == generation
    }

    fn publish(&self, request: &Request, listing: &Listing, counted: &Counted, loading: bool) {
        let order: Arc<[u32]> = self.pool.install(|| match &listing.name_index {
            Some(index) => index.build_order(
                &listing.store,
                listing.details.as_deref(),
                counted.settled.as_deref(),
                request.options,
            ),
            None => sort::build_order(
                &listing.store,
                listing.details.as_deref(),
                counted.settled.as_deref(),
                request.options,
            )
            .into(),
        });
        self.publish_rows(
            request,
            listing,
            counted.totals.clone(),
            loading,
            order,
            None,
        );
    }

    /// Publishes a snapshot showing `order`, which may differ from what the
    /// requested options would give while details are still arriving.
    fn publish_rows(
        &self,
        request: &Request,
        listing: &Listing,
        totals: Option<Arc<FolderTotals>>,
        loading: bool,
        mut order: Arc<[u32]>,
        precomputed_shown_size: Option<Option<u64>>,
    ) {
        if !self.is_current(request.generation) {
            return;
        }
        let unfiltered = order.len();
        let mut used_filter = false;
        if let Some(filter) = &request.filter {
            used_filter = true;
            order = self
                .pool
                .install(|| {
                    order
                        .par_iter()
                        .copied()
                        .filter(|&index| filter.matches(listing.store.name(index)))
                        .collect::<Vec<u32>>()
                })
                .into();
        }
        let shown_size = match precomputed_shown_size {
            Some(size) if !used_filter => size,
            _ => listing.details.as_deref().and_then(|details| {
                let store = &listing.store;
                self.pool.install(|| {
                    order
                        .par_iter()
                        .filter(|&&index| !store.is_container(index))
                        .filter_map(|&index| details.get(index).map(|meta| meta.size))
                        .map(Some)
                        .reduce(
                            || None,
                            |a, b| match (a, b) {
                                (Some(x), Some(y)) => Some(x.saturating_add(y)),
                                (Some(x), None) | (None, Some(x)) => Some(x),
                                (None, None) => None,
                            },
                        )
                })
            }),
        };
        let snapshot = Snapshot {
            path: request.path.clone(),
            generation: request.generation,
            loading,
            options: request.options,
            listing: listing.id,
            store: listing.store.clone(),
            details: listing.details.clone(),
            totals,
            order,
            filter: request.filter.clone(),
            unfiltered,
            shown_size,
        };
        // The consumer having gone away is not an error for a worker.
        let _ = self.events.send(ModelEvent::Snapshot(Arc::new(snapshot)));
    }

    /// Reads the metadata of every entry on the CPU pool, starting with the
    /// entries at the top of the list and publishing partial results as it
    /// goes, so the rows a user is looking at fill in first. Returns `None`
    /// when the request was superseded meanwhile; otherwise returns
    /// [`LoadedDetails`] where `order` is `Some` when the interim order is
    /// already in final sort order.
    fn load_details(&self, request: &Request, listing: &mut Listing) -> Option<LoadedDetails> {
        let store = listing.store.clone();
        // While a sort that needs details is incomplete, rows keep name order:
        // sorting by half-known sizes would shuffle them as results arrive.
        let interim = if request.options.sort.needs_details() {
            ViewOptions {
                sort: SortKey::Name,
                descending: false,
                ..request.options
            }
        } else {
            request.options
        };
        let name_index = listing.name_index.clone().unwrap_or_else(|| {
            let built = Arc::new(self.pool.install(|| sort::NameIndex::build(&store)));
            listing.name_index = Some(Arc::clone(&built));
            built
        });
        let reading_order = self.pool.install(|| {
            let everything = ViewOptions {
                show_hidden: true,
                ..interim
            };
            name_index.build_order(&store, None, None, everything)
        });

        // The rows shown while loading never change order: they are the reading
        // order without the entries the options hide.
        let interim_rows: Arc<[u32]> = if interim.show_hidden {
            Arc::clone(&reading_order)
        } else {
            self.pool
                .install(|| name_index.build_order(&store, None, None, interim))
        };
        // Show the entries at once, before any of their details are known.
        if !request.quiet {
            self.publish_rows(
                request,
                listing,
                None,
                true,
                Arc::clone(&interim_rows),
                Some(None),
            );
        }

        let dir_meta = self.fs.open_dir_metadata(&request.path);
        let mut details = Details::reading(&reading_order);
        let total = reading_order.len();
        let show_hidden = interim.show_hidden;
        let track_shown_size = request.filter.is_none();
        let mut running_shown_size: Option<u64> = None;

        // Sweep in doubling publish windows; inside one `pool.install` per
        // window, each batch allocates its own `(present, entries)` vectors and
        // fills them directly in parallel at 64-entry word granularity.
        let mut start = 0usize;
        let mut publish_at = DETAILS_BATCH;
        while start < total {
            let end = publish_at.min(total);
            let window = &reading_order[start..end];
            let cancelled = AtomicBool::new(false);
            let batch_results: Vec<(DetailsBatch, Option<u64>)> = self.pool.install(|| {
                window
                    .par_chunks(DETAILS_BATCH)
                    .map(|batch_slice| {
                        let words = batch_slice.len().div_ceil(64);
                        let mut present = vec![0u64; words];
                        let mut entries = vec![Metadata::default(); batch_slice.len()];
                        let (all_present, batch_size) = present
                            .par_iter_mut()
                            .zip(entries.par_chunks_mut(64))
                            .zip(batch_slice.par_chunks(64))
                            .enumerate()
                            .map(|(word_idx, ((mask_slot, entry_slot), id_slice))| {
                                if cancelled.load(Ordering::Relaxed) {
                                    return (false, None);
                                }
                                if word_idx.is_multiple_of(DETAILS_CANCEL_WORD_STRIDE)
                                    && !self.is_current(request.generation)
                                {
                                    cancelled.store(true, Ordering::Relaxed);
                                    return (false, None);
                                }
                                let mut mask = 0u64;
                                let mut word_all_present = true;
                                let mut word_size: Option<u64> = None;
                                for (bit, (&index, dst)) in
                                    id_slice.iter().zip(entry_slot.iter_mut()).enumerate()
                                {
                                    let meta = match dir_meta.as_deref() {
                                        Some(dm) => dm
                                            .metadata_of(store.name(index), store.kind(index))
                                            .ok(),
                                        None => {
                                            let path = request
                                                .path
                                                .join(OsStr::from_bytes(store.name(index)));
                                            self.fs.metadata(&path).ok()
                                        }
                                    };
                                    if let Some(meta) = meta {
                                        mask |= 1u64 << bit;
                                        *dst = meta;
                                        if track_shown_size
                                            && !store.is_container(index)
                                            && (show_hidden || !store.is_hidden(index))
                                        {
                                            word_size = Some(
                                                word_size.unwrap_or(0).saturating_add(meta.size),
                                            );
                                        }
                                    } else {
                                        word_all_present = false;
                                    }
                                }
                                *mask_slot = mask;
                                (word_all_present, word_size)
                            })
                            .reduce(
                                || (true, None),
                                |(ap1, s1), (ap2, s2)| {
                                    let size = match (s1, s2) {
                                        (Some(a), Some(b)) => Some(a.saturating_add(b)),
                                        (Some(a), None) | (None, Some(a)) => Some(a),
                                        (None, None) => None,
                                    };
                                    (ap1 & ap2, size)
                                },
                            );
                        (
                            DetailsBatch::from_parts(
                                present.into_boxed_slice(),
                                entries.into_boxed_slice(),
                                all_present,
                            ),
                            batch_size,
                        )
                    })
                    .collect()
            });
            if cancelled.load(Ordering::Relaxed) || !self.is_current(request.generation) {
                return None;
            }
            for (batch, batch_size) in batch_results {
                if let Some(bytes) = batch_size {
                    running_shown_size =
                        Some(running_shown_size.unwrap_or(0).saturating_add(bytes));
                }
                details.push_batch(batch);
            }
            start = end;
            if start < total && !request.quiet {
                listing.details = Some(Arc::new(details.clone()));
                self.publish_rows(
                    request,
                    listing,
                    None,
                    true,
                    Arc::clone(&interim_rows),
                    track_shown_size.then_some(running_shown_size),
                );
                publish_at *= 2;
            }
        }
        listing.details = Some(Arc::new(details));
        let reusable = (!request.options.sort.needs_details()).then_some(interim_rows);
        Some(LoadedDetails {
            order: reusable,
            shown_size: running_shown_size,
        })
    }

    fn fail(self: &Arc<Self>, request: Request, error: LoadError) {
        if request.background {
            // A re-read the user did not ask for. If the directory is gone,
            // move out of it; any other failure leaves the last listing shown.
            if matches!(error, LoadError::NotFound | LoadError::NotADirectory) {
                self.leave_vanished(request);
            }
            return;
        }
        // The location stays at the requested folder (see `ModelEvent::Failed`).
        if !self.is_current(request.generation) {
            return;
        }
        let _ = self.events.send(ModelEvent::Failed {
            generation: request.generation,
            path: request.path,
            error,
        });
    }

    /// Starts watching `path` for changes, replacing any earlier watch if
    /// `generation` is still current. If `before` was recorded before listing
    /// started and the directory's inode/mtime changed while the watch was
    /// being installed, marks the listing dirty so a refresh follows.
    fn watch_path_for(&self, generation: u64, path: &Path, before: Option<FileInfo>) {
        if !self.is_current(generation) {
            return;
        }
        {
            let watch = lock(&self.watch);
            if watch.as_ref().is_some_and(|(watched, _)| watched == path) {
                return;
            }
        }
        let changed = self.changed.clone();
        let notify = Box::new(move || {
            // A full queue or a finished model both mean there is nothing to do.
            let _ = changed.try_send(());
        });
        let installed = match self.fs.watch(path, notify) {
            Ok(guard) => Some((path.to_path_buf(), guard)),
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "live updates unavailable");
                None
            }
        };
        let mut watch = lock(&self.watch);
        if self.is_current(generation) {
            *watch = installed;
            if let Some(before) = before
                && self.fs.info(path).ok().is_some_and(|after| {
                    after.modified_ns != before.modified_ns
                        || after.inode != before.inode
                        || after.device != before.device
                })
            {
                self.dirty.store(true, Ordering::Release);
            }
        }
    }

    /// Re-reads the current directory after a change, if its listing is
    /// finished and still current. Otherwise the change is remembered and the
    /// listing in progress triggers the re-read when it finishes.
    fn refresh(self: &Arc<Self>) {
        let current = self.generation.load(Ordering::Acquire);
        let path = lock(&self.complete)
            .as_ref()
            .filter(|complete| complete.generation == current)
            .map(|complete| complete.path.clone());
        let Some(path) = path else {
            self.dirty.store(true, Ordering::Release);
            return;
        };
        // Claim the next generation only if no request was made meanwhile, so
        // a re-read never supersedes something the user asked for.
        let generation = current + 1;
        if self
            .generation
            .compare_exchange(current, generation, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            self.dirty.store(true, Ordering::Release);
            return;
        }
        let request = Request {
            path,
            generation,
            options: *lock(&self.options),
            filter: lock(&self.filter).clone(),
            quiet: true,
            background: true,
        };
        self.list(request);
    }

    /// Publishes the finished listing again, where the totals changed what it
    /// shows, unless a request is on its way: that one will show them.
    fn show_again(self: &Arc<Self>) {
        let current = self.generation.load(Ordering::Acquire);
        let listed = lock(&self.complete)
            .as_ref()
            .filter(|complete| complete.generation == current)
            .map(|complete| {
                let listing = Listing {
                    id: complete.listing,
                    store: complete.store.clone(),
                    details: complete.details.clone(),
                    name_index: complete.name_index.clone(),
                };
                (complete.path.clone(), listing)
            });
        let Some((path, listing)) = listed else {
            return;
        };
        let generation = current + 1;
        if self
            .generation
            .compare_exchange(current, generation, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let request = Request {
            path,
            generation,
            options: *lock(&self.options),
            filter: lock(&self.filter).clone(),
            quiet: true,
            background: true,
        };
        self.finish(request, listing);
    }

    /// The directory of a re-read has gone: show its nearest existing ancestor.
    fn leave_vanished(self: &Arc<Self>, request: Request) {
        let Some(ancestor) = request
            .path
            .ancestors()
            .skip(1)
            .find(|ancestor| self.fs.is_dir(ancestor))
            .map(Path::to_path_buf)
        else {
            return;
        };
        {
            let mut history = lock(&self.history);
            if !self.is_current(request.generation) {
                return;
            }
            let position = history.position;
            if let Some(entry) = history.entries.get_mut(position) {
                *entry = ancestor.clone();
            }
        }
        let _ = self.events.send(ModelEvent::Moved {
            generation: request.generation,
            from: request.path,
        });
        self.list(Request {
            path: ancestor,
            generation: request.generation,
            options: request.options,
            filter: request.filter,
            quiet: false,
            background: false,
        });
    }

    fn list(self: &Arc<Self>, request: Request) {
        // Start installing the directory watch concurrently with `read_dir_chunks`.
        // On Linux, `inotify_add_watch` on a 500k-entry directory walks all cached
        // child dentries (~35 ms); overlapping it avoids delaying first entries
        // while joining before the final snapshot preserves watch readiness and
        // comparing pre/post directory metadata prevents missed changes.
        let watch_done = if !request.quiet
            && !lock(&self.watch)
                .as_ref()
                .is_some_and(|(watched, _)| watched == &request.path)
        {
            let before = self.fs.info(&request.path).ok();
            let (done_tx, done_rx) = flume::bounded(1);
            let shared = Arc::clone(self);
            let path = request.path.clone();
            let generation = request.generation;
            self.pool.spawn(move || {
                shared.watch_path_for(generation, &path, before);
                let _ = done_tx.send(());
            });
            Some(done_rx)
        } else {
            None
        };

        let mut store = EntryStore::default();
        let mut publish_at = CHUNK_LEN;
        let use_incremental_name = request.options.sort != SortKey::Type;
        let mut sorter = sort::IncrementalNameSorter::default();
        let mut pending_keys: Vec<flume::Receiver<sort::ChunkKeys>> = Vec::new();
        let mut next_base_id = 0u32;
        let read_result = self.fs.read_dir_chunks(
            &request.path,
            &|| !self.is_current(request.generation),
            &mut |chunk| {
                let chunk_arc = Arc::new(chunk);
                let base_id = next_base_id;
                next_base_id = next_base_id.saturating_add(chunk_arc.len() as u32);
                store.push_chunk_arc(Arc::clone(&chunk_arc));
                if use_incremental_name {
                    // Overlap NameKey extraction with getdents64 for later chunks.
                    let (tx, rx) = flume::bounded(1);
                    self.pool.spawn(move || {
                        let keys = sort::extract_chunk_keys(&chunk_arc, base_id);
                        let _ = tx.send(keys);
                    });
                    pending_keys.push(rx);
                }
                // Publish at doubling sizes so the total sorting work stays linear.
                if store.len() >= publish_at
                    && !request.quiet
                    && self.is_current(request.generation)
                {
                    let partial = Listing {
                        id: request.generation,
                        store: store.clone(),
                        details: None,
                        name_index: None,
                    };
                    if use_incremental_name {
                        let drained = drain_chunk_keys(&mut pending_keys);
                        let order = self.pool.install(|| {
                            sorter.ingest_chunks(&partial.store, drained);
                            sorter.name_order(&partial.store, request.options)
                        });
                        self.publish_rows(&request, &partial, None, true, order, None);
                    } else {
                        self.publish(&request, &partial, &Counted::default(), true);
                    }
                    publish_at *= 2;
                }
            },
        );
        let skipped = match read_result {
            Ok(skipped) => skipped,
            Err(error) => {
                if let Some(done) = watch_done {
                    let _ = done.recv();
                }
                return self.fail(request, error.into());
            }
        };
        if !self.is_current(request.generation) {
            return;
        }
        if skipped > 0 {
            tracing::warn!(path = %request.path.display(), skipped, "unreadable directory entries");
        }
        let name_index = if use_incremental_name {
            let drained = drain_chunk_keys(&mut pending_keys);
            Some(Arc::new(self.pool.install(|| {
                sorter.ingest_chunks(&store, drained);
                sorter.into_index()
            })))
        } else {
            None
        };
        if let Some(done) = watch_done {
            let _ = done.recv();
        }
        let listing = Listing {
            id: request.generation,
            store,
            details: None,
            name_index,
        };
        self.finish(request, listing);
    }

    /// Completes a listing: loads details if the options need them, records
    /// the result for reuse, and publishes the final snapshot.
    ///
    /// The record is stored before the final snapshot is published: a consumer
    /// reacting to the snapshot must already find the listing reusable.
    fn finish(self: &Arc<Self>, request: Request, mut listing: Listing) {
        let missing_details = request.options.needs_details() && listing.details.is_none();
        let (reused_order, precomputed_size) = if missing_details {
            match self.load_details(&request, &mut listing) {
                Some(loaded) => (loaded.order, Some(loaded.shown_size)),
                None => return,
            }
        } else {
            (None, None)
        };
        if !self.is_current(request.generation) {
            return;
        }
        let changes = self.counting.changes();
        let counted = self.ready_totals(&request, &listing);
        *lock(&self.complete) = Some(Complete {
            generation: request.generation,
            path: request.path.clone(),
            listing: listing.id,
            store: listing.store.clone(),
            details: listing.details.clone(),
            name_index: listing.name_index.clone(),
        });
        match reused_order {
            Some(order) => {
                self.publish_rows(
                    &request,
                    &listing,
                    counted.totals.clone(),
                    false,
                    order,
                    precomputed_size,
                );
            }
            None => self.publish(&request, &listing, &counted, false),
        }
        self.start_counting();
        // What came in while this was being published had nothing to show it.
        if changes != self.counting.changes() && self.is_current(request.generation) {
            self.show_again();
        }
        if self.dirty.swap(false, Ordering::AcqRel) {
            let _ = self.changed.try_send(());
        }
    }
}

/// Re-reads the directory after change notifications until the model is gone.
fn refresh_loop(shared: Weak<Shared>, changes: flume::Receiver<()>) {
    while changes.recv().is_ok() {
        thread::sleep(REFRESH_DELAY);
        while changes.try_recv().is_ok() {}
        let Some(shared) = shared.upgrade() else {
            break;
        };
        let started = Instant::now();
        shared.refresh();
        let rest = started.elapsed() * REFRESH_REST_FACTOR;
        drop(shared);
        thread::sleep(rest);
    }
}

struct LoadedDetails {
    order: Option<Arc<[u32]>>,
    shown_size: Option<u64>,
}

fn drain_chunk_keys(pending: &mut Vec<flume::Receiver<sort::ChunkKeys>>) -> Vec<sort::ChunkKeys> {
    let mut out = Vec::with_capacity(pending.len());
    for rx in pending.drain(..) {
        if let Ok(keys) = rx.recv() {
            out.push(keys);
        }
    }
    out
}

struct Request {
    path: PathBuf,
    generation: u64,
    options: ViewOptions,
    /// The name filter to apply to the published rows.
    filter: Option<Arc<NameFilter>>,
    /// Publish only the finished result, retaining the previous complete view.
    quiet: bool,
    /// Watcher refreshes leave the previous view on failure; explicit requests
    /// report errors to the user even when publication is quiet.
    background: bool,
}

impl Drop for DirectoryModel {
    fn drop(&mut self) {
        self.shared.counting.leave();
    }
}

/// Navigation and listing for one view of the filesystem.
///
/// Every method returns immediately. Listing and sorting run on worker threads
/// and their results arrive as [`ModelEvent`]s on the channel returned by
/// [`DirectoryModel::new`]. Each request has a generation number; consumers
/// should ignore snapshots older than the latest generation they asked for.
pub struct DirectoryModel {
    shared: Arc<Shared>,
    options: ViewOptions,
    filter: Option<Arc<NameFilter>>,
}

/// One pool of CPU workers for every model in the process: a window with
/// many tabs shares the cores rather than starting a pool per pane.
fn cpu_pool() -> io::Result<Arc<rayon::ThreadPool>> {
    static POOL: std::sync::OnceLock<Result<Arc<rayon::ThreadPool>, String>> =
        std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        rayon::ThreadPoolBuilder::new()
            .thread_name(|index| format!("rustphin-cpu-{index}"))
            .build()
            .map(Arc::new)
            .map_err(|error| error.to_string())
    })
    .clone()
    .map_err(io::Error::other)
}

impl DirectoryModel {
    /// Creates a model reading through `fs`, and the channel its events arrive on.
    pub fn new(fs: Arc<dyn Fs>) -> io::Result<(Self, flume::Receiver<ModelEvent>)> {
        let (events, receiver) = flume::unbounded();
        let pool = cpu_pool()?;
        let (changed, changes) = flume::bounded(1);
        let shared = Arc::new(Shared {
            fs,
            events,
            pool,
            generation: AtomicU64::new(0),
            history: Mutex::default(),
            complete: Mutex::default(),
            options: Mutex::new(ViewOptions::default()),
            filter: Mutex::new(None),
            watch: Mutex::default(),
            changed,
            dirty: AtomicBool::new(false),
            counting: Counting::default(),
        });
        let watcher = Arc::downgrade(&shared);
        if let Err(error) = thread::Builder::new()
            .name("rustphin-watch".to_owned())
            .spawn(move || refresh_loop(watcher, changes))
        {
            tracing::warn!(%error, "live updates unavailable");
        }
        Ok((
            Self {
                shared,
                options: ViewOptions::default(),
                filter: None,
            },
            receiver,
        ))
    }

    /// The directory currently shown, if any has been opened.
    pub fn location(&self) -> Option<PathBuf> {
        lock(&self.shared.history).current().cloned()
    }

    /// The options in effect.
    pub fn options(&self) -> ViewOptions {
        self.options
    }

    /// Whether [`Self::back`] would navigate.
    pub fn can_go_back(&self) -> bool {
        lock(&self.shared.history).position > 0
    }

    /// Whether [`Self::forward`] would navigate.
    pub fn can_go_forward(&self) -> bool {
        let history = lock(&self.shared.history);
        history.position + 1 < history.entries.len()
    }

    /// Opens `path` as a new step in the history. Returns the request's generation.
    pub fn open(&mut self, path: impl Into<PathBuf>) -> u64 {
        let path = path.into();
        self.navigate(|history| {
            if history.current() == Some(&path) {
                return;
            }
            if !history.entries.is_empty() {
                history.entries.truncate(history.position + 1);
            }
            history.entries.push(path);
            history.position = history.entries.len() - 1;
        })
    }

    /// Opens the parent of the current directory. Returns `None` at the root.
    pub fn up(&mut self) -> Option<u64> {
        let parent = self.location()?.parent()?.to_path_buf();
        Some(self.open(parent))
    }

    /// Goes one step back in the history, if possible.
    pub fn back(&mut self) -> Option<u64> {
        self.can_go_back()
            .then(|| self.navigate(|history| history.position -= 1))
    }

    /// Goes one step forward in the history, if possible.
    pub fn forward(&mut self) -> Option<u64> {
        self.can_go_forward()
            .then(|| self.navigate(|history| history.position += 1))
    }

    /// Lists the current directory again, retaining the current view until the
    /// complete replacement is ready, including during an unfinished first read.
    pub fn reload(&mut self) -> Option<u64> {
        self.location()?;
        Some(self.navigate_with(|_| {}, true))
    }

    /// Matches a selection to a replacement snapshot on the core worker pool.
    /// A different directory clears the selection, even when names match.
    /// The consumer must discard the result if its selection changed meanwhile.
    /// Dropping the receiver abandons delivery without blocking the worker.
    pub fn carry_selection(
        &self,
        mut selection: Selection,
        old: Arc<Snapshot>,
        new: Arc<Snapshot>,
    ) -> flume::Receiver<Selection> {
        let (send, receive) = flume::bounded(1);
        self.shared.pool.spawn(move || {
            if old.path() == new.path() {
                selection.carry_over(&old, &new);
            } else {
                selection.sync(&new);
            }
            // A closed view or superseded request no longer needs the result.
            let _ = send.send(selection);
        });
        receive
    }

    /// Changes the view options and republishes the current directory.
    pub fn set_options(&mut self, options: ViewOptions) -> Option<u64> {
        if options == self.options {
            return None;
        }
        self.options = options;
        *lock(&self.shared.options) = options;
        self.republish()
    }

    /// Counts the folders shown through `sizer` from now on, or, with
    /// `None`, no longer. Totals come with the snapshots and as
    /// [`ModelEvent::FolderSizes`]. Returns the generation that shows the
    /// change, when a finished listing can.
    pub fn set_folder_sizes(&mut self, sizer: Option<Arc<FolderSizer>>) -> Option<u64> {
        if !self.shared.counting.set_sizer(sizer) {
            return None;
        }
        let current = self.shared.generation.load(Ordering::Acquire);
        // One on its way takes the change up as it finishes.
        let finished = lock(&self.shared.complete)
            .as_ref()
            .is_some_and(|complete| complete.generation == current);
        if finished { self.republish() } else { None }
    }

    /// Counts every folder shown again: something may have changed deeper
    /// than the folder's watch sees, as Rustphin's own operations do.
    pub fn recount_folders(&self) {
        self.shared.recount_folders();
    }

    /// Says whether this model is shown (it is until told otherwise). One
    /// that is not starts no count of folders' sizes; once shown, it counts
    /// what waited (W-194).
    pub fn set_shown(&self, shown: bool) {
        if self.shared.counting.set_shown(shown) && shown {
            self.shared.start_counting();
        }
    }

    /// Says which entries of `listing` are in view, to be counted first.
    pub fn show_in_view(&self, listing: u64, entries: Vec<u32>) {
        self.shared.counting.show_in_view(listing, entries);
    }

    /// The filter-bar filter now applied, if any.
    pub fn filter(&self) -> Option<&NameFilter> {
        self.filter.as_deref()
    }

    /// Shows only entries whose name matches `filter`, or every entry with
    /// `None`, and republishes the current directory. Navigating to another
    /// folder clears it; reloading keeps it.
    pub fn set_filter(&mut self, filter: Option<NameFilter>) -> Option<u64> {
        if filter.as_ref() == self.filter.as_deref() {
            return None;
        }
        self.filter = filter.map(Arc::new);
        *lock(&self.shared.filter) = self.filter.clone();
        self.republish()
    }

    /// Republishes the complete listing with the current options and filter
    /// without reading the directory again, or reloads it when incomplete.
    fn republish(&mut self) -> Option<u64> {
        let options = self.options;
        let current = self.shared.generation.load(Ordering::Acquire);
        let listed = lock(&self.shared.complete)
            .as_ref()
            .filter(|complete| complete.generation == current)
            .map(|complete| {
                let listing = Listing {
                    id: complete.listing,
                    store: complete.store.clone(),
                    details: complete.details.clone(),
                    name_index: complete.name_index.clone(),
                };
                (complete.path.clone(), listing)
            });
        let Some((path, listing)) = listed else {
            return self.reload();
        };
        // The listing is complete: reuse it without reading the directory again.
        let generation = self.shared.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let request = Request {
            path,
            generation,
            options,
            filter: self.filter.clone(),
            quiet: false,
            background: false,
        };
        let shared = Arc::clone(&self.shared);
        self.spawn("rustphin-sort", request, move |request| {
            shared.finish(request, listing);
        });
        Some(generation)
    }

    /// Applies `change` to the history and starts listing the resulting location.
    fn navigate(&mut self, change: impl FnOnce(&mut History)) -> u64 {
        self.navigate_with(change, false)
    }

    fn navigate_with(&mut self, change: impl FnOnce(&mut History), quiet: bool) -> u64 {
        // Going to another folder clears the name filter, as in Dolphin; a
        // reload (quiet) keeps it.
        if !quiet {
            self.filter = None;
            *lock(&self.shared.filter) = None;
        }
        let (request, generation) = {
            let mut history = lock(&self.shared.history);
            change(&mut history);
            let generation = self.shared.generation.fetch_add(1, Ordering::AcqRel) + 1;
            if !quiet {
                self.shared.counting.leave();
            }
            let path = history.current().cloned().unwrap_or_default();
            (
                Request {
                    path,
                    generation,
                    options: self.options,
                    filter: self.filter.clone(),
                    quiet,
                    background: false,
                },
                generation,
            )
        };
        let shared = Arc::clone(&self.shared);
        self.spawn("rustphin-list", request, move |request| {
            shared.list(request)
        });
        generation
    }

    fn spawn(&self, name: &str, request: Request, work: impl FnOnce(Request) + Send + 'static) {
        let (generation, path) = (request.generation, request.path.clone());
        let spawned = thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || work(request));
        if let Err(error) = spawned {
            let options = self.options;
            self.shared.fail(
                Request {
                    path,
                    generation,
                    options,
                    filter: None,
                    quiet: false,
                    background: false,
                },
                error.into(),
            );
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::{fs, os::unix::ffi::OsStringExt, time::Duration};

    use super::*;
    use crate::{RawEntry, RealFs};

    const TIMEOUT: Duration = Duration::from_secs(10);

    /// Waits for the final outcome of `generation`.
    fn settle(events: &flume::Receiver<ModelEvent>, generation: u64) -> ModelEvent {
        loop {
            let event = events.recv_timeout(TIMEOUT).expect("model event");
            match &event {
                ModelEvent::Snapshot(s) if s.generation() == generation && !s.is_loading() => {
                    return event;
                }
                ModelEvent::Failed {
                    generation: failed, ..
                } if *failed == generation => {
                    return event;
                }
                _ => {}
            }
        }
    }

    fn snapshot(events: &flume::Receiver<ModelEvent>, generation: u64) -> Arc<Snapshot> {
        match settle(events, generation) {
            ModelEvent::Snapshot(snapshot) => snapshot,
            other => panic!("expected a snapshot, got {other:?}"),
        }
    }

    fn names(snapshot: &Snapshot) -> Vec<String> {
        (0..snapshot.len())
            .map(|row| String::from_utf8_lossy(snapshot.name(row)).into_owned())
            .collect()
    }

    fn tree() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for name in ["file10.txt", "file2.txt", ".hidden", "Zeta.md"] {
            fs::write(dir.path().join(name), b"").unwrap();
        }
        fs::create_dir(dir.path().join("sub")).unwrap();
        fs::write(dir.path().join("sub/inner.txt"), b"").unwrap();
        std::os::unix::fs::symlink(dir.path().join("sub"), dir.path().join("alias")).unwrap();
        dir
    }

    #[test]
    fn lists_sorted_with_folders_first() {
        let dir = tree();
        let (mut model, events) = DirectoryModel::new(Arc::new(RealFs)).unwrap();
        let shown = snapshot(&events, model.open(dir.path()));

        assert_eq!(
            names(&shown),
            ["alias", "sub", "file2.txt", "file10.txt", "Zeta.md"]
        );
        assert_eq!(shown.total(), 6);
        assert!(shown.is_container(0) && shown.kind(0) == EntryKind::Symlink);
        assert_eq!(shown.link_target_name(0), Some(&b"sub"[..]));
        assert_eq!(shown.link_target_name(1), None);
        assert!(!shown.is_container(2));
        assert_eq!(shown.entry_path(1), dir.path().join("sub"));
        assert_eq!(shown.row_of(b"Zeta.md"), Some(4));
        // Many names in one pass give the same rows, in the order asked.
        let asked = [
            b"Zeta.md".to_vec(),
            b"missing".to_vec(),
            b"sub".to_vec(),
            b"Zeta.md".to_vec(),
        ];
        assert_eq!(shown.rows_of(&asked), [Some(4), None, Some(1), Some(4)]);
        // The listed names include what is not shown.
        let listed = shown.listed_names();
        assert!(listed.contains(&b".hidden"[..]) && listed.contains(&b"sub"[..]));
        assert!(!listed.contains(&b"missing"[..]));
    }

    #[test]
    fn options_resort_without_relisting() {
        let dir = tree();
        let (mut model, events) = DirectoryModel::new(Arc::new(RealFs)).unwrap();
        snapshot(&events, model.open(dir.path()));
        // Entries created after the listing must not appear: the store is reused.
        fs::write(dir.path().join("later.txt"), b"").unwrap();

        let options = ViewOptions {
            show_hidden: true,
            folders_first: false,
            ..ViewOptions::default()
        };
        let shown = snapshot(&events, model.set_options(options).unwrap());
        assert_eq!(
            names(&shown),
            [
                ".hidden",
                "alias",
                "file2.txt",
                "file10.txt",
                "sub",
                "Zeta.md"
            ]
        );
        // Rows report whether their own entry is hidden, through the sort order.
        let hidden: Vec<bool> = (0..shown.len()).map(|row| shown.is_hidden(row)).collect();
        assert_eq!(hidden, [true, false, false, false, false, false]);
        assert_eq!(model.set_options(options), None);

        let reloaded = snapshot(&events, model.reload().unwrap());
        assert!(names(&reloaded).contains(&"later.txt".to_owned()));
    }

    #[test]
    fn navigates_through_history() {
        let dir = tree();
        let (mut model, events) = DirectoryModel::new(Arc::new(RealFs)).unwrap();
        assert_eq!(model.location(), None);
        assert_eq!(model.up(), None);

        snapshot(&events, model.open(dir.path()));
        let inner = snapshot(&events, model.open(dir.path().join("sub")));
        assert_eq!(names(&inner), ["inner.txt"]);
        assert!(model.can_go_back() && !model.can_go_forward());

        let back = snapshot(&events, model.back().unwrap());
        assert_eq!(back.path(), dir.path());
        assert!(model.can_go_forward());
        assert_eq!(
            snapshot(&events, model.forward().unwrap()).path(),
            dir.path().join("sub")
        );
        assert_eq!(model.forward(), None);

        assert_eq!(snapshot(&events, model.up().unwrap()).path(), dir.path());
        assert_eq!(model.location().as_deref(), Some(dir.path()));
        // Opening a new location drops the forward history.
        snapshot(&events, model.back().unwrap());
        snapshot(&events, model.open(dir.path().join("alias")));
        assert!(!model.can_go_forward());
    }

    #[test]
    fn a_failed_open_stays_at_the_requested_folder() {
        let dir = tree();
        let (mut model, events) = DirectoryModel::new(Arc::new(RealFs)).unwrap();
        snapshot(&events, model.open(dir.path()));

        let missing = dir.path().join("nope");
        let ModelEvent::Failed { path, error, .. } = settle(&events, model.open(&missing)) else {
            panic!("expected a failure");
        };
        assert_eq!((path, error), (missing.clone(), LoadError::NotFound));
        // As Dolphin: the view is at the folder it could not open, and Back
        // returns to where it was.
        assert_eq!(model.location(), Some(missing.clone()));
        let back = snapshot(&events, model.back().unwrap());
        assert_eq!(back.path(), dir.path());
        assert!(model.can_go_forward());

        let file = dir.path().join("Zeta.md");
        let ModelEvent::Failed { error, .. } = settle(&events, model.open(file)) else {
            panic!("expected a failure");
        };
        assert_eq!(error, LoadError::NotADirectory);
    }

    #[test]
    fn keeps_names_that_are_not_utf8() {
        let dir = tempfile::tempdir().unwrap();
        let raw = b"bad\xff\nname".to_vec();
        fs::write(
            dir.path().join(std::ffi::OsString::from_vec(raw.clone())),
            b"",
        )
        .unwrap();
        let (mut model, events) = DirectoryModel::new(Arc::new(RealFs)).unwrap();
        let shown = snapshot(&events, model.open(dir.path()));

        assert_eq!(shown.name(0), raw);
        assert!(shown.entry_path(0).exists());
        assert_eq!(
            crate::display_name(shown.name(0)),
            "bad\u{fffd}\u{240a}name"
        );
    }

    /// A filesystem with one huge synthetic directory and controllable failures.
    struct FakeFs {
        entries: usize,
    }

    impl Fs for FakeFs {
        fn read_dir(
            &self,
            path: &Path,
        ) -> io::Result<Box<dyn Iterator<Item = io::Result<RawEntry>> + '_>> {
            if path == Path::new("/denied") {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            Ok(Box::new((0..self.entries).map(|n| {
                if n % 1000 == 999 {
                    return Err(io::Error::other("unreadable entry"));
                }
                Ok(RawEntry {
                    name: format!("item{n}").into_bytes(),
                    kind: EntryKind::File,
                })
            })))
        }

        fn is_dir(&self, _: &Path) -> bool {
            false
        }

        fn metadata(&self, path: &Path) -> io::Result<Metadata> {
            // "item<n>" was modified at second -n, and its size runs against
            // name order: (n * 7919) % entries, a different size for each
            // entry. Every seventh entry cannot be read.
            let n: u64 = path
                .file_name()
                .and_then(|name| name.to_str()?.strip_prefix("item")?.parse().ok())
                .ok_or(io::ErrorKind::NotFound)?;
            if n % 7 == 6 {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            Ok(Metadata {
                size: n * 7919 % self.entries as u64,
                modified: -(n as i64),
                ..Metadata::default()
            })
        }

        fn watch(&self, _: &Path, _: Box<dyn Fn() + Send + Sync>) -> io::Result<WatchGuard> {
            Ok(Box::new(()))
        }
    }

    #[test]
    fn streams_large_listings_and_skips_bad_entries() {
        let entries = CHUNK_LEN * 5 + 123;
        let (mut model, events) = DirectoryModel::new(Arc::new(FakeFs { entries })).unwrap();
        let generation = model.open("/big");

        let mut partial = Vec::new();
        let last = loop {
            match events.recv_timeout(TIMEOUT).unwrap() {
                ModelEvent::Snapshot(s) if s.is_loading() => partial.push(s),
                ModelEvent::Snapshot(s) => break s,
                other => panic!("unexpected {other:?}"),
            }
        };
        assert_eq!(last.generation(), generation);
        assert_eq!(last.len(), entries - entries / 1000);
        assert_eq!(
            partial.iter().map(|s| s.len()).collect::<Vec<_>>(),
            [CHUNK_LEN, CHUNK_LEN * 2, CHUNK_LEN * 4]
        );
        for shown in partial.iter().chain([&last]) {
            let sorted = (1..shown.len())
                .all(|row| crate::natural_cmp(shown.name(row - 1), shown.name(row)).is_lt());
            assert!(sorted, "snapshot of {} rows is sorted", shown.len());
        }
        // An earlier snapshot is unaffected by the listing having grown.
        assert_eq!(partial[0].name(0), b"item0");
    }

    #[test]
    fn permission_errors_are_reported() {
        let (mut model, events) = DirectoryModel::new(Arc::new(FakeFs { entries: 0 })).unwrap();
        let ModelEvent::Failed { error, .. } = settle(&events, model.open("/denied")) else {
            panic!("expected a failure");
        };
        assert_eq!(error, LoadError::PermissionDenied);
        assert_eq!(model.location().as_deref(), Some(Path::new("/denied")));
        assert!(!model.can_go_back());
    }

    #[test]
    fn a_newer_request_supersedes_an_older_one() {
        let (mut model, events) = DirectoryModel::new(Arc::new(FakeFs {
            entries: CHUNK_LEN * 8,
        }))
        .unwrap();
        let first = model.open("/first");
        let second = model.open("/second");
        let shown = snapshot(&events, second);
        assert_eq!(shown.path(), Path::new("/second"));
        assert!(second > first);
    }
    #[test]
    fn results_of_a_superseded_request_are_not_published() {
        let (mut model, events) = DirectoryModel::new(Arc::new(FakeFs { entries: 3 })).unwrap();
        let stale = model.open("/first");
        snapshot(&events, model.open("/second"));
        while events.try_recv().is_ok() {}

        // A listing that finishes after a newer request was made reaches `publish`
        // with its old generation. Called directly so the check has no race.
        let request = Request {
            path: PathBuf::from("/first"),
            generation: stale,
            options: ViewOptions::default(),
            filter: None,
            quiet: false,
            background: false,
        };
        let listing = Listing {
            id: stale,
            store: EntryStore::default(),
            details: None,
            name_index: None,
        };
        model
            .shared
            .publish(&request, &listing, &Counted::default(), false);

        assert!(matches!(events.try_recv(), Err(flume::TryRecvError::Empty)));
    }

    #[test]
    fn details_load_only_when_the_options_ask_for_them() {
        let (mut model, events) = DirectoryModel::new(Arc::new(FakeFs { entries: 10 })).unwrap();
        let plain = snapshot(&events, model.open("/dir"));
        assert_eq!(plain.metadata(0), None);

        let options = ViewOptions {
            details: true,
            ..ViewOptions::default()
        };
        let detailed = snapshot(&events, model.set_options(options).unwrap());
        assert_eq!(names(&detailed)[3], "item3");
        assert_eq!(
            detailed.metadata(3),
            Some(Metadata {
                size: 3 * 7919 % 10,
                modified: -3,
                ..Metadata::default()
            })
        );
        // An entry whose details cannot be read is still listed, without them.
        assert_eq!(names(&detailed)[6], "item6");
        assert_eq!(detailed.metadata(6), None);
    }

    #[test]
    fn sorting_by_size_orders_by_loaded_details() {
        let (mut model, events) = DirectoryModel::new(Arc::new(FakeFs { entries: 6 })).unwrap();
        snapshot(&events, model.open("/dir"));
        let options = ViewOptions {
            sort: SortKey::Size,
            descending: true,
            ..ViewOptions::default()
        };
        let shown = snapshot(&events, model.set_options(options).unwrap());
        // Sizes are 5n mod 6: item1 is the largest, item0 the smallest.
        assert_eq!(
            names(&shown),
            ["item1", "item2", "item3", "item4", "item5", "item0"]
        );
    }

    #[test]
    fn opening_with_a_details_sort_shows_names_first_then_the_sorted_result() {
        let (mut model, events) = DirectoryModel::new(Arc::new(FakeFs { entries: 4 })).unwrap();
        model.set_options(ViewOptions {
            sort: SortKey::Modified,
            ..ViewOptions::default()
        });
        let generation = model.open("/dir");

        let ModelEvent::Snapshot(interim) = events.recv_timeout(TIMEOUT).unwrap() else {
            panic!("expected a snapshot");
        };
        assert!(interim.is_loading());
        assert_eq!(names(&interim), ["item0", "item1", "item2", "item3"]);
        let done = snapshot(&events, generation);
        // Modified at second -n: the largest n is the oldest.
        assert_eq!(names(&done), ["item3", "item2", "item1", "item0"]);
    }

    #[test]
    fn entry_ids_survive_a_resort_and_the_listing_changes_on_reload() {
        let (mut model, events) = DirectoryModel::new(Arc::new(FakeFs { entries: 5 })).unwrap();
        let first = snapshot(&events, model.open("/dir"));
        let id_of_item4 = first.entry_id(first.row_of(b"item4").unwrap());

        let reversed = ViewOptions {
            descending: true,
            ..ViewOptions::default()
        };
        let resorted = snapshot(&events, model.set_options(reversed).unwrap());
        assert_eq!(resorted.listing(), first.listing());
        assert_eq!(resorted.row_of(b"item4"), Some(0));
        assert_eq!(resorted.entry_id(0), id_of_item4);

        let reloaded = snapshot(&events, model.reload().unwrap());
        assert_ne!(reloaded.listing(), first.listing());
    }

    /// Lists "item0".."item<n-1>" (name order, all files) for selection tests.
    fn listed(entries: usize) -> (DirectoryModel, flume::Receiver<ModelEvent>, Arc<Snapshot>) {
        let (mut model, events) = DirectoryModel::new(Arc::new(FakeFs { entries })).unwrap();
        let shown = snapshot(&events, model.open("/dir"));
        (model, events, shown)
    }

    fn selected_names(selection: &crate::Selection, shown: &Snapshot) -> Vec<String> {
        selection
            .rows(shown)
            .into_iter()
            .map(|row| String::from_utf8_lossy(shown.name(row)).into_owned())
            .collect()
    }

    #[test]
    fn a_plain_click_selects_only_that_entry() {
        let (_model, _events, shown) = listed(5);
        let mut selection = crate::Selection::default();
        selection.select_only(&shown, 1);
        selection.select_only(&shown, 3);

        assert_eq!(selected_names(&selection, &shown), ["item3"]);
        assert_eq!(selection.len(), 1);
        assert_eq!(selection.focus_row(&shown), Some(3));
        assert!(selection.contains(&shown, 3) && !selection.contains(&shown, 1));
    }

    #[test]
    fn toggling_adds_and_removes_entries() {
        let (_model, _events, shown) = listed(5);
        let mut selection = crate::Selection::default();
        selection.select_only(&shown, 0);
        selection.toggle(&shown, 2);
        selection.toggle(&shown, 4);
        selection.toggle(&shown, 2);

        assert_eq!(selected_names(&selection, &shown), ["item0", "item4"]);
        assert_eq!(selection.len(), 2);
    }

    #[test]
    fn extending_selects_the_range_from_the_anchor_in_either_direction() {
        let (_model, _events, shown) = listed(6);
        let mut selection = crate::Selection::default();
        selection.select_only(&shown, 3);
        selection.extend_to(&shown, 5);
        assert_eq!(
            selected_names(&selection, &shown),
            ["item3", "item4", "item5"]
        );

        // Extending again replaces the range; the anchor stays where it was.
        selection.extend_to(&shown, 1);
        assert_eq!(
            selected_names(&selection, &shown),
            ["item1", "item2", "item3"]
        );
        assert_eq!(selection.focus_row(&shown), Some(1));
    }

    #[test]
    fn extending_without_an_anchor_selects_just_that_row() {
        let (_model, _events, shown) = listed(4);
        let mut selection = crate::Selection::default();
        selection.extend_to(&shown, 2);
        assert_eq!(selected_names(&selection, &shown), ["item2"]);
    }

    #[test]
    fn select_all_and_invert_cover_the_shown_entries() {
        let (_model, _events, shown) = listed(4);
        let mut selection = crate::Selection::default();
        selection.select_all(&shown);
        assert_eq!(selection.len(), 4);

        selection.toggle(&shown, 1);
        selection.invert(&shown);
        assert_eq!(selected_names(&selection, &shown), ["item1"]);
        selection.clear();
        assert!(selection.is_empty());
    }

    #[test]
    fn rows_outside_the_list_are_ignored() {
        let (_model, _events, shown) = listed(2);
        let mut selection = crate::Selection::default();
        selection.select_only(&shown, 9);
        selection.toggle(&shown, 2);
        selection.extend_to(&shown, 2);
        assert!(selection.is_empty());
    }

    #[test]
    fn the_selection_revision_changes_with_the_selected_entries_only() {
        let (_model, _events, shown) = listed(5);
        let mut selection = crate::Selection::default();
        selection.select_only(&shown, 0);
        let one = selection.revision();
        // A copy is the same selection.
        assert_eq!(selection.clone().revision(), one);
        // Another entry with the same count is a different selection.
        selection.select_only(&shown, 1);
        let other = selection.revision();
        assert_ne!(other, one);
        selection.clear();
        assert_ne!(selection.revision(), other);
        // Independent selections never share a revision once changed.
        let mut second = crate::Selection::default();
        second.select_only(&shown, 1);
        assert_ne!(second.revision(), other);
        assert_ne!(second.revision(), selection.revision());
    }

    #[test]
    fn the_selection_follows_its_entries_through_a_resort() {
        let (mut model, events, shown) = listed(5);
        let mut selection = crate::Selection::default();
        selection.select_only(&shown, 0);
        selection.toggle(&shown, 1);

        let reversed = ViewOptions {
            descending: true,
            ..ViewOptions::default()
        };
        let resorted = snapshot(&events, model.set_options(reversed).unwrap());
        selection.sync(&resorted);

        assert_eq!(selection.rows(&resorted), [3, 4]);
        assert_eq!(selected_names(&selection, &resorted), ["item1", "item0"]);
        assert_eq!(selection.focus_row(&resorted), Some(3));
    }

    #[test]
    fn reading_the_directory_again_empties_the_selection() {
        let (mut model, events, shown) = listed(3);
        let mut selection = crate::Selection::default();
        selection.select_all(&shown);

        let reloaded = snapshot(&events, model.reload().unwrap());
        assert!(!selection.contains(&reloaded, 0));
        selection.sync(&reloaded);
        assert!(selection.is_empty());
    }

    #[test]
    fn entries_that_stop_being_shown_leave_the_selection() {
        let dir = tree();
        let (mut model, events) = DirectoryModel::new(Arc::new(RealFs)).unwrap();
        let all = ViewOptions {
            show_hidden: true,
            ..ViewOptions::default()
        };
        model.set_options(all);
        let shown = snapshot(&events, model.open(dir.path()));
        let mut selection = crate::Selection::default();
        selection.select_only(&shown, shown.row_of(b".hidden").unwrap());
        selection.toggle(&shown, shown.row_of(b"Zeta.md").unwrap());

        let visible_only = snapshot(&events, model.set_options(ViewOptions::default()).unwrap());
        selection.sync(&visible_only);

        assert_eq!(selected_names(&selection, &visible_only), ["Zeta.md"]);
        assert_eq!(selection.len(), 1);
    }

    #[test]
    fn type_ahead_finds_the_next_name_with_the_prefix_and_wraps() {
        let dir = tree();
        let (mut model, events) = DirectoryModel::new(Arc::new(RealFs)).unwrap();
        // Rows: alias, sub, file2.txt, file10.txt, Zeta.md.
        let shown = snapshot(&events, model.open(dir.path()));

        assert_eq!(shown.find_prefix(b"f", 0), Some(2));
        assert_eq!(shown.find_prefix(b"F", 3), Some(3));
        assert_eq!(shown.find_prefix(b"file1", 0), Some(3));
        assert_eq!(shown.find_prefix(b"zeta", 1), Some(4));
        // Past the last match the search wraps to the top.
        assert_eq!(shown.find_prefix(b"a", 1), Some(0));
        assert_eq!(shown.find_prefix(b"s", 4), Some(1));
    }

    #[test]
    fn type_ahead_finds_nothing_for_an_absent_or_empty_prefix() {
        let dir = tree();
        let (mut model, events) = DirectoryModel::new(Arc::new(RealFs)).unwrap();
        let shown = snapshot(&events, model.open(dir.path()));

        assert_eq!(shown.find_prefix(b"q", 0), None);
        assert_eq!(shown.find_prefix(b"", 0), None);
        assert_eq!(shown.find_prefix(b"file2.txt.more", 0), None);
    }

    /// Collects every snapshot of `generation` up to and including the final one.
    fn all_snapshots(events: &flume::Receiver<ModelEvent>, generation: u64) -> Vec<Arc<Snapshot>> {
        let mut seen = Vec::new();
        loop {
            match events.recv_timeout(TIMEOUT).unwrap() {
                ModelEvent::Snapshot(s) if s.generation() == generation => {
                    let last = !s.is_loading();
                    seen.push(s);
                    if last {
                        return seen;
                    }
                }
                ModelEvent::Snapshot(_) => {}
                other => panic!("unexpected {other:?}"),
            }
        }
    }

    #[test]
    fn details_arrive_for_the_top_of_the_list_before_the_rest() {
        let entries = DETAILS_BATCH * 4;
        let (mut model, events) = DirectoryModel::new(Arc::new(FakeFs { entries })).unwrap();
        snapshot(&events, model.open("/dir"));
        let detailed = ViewOptions {
            details: true,
            ..ViewOptions::default()
        };
        let seen = all_snapshots(&events, model.set_options(detailed).unwrap());

        // Neither the first row ("item0") nor the last is one of the fake
        // filesystem's entries with unreadable details.
        let done = seen.last().unwrap();
        let last = done.len() - 1;
        let partial = seen
            .iter()
            .find(|s| s.metadata(0).is_some() && s.metadata(last).is_none());
        assert!(
            partial.is_some_and(|s| s.is_loading()),
            "no partial snapshot"
        );
        assert!(done.metadata(0).is_some() && done.metadata(last).is_some());
    }

    #[test]
    fn rows_keep_name_order_until_a_size_sort_has_every_size() {
        let entries = DETAILS_BATCH * 4;
        let (mut model, events) = DirectoryModel::new(Arc::new(FakeFs { entries })).unwrap();
        snapshot(&events, model.open("/dir"));
        let by_size = ViewOptions {
            sort: SortKey::Size,
            descending: true,
            ..ViewOptions::default()
        };
        let seen = all_snapshots(&events, model.set_options(by_size).unwrap());

        let (done, loading) = seen.split_last().unwrap();
        assert!(loading.len() >= 2, "expected partial snapshots");
        for partial in loading {
            assert_eq!(partial.name(0), b"item0");
            assert_eq!(partial.options().sort, SortKey::Size);
        }
        let sizes: Vec<u64> = (0..done.len())
            .filter_map(|row| done.metadata(row))
            .map(|metadata| metadata.size)
            .collect();
        assert!(sizes.len() > entries / 2, "sizes missing: {}", sizes.len());
        assert!(
            sizes.is_sorted_by(|a, b| a >= b),
            "not largest first: {sizes:?}"
        );
    }

    #[test]
    fn hidden_entries_stay_hidden_while_details_load() {
        let dir = tree();
        let (mut model, events) = DirectoryModel::new(Arc::new(RealFs)).unwrap();
        model.set_options(ViewOptions {
            details: true,
            ..ViewOptions::default()
        });
        let seen = all_snapshots(&events, model.open(dir.path()));

        assert!(
            seen.len() >= 2,
            "expected a snapshot from before the details"
        );
        for shown in &seen {
            assert_eq!(shown.row_of(b".hidden"), None);
            assert_eq!(shown.len(), 5);
        }
    }

    #[test]
    fn a_rubber_band_replaces_the_selection_or_adds_to_it() {
        let (_model, _events, shown) = listed(6);
        let mut selection = crate::Selection::default();
        selection.select_only(&shown, 0);

        selection.select_rows(&shown, [2, 3], false);
        assert_eq!(selected_names(&selection, &shown), ["item2", "item3"]);
        assert_eq!(selection.focus_row(&shown), Some(3));

        selection.select_rows(&shown, [5, 99], true);
        assert_eq!(
            selected_names(&selection, &shown),
            ["item2", "item3", "item5"]
        );

        selection.select_rows(&shown, [], false);
        assert!(selection.is_empty());
    }

    /// Waits for a finished snapshot that satisfies `wanted`, returning it and
    /// every event seen on the way.
    fn await_snapshot(
        events: &flume::Receiver<ModelEvent>,
        wanted: impl Fn(&Snapshot) -> bool,
    ) -> (Arc<Snapshot>, Vec<ModelEvent>) {
        let mut seen = Vec::new();
        loop {
            let event = events.recv_timeout(TIMEOUT).expect("the change to show up");
            seen.push(event.clone());
            if let ModelEvent::Snapshot(shown) = event
                && !shown.is_loading()
                && wanted(&shown)
            {
                return (shown, seen);
            }
        }
    }

    #[test]
    fn a_file_created_by_another_program_appears_without_a_reload() {
        let dir = tree();
        let (mut model, events) = DirectoryModel::new(Arc::new(RealFs)).unwrap();
        let before = snapshot(&events, model.open(dir.path()));
        assert_eq!(before.row_of(b"arrived.txt"), None);

        fs::write(dir.path().join("arrived.txt"), b"").unwrap();

        let (after, seen) = await_snapshot(&events, |s| s.row_of(b"arrived.txt").is_some());
        assert_eq!(after.len(), before.len() + 1);
        assert!(after.generation() > before.generation());
        // A re-read shows only its finished result, never a partial one.
        let flickered = seen
            .iter()
            .any(|event| matches!(event, ModelEvent::Snapshot(s) if s.is_loading()));
        assert!(!flickered);
    }

    #[test]
    fn removed_and_renamed_entries_follow_the_directory() {
        let dir = tree();
        let (mut model, events) = DirectoryModel::new(Arc::new(RealFs)).unwrap();
        snapshot(&events, model.open(dir.path()));

        fs::remove_file(dir.path().join("Zeta.md")).unwrap();
        fs::rename(dir.path().join("file2.txt"), dir.path().join("renamed.txt")).unwrap();

        let (after, _) = await_snapshot(&events, |s| {
            s.row_of(b"Zeta.md").is_none() && s.row_of(b"renamed.txt").is_some()
        });
        assert_eq!(after.row_of(b"file2.txt"), None);
    }

    #[test]
    fn live_updates_keep_the_view_options() {
        let dir = tree();
        let (mut model, events) = DirectoryModel::new(Arc::new(RealFs)).unwrap();
        model.set_options(ViewOptions {
            show_hidden: true,
            details: true,
            ..ViewOptions::default()
        });
        snapshot(&events, model.open(dir.path()));

        fs::write(dir.path().join(".arrived"), b"12345").unwrap();

        let (after, seen) = await_snapshot(&events, |s| s.row_of(b".arrived").is_some());
        let row = after.row_of(b".arrived").unwrap();
        assert_eq!(after.metadata(row).map(|m| m.size), Some(5));
        // Sizes and dates must not blank out while the re-read loads them again.
        let flickered = seen
            .iter()
            .any(|event| matches!(event, ModelEvent::Snapshot(s) if s.is_loading()));
        assert!(!flickered);
    }

    #[test]
    fn the_name_filter_narrows_rows_survives_reloads_and_updates_and_clears_on_navigation() {
        let dir = tree();
        let (mut model, events) = DirectoryModel::new(Arc::new(RealFs)).unwrap();
        snapshot(&events, model.open(dir.path()));

        let generation = model.set_filter(NameFilter::new("FILE")).unwrap();
        let filtered = snapshot(&events, generation);
        assert_eq!(names(&filtered), ["file2.txt", "file10.txt"]);
        assert_eq!(filtered.unfiltered_len(), 5);
        assert!(filtered.row_of(b"Zeta.md").is_none());
        assert!(filtered.is_listed(b"Zeta.md") && filtered.is_listed(b".hidden"));
        assert!(!filtered.is_listed(b"Zeta"));
        assert_eq!(filtered.filter().map(NameFilter::text), Some("FILE"));
        assert_eq!(model.set_filter(NameFilter::new("FILE")), None);

        let reloaded = snapshot(&events, model.reload().unwrap());
        assert_eq!(names(&reloaded), ["file2.txt", "file10.txt"]);

        fs::write(dir.path().join("file3.txt"), b"").unwrap();
        fs::write(dir.path().join("other.md"), b"").unwrap();
        let (updated, _) = await_snapshot(&events, |s| s.row_of(b"file3.txt").is_some());
        assert_eq!(names(&updated), ["file2.txt", "file3.txt", "file10.txt"]);

        let elsewhere = snapshot(&events, model.open(dir.path().join("sub")));
        assert!(elsewhere.filter().is_none());
        assert!(model.filter().is_none());
        assert_eq!(names(&elsewhere), ["inner.txt"]);

        let back = snapshot(&events, model.back().unwrap());
        assert_eq!(back.len(), back.unfiltered_len());
    }

    #[test]
    fn a_directory_that_vanishes_gives_way_to_its_parent() {
        let dir = tree();
        let (mut model, events) = DirectoryModel::new(Arc::new(RealFs)).unwrap();
        let sub = dir.path().join("sub");
        snapshot(&events, model.open(&sub));

        fs::remove_dir_all(&sub).unwrap();

        let (shown, seen) = await_snapshot(&events, |s| s.path() == dir.path());
        assert_eq!(shown.row_of(b"sub"), None);
        assert_eq!(model.location().as_deref(), Some(dir.path()));
        let told = seen
            .iter()
            .any(|event| matches!(event, ModelEvent::Moved { from, .. } if *from == sub));
        assert!(told, "no Moved event");
    }

    /// A filesystem of empty folders that keeps the paths it is watching
    /// until their guards are dropped.
    #[derive(Default)]
    struct WatchListFs {
        watched: Arc<Mutex<Vec<PathBuf>>>,
    }

    /// Takes its path off the list when dropped.
    struct Unwatch {
        watched: Arc<Mutex<Vec<PathBuf>>>,
        path: PathBuf,
    }

    impl Drop for Unwatch {
        fn drop(&mut self) {
            lock(&self.watched).retain(|path| *path != self.path);
        }
    }

    impl Fs for WatchListFs {
        fn read_dir(
            &self,
            _: &Path,
        ) -> io::Result<Box<dyn Iterator<Item = io::Result<RawEntry>> + '_>> {
            Ok(Box::new(std::iter::empty()))
        }

        fn is_dir(&self, _: &Path) -> bool {
            true
        }

        fn metadata(&self, _: &Path) -> io::Result<Metadata> {
            Err(io::ErrorKind::NotFound.into())
        }

        fn watch(&self, path: &Path, _: Box<dyn Fn() + Send + Sync>) -> io::Result<WatchGuard> {
            lock(&self.watched).push(path.to_path_buf());
            Ok(Box::new(Unwatch {
                watched: Arc::clone(&self.watched),
                path: path.to_path_buf(),
            }))
        }
    }

    #[test]
    fn leaving_a_directory_stops_watching_it() {
        let fs = Arc::new(WatchListFs::default());
        let (mut model, events) = DirectoryModel::new(Arc::clone(&fs) as Arc<dyn Fs>).unwrap();
        snapshot(&events, model.open("/parent"));

        snapshot(&events, model.open("/parent/sub"));

        assert_eq!(*lock(&fs.watched), [PathBuf::from("/parent/sub")]);
    }

    #[test]
    fn a_directory_entered_later_is_the_one_watched() {
        let dir = tree();
        let (mut model, events) = DirectoryModel::new(Arc::new(RealFs)).unwrap();
        snapshot(&events, model.open(dir.path()));
        snapshot(&events, model.open(dir.path().join("sub")));

        fs::write(dir.path().join("sub/here.txt"), b"").unwrap();

        let (after, _) = await_snapshot(&events, |s| s.row_of(b"here.txt").is_some());
        assert_eq!(after.path(), dir.path().join("sub"));
    }

    /// A filesystem with one directory whose size the test controls and whose
    /// change notification the test fires by hand.
    #[derive(Default)]
    struct LiveFs {
        entries: std::sync::atomic::AtomicUsize,
        denied: AtomicBool,
        on_change: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    }

    impl LiveFs {
        fn grow_to(&self, entries: usize) {
            self.entries.store(entries, Ordering::Release);
            if let Some(notify) = lock(&self.on_change).as_ref() {
                notify();
            }
        }
    }

    impl Fs for LiveFs {
        fn read_dir(
            &self,
            _: &Path,
        ) -> io::Result<Box<dyn Iterator<Item = io::Result<RawEntry>> + '_>> {
            if self.denied.load(Ordering::Acquire) {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            let entries = self.entries.load(Ordering::Acquire);
            Ok(Box::new((0..entries).map(|n| {
                Ok(RawEntry {
                    name: format!("item{n}").into_bytes(),
                    kind: EntryKind::File,
                })
            })))
        }

        fn is_dir(&self, _: &Path) -> bool {
            false
        }

        fn metadata(&self, _: &Path) -> io::Result<Metadata> {
            Ok(Metadata {
                size: 1,
                ..Metadata::default()
            })
        }

        fn watch(
            &self,
            _: &Path,
            on_change: Box<dyn Fn() + Send + Sync>,
        ) -> io::Result<WatchGuard> {
            *lock(&self.on_change) = Some(on_change);
            Ok(Box::new(()))
        }
    }

    #[test]
    fn manual_refresh_replaces_a_large_listing_only_when_complete() {
        let (mut model, events, before) = listed(CHUNK_LEN * 3 + 1);
        let mut selection = crate::Selection::default();
        selection.select_all(&before);

        let generation = model.reload().unwrap();
        let (after, seen) =
            await_snapshot(&events, |s| s.generation() == generation && !s.is_loading());
        selection = model
            .carry_selection(selection, Arc::clone(&before), Arc::clone(&after))
            .recv_timeout(TIMEOUT)
            .unwrap();

        assert_eq!(
            seen.len(),
            1,
            "refresh exposed partial replacement listings"
        );
        assert_eq!(selection.len(), before.len());
        assert_eq!(selected_names(&selection, &after), names(&before));
    }

    #[test]
    fn manual_refresh_reports_a_read_failure_and_keeps_location() {
        let fs = Arc::new(LiveFs::default());
        fs.grow_to(3);
        let (mut model, events) = DirectoryModel::new(Arc::clone(&fs) as Arc<dyn Fs>).unwrap();
        snapshot(&events, model.open("/big"));
        fs.denied.store(true, Ordering::Release);

        let failed = settle(&events, model.reload().unwrap());

        assert!(matches!(failed, ModelEvent::Failed {
            error: LoadError::PermissionDenied, path, ..
        } if path == Path::new("/big")));
        assert_eq!(model.location().as_deref(), Some(Path::new("/big")));
    }

    #[test]
    fn re_reading_a_large_directory_shows_only_the_finished_result() {
        let fs = Arc::new(LiveFs::default());
        fs.grow_to(CHUNK_LEN * 3);
        let (mut model, events) = DirectoryModel::new(Arc::clone(&fs) as Arc<dyn Fs>).unwrap();
        snapshot(&events, model.open("/big"));

        fs.grow_to(CHUNK_LEN * 3 + 1);

        let (after, seen) = await_snapshot(&events, |s| s.len() == CHUNK_LEN * 3 + 1);
        assert_eq!(after.path(), Path::new("/big"));
        assert_eq!(
            seen.len(),
            1,
            "partial results were published: {}",
            seen.len()
        );
    }

    #[test]
    fn the_selection_survives_a_live_update_by_name() {
        let dir = tree();
        let (mut model, events) = DirectoryModel::new(Arc::new(RealFs)).unwrap();
        // Rows: alias, sub, file2.txt, file10.txt, Zeta.md.
        let before = snapshot(&events, model.open(dir.path()));
        let mut selection = crate::Selection::default();
        selection.select_only(&before, before.row_of(b"file10.txt").unwrap());
        selection.toggle(&before, before.row_of(b"Zeta.md").unwrap());
        selection.toggle(&before, before.row_of(b"file2.txt").unwrap());

        // One selected entry goes away and a new one sorts in above the rest.
        fs::remove_file(dir.path().join("Zeta.md")).unwrap();
        fs::write(dir.path().join("a-new-file.txt"), b"").unwrap();
        let (after, _) = await_snapshot(&events, |s| {
            s.row_of(b"a-new-file.txt").is_some() && s.row_of(b"Zeta.md").is_none()
        });
        selection = model
            .carry_selection(selection, before, Arc::clone(&after))
            .recv_timeout(TIMEOUT)
            .unwrap();

        assert_eq!(
            selected_names(&selection, &after),
            ["file2.txt", "file10.txt"]
        );
        assert_eq!(selection.len(), 2);
        assert_eq!(selection.focus_row(&after), after.row_of(b"file2.txt"));
    }

    #[test]
    fn selection_transfer_does_not_select_same_names_in_another_folder() {
        let (mut model, events, before) = listed(5);
        let mut selection = crate::Selection::default();
        selection.select_only(&before, 1);
        let after = snapshot(&events, model.open("/elsewhere"));

        let carried = model
            .carry_selection(selection, before, Arc::clone(&after))
            .recv_timeout(TIMEOUT)
            .unwrap();

        assert!(carried.is_empty());
        assert_eq!(carried.focus_row(&after), None);
    }

    #[test]
    fn carrying_a_selection_over_a_resort_keeps_it_as_it_is() {
        let (mut model, events, shown) = listed(5);
        let mut selection = crate::Selection::default();
        selection.select_only(&shown, 4);

        let reversed = ViewOptions {
            descending: true,
            ..ViewOptions::default()
        };
        let resorted = snapshot(&events, model.set_options(reversed).unwrap());
        selection.carry_over(&shown, &resorted);

        assert_eq!(selected_names(&selection, &resorted), ["item4"]);
        assert_eq!(selection.focus_row(&resorted), Some(0));
    }

    struct DirectDetailsFs {
        entries: usize,
    }

    impl Fs for DirectDetailsFs {
        fn read_dir(
            &self,
            _: &Path,
        ) -> io::Result<Box<dyn Iterator<Item = io::Result<RawEntry>> + '_>> {
            Ok(Box::new(std::iter::empty()))
        }

        fn read_dir_chunks(
            &self,
            _: &Path,
            should_stop: &dyn Fn() -> bool,
            on_chunk: &mut dyn FnMut(crate::Chunk),
        ) -> io::Result<usize> {
            let mut chunk = crate::Chunk::with_capacity(CHUNK_LEN);
            for n in 0..self.entries {
                if n.is_multiple_of(512) && should_stop() {
                    return Ok(0);
                }
                chunk.push(format!("item{n:05}").as_bytes(), EntryKind::File, false);
                if chunk.len() == CHUNK_LEN {
                    on_chunk(std::mem::replace(
                        &mut chunk,
                        crate::Chunk::with_capacity(CHUNK_LEN),
                    ));
                }
            }
            if !chunk.is_empty() && !should_stop() {
                on_chunk(chunk);
            }
            Ok(0)
        }

        fn is_dir(&self, _: &Path) -> bool {
            false
        }

        fn metadata(&self, path: &Path) -> io::Result<Metadata> {
            let n: u64 = path
                .file_name()
                .and_then(|name| name.to_str()?.strip_prefix("item")?.parse().ok())
                .ok_or(io::ErrorKind::NotFound)?;
            if n % 113 == 17 {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            Ok(Metadata {
                size: n + 1,
                modified: -(n as i64),
                ..Metadata::default()
            })
        }

        fn watch(&self, _: &Path, _: Box<dyn Fn() + Send + Sync>) -> io::Result<WatchGuard> {
            Ok(Box::new(()))
        }
    }

    #[test]
    fn direct_in_place_details_fill_top_batch_first_with_exact_metadata_and_total() {
        let entries = DETAILS_BATCH * 2 + 137;
        let fs = Arc::new(DirectDetailsFs { entries });
        let (mut model, events) = DirectoryModel::new(fs).unwrap();
        snapshot(&events, model.open("/direct"));
        let detailed = ViewOptions {
            details: true,
            ..ViewOptions::default()
        };
        let seen = all_snapshots(&events, model.set_options(detailed).unwrap());
        let first_with_details = seen
            .iter()
            .find(|s| s.is_loading() && s.metadata(0).is_some())
            .expect("partial snapshot with top batch");
        for row in 0..DETAILS_BATCH {
            let expected = if (row as u64) % 113 == 17 {
                None
            } else {
                Some(Metadata {
                    size: row as u64 + 1,
                    modified: -(row as i64),
                    ..Metadata::default()
                })
            };
            assert_eq!(
                first_with_details.metadata(row),
                expected,
                "row {row} missing or wrong in top batch"
            );
        }
        assert_eq!(
            first_with_details.metadata(DETAILS_BATCH),
            None,
            "second batch should not be populated in first partial snapshot"
        );

        let done = seen.last().unwrap();
        let mut expected_total = 0u64;
        for row in 0..entries {
            let expected = if (row as u64) % 113 == 17 {
                None
            } else {
                expected_total += row as u64 + 1;
                Some(Metadata {
                    size: row as u64 + 1,
                    modified: -(row as i64),
                    ..Metadata::default()
                })
            };
            assert_eq!(done.metadata(row), expected, "final mismatch at row {row}");
        }
        assert_eq!(done.shown_size(), Some(expected_total));
    }

    #[test]
    fn direct_in_place_details_aborts_cleanly_when_superseded_mid_load() {
        struct CancelSharedFs {
            shared: Weak<Shared>,
            calls: std::sync::atomic::AtomicUsize,
        }
        impl Fs for CancelSharedFs {
            fn read_dir(
                &self,
                _: &Path,
            ) -> io::Result<Box<dyn Iterator<Item = io::Result<RawEntry>> + '_>> {
                Ok(Box::new(std::iter::empty()))
            }
            fn is_dir(&self, _: &Path) -> bool {
                false
            }
            fn metadata(&self, _: &Path) -> io::Result<Metadata> {
                let n = self.calls.fetch_add(1, Ordering::Relaxed);
                if n == DETAILS_BATCH / 2
                    && let Some(shared) = self.shared.upgrade()
                {
                    shared.generation.store(2, Ordering::Release);
                }
                Ok(Metadata {
                    size: n as u64,
                    ..Metadata::default()
                })
            }
            fn watch(&self, _: &Path, _: Box<dyn Fn() + Send + Sync>) -> io::Result<WatchGuard> {
                Ok(Box::new(()))
            }
        }
        let entries = DETAILS_BATCH * 3;
        let (tx, _rx) = flume::unbounded();
        let (chg, _chgs) = flume::bounded(1);
        let target = Arc::new_cyclic(|weak| Shared {
            fs: Arc::new(CancelSharedFs {
                shared: weak.clone(),
                calls: std::sync::atomic::AtomicUsize::new(0),
            }),
            events: tx,
            pool: cpu_pool().unwrap(),
            generation: AtomicU64::new(1),
            history: Mutex::default(),
            complete: Mutex::default(),
            options: Mutex::new(ViewOptions::default()),
            filter: Mutex::new(None),
            watch: Mutex::default(),
            changed: chg,
            dirty: AtomicBool::new(false),
            counting: Counting::default(),
        });
        let request = Request {
            path: PathBuf::from("/cancel"),
            generation: 1,
            options: ViewOptions {
                details: true,
                ..ViewOptions::default()
            },
            filter: None,
            quiet: false,
            background: false,
        };
        let mut cancel_store = EntryStore::default();
        let mut chunk = crate::Chunk::with_capacity(CHUNK_LEN);
        for n in 0..entries {
            chunk.push(format!("f{n:05}").as_bytes(), EntryKind::File, false);
            if chunk.len() == CHUNK_LEN {
                cancel_store.push_chunk(std::mem::replace(
                    &mut chunk,
                    crate::Chunk::with_capacity(CHUNK_LEN),
                ));
            }
        }
        if !chunk.is_empty() {
            cancel_store.push_chunk(chunk);
        }
        let mut cancel_listing = Listing {
            id: 1,
            store: cancel_store,
            details: None,
            name_index: None,
        };
        assert!(target.load_details(&request, &mut cancel_listing).is_none());
        assert!(cancel_listing.details.is_none());
    }
}
