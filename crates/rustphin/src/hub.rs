//! The application's file operations on RUNE (W-114f, W-173f), as the Qt
//! build's `hub.rs` runs them: the core's operation engine, the clipboard
//! and the trash, one for the process on the UI thread, shared by every
//! window. What is shown and decided lives in `rustphin-view`'s
//! [`OperationBoard`]; the hub feeds it the engine's events and acts on what
//! it returns. All changes to files go through [`start`], which hands them
//! to the engine's own threads (D-011).
//!
//! The engine's events and the workers' answers wait in channels until a
//! window's `poll` takes them ([`poll`]); the threads that fill them wake
//! every window. Headless tests install a hub over an in-memory clipboard
//! and a trash in their own folder (`install_for_tests`), so a test never
//! touches the user's clipboard or trash.

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use rustphin_core::{
    RealFs,
    ops::{NoTrash, OpEvent, OpId, Operations, Request},
};
use rustphin_platform::{
    archive_tool::ForeignArchives,
    clipboard::{self, FileClip, FileClipboard},
    trash::FreedesktopTrash,
};
use rustphin_view::{
    format::{count, plural},
    operation_board::{
        Expiry, FollowUp, Launch, OperationBoard, Reply, TrashEmptying, admin_first_id, is_admin,
    },
    operations::Listed,
    questions::Answer,
    transfer::SAMPLE,
};

/// Work handed to the hub from another thread.
type Job = Box<dyn FnOnce(&mut Hub) + Send>;

/// Wakes the windows, from any thread, keyed by registration id so closed
/// windows unregister cleanly instead of leaking wakers across a session.
type Wakers = Arc<Mutex<Vec<(u64, rune::Waker)>>>;

/// Removes a window's hub waker when dropped (on window close).
pub struct WakerGuard {
    id: u64,
    wakers: Wakers,
}

impl Drop for WakerGuard {
    fn drop(&mut self) {
        if let Ok(mut wakers) = self.wakers.lock() {
            wakers.retain(|(id, _)| *id != self.id);
        }
    }
}

/// Something the hub has to do later.
enum Timer {
    /// Take a notice away, unless a newer one replaced it.
    Expire(Expiry),
    /// Look again: an operation may now be shown.
    Redraw,
    /// Measure the running operations' speed.
    Tick,
}

/// The hub's state: the engine's runner, the board it reports to, the
/// clipboard and the trash.
pub struct Hub {
    ops: Operations,
    /// The runner of the windows acting as administrator (W-098), through
    /// KDE's helper, once access was granted.
    admin_ops: Option<Operations>,
    admin_runs: u64,
    /// Where the runners' events arrive, for a new runner's.
    events_in: flume::Sender<OpEvent>,
    trash: Option<Arc<FreedesktopTrash>>,
    /// What the operations show, and what the clipboard holds.
    pub board: OperationBoard,
    clipboard: Arc<dyn FileClipboard>,
    _clipboard_watch: Option<clipboard::WatchGuard>,
    events: flume::Receiver<OpEvent>,
    jobs: (flume::Sender<Job>, flume::Receiver<Job>),
    wakers: Wakers,
    timers: Vec<(Instant, Timer)>,
    ticking: bool,
    /// Bumped whenever the board may show something else.
    revision: u64,
}

thread_local! {
    static HUB: RefCell<Option<Hub>> = const { RefCell::new(None) };
}

/// Runs `look` on the hub, starting it over the user's trash and the
/// session's clipboard the first time.
pub fn with<R>(look: impl FnOnce(&mut Hub) -> R) -> R {
    HUB.with(|hub| {
        let mut hub = hub.borrow_mut();
        let hub = hub.get_or_insert_with(|| {
            let fs = Arc::new(RealFs);
            let trash = FreedesktopTrash::for_user(fs).map(Arc::new);
            Hub::new(trash, clipboard::for_session())
        });
        look(hub)
    })
}

/// A hub over an in-memory clipboard and a trash in `trash` (a folder of
/// the test's own), for this thread's tests.
#[cfg(test)]
pub fn install_for_tests(trash: PathBuf) {
    let clipboard = rustphin_platform::clipboard::LocalClipboard::default();
    install_with(trash, Arc::new(clipboard));
}

