//! Counting the shown folder's folders (W-189b, R-025).
//!
//! One thread works for each visit to a folder. A re-read of the same folder
//! does not restart it, or a folder changing twice a second would never get
//! the total of a long count: the visit follows its folders by name into
//! each new listing, and recounts a changing folder at most every half
//! minute, walking a hundredth of the time at most. A model that is not
//! shown starts no count: what waits is counted once it is (W-194). A sort
//! by size moves rows only once every total is in.

use std::{
    collections::{HashMap, HashSet},
    ffi::OsStr,
    os::unix::ffi::OsStrExt,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use super::{Listing, ModelEvent, Request, Shared, lock};
use crate::{
    EntryKind, EntryStore, FolderCount, FolderSizer, FolderTotals, SortKey, sort::natural_cmp,
};

/// The totals are sent on at most this often.
const TOLD_EVERY: Duration = Duration::from_millis(30);
/// How many times as long as a count took a changing folder rests after it.
const REST_FACTOR: u32 = 100;
/// …but never longer: a first count off a cold disk, or the machine asleep
/// during one, is not what the next will take.
const LONGEST_REST: Duration = Duration::from_secs(600);
/// How often a thread waiting to recount looks whether it is still wanted.
const WAIT: Duration = Duration::from_millis(50);

#[derive(Default)]
struct State {
    sizer: Option<Arc<FolderSizer>>,
    visit: Option<Visit>,
    /// The entries in view, to count first, and their listing.
    in_view: (u64, Vec<u32>),
}

/// One stay in a folder.
struct Visit {
    path: PathBuf,
    sizer: Arc<FolderSizer>,
    /// Set when the visit ends; also tells this visit from the next.
    stop: Arc<AtomicBool>,
    listing: u64,
    store: EntryStore,
    /// The folders shown (links to folders are not), by name.
    folders: HashMap<Box<[u8]>, u32>,
    show_hidden: bool,
    totals: FolderTotals,
    /// The totals as they were when all were last in: what a sort uses.
    settled: Option<Arc<FolderTotals>>,
    /// Entries to count; some may be being counted for an older change.
    due: HashSet<u32>,
    /// `due` in name order, the next one last.
    queue: Vec<u32>,
    /// The folders being counted, by name: entry numbers change with the listing.
    running: HashSet<Box<[u8]>>,
    working: bool,
    /// A count of every folder is on.
    recounting: bool,
    /// When every folder was last counted, and how long that took.
    counted_at: Instant,
    took: Duration,
    /// A change waits to be counted until then.
    recount_at: Option<Instant>,
    /// Totals changed since they were last sent.
    unsent: bool,
    sent_at: Option<Instant>,
}

/// A model's counting.
#[derive(Default)]
pub(super) struct Counting {
    state: Mutex<State>,
    /// The model is in a tab behind. Set before the state's lock is taken to
    /// start counting, read under it to end, so no visit is left unstarted.
    hidden: AtomicBool,
    /// Moves whenever what a finished listing publishes would differ.
    changes: AtomicU64,
}

impl Counting {
    /// Ends the visit: its threads stop within a tick.
    pub(super) fn leave(&self) {
        let mut state = lock(&self.state);
        if let Some(visit) = state.visit.take() {
            visit.stop.store(true, Ordering::Relaxed);
        }
        state.in_view = (0, Vec::new());
    }

    /// Counts through `sizer` from now on; `None` stops. True when that changes it.
    pub(super) fn set_sizer(&self, sizer: Option<Arc<FolderSizer>>) -> bool {
        let mut state = lock(&self.state);
        let same = match (&state.sizer, &sizer) {
            (Some(old), Some(new)) => Arc::ptr_eq(old, new),
            (None, None) => true,
            _ => false,
        };
        if same {
            return false;
        }
        if let Some(visit) = state.visit.take() {
            visit.stop.store(true, Ordering::Relaxed);
        }
        state.sizer = sizer;
        self.changes.fetch_add(1, Ordering::Relaxed);
        true
    }

    /// Says whether the model is shown; true when that is news.
    pub(super) fn set_shown(&self, shown: bool) -> bool {
        self.hidden.swap(!shown, Ordering::Relaxed) == shown
    }

    pub(super) fn changes(&self) -> u64 {
        self.changes.load(Ordering::Relaxed)
    }

    pub(super) fn show_in_view(&self, listing: u64, entries: Vec<u32>) {
        lock(&self.state).in_view = (listing, entries);
    }
}

/// Where a visit stands after a walk.
enum Walked {
    /// More became due meanwhile.
    More,
    /// All is in: whether that moves a sort by size, and when to recount.
    All { moved: bool, then: Option<Instant> },
}

/// What a finished listing is published with.
#[derive(Default)]
pub(super) struct Counted {
    /// The totals so far, the remembered ones among them.
    pub(super) totals: Option<Arc<FolderTotals>>,
    /// Those to sort by.
    pub(super) settled: Option<Arc<FolderTotals>>,
}

impl Visit {
    fn new(path: PathBuf, sizer: Arc<FolderSizer>) -> Self {
        Self {
            path,
            sizer,
            stop: Arc::default(),
            listing: 0,
            store: EntryStore::default(),
            folders: HashMap::new(),
            show_hidden: false,
            totals: FolderTotals::default(),
            settled: None,
            due: HashSet::new(),
            queue: Vec::new(),
            running: HashSet::new(),
            working: false,
            recounting: false,
            counted_at: Instant::now(),
            took: Duration::ZERO,
            recount_at: None,
            unsent: false,
            sent_at: None,
        }
    }

    fn entry_path(&self, name: &[u8]) -> PathBuf {
        self.path.join(OsStr::from_bytes(name))
    }

    /// Makes every folder shown due.
    fn recount(&mut self) {
        self.due = self.folders.values().copied().collect();
        self.recount_at = None;
        self.counted_at = Instant::now();
        self.recounting = true;
        self.order_queue();
    }

    fn order_queue(&mut self) {
        let store = &self.store;
        self.queue = self.due.iter().copied().collect();
        self.queue
            .sort_unstable_by(|&a, &b| natural_cmp(store.name(b), store.name(a)));
    }

    fn all_known(&self) -> bool {
        self.folders.values().all(|&id| self.totals.is_known(id))
    }

    /// Follows the folder into `listing`, or into what is now shown of it.
    /// `first` is a new visit, `unasked` a re-read nobody asked for.
    fn follow(&mut self, listing: &Listing, show_hidden: bool, first: bool, unasked: bool) {
        let reread = first || self.listing != listing.id;
        if !reread && self.show_hidden == show_hidden {
            return;
        }
        let store = &listing.store;
        let folders: HashMap<Box<[u8]>, u32> = (0..store.len() as u32)
            .filter(|&id| store.kind(id) == EntryKind::Directory)
            .filter(|&id| show_hidden || !store.is_hidden(id))
            .map(|id| (Box::from(store.name(id)), id))
            .collect();
        let before = std::mem::replace(&mut self.folders, folders);
        self.show_hidden = show_hidden;
        self.listing = listing.id;
        self.store = listing.store.clone();
        if reread {
            let mut totals = FolderTotals::of(listing.id);
            for (name, &id) in &self.folders {
                let known = self.sizer.recall(&self.entry_path(name)).or_else(|| {
                    // A running total goes along.
                    before.get(name).and_then(|&old| self.totals.get(old))
                });
                if let Some(count) = known {
                    totals.set(id, count);
                }
            }
            self.totals = totals;
        }
        let long = self.took.saturating_mul(REST_FACTOR).min(LONGEST_REST);
        let rest_until = self.counted_at + self.sizer.rest().max(long);
        if reread && (first || !unasked || Instant::now() >= rest_until) {
            self.recount();
        } else if reread {
            // Counted too recently: only what is new now, the rest later.
            let mut due = HashSet::new();
            for (name, &id) in &self.folders {
                let waited = before.get(name).is_some_and(|old| self.due.contains(old));
                if waited || (!self.totals.is_known(id) && !self.running.contains(name)) {
                    due.insert(id);
                }
            }
            self.due = due;
            self.recount_at = Some(rest_until);
            self.order_queue();
        } else {
            // The same listing, other folders shown.
            self.due
                .retain(|id| self.folders.contains_key(store.name(*id)));
            for (name, &id) in &self.folders {
                if !before.contains_key(name) {
                    if let Some(count) = self.sizer.recall(&self.entry_path(name)) {
                        self.totals.set(id, count);
                    }
                    self.due.insert(id);
                }
            }
            self.order_queue();
        }
        self.settled = self.all_known().then(|| Arc::new(self.totals.clone()));
    }

    /// The next folder to count: what is in view, then by name.
    fn next(&mut self, in_view: &(u64, Vec<u32>)) -> Option<Box<[u8]>> {
        let shown = if in_view.0 == self.listing {
            &in_view.1[..]
        } else {
            &[]
        };
        let can = |visit: &Self, id: u32| {
            visit.due.contains(&id) && !visit.running.contains(visit.store.name(id))
        };
        let mut chosen = shown.iter().copied().find(|&id| can(self, id));
        while chosen.is_none() {
            let id = self.queue.pop()?;
            chosen = can(self, id).then_some(id);
        }
        let id = chosen?;
        self.due.remove(&id);
        let name: Box<[u8]> = self.store.name(id).into();
        self.running.insert(name.clone());
        Some(name)
    }

    /// Settles after a walk that found `counted_any` folder to count.
    fn walked(&mut self, counted_any: bool) -> Walked {
        // All told, unless the walker could not finish them.
        self.running.clear();
        if !self.due.is_empty() {
            if counted_any {
                return Walked::More;
            }
            // Nothing can count here (no thread could start): leave them.
            self.due.clear();
        }
        if self.recounting {
            self.recounting = false;
            self.took = self.counted_at.elapsed();
        }
        let moved = self.all_known()
            && self.settled.as_ref().is_none_or(|settled| {
                self.folders
                    .values()
                    .any(|&id| settled.get(id) != self.totals.get(id))
            });
        if moved {
            self.settled = Some(Arc::new(self.totals.clone()));
        }
        self.working = self.recount_at.is_some();
        Walked::All {
            moved,
            then: self.recount_at,
        }
    }

    /// Takes one thing a count told of the folder called `name`.
    fn take(&mut self, name: &[u8], count: FolderCount) {
        let over = !matches!(count, FolderCount::Counting(_));
        if over {
            self.running.remove(name);
            self.sizer.remember(self.entry_path(name), count);
        }
        if let Some(&id) = self.folders.get(name)
            // A folder seen before keeps its last total until the new one.
            && (over || !self.totals.is_known(id))
        {
            self.totals.set(id, count);
            self.unsent = true;
        }
    }
}

impl Shared {
    /// Readies `listing`'s totals, as finished for `request`: what is known
    /// of them, and what is now due.
    pub(super) fn ready_totals(&self, request: &Request, listing: &Listing) -> Counted {
        let mut state = lock(&self.counting.state);
        let Some(sizer) = state.sizer.clone() else {
            return Counted::default();
        };
        // Under the lock: navigating raises the generation before it leaves.
        if !self.is_current(request.generation) {
            return Counted::default();
        }
        let staying = state
            .visit
            .as_ref()
            .is_some_and(|visit| visit.path == request.path);
        if !staying && let Some(left) = state.visit.take() {
            left.stop.store(true, Ordering::Relaxed);
        }
        let visit = state
            .visit
            .get_or_insert_with(|| Visit::new(request.path.clone(), sizer));
        visit.follow(
            listing,
            request.options.show_hidden,
            !staying,
            request.background,
        );
        visit.unsent = false;
        let totals = Arc::new(visit.totals.clone());
        // Told as well, so the newest event is never older than a snapshot.
        let _ = self
            .events
            .send(ModelEvent::FolderSizes(Arc::clone(&totals)));
        Counted {
            totals: Some(totals),
            settled: visit.settled.clone(),
        }
    }

    /// Starts the visit's thread where something waits and none works.
    pub(super) fn start_counting(self: &Arc<Self>) {
        let mut state = lock(&self.counting.state);
        let Some(visit) = state.visit.as_mut() else {
            return;
        };
        if visit.working {
            return;
        }
        if visit.due.is_empty() && visit.recount_at.is_none() {
            // Nothing to wait for, as in a folder without folders.
            if visit.settled.is_none() && visit.running.is_empty() && visit.all_known() {
                visit.settled = Some(Arc::new(visit.totals.clone()));
            }
            return;
        }
        if self.counting.hidden.load(Ordering::Relaxed) {
            return;
        }
        if visit.recounting {
            // Timed from here: what waited while hidden took no counting.
            visit.counted_at = Instant::now();
        }
        let (shared, stop) = (Arc::clone(self), Arc::clone(&visit.stop));
        let started = thread::Builder::new()
            .name("rustphin-sizes".to_owned())
            .spawn(move || shared.count_folders(&stop));
        match started {
            Ok(_) => visit.working = true,
            Err(error) => tracing::warn!(%error, "folders cannot be counted"),
        }
    }

    /// Counts every folder of the folder shown again.
    pub(super) fn recount_folders(self: &Arc<Self>) {
        if let Some(visit) = lock(&self.counting.state).visit.as_mut() {
            visit.recount();
        }
        self.start_counting();
    }

    /// `act` on the visit `stop` is of; `None` once it ended.
    fn during<T>(
        &self,
        stop: &Arc<AtomicBool>,
        act: impl FnOnce(&mut Visit, &(u64, Vec<u32>)) -> T,
    ) -> Option<T> {
        let mut state = lock(&self.counting.state);
        let State { visit, in_view, .. } = &mut *state;
        visit
            .as_mut()
            .filter(|visit| Arc::ptr_eq(&visit.stop, stop))
            .map(|visit| act(visit, in_view))
    }

    /// Sends the totals on when they changed, `now` or when it is time.
    fn send_totals(&self, stop: &Arc<AtomicBool>, now: bool) {
        self.during(stop, |visit, _| {
            let time = visit.sent_at.is_none_or(|at| at.elapsed() >= TOLD_EVERY);
            if visit.unsent && (now || time) {
                visit.unsent = false;
                visit.sent_at = Some(Instant::now());
                // The consumer having gone away is not an error for a worker.
                let _ = self
                    .events
                    .send(ModelEvent::FolderSizes(Arc::new(visit.totals.clone())));
            }
        });
    }

    /// Under the state's lock: whether the visit's thread is to end as the
    /// model is hidden. What waits stays, for when it is shown.
    fn ends_while_hidden(&self, visit: &mut Visit) -> bool {
        let hidden = self.counting.hidden.load(Ordering::Relaxed);
        if hidden {
            visit.working = false;
        }
        hidden
    }

    /// The visit's thread: counts what is due, waits while a recount is
    /// owed, and ends with the visit or when nothing is.
    fn count_folders(self: &Arc<Self>, stop: &Arc<AtomicBool>) {
        loop {
            let sizer = self.during(stop, |visit, _| {
                if self.ends_while_hidden(visit) {
                    return None;
                }
                // Afresh: the last walk passed over what was still running.
                visit.order_queue();
                Some(Arc::clone(&visit.sizer))
            });
            let Some(Some(sizer)) = sizer else {
                return;
            };
            let given = Mutex::new(Vec::<Box<[u8]>>::new());
            let next = || {
                let (name, path) = self.during(stop, |visit, in_view| {
                    let name = visit.next(in_view)?;
                    let path = visit.entry_path(&name);
                    Some((name, path))
                })??;
                let mut given = lock(&given);
                given.push(name);
                Some(((given.len() - 1) as u32, path))
            };
            let cancelled = || {
                self.send_totals(stop, false);
                stop.load(Ordering::Relaxed)
            };
            sizer.walker().count(&next, &cancelled, &mut |found| {
                let names: Vec<(Box<[u8]>, FolderCount)> = {
                    let given = lock(&given);
                    found
                        .iter()
                        .filter_map(|&(number, count)| {
                            Some((given.get(number as usize)?.clone(), count))
                        })
                        .collect()
                };
                self.during(stop, |visit, _| {
                    for (name, count) in &names {
                        visit.take(name, *count);
                    }
                });
                self.send_totals(stop, false);
            });
            let counted_any = !lock(&given).is_empty();
            let Some(after) = self.during(stop, |visit, _| visit.walked(counted_any)) else {
                return;
            };
            let (moved, then) = match after {
                Walked::More => continue,
                Walked::All { moved, then } => (moved, then),
            };
            self.send_totals(stop, true);
            if moved {
                self.counting.changes.fetch_add(1, Ordering::Relaxed);
                if lock(&self.options).sort == SortKey::Size {
                    self.show_again();
                }
            }
            if then.is_none() {
                return;
            }
            loop {
                thread::sleep(WAIT);
                let Some(Some(go)) = self.during(stop, |visit, _| {
                    if self.ends_while_hidden(visit) {
                        return None;
                    }
                    Some(match visit.recount_at {
                        _ if !visit.due.is_empty() => true,
                        Some(at) if Instant::now() < at => false,
                        Some(_) => {
                            visit.recount();
                            true
                        }
                        None => true,
                    })
                }) else {
                    return;
                };
                if go {
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::{fs, os::unix::fs::symlink};

    use crate::{DirectoryModel, FolderTotal, FolderWalker, Found, RealFs, Snapshot, ViewOptions};

    use super::*;

    const PATIENCE: Duration = Duration::from_secs(10);
    const NEVER: Duration = Duration::from_secs(3600);

    /// A walker the test steps: it says which folder it took, and tells
    /// that one's count when allowed.
    struct Stepped {
        took: flume::Sender<String>,
        allowed: flume::Receiver<FolderCount>,
        ended: flume::Sender<()>,
    }

    impl FolderWalker for Stepped {
        fn count(
            &self,
            next: &(dyn Fn() -> Option<(u32, PathBuf)> + Sync),
            cancelled: &dyn Fn() -> bool,
            found: &mut Found<'_>,
        ) {
            'folders: while let Some((id, path)) = next() {
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                let _ = self.took.send(name);
                loop {
                    if cancelled() {
                        break 'folders;
                    }
                    match self.allowed.recv_timeout(Duration::from_millis(5)) {
                        Ok(count) => {
                            found(&[(id, count)]);
                            if let FolderCount::Counting(_) = count {
                                let _ = self.took.send("counting".to_owned());
                            } else {
                                break;
                            }
                        }
                        Err(flume::RecvTimeoutError::Timeout) => {}
                        Err(flume::RecvTimeoutError::Disconnected) => break 'folders,
                    }
                }
            }
            let _ = self.ended.send(());
        }
    }

    struct Scene {
        dir: tempfile::TempDir,
        model: DirectoryModel,
        events: flume::Receiver<ModelEvent>,
        took: flume::Receiver<String>,
        allow: flume::Sender<FolderCount>,
        ended: flume::Receiver<()>,
        latest: Option<Arc<Snapshot>>,
        newer: Option<Arc<FolderTotals>>,
    }

    impl Scene {
        /// A model in a folder holding `folders`, resting `rest` between recounts.
        fn new(folders: &[&str], options: ViewOptions, rest: Duration) -> Self {
            let dir = tempfile::tempdir().unwrap();
            for folder in folders {
                fs::create_dir(dir.path().join(folder)).unwrap();
            }
            let (took_send, took) = flume::unbounded();
            let (allow, allowed) = flume::unbounded();
            let (ended_send, ended) = flume::unbounded();
            let walker = Stepped {
                took: took_send,
                allowed,
                ended: ended_send,
            };
            let sizer = Arc::new(FolderSizer::with_limits(Arc::new(walker), 100, rest));
            let (mut model, events) = DirectoryModel::new(Arc::new(RealFs)).unwrap();
            model.set_options(options);
            model.set_folder_sizes(Some(sizer));
            model.open(dir.path());
            Self {
                dir,
                model,
                events,
                took,
                allow,
                ended,
                latest: None,
                newer: None,
            }
        }

        fn taken(&self) -> String {
            self.took.recv_timeout(PATIENCE).unwrap()
        }

        fn counted(&self, bytes: u64) {
            self.allow.send(FolderCount::Counted(of(bytes))).unwrap();
        }

        /// A running total, told before this returns.
        fn counting(&self, bytes: u64) {
            self.allow.send(FolderCount::Counting(of(bytes))).unwrap();
            assert_eq!(self.taken(), "counting");
        }

        fn until(&mut self, done: impl Fn(&Self) -> bool) {
            let end = Instant::now() + PATIENCE;
            while !done(self) {
                let left = end.saturating_duration_since(Instant::now());
                match self.events.recv_timeout(left) {
                    Ok(ModelEvent::Snapshot(snapshot)) if !snapshot.is_loading() => {
                        self.latest = Some(snapshot);
                    }
                    Ok(ModelEvent::FolderSizes(totals)) => self.newer = Some(totals),
                    Ok(_) => {}
                    Err(error) => panic!(
                        "waited in vain ({error}): {:?} {:?}",
                        self.names(),
                        self.sizes()
                    ),
                }
            }
        }

        fn names(&self) -> Vec<String> {
            self.latest.as_ref().map_or_else(Vec::new, |shown| {
                (0..shown.len())
                    .map(|row| String::from_utf8_lossy(shown.name(row)).into_owned())
                    .collect()
            })
        }

        /// Each row's total, as a view would show it.
        fn sizes(&self) -> Vec<Option<u64>> {
            self.latest.as_ref().map_or_else(Vec::new, |shown| {
                (0..shown.len())
                    .map(|row| match shown.folder_count(row, self.newer.as_deref()) {
                        Some(FolderCount::Counted(total)) => Some(total.bytes),
                        _ => None,
                    })
                    .collect()
            })
        }

        fn nothing_taken(&self) {
            // The walk ends where it would have taken the next.
            self.ended.recv_timeout(PATIENCE).unwrap();
            assert_eq!(self.took.try_recv().ok(), None);
        }
    }

    fn of(bytes: u64) -> FolderTotal {
        FolderTotal {
            bytes,
            ..FolderTotal::default()
        }
    }

    fn by_size() -> ViewOptions {
        ViewOptions {
            sort: SortKey::Size,
            ..ViewOptions::default()
        }
    }

    #[test]
    fn rows_take_their_places_by_size_once_every_total_is_in() {
        let mut scene = Scene::new(&["a", "b", "c"], by_size(), NEVER);
        assert_eq!(scene.taken(), "a");
        scene.counted(300);
        scene.until(|s| s.sizes().first() == Some(&Some(300)));
        assert_eq!(scene.names(), ["a", "b", "c"], "not while two are missing");
        assert_eq!(scene.taken(), "b");
        scene.counted(100);
        scene.until(|s| s.sizes().get(1) == Some(&Some(100)));
        assert_eq!(scene.names(), ["a", "b", "c"], "nor while one is");
        assert_eq!(scene.taken(), "c");
        scene.counted(200);
        scene.until(|s| s.names() == ["b", "c", "a"]);
        assert_eq!(scene.sizes(), [Some(100), Some(200), Some(300)]);
        // Totals of another listing say nothing of this one's rows.
        let shown = scene.latest.unwrap();
        let other = FolderTotals::of(shown.listing() + 1);
        assert_eq!(
            shown.folder_count(0, Some(&other)),
            Some(FolderCount::Counted(of(100)))
        );
    }

    #[test]
    fn a_new_folder_does_not_move_the_others_before_its_total_is_in() {
        let mut scene = Scene::new(&["a"], by_size(), NEVER);
        assert_eq!(scene.taken(), "a");
        scene.counted(5);
        scene.until(|s| s.sizes() == [Some(5)]);
        fs::create_dir(scene.dir.path().join("m")).unwrap();
        assert_eq!(scene.taken(), "m");
        scene.until(|s| s.names().len() == 2);
        assert_eq!(scene.names(), ["a", "m"]);
        scene.counted(1);
        scene.until(|s| s.names() == ["m", "a"]);
    }

    #[test]
    fn a_reload_during_a_count_counts_that_folder_again_after_it() {
        let mut scene = Scene::new(&["a"], ViewOptions::default(), NEVER);
        assert_eq!(scene.taken(), "a");
        let generation = scene.model.reload().unwrap();
        scene.until(|s| {
            s.latest
                .as_ref()
                .is_some_and(|shown| shown.generation() == generation)
        });
        scene.counted(1);
        assert_eq!(scene.taken(), "a");
        scene.counted(2);
        scene.until(|s| s.sizes() == [Some(2)]);
    }

    #[test]
    fn a_folder_is_never_counted_twice_at_once() {
        let sizer = Arc::new(FolderSizer::new(Arc::new(Idle)));
        let mut visit = Visit::new(PathBuf::from("/folder"), sizer);
        let mut chunk = crate::Chunk::default();
        chunk.push(b"a", EntryKind::Directory, true);
        let mut store = EntryStore::default();
        store.push_chunk(chunk);
        let listing = Listing {
            id: 1,
            store,
            details: None,
            name_index: None,
        };
        visit.follow(&listing, false, true, false);
        let nothing_in_view = (0, Vec::new());
        assert_eq!(visit.next(&nothing_in_view).as_deref(), Some(&b"a"[..]));
        visit.recount();
        assert_eq!(visit.next(&nothing_in_view), None);
        // But after it: that walk does not end the count.
        assert!(matches!(visit.walked(true), Walked::More));
        visit.order_queue();
        assert_eq!(visit.next(&nothing_in_view).as_deref(), Some(&b"a"[..]));
    }

    #[test]
    fn a_folder_that_keeps_changing_is_walked_a_hundredth_of_the_time_at_most() {
        for (took, rests) in [(0, 30), (2, 200), (3600, 600)] {
            let sizer = Arc::new(FolderSizer::new(Arc::new(Idle)));
            let mut visit = Visit::new(PathBuf::from("/folder"), sizer);
            let listing = |id| Listing {
                id,
                store: EntryStore::default(),
                details: None,
                name_index: None,
            };
            visit.follow(&listing(1), false, true, false);
            visit.took = Duration::from_secs(took);
            visit.follow(&listing(2), false, false, true);
            let rested = visit.recount_at.unwrap() - visit.counted_at;
            assert!(
                rested >= Duration::from_secs(rests) && rested <= Duration::from_secs(rests + 1),
                "after {took} s of counting it rests {rested:?}"
            );
        }
    }

    #[test]
    fn a_model_not_shown_counts_nothing_until_it_is() {
        let mut scene = Scene::new(&["a"], ViewOptions::default(), NEVER);
        assert_eq!(scene.taken(), "a");
        scene.model.set_shown(false);
        scene.counted(1);
        scene.until(|s| s.sizes() == [Some(1)]);
        scene.ended.recv_timeout(PATIENCE).unwrap();
        // An operation's end, and a folder made meanwhile.
        scene.model.recount_folders();
        fs::create_dir(scene.dir.path().join("b")).unwrap();
        scene.until(|s| s.names() == ["a", "b"]);
        assert_eq!(scene.took.try_recv().ok(), None, "counted while hidden");
        // Hidden for a quarter of an hour, which is no time spent counting.
        let long = Duration::from_secs(900);
        lock(&scene.model.shared.counting.state)
            .visit
            .as_mut()
            .unwrap()
            .counted_at -= long;
        scene.model.set_shown(true);
        assert_eq!(scene.taken(), "a");
        scene.counted(5);
        assert_eq!(scene.taken(), "b");
        scene.counted(7);
        scene.until(|s| s.sizes() == [Some(5), Some(7)]);
        scene.ended.recv_timeout(PATIENCE).unwrap();
        let end = Instant::now() + PATIENCE;
        loop {
            let visit = lock(&scene.model.shared.counting.state)
                .visit
                .as_ref()
                .map(|visit| (visit.recounting, visit.took))
                .unwrap();
            if !visit.0 {
                assert!(
                    visit.1 < long,
                    "hidden time taken as counting: {:?}",
                    visit.1
                );
                break;
            }
            assert!(Instant::now() < end, "the recount never ends");
            thread::yield_now();
        }
    }

    #[test]
    fn a_model_hidden_while_it_waits_to_recount_lets_its_thread_go() {
        let mut scene = Scene::new(&["a"], ViewOptions::default(), NEVER);
        assert_eq!(scene.taken(), "a");
        scene.counted(1);
        scene.until(|s| s.sizes() == [Some(1)]);
        scene.ended.recv_timeout(PATIENCE).unwrap();
        fs::create_dir(scene.dir.path().join("b")).unwrap();
        assert_eq!(scene.taken(), "b");
        scene.model.set_shown(false);
        scene.counted(2);
        let end = Instant::now() + PATIENCE;
        loop {
            let working = lock(&scene.model.shared.counting.state)
                .visit
                .as_ref()
                .is_some_and(|visit| visit.working);
            if !working {
                break;
            }
            assert!(Instant::now() < end, "still polling for a hidden folder");
            thread::yield_now();
        }
        // The recount owed is not forgotten.
        assert!(
            lock(&scene.model.shared.counting.state)
                .visit
                .as_ref()
                .is_some_and(|visit| visit.recount_at.is_some())
        );
    }

    struct Idle;

    impl FolderWalker for Idle {
        fn count(
            &self,
            _: &(dyn Fn() -> Option<(u32, PathBuf)> + Sync),
            _: &dyn Fn() -> bool,
            _: &mut Found<'_>,
        ) {
        }
    }

    #[test]
    fn a_folder_seen_before_shows_its_last_total_at_once_and_is_recounted() {
        let mut scene = Scene::new(&["a"], ViewOptions::default(), NEVER);
        assert_eq!(scene.taken(), "a");
        scene.counted(5);
        scene.until(|s| s.sizes() == [Some(5)]);
        let folder = scene.dir.path().join("a");
        scene.model.open(&folder);
        scene.until(|s| {
            s.latest
                .as_ref()
                .is_some_and(|shown| shown.path() == folder)
        });
        scene.model.back();
        scene.newer = None;
        let parent = scene.dir.path().to_owned();
        scene.until(|s| {
            s.latest
                .as_ref()
                .is_some_and(|shown| shown.path() == parent)
        });
        assert_eq!(scene.sizes(), [Some(5)], "before any count ends");
        assert_eq!(scene.taken(), "a");
        scene.counting(2);
        let turned = ViewOptions {
            descending: true,
            ..ViewOptions::default()
        };
        let generation = scene.model.set_options(turned).unwrap();
        scene.until(|s| {
            s.latest
                .as_ref()
                .is_some_and(|shown| shown.generation() == generation)
        });
        scene.newer = None;
        assert_eq!(
            scene.sizes(),
            [Some(5)],
            "a running total does not replace it"
        );
        scene.counted(9);
        scene.until(|s| s.sizes() == [Some(9)]);
    }

    #[test]
    fn what_is_in_view_is_counted_first() {
        let mut scene = Scene::new(&["a", "b", "c", "d"], ViewOptions::default(), NEVER);
        assert_eq!(scene.taken(), "a");
        scene.until(|s| s.latest.is_some());
        let shown = scene.latest.clone().unwrap();
        scene
            .model
            .show_in_view(shown.listing(), vec![shown.entry_id(3)]);
        for expected in ["d", "b", "c"] {
            scene.counted(1);
            assert_eq!(scene.taken(), expected);
        }
    }

    #[test]
    fn leaving_stops_the_count_at_once() {
        let mut scene = Scene::new(&["a", "b"], ViewOptions::default(), NEVER);
        assert_eq!(scene.taken(), "a");
        let left = Instant::now();
        // Even for a folder that cannot be shown.
        scene.model.open(scene.dir.path().join("gone"));
        scene.ended.recv_timeout(PATIENCE).unwrap();
        assert!(
            left.elapsed() < Duration::from_millis(50),
            "{:?}",
            left.elapsed()
        );
        assert_eq!(scene.took.try_recv().ok(), None);
    }

    #[test]
    fn closing_the_model_stops_the_count() {
        let scene = Scene::new(&["a", "b"], ViewOptions::default(), NEVER);
        assert_eq!(scene.taken(), "a");
        drop(scene.model);
        scene.ended.recv_timeout(PATIENCE).unwrap();
    }

    #[test]
    fn a_re_read_neither_restarts_a_count_nor_loses_what_it_finds() {
        let mut scene = Scene::new(&["m"], ViewOptions::default(), NEVER);
        assert_eq!(scene.taken(), "m");
        scene.until(|s| s.latest.is_some());
        // "a" takes the place of "m" in the new listing.
        fs::create_dir(scene.dir.path().join("a")).unwrap();
        scene.until(|s| s.names() == ["a", "m"]);
        assert_eq!(scene.took.try_recv().ok(), None, "still the first count");
        scene.counted(7);
        scene.until(|s| s.sizes().get(1) == Some(&Some(7)));
        assert_eq!(scene.taken(), "a");
        scene.counted(3);
        scene.until(|s| s.sizes() == [Some(3), Some(7)]);
        scene.nothing_taken();
    }

    #[test]
    fn a_changing_folder_counts_only_what_is_new_until_it_has_rested() {
        let mut scene = Scene::new(&["old"], ViewOptions::default(), NEVER);
        assert_eq!(scene.taken(), "old");
        scene.counted(1);
        scene.until(|s| s.sizes() == [Some(1)]);
        scene.ended.recv_timeout(PATIENCE).unwrap();
        fs::create_dir(scene.dir.path().join("young")).unwrap();
        assert_eq!(scene.taken(), "young");
        scene.counted(2);
        scene.until(|s| s.sizes() == [Some(1), Some(2)]);
        scene.nothing_taken();
        // Asked, it does not rest.
        scene.model.recount_folders();
        assert_eq!(scene.taken(), "old");
        scene.counted(10);
        assert_eq!(scene.taken(), "young");
        scene.counted(20);
        scene.until(|s| s.sizes() == [Some(10), Some(20)]);
    }

    #[test]
    fn a_change_is_counted_once_the_rest_is_over() {
        let mut scene = Scene::new(&["a"], ViewOptions::default(), Duration::from_millis(500));
        assert_eq!(scene.taken(), "a");
        scene.counted(1);
        scene.until(|s| s.sizes() == [Some(1)]);
        fs::write(scene.dir.path().join("file"), b"x").unwrap();
        assert_eq!(scene.taken(), "a");
        scene.counted(2);
        scene.until(|s| s.sizes().first() == Some(&Some(2)));
    }

    #[test]
    fn hidden_folders_are_counted_once_shown_and_links_to_folders_never() {
        let mut scene = Scene::new(&["a", ".hidden"], ViewOptions::default(), NEVER);
        symlink("a", scene.dir.path().join("link")).unwrap();
        assert_eq!(scene.taken(), "a");
        scene.counted(1);
        scene.until(|s| s.sizes().first() == Some(&Some(1)) && s.names().len() == 2);
        scene.nothing_taken();
        scene.model.set_options(ViewOptions {
            show_hidden: true,
            ..ViewOptions::default()
        });
        assert_eq!(scene.taken(), ".hidden");
        scene.counted(4);
        scene.until(|s| s.names().len() == 3 && s.sizes() == [Some(4), Some(1), None]);
    }

    #[test]
    fn switched_off_the_count_stops_and_the_totals_go() {
        let mut scene = Scene::new(&["a", "b"], ViewOptions::default(), NEVER);
        assert_eq!(scene.taken(), "a");
        scene.counted(1);
        scene.until(|s| s.sizes().first() == Some(&Some(1)));
        let generation = scene.model.set_folder_sizes(None).unwrap();
        scene.until(|s| {
            s.latest
                .as_ref()
                .is_some_and(|shown| shown.generation() == generation)
        });
        scene.newer = None;
        assert_eq!(scene.sizes(), [None, None]);
        scene.ended.recv_timeout(PATIENCE).unwrap();
    }
}