/// [`install_for_tests`], over `clipboard`.
#[cfg(test)]
pub fn install_with(trash: PathBuf, clipboard: Arc<dyn FileClipboard>) {
    use std::os::unix::fs::MetadataExt as _;
    let uid = std::fs::metadata(trash.parent().unwrap_or(&trash)).map_or(0, |m| m.uid());
    let fs = Arc::new(RealFs);
    let trash = Arc::new(FreedesktopTrash::new(fs, trash, uid));
    HUB.with(|hub| {
        *hub.borrow_mut() = Some(Hub::new(Some(trash), clipboard));
    });
}

impl Hub {
    fn new(trash: Option<Arc<FreedesktopTrash>>, clipboard: Arc<dyn FileClipboard>) -> Self {
        let engine_trash: Arc<dyn rustphin_core::ops::Trash> = match &trash {
            Some(trash) => trash.clone(),
            None => {
                eprintln!("rustphin: no data directory is known, so there is no trash");
                Arc::new(NoTrash)
            }
        };
        // Archives Rustphin does not read itself: libarchive, else 7-Zip (D-036).
        let foreign = Arc::new(ForeignArchives::installed());
        let (ops, engine_events) = Operations::new(Arc::new(RealFs), engine_trash, foreign);
        let wakers = Wakers::default();
        let (events_in, events) = flume::unbounded();
        forward(engine_events, events_in.clone(), Arc::clone(&wakers));
        let jobs = flume::unbounded::<Job>();
        let (send, woken) = (jobs.0.clone(), Arc::clone(&wakers));
        let watch = clipboard.watch(Box::new(move || {
            if send
                .send(Box::new(|hub: &mut Hub| hub.refresh_clip()))
                .is_ok()
            {
                wake(&woken);
            }
        }));
        let hub = Self {
            ops,
            admin_ops: None,
            admin_runs: 0,
            events_in,
            trash,
            board: OperationBoard::new(),
            clipboard,
            _clipboard_watch: watch,
            events,
            jobs,
            wakers,
            timers: Vec::new(),
            ticking: false,
            revision: 0,
        };
        hub.refresh_clip();
        hub
    }

    /// Runs `work` on a thread of its own, then `then` with its answer on
    /// the hub, from a window's next poll.
    fn spawn<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
        then: impl FnOnce(&mut Hub, T) + Send + 'static,
    ) {
        let (send, wakers) = (self.jobs.0.clone(), Arc::clone(&self.wakers));
        let spawned = std::thread::Builder::new()
            .name("rustphin-hub".into())
            .spawn(move || {
                let answer = work();
                let job: Job = Box::new(move |hub| then(hub, answer));
                if send.send(job).is_ok() {
                    wake(&wakers);
                }
            });
        if let Err(error) = spawned {
            eprintln!("rustphin: a worker could not start: {error}");
        }
    }

    /// Takes the notice away once `expiry` has passed.
    fn schedule(&mut self, expiry: Option<Expiry>) {
        if let Some(expiry) = expiry {
            self.timers
                .push((Instant::now() + expiry.after, Timer::Expire(expiry)));
        }
    }

    /// The runner for what a window asks: the administrator's for a window
    /// acting as one (`admin`), else the user's own.
    fn runner(&self, admin: bool) -> &Operations {
        match &self.admin_ops {
            Some(runner) if admin => runner,
            _ => &self.ops,
        }
    }

    /// The runner that started the operation `id`.
    fn runner_of(&self, id: OpId) -> &Operations {
        match &self.admin_ops {
            Some(admin) if is_admin(id) => admin,
            _ => &self.ops,
        }
    }

    /// Starts `launch`, with its words.
    fn launch(&mut self, launch: Launch) {
        let id = self.runner(launch.admin).start(launch.request);
        if let Some(words) = launch.words {
            self.board.describe(id, words);
        }
    }

    /// [`Self::launch`] for a paste that moves the cut files `clip`.
    fn launch_cut(&mut self, launch: Launch, clip: FileClip) {
        let id = self.runner(launch.admin).start(launch.request);
        self.board.moves_cut(id, clip);
    }

    /// [`Self::launch`], and views select what it made.
    fn launch_shown(&mut self, launch: Launch) {
        let id = self.runner(launch.admin).start(launch.request);
        self.board.reveal_made(id);
    }

    /// The desktop trash, when there is one.
    pub fn trash(&self) -> Option<Arc<FreedesktopTrash>> {
        self.trash.clone()
    }

    fn on_event(&mut self, event: OpEvent) {
        let FollowUp {
            redraw_after,
            expiry,
        } = self.board.on_event(event, Instant::now());
        tell_news(self);
        if let Some(clip) = self.board.take_refused_cut() {
            let clipboard = Arc::clone(&self.clipboard);
            self.spawn(
                move || clipboard.write(&clip).is_ok(),
                |hub, _| hub.refresh_clip(),
            );
        }
        if let Some(delay) = redraw_after {
            self.timers.push((Instant::now() + delay, Timer::Redraw));
        }
        self.schedule(expiry);
        if !self.ticking && self.board.running_count() > 0 {
            self.ticking = true;
            self.timers.push((Instant::now() + SAMPLE, Timer::Tick));
        }
    }

    /// Reads the clipboard again, in the background.
    fn refresh_clip(&self) {
        let clipboard = Arc::clone(&self.clipboard);
        // An unreadable clipboard holds nothing for us.
        self.spawn(
            move || {
                let clip = clipboard.read().ok().flatten();
                let image = clip.is_none() && clipboard.has_image();
                (clip, image)
            },
            |hub, (clip, image)| {
                hub.board.clip_read(clip, image);
            },
        );
    }
}

/// Wakes every window.
fn wake(wakers: &Wakers) {
    if let Ok(wakers) = wakers.lock() {
        for (_, wake) in wakers.iter() {
            wake();
        }
    }
}

/// Wakes every window that is open when it is called, from any thread.
pub fn waker_of_all() -> impl Fn() + Send + 'static {
    let wakers = with(|hub| Arc::clone(&hub.wakers));
    move || wake(&wakers)
}

/// Lets a window be woken when the operations or the clipboard change.
/// Dropping the returned guard removes the waker when the window closes.
pub fn register(waker: rune::Waker) -> WakerGuard {
    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let wakers = with(|hub| {
        if let Ok(mut wakers) = hub.wakers.lock() {
            wakers.push((id, waker));
        }
        Arc::clone(&hub.wakers)
    });
    WakerGuard { id, wakers }
}

/// Takes the engine's events, the workers' answers and the timers that are
/// due; gives whether the board may show something else, and when to look
/// again.
pub fn poll(now: Instant) -> (bool, Option<Instant>) {
    with(|hub| {
        let before = hub.revision;
        let events: Vec<OpEvent> = hub.events.try_iter().collect();
        let changed = !events.is_empty();
        if changed {
            hub.board.set_wall_clock(jiff::Timestamp::now());
        }
        for event in events {
            hub.on_event(event);
        }
        let jobs: Vec<Job> = hub.jobs.1.try_iter().collect();
        let changed = changed || !jobs.is_empty();
        for job in jobs {
            job(hub);
        }
        let (due, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut hub.timers)
            .into_iter()
            .partition(|(at, _)| *at <= now);
        hub.timers = waiting;
        let changed = changed || !due.is_empty();
        for (_, timer) in due {
            match timer {
                Timer::Expire(expiry) => hub.board.expire(expiry),
                Timer::Redraw => {}
                Timer::Tick => match hub.board.tick(now) {
                    Some(delay) => hub.timers.push((now + delay, Timer::Tick)),
                    None => hub.ticking = false,
                },
            }
        }
        if changed {
            hub.revision += 1;
        }
        let next = hub.timers.iter().map(|(at, _)| *at).min();
        (hub.revision != before, next)
    })
}

/// Marks the board changed, for what a window did to it directly.
fn changed(hub: &mut Hub) {
    hub.revision += 1;
}

/// Starts an operation its progress line and final notice describe with
/// `words`; a lasting notice stays until dismissed.
pub fn start_lasting(request: Request, words: rustphin_view::operation_board::Words) {
    with(|hub| {
        hub.launch(Launch {
            request,
            words: Some(words),
            admin: false,
        });
        changed(hub);
    });
}

/// Starts a file operation in the background, as administrator for a
/// window acting as one (`admin`).
pub fn start(request: Request, admin: bool) {
    with(|hub| {
        hub.runner(admin).start(request);
        changed(hub);
    });
}

/// Makes the runner that works through `fs`, KDE's helper (W-098), for the
/// windows acting as administrator.
pub fn set_admin(fs: Arc<dyn rustphin_core::Fs>) {
    with(|hub| {
        hub.admin_runs += 1;
        let first = admin_first_id(hub.admin_runs);
        // No 7-Zip: it would read the archive with the user's own rights.
        let foreign = Arc::new(ForeignArchives::as_administrator());
        let (ops, events) = Operations::with_first_id(fs, Arc::new(NoTrash), foreign, first);
        forward(events, hub.events_in.clone(), Arc::clone(&hub.wakers));
        hub.admin_ops = Some(ops);
        changed(hub);
    });
}

/// Copies or moves dropped `sources` into `into`; asks which when `action`
/// is `None`. Dropped in a window acting as administrator (`admin`), it runs
/// with those rights.
pub fn drop_files(sources: Vec<PathBuf>, into: PathBuf, copy: bool, admin: bool) {
    with(|hub| {
        let launch = hub.board.drop_files(sources, into, copy, admin);
        hub.launch(launch);
        changed(hub);
    });
}

/// Puts `paths` in the tray, which every window shows.
pub fn collect(paths: Vec<PathBuf>) {
    with(|hub| {
        hub.board.collect(paths);
        changed(hub);
        wake(&hub.wakers);
    });
}

/// Takes `path` out of the tray, or everything.
pub fn put_back(path: Option<&Path>) {
    with(|hub| {
        match path {
            Some(path) => hub.board.put_back(path),
            None => hub.board.clear_tray(),
        }
        changed(hub);
        wake(&hub.wakers);
    });
}

/// Copies, or moves, the tray's entries into `into`. They leave the tray
/// once they are there.
pub fn empty_tray(into: PathBuf, moving: bool, admin: bool) {
    with(|hub| {
        let taken = hub.board.waiting_in_tray();
        if taken.is_empty() {
            return;
        }
        match hub.board.empty_tray(into, moving, admin) {
            Some(launch) => {
                let id = hub.runner(launch.admin).start(launch.request);
                hub.board.takes_tray(id, taken);
            }
            None => {
                let expiry = hub.board.say(
                    "Nothing in the tray can go into this folder.".to_owned(),
                    false,
                );
                hub.schedule(expiry);
            }
        }
        changed(hub);
    });
}

/// Hands a runner's events to the hub, waking the windows.
fn forward(events: flume::Receiver<OpEvent>, into: flume::Sender<OpEvent>, wakers: Wakers) {
    let forwarded = std::thread::Builder::new()
        .name("rustphin-ops".into())
        .spawn(move || {
            while let Ok(event) = events.recv() {
                if into.send(event).is_err() {
                    break;
                }
                wake(&wakers);
            }
        });
    if let Err(error) = forwarded {
        eprintln!("rustphin: the operations' events cannot be followed: {error}");
    }
}

/// Fast check whether any entries are currently cut, so visible rows skip
/// constructing a `PathBuf` on every frame when the clipboard has no cut items.
pub fn has_cut() -> bool {
    HUB.with(|hub| {
        hub.try_borrow()
            .ok()
            .is_some_and(|hub| hub.as_ref().is_some_and(|hub| hub.board.has_cut()))
    })
}

/// Whether `path` was cut and is waiting to be pasted somewhere.
pub fn is_cut(path: &Path) -> bool {
    HUB.with(|hub| {
        hub.try_borrow()
            .ok()
            .is_some_and(|hub| hub.as_ref().is_some_and(|hub| hub.board.is_cut(path)))
    })
}

/// Reverts the latest operation of the user's own runner, or of the
/// administrator's for a window acting as one; or says that there is none.
pub fn undo(admin: bool) {
    with(|hub| {
        if hub.runner(admin).undo().is_none() {
            let expiry = hub.board.nothing_to_undo();
            hub.schedule(expiry);
        }
        changed(hub);
    });
}

/// Does what the latest undo took back once more, on the runner that
/// [`undo`] uses; or says that there is nothing.
pub fn redo(admin: bool) {
    with(|hub| {
        if hub.runner(admin).redo().is_none() {
            let expiry = hub.board.nothing_to_redo();
            hub.schedule(expiry);
        }
        changed(hub);
    });
}

/// Whether [`redo`] has something to do.
pub fn can_redo(admin: bool) -> bool {
    with(|hub| hub.runner(admin).can_redo())
}

/// Does what the finished operation `number` left out once more.
pub fn try_again(number: u64) {
    with(|hub| {
        if let Some(launch) = hub.board.try_again(number) {
            hub.launch(launch);
        }
        changed(hub);
    });
}

/// Forgets the finished operations.
pub fn clear_reports() {
    with(|hub| {
        hub.board.clear_reports();
        changed(hub);
    });
}

/// Asks the operation shown in progress, or the one `id`, to stop.
pub fn cancel(id: Option<OpId>) {
    with(|hub| {
        if let Some(id) = hub.board.to_cancel(id) {
            hub.runner_of(id).cancel(id);
        }
    });
}

/// Pauses the operation `id` or lets it go on; without one, all copies and
/// moves.
pub fn toggle_pause(id: Option<OpId>) {
    with(|hub| {
        let ids = id.map_or_else(|| hub.board.to_toggle(), |id| vec![id]);
        for id in ids {
            if let Some(paused) = hub.board.toggle_pause(id, Instant::now()) {
                hub.runner_of(id).pause(id, paused);
            }
        }
        changed(hub);
    });
}

thread_local! {
    /// The file window that has the keyboard now.
    static FOCUSED: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
    static FOCUS_GAINS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The file window `key` got the keyboard or lost it.
pub fn window_focus(key: u64, focused: bool) {
    FOCUSED.with(|now| {
        if focused {
            now.set(Some(key));
            FOCUS_GAINS.with(|gains| gains.set(gains.get().wrapping_add(1)));
            crate::phones::refresh();
        } else if now.get() == Some(key) {
            now.set(None);
        }
    });
}

/// Counts the times that a file window got the keyboard: other programs can
/// have changed something meanwhile.
pub fn focus_gains() -> u64 {
    FOCUS_GAINS.with(std::cell::Cell::get)
}

/// Tells the user about a long operation that ended, unless they look at a
/// window of Rustphin, which says so itself.
fn tell_news(hub: &mut Hub) {
    let Some(news) = hub.board.take_news() else {
        return;
    };
    if FOCUSED.with(std::cell::Cell::get).is_some() {
        return;
    }
    #[cfg(test)]
    TOLD.with(|told| told.borrow_mut().push(news));
    #[cfg(not(test))]
    hub.spawn(
        move || rustphin_platform::notify::show(&news, ""),
        |_, shown| {
            if let Err(error) = shown {
                tracing::info!(%error, "no notification");
            }
        },
    );
}

#[cfg(test)]
thread_local! {
    /// The notifications that tests would have shown.
    pub static TOLD: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Moves `paths` to the trash, asking first when Settings says so; as
/// administrator (`admin`), deletes for good after asking.
pub fn trash(paths: Vec<PathBuf>, listed: Vec<Listed>, admin: bool) {
    if paths.is_empty() {
        return;
    }
    let ask = crate::prefs::with(|store| store.settings().confirmations().trash);
    with(|hub| {
        if let Some(launch) = hub.board.trash(paths, listed, ask, admin) {
            hub.launch(launch);
        }
        changed(hub);
    });
}

/// Asks for confirmation, then deletes `paths` for good, as administrator
/// for a window acting as one (`admin`).
pub fn delete(paths: Vec<PathBuf>, listed: Vec<Listed>, admin: bool) {
    if !paths.is_empty() {
        with(|hub| {
            hub.board.delete(paths, listed, admin);
            changed(hub);
        });
    }
}

/// Answers the question shown.
pub fn answer(answer: Answer, apply_to_all: bool, password: Option<String>) {
    with(|hub| {
        match hub.board.answer(answer, apply_to_all, password) {
            Some(Reply::Resolve(id, resolution)) => hub.runner_of(id).resolve(id, resolution),
            Some(Reply::Recover(id, recovery)) => hub.runner_of(id).recover(id, recovery),
            Some(Reply::Password(id, password)) => hub.runner_of(id).give_password(id, password),
            Some(Reply::Start(launch)) => hub.launch(launch),
            None => {}
        }
        changed(hub);
    });
}

/// Brings the trashed entries whose contents are `contents` back from the
/// trash directory `dir`.
pub fn restore(dir: PathBuf, contents: Vec<PathBuf>) {
    with(|hub| {
        let Some(trash) = hub.trash() else {
            return;
        };
        hub.spawn(
            move || trash.items_for(&dir, &contents),
            |hub, found| match found {
                Ok((items, without_record)) => {
                    if without_record > 0 {
                        let expiry = hub.board.say(
                            format!(
                                "{} {} no record of where it came from and cannot be restored. Move it out by hand.",
                                count(without_record),
                                plural(without_record, "entry has", "entries have")
                            ),
                            true,
                        );
                        hub.schedule(expiry);
                    }
                    if !items.is_empty() {
                        hub.ops.start(Request::Restore { items });
                    }
                }
                Err(error) => {
                    let expiry = hub
                        .board
                        .say(format!("The trash could not be read: {error}."), true);
                    hub.schedule(expiry);
                }
            },
        );
    });
}

/// Asks for confirmation, then removes everything in the trash directory
/// `dir`.
pub fn empty_trash(dir: PathBuf) {
    let ask = crate::prefs::with(|store| store.settings().confirmations().empty_trash);
    with(|hub| {
        let Some(trash) = hub.trash() else {
            return;
        };
        hub.spawn(
            move || {
                trash
                    .list_dir(&dir)
                    .and_then(|entries| Ok((entries.len(), trash.everything_in(&dir)?)))
            },
            move |hub, found| match found {
                Ok((entries, paths)) => match hub.board.empty_trash(entries, paths, ask) {
                    TrashEmptying::Said(expiry) => hub.schedule(expiry),
                    TrashEmptying::Asked => {}
                    TrashEmptying::Start(launch) => hub.launch(launch),
                },
                Err(error) => {
                    let expiry = hub
                        .board
                        .say(format!("The trash could not be read: {error}."), true);
                    hub.schedule(expiry);
                }
            },
        );
    });
}

/// Puts `paths` on the clipboard, to be copied or, with `cut`, moved by the
/// next paste, here or in another application.
pub fn pick_up(paths: Vec<PathBuf>, cut: bool) {
    if paths.is_empty() {
        return;
    }
    with(|hub| {
        let clip = FileClip { paths, cut };
        let clipboard = Arc::clone(&hub.clipboard);
        let written = clip.clone();
        hub.spawn(
            move || clipboard.write(&written),
            move |hub, written| {
                let expiry = match written {
                    Ok(()) => {
                        let shared = hub.clipboard.is_shared();
                        hub.board.picked_up(clip, shared)
                    }
                    Err(error) => hub.board.say(
                        format!("The clipboard could not be written: {error}."),
                        true,
                    ),
                };
                hub.schedule(expiry);
            },
        );
    });
}

/// Makes a link in `into` to each file on the clipboard.
pub fn paste_links(into: PathBuf) {
    with(|hub| {
        let clipboard = Arc::clone(&hub.clipboard);
        hub.spawn(
            move || clipboard.read(),
            move |hub, read| match read {
                Ok(Some(clip)) => hub.launch(OperationBoard::paste_links(clip, into)),
                Ok(None) => nothing_to_paste(hub),
                Err(error) => unreadable(hub, &error),
            },
        );
    });
}

fn nothing_to_paste(hub: &mut Hub) {
    let expiry = hub.board.say(
        "The clipboard holds no files and no picture.".to_owned(),
        false,
    );
    hub.schedule(expiry);
}

fn unreadable(hub: &mut Hub, error: &clipboard::ClipboardError) {
    let expiry = hub
        .board
        .say(format!("The clipboard could not be read: {error}."), true);
    hub.schedule(expiry);
}

/// Writes the picture on the clipboard into `into`, under a free name.
fn paste_image(hub: &Hub, into: PathBuf, admin: bool) {
    let clipboard = Arc::clone(&hub.clipboard);
    hub.spawn(
        move || {
            clipboard.image().map(|image| {
                image.map(|image| {
                    let name = format!("Pasted image.{}", image.extension);
                    let name = rustphin_platform::templates::free_file_name(&name, |name| {
                        into.join(name).symlink_metadata().is_ok()
                    });
                    (into.join(name), image.bytes)
                })
            })
        },
        move |hub, read| match read {
            Ok(Some((path, bytes))) => {
                if let Some(launch) = OperationBoard::paste_image(&path, bytes, admin) {
                    hub.launch_shown(launch);
                }
            }
            Ok(None) => nothing_to_paste(hub),
            Err(error) => unreadable(hub, &error),
        },
    );
}

/// Copies or moves the files on the clipboard into `into`, or writes the
/// picture on it there.
pub fn paste(into: PathBuf, admin: bool) {
    with(|hub| {
        let clipboard = Arc::clone(&hub.clipboard);
        hub.spawn(
            move || {
                let read = clipboard.read();
                if let Ok(Some(clip)) = &read
                    && clip.cut
                {
                    // A move happens once: the clipboard is emptied, as
                    // other file managers do.
                    let _ = clipboard.clear();
                }
                read
            },
            move |hub, read| match read {
                Ok(Some(clip)) => {
                    let launch = hub.board.paste(clip.clone(), into, admin);
                    if clip.cut {
                        hub.launch_cut(launch, clip);
                    } else {
                        hub.launch(launch);
                    }
                }
                Ok(None) => paste_image(hub, into, admin),
                Err(error) => unreadable(hub, &error),
            },
        );
    });
}

/// Shows `text` as the latest message.
pub fn say(text: String, is_error: bool) {
    with(|hub| {
        let expiry = hub.board.say(text, is_error);
        hub.schedule(expiry);
        changed(hub);
    });
}

/// Says why a saved file is kept as it is, after what was said of others.
pub fn say_kept(text: String) {
    with(|hub| {
        hub.board.say_kept(text);
        changed(hub);
    });
}

/// Dismisses the message being shown.
pub fn dismiss_notice() {
    with(|hub| {
        hub.board.dismiss();
        changed(hub);
    });
}

/// Shows `text`, which reports no error, until [`withdraw`] is called with
/// the returned ticket or a later message replaces it.
pub fn say_until_withdrawn(text: String) -> u64 {
    with(|hub| {
        changed(hub);
        hub.board.say_until_withdrawn(text)
    })
}

/// Removes the message shown under `ticket`, unless a later one replaced it.
pub fn withdraw(ticket: u64) {
    with(|hub| {
        hub.board.withdraw(ticket);
        changed(hub);
    });
}

/// How long until `at`, from now; none once it has passed.
pub fn until(at: Instant) -> Duration {
    at.saturating_duration_since(Instant::now())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use rustphin_core::ops::Finished;

    use super::*;

    /// W-287: the desktop tells of an operation that went wrong while the
    /// user looks elsewhere; a window of Rustphin says it by itself.
    #[test]
    fn the_desktop_is_told_only_while_no_window_of_rustphin_has_the_keyboard() {
        let dir = tempfile::tempdir().unwrap();
        install_for_tests(dir.path().join("trash"));
        let refused = || {
            with(|hub| {
                let id = OpId::from_u64(7);
                let request = Request::Copy {
                    sources: vec!["/a/x".into()],
                    into: "/b".into(),
                };
                hub.on_event(OpEvent::Started {
                    id,
                    request,
                    undo: false,
                });
                hub.on_event(OpEvent::Finished {
                    id,
                    result: Finished::Refused("the disk is full".to_owned()),
                });
            });
            TOLD.with(|told| std::mem::take(&mut *told.borrow_mut()).len())
        };
        window_focus(1, true);
        window_focus(2, true);
        // The window left behind tells of its loss last.
        window_focus(1, false);
        assert_eq!(refused(), 0);
        window_focus(2, false);
        assert_eq!(refused(), 1);
    }
}
