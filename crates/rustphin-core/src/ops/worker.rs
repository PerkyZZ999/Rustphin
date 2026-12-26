//! Operations on worker threads: requests go in, progress, questions and
//! results come back as events on a channel.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use super::{
    Conflict, ConflictChoice, Controller, Failure, Gate, History, Outcome, Progress, Recovery,
    Request, Resolution, Trash, run,
};
use crate::{Fs, archive::ForeignReader};

/// Identifies one running or finished operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OpId(u64);

impl OpId {
    /// The id as a number, unique within its [`Operations`].
    pub fn as_u64(self) -> u64 {
        self.0
    }

    /// The id numbered `number`, as [`Self::as_u64`] gave it: for a view
    /// that keeps an operation's number apart from the operation.
    pub fn from_u64(number: u64) -> Self {
        Self(number)
    }
}

/// Something an operation has to tell or ask.
#[derive(Debug)]
pub enum OpEvent {
    /// An operation began. `undo` is true when it reverts `request`.
    Started {
        /// The operation.
        id: OpId,
        /// What is being done, or undone.
        request: Request,
        /// Whether this reverts `request` instead of performing it.
        undo: bool,
    },
    /// How far it is. Sent at most every [`PROGRESS_INTERVAL`].
    Progress {
        /// The operation.
        id: OpId,
        /// Its state.
        progress: Progress,
    },
    /// A name is taken. The operation waits for [`Operations::resolve`].
    Conflict {
        /// The operation.
        id: OpId,
        /// What collides with what.
        conflict: Conflict,
    },
    /// An entry failed. The operation waits for [`Operations::recover`].
    Failed {
        /// The operation.
        id: OpId,
        /// The entry.
        path: PathBuf,
        /// Why, in words for the user.
        message: String,
    },
    /// An archive is encrypted. The operation waits for
    /// [`Operations::give_password`].
    Password {
        /// The operation.
        id: OpId,
        /// The archive.
        archive: PathBuf,
        /// The password given before was not right.
        wrong: bool,
    },
    /// The operation is over.
    Finished {
        /// The operation.
        id: OpId,
        /// How it ended.
        result: Finished,
    },
}

/// How an operation ended.
#[derive(Debug)]
pub enum Finished {
    /// It ran; the outcome says whether to the end and what was left out.
    Done(Outcome),
    /// It was refused before anything changed. The message is for the user.
    Refused(String),
    /// The previous operation was reverted, but for these entries, which
    /// could not be ([`super::kept`]).
    Undone {
        /// What stays as the operation left it.
        kept: Vec<std::path::PathBuf>,
    },
    /// The undo was refused or stopped; the message says why.
    UndoFailed(String),
}

/// Shortest time between two [`OpEvent::Progress`] events of one operation.
pub const PROGRESS_INTERVAL: Duration = Duration::from_millis(50);

enum Answer {
    Resolution(Resolution),
    Recovery(Recovery),
    /// A password, or none to stop. Never logged.
    Password(Option<String>),
}

struct Running {
    gate: Gate,
    answers: flume::Sender<Answer>,
}

struct Shared {
    fs: Arc<dyn Fs>,
    trash: Arc<dyn Trash>,
    foreign: Arc<dyn ForeignReader>,
    events: flume::Sender<OpEvent>,
    history: Mutex<History>,
    /// What undo took back, latest last, until something else changes.
    undone: Mutex<Vec<Request>>,
    running: Mutex<HashMap<OpId, Running>>,
}

/// What a new operation does.
enum Work {
    /// Something the user asked for.
    New(Request),
    /// What the latest undo took back, once more.
    Again(Request),
    /// Revert the latest operation.
    Undo,
}

/// Whether `request` still means the same once it was undone. An undone
/// restore has a new record in the trash, and a recovery has none left.
fn repeatable(request: &Request) -> bool {
    !matches!(
        request,
        Request::Restore { .. } | Request::RecoverRenameBatch { .. }
    )
}

/// What an operation that panicked ends with: said to the user after "Not
/// done:".
pub const INTERNAL_ERROR: &str = "Rustphin hit an internal error and stopped this operation; what it had already changed stays as it is. Please report it";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic on another operation's thread must not disable this one.
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Runs file operations in the background, each on its own thread, and keeps
/// the session's undo history.
pub struct Operations {
    shared: Arc<Shared>,
    next_id: AtomicU64,
}

impl Operations {
    /// Creates the runner and the channel its events arrive on. Its
    /// operations change files through `fs`, trash through `trash` and read
    /// the archive formats Rustphin does not read itself through `foreign`.
    pub fn new(
        fs: Arc<dyn Fs>,
        trash: Arc<dyn Trash>,
        foreign: Arc<dyn ForeignReader>,
    ) -> (Self, flume::Receiver<OpEvent>) {
        Self::with_first_id(fs, trash, foreign, 0)
    }

    /// As [`Self::new`], numbering operations from `first`, so the ids of two
    /// runners that report to one consumer never meet.
    pub fn with_first_id(
        fs: Arc<dyn Fs>,
        trash: Arc<dyn Trash>,
        foreign: Arc<dyn ForeignReader>,
        first: u64,
    ) -> (Self, flume::Receiver<OpEvent>) {
        let (events, receiver) = flume::unbounded();
        let shared = Arc::new(Shared {
            fs,
            trash,
            foreign,
            events,
            history: Mutex::default(),
            undone: Mutex::default(),
            running: Mutex::default(),
        });
        (
            Self {
                shared,
                next_id: AtomicU64::new(first),
            },
            receiver,
        )
    }

    /// Starts `request`. Its events carry the returned id.
    pub fn start(&self, request: Request) -> OpId {
        self.spawn(Work::New(request))
    }

    /// Starts reverting the most recent operation that can be undone.
    /// Returns `None` when there is none.
    pub fn undo(&self) -> Option<OpId> {
        if lock(&self.shared.history).is_empty() {
            return None;
        }
        Some(self.spawn(Work::Undo))
    }

    /// Whether [`Self::redo`] has something to do.
    pub fn can_redo(&self) -> bool {
        !lock(&self.shared.undone).is_empty()
    }

    /// Does what the latest undo took back once more. Returns `None` when
    /// there is nothing: no undo yet, or another operation changed something
    /// since. It runs as a new operation, with every check and question of
    /// one, so nothing is replaced without asking.
    pub fn redo(&self) -> Option<OpId> {
        let request = lock(&self.shared.undone).pop()?;
        Some(self.spawn(Work::Again(request)))
    }

    /// The request the next [`Self::undo`] would revert.
    pub fn undoable(&self) -> Option<Request> {
        lock(&self.shared.history)
            .last()
            .map(|record| record.request.clone())
    }

    /// Asks operation `id` to stop at the next safe point. What it has done
    /// stays done and can be undone.
    pub fn cancel(&self, id: OpId) {
        if let Some(running) = lock(&self.shared.running).get(&id) {
            running.gate.stop();
            // Wake it if it is waiting for an answer.
            let _ = running.answers.send(Answer::Recovery(Recovery::Cancel));
        }
    }

    /// Pauses operation `id` at its next safe point (`paused`), or lets it go
    /// on. Only a request that [`super::can_pause`] stands still.
    pub fn pause(&self, id: OpId, paused: bool) {
        if let Some(running) = lock(&self.shared.running).get(&id) {
            running.gate.pause(paused);
        }
    }

    /// Answers the [`OpEvent::Conflict`] operation `id` is waiting on.
    pub fn resolve(&self, id: OpId, resolution: Resolution) {
        self.answer(id, Answer::Resolution(resolution));
    }

    /// Answers the [`OpEvent::Failed`] operation `id` is waiting on.
    pub fn recover(&self, id: OpId, recovery: Recovery) {
        self.answer(id, Answer::Recovery(recovery));
    }

    /// Answers the [`OpEvent::Password`] operation `id` is waiting on;
    /// `None` stops it.
    pub fn give_password(&self, id: OpId, password: Option<String>) {
        self.answer(id, Answer::Password(password));
    }

    fn answer(&self, id: OpId, answer: Answer) {
        if let Some(running) = lock(&self.shared.running).get(&id) {
            let _ = running.answers.send(answer);
        }
    }

    /// Does `work` on a new thread.
    fn spawn(&self, work: Work) -> OpId {
        let id = OpId(self.next_id.fetch_add(1, Ordering::Relaxed));
        let gate = Gate::default();
        let (answers, answer_receiver) = flume::unbounded();
        lock(&self.shared.running).insert(
            id,
            Running {
                gate: gate.clone(),
                answers,
            },
        );
        let shared = self.shared.clone();
        let run = move || {
            let mut controller = ChannelController {
                id,
                events: shared.events.clone(),
                answers: answer_receiver,
                gate,
                last_progress: None,
            };
            // A panic in the operation must still end it for the interface,
            // which otherwise shows it running for ever.
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match work {
                Work::New(request) => perform(&shared, id, request, false, &mut controller),
                Work::Again(request) => perform(&shared, id, request, true, &mut controller),
                Work::Undo => revert(&shared, id, &mut controller),
            }))
            .unwrap_or_else(|_| Finished::Refused(INTERNAL_ERROR.to_owned()));
            lock(&shared.running).remove(&id);
            let _ = shared.events.send(OpEvent::Finished { id, result });
        };
        if let Err(error) = thread::Builder::new()
            .name("rustphin-operation".to_owned())
            .spawn(run)
        {
            lock(&self.shared.running).remove(&id);
            let _ = self.shared.events.send(OpEvent::Finished {
                id,
                result: Finished::Refused(format!("no thread could be started: {error}")),
            });
        }
        id
    }
}

impl Drop for Operations {
    /// Stops every operation at its next safe point. Their threads hold the
    /// shared state, so without this one waiting for an answer would wait
    /// forever.
    fn drop(&mut self) {
        for running in lock(&self.shared.running).values() {
            running.gate.stop();
            let _ = running.answers.send(Answer::Recovery(Recovery::Cancel));
        }
    }
}

fn perform(
    shared: &Shared,
    id: OpId,
    request: Request,
    again: bool,
    controller: &mut ChannelController,
) -> Finished {
    let _ = shared.events.send(OpEvent::Started {
        id,
        request: request.clone(),
        undo: false,
    });
    match run(
        &*shared.fs,
        &*shared.trash,
        &*shared.foreign,
        &request,
        controller,
    ) {
        Ok(outcome) => {
            if outcome.changes.is_empty() {
                if again {
                    lock(&shared.undone).push(request);
                }
            } else {
                if !again {
                    lock(&shared.undone).clear();
                }
                lock(&shared.history).push(request, outcome.changes.clone());
            }
            Finished::Done(outcome)
        }
        Err(error) => {
            // Nothing changed: it can be tried again.
            if again {
                lock(&shared.undone).push(request);
            }
            Finished::Refused(error.to_string())
        }
    }
}

fn revert(shared: &Shared, id: OpId, controller: &mut ChannelController) -> Finished {
    // The history is locked for the whole undo: two undos must not interleave.
    let mut history = lock(&shared.history);
    let Some(request) = history.last().map(|record| record.request.clone()) else {
        return Finished::UndoFailed("there is nothing to undo".to_owned());
    };
    let _ = shared.events.send(OpEvent::Started {
        id,
        request,
        undo: true,
    });
    match history.undo_last(&*shared.fs, &*shared.trash, controller) {
        Some(Ok(record)) => {
            let kept = super::kept(&record.changes);
            if repeatable(&record.request) {
                lock(&shared.undone).push(record.request);
            }
            Finished::Undone { kept }
        }
        Some(Err(error)) => Finished::UndoFailed(error.to_string()),
        None => Finished::UndoFailed("there is nothing to undo".to_owned()),
    }
}

/// Forwards an operation's reports and questions over the channel and blocks
/// its thread until a question is answered.
struct ChannelController {
    id: OpId,
    events: flume::Sender<OpEvent>,
    answers: flume::Receiver<Answer>,
    gate: Gate,
    last_progress: Option<Instant>,
}

impl ChannelController {
    /// Waits out a pause before an answer is acted on; false when the
    /// operation was stopped meanwhile.
    fn goes_on(&self) -> bool {
        !self.cancelled()
    }
}

impl Controller for ChannelController {
    fn progress(&mut self, progress: &Progress) {
        let now = Instant::now();
        let due = self
            .last_progress
            .is_none_or(|last| now.duration_since(last) >= PROGRESS_INTERVAL);
        let finished = progress.items_total > 0 && progress.items_done == progress.items_total;
        if due || finished {
            self.last_progress = Some(now);
            let _ = self.events.send(OpEvent::Progress {
                id: self.id,
                progress: progress.clone(),
            });
        }
    }

    fn cancelled(&self) -> bool {
        self.gate.pass();
        self.gate.is_stopped()
    }

    fn gate(&self) -> Gate {
        self.gate.clone()
    }

    fn conflict(&mut self, conflict: &Conflict) -> Resolution {
        let cancel = Resolution {
            choice: ConflictChoice::Cancel,
            apply_to_all: false,
        };
        let asked = self.events.send(OpEvent::Conflict {
            id: self.id,
            conflict: conflict.clone(),
        });
        if asked.is_err() {
            // Nobody is listening any more.
            return cancel;
        }
        loop {
            match self.answers.recv() {
                Ok(Answer::Resolution(resolution)) if self.goes_on() => return resolution,
                Ok(Answer::Resolution(_) | Answer::Recovery(Recovery::Cancel)) | Err(_) => {
                    return cancel;
                }
                // An answer to a different kind of question: keep waiting.
                Ok(Answer::Recovery(_) | Answer::Password(_)) => {}
            }
        }
    }

    fn failure(&mut self, failure: &Failure) -> Recovery {
        let asked = self.events.send(OpEvent::Failed {
            id: self.id,
            path: failure.path.clone(),
            message: failure.error.to_string(),
        });
        if asked.is_err() {
            return Recovery::Cancel;
        }
        loop {
            match self.answers.recv() {
                Ok(Answer::Recovery(recovery)) if self.goes_on() => return recovery,
                Ok(Answer::Recovery(_)) | Err(_) => return Recovery::Cancel,
                Ok(Answer::Resolution(_) | Answer::Password(_)) => {}
            }
        }
    }

    fn password(&mut self, archive: &Path, wrong: bool) -> Option<String> {
        let asked = self.events.send(OpEvent::Password {
            id: self.id,
            archive: archive.to_owned(),
            wrong,
        });
        if asked.is_err() {
            return None;
        }
        loop {
            match self.answers.recv() {
                Ok(Answer::Password(password)) => return password,
                Ok(Answer::Recovery(Recovery::Cancel)) | Err(_) => return None,
                Ok(Answer::Recovery(_) | Answer::Resolution(_)) => {}
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::fs;

    use super::{
        super::{
            NoTrash,
            faults::{Fault, FaultFs},
            tests::{copy, dirs, file, move_, names, read, tree},
        },
        *,
    };
    use crate::{RealFs, archive::NoForeignReader};

    const TIMEOUT: Duration = Duration::from_secs(20);

    fn operations(fs: impl Fs) -> (Operations, flume::Receiver<OpEvent>) {
        Operations::new(Arc::new(fs), Arc::new(NoTrash), Arc::new(NoForeignReader))
    }

    /// Waits for the next event that is not a progress report.
    fn next(events: &flume::Receiver<OpEvent>) -> OpEvent {
        loop {
            match events.recv_timeout(TIMEOUT).expect("an event in time") {
                OpEvent::Progress { .. } => {}
                event => return event,
            }
        }
    }

    fn finished(events: &flume::Receiver<OpEvent>, id: OpId) -> Finished {
        match next(events) {
            OpEvent::Finished { id: done, result } if done == id => result,
            other => panic!("expected the end of {id:?}, got {other:?}"),
        }
    }

    /// A trash whose code is broken.
    struct PanickingTrash;

    impl crate::ops::Trash for PanickingTrash {
        fn trash(&self, _: &Path) -> std::io::Result<crate::ops::TrashedItem> {
            panic!("a bug in the trash")
        }

        fn restore(&self, _: &crate::ops::TrashedItem) -> std::io::Result<()> {
            panic!("a bug in the trash")
        }
    }

    /// Starts `id`'s operation to its end, past its start.
    fn ended(events: &flume::Receiver<OpEvent>, id: OpId) -> Finished {
        assert!(matches!(next(events), OpEvent::Started { .. }));
        finished(events, id)
    }

    fn rename(path: PathBuf, new_name: &str) -> Request {
        Request::Rename {
            path,
            new_name: new_name.into(),
        }
    }

    #[test]
    fn redo_does_what_undo_took_back_in_order() {
        let d = dirs();
        file(d.src.join("a"), "a");
        let (ops, events) = operations(RealFs);
        assert!(ops.redo().is_none(), "nothing was undone yet");
        ended(&events, ops.start(rename(d.src.join("a"), "b")));
        ended(&events, ops.start(rename(d.src.join("b"), "c")));
        ended(&events, ops.undo().unwrap());
        ended(&events, ops.undo().unwrap());
        assert_eq!(names(&d.src), ["a"]);

        ended(&events, ops.redo().unwrap());
        assert_eq!(names(&d.src), ["b"]);
        ended(&events, ops.redo().unwrap());
        assert_eq!(names(&d.src), ["c"]);
        assert!(ops.redo().is_none());
        ended(&events, ops.undo().unwrap());
        assert_eq!(names(&d.src), ["b"], "a redone operation can be undone");
    }

    #[test]
    fn another_change_after_an_undo_ends_the_redo() {
        let d = dirs();
        file(d.src.join("a"), "a");
        let (ops, events) = operations(RealFs);
        ended(&events, ops.start(rename(d.src.join("a"), "b")));
        ended(&events, ops.undo().unwrap());
        ended(&events, ops.start(rename(d.src.join("a"), "z")));
        assert!(ops.redo().is_none());
        assert_eq!(names(&d.src), ["z"]);
    }

    #[test]
    fn a_refused_redo_replaces_nothing_and_can_be_tried_again() {
        let d = dirs();
        file(d.src.join("a"), "mine");
        let (ops, events) = operations(RealFs);
        ended(&events, ops.start(rename(d.src.join("a"), "b")));
        ended(&events, ops.undo().unwrap());
        file(d.src.join("b"), "someone else's");

        let refused = ended(&events, ops.redo().unwrap());
        assert!(matches!(refused, Finished::Refused(_)), "{refused:?}");
        assert_eq!(read(d.src.join("b")), "someone else's");
        assert_eq!(read(d.src.join("a")), "mine");

        fs::remove_file(d.src.join("b")).unwrap();
        ended(&events, ops.redo().unwrap());
        assert_eq!(names(&d.src), ["b"]);
    }

    #[test]
    fn an_operation_that_panics_still_ends_and_says_so() {
        let d = dirs();
        file(d.src.join("a.txt"), "a");
        let (ops, events) = Operations::new(
            Arc::new(RealFs),
            Arc::new(PanickingTrash),
            Arc::new(crate::archive::NoForeignReader),
        );

        let id = ops.start(Request::Trash {
            paths: vec![d.src.join("a.txt")],
        });

        assert!(matches!(next(&events), OpEvent::Started { .. }));
        assert!(matches!(
            finished(&events, id),
            Finished::Refused(message) if message == INTERNAL_ERROR
        ));
        assert_eq!(read(d.src.join("a.txt")), "a");
        // The runner goes on working.
        let id = ops.start(copy(&[d.src.join("a.txt")], &d.dst));
        assert!(matches!(next(&events), OpEvent::Started { .. }));
        assert!(matches!(finished(&events, id), Finished::Done(_)));
    }

    #[test]
    fn an_operation_reports_its_start_progress_and_end() {
        let d = dirs();
        file(d.src.join("a.txt"), "a");
        let (ops, events) = operations(RealFs);

        let id = ops.start(copy(&[d.src.join("a.txt")], &d.dst));

        assert!(matches!(
            events.recv_timeout(TIMEOUT).unwrap(),
            OpEvent::Started { id: started, undo: false, request: Request::Copy { .. } } if started == id
        ));
        let mut last = None;
        let result = loop {
            match events.recv_timeout(TIMEOUT).unwrap() {
                OpEvent::Progress { progress, .. } => last = Some(progress),
                OpEvent::Finished { result, .. } => break result,
                other => panic!("unexpected {other:?}"),
            }
        };
        let last = last.expect("at least the final progress report");
        assert_eq!((last.items_done, last.items_total), (1, 1));
        assert!(matches!(result, Finished::Done(outcome) if outcome.completed));
        assert_eq!(read(d.dst.join("a.txt")), "a");
    }

    #[test]
    fn a_runner_numbers_its_operations_from_where_it_is_told() {
        let d = dirs();
        file(d.src.join("a.txt"), "a");
        let (ops, events) = Operations::with_first_id(
            Arc::new(RealFs),
            Arc::new(NoTrash),
            Arc::new(NoForeignReader),
            1 << 62,
        );

        let id = ops.start(copy(&[d.src.join("a.txt")], &d.dst));

        assert_eq!(id.as_u64(), 1 << 62);
        assert!(matches!(next(&events), OpEvent::Started { id: started, .. } if started == id));
        assert!(matches!(finished(&events, id), Finished::Done(_)));
        assert_eq!(
            ops.start(copy(&[d.src.join("a.txt")], &d.src)).as_u64(),
            (1 << 62) + 1
        );
    }

    #[test]
    fn a_conflict_waits_for_the_answer() {
        let d = dirs();
        file(d.src.join("a.txt"), "new");
        file(d.dst.join("a.txt"), "old");
        let (ops, events) = operations(RealFs);

        let id = ops.start(copy(&[d.src.join("a.txt")], &d.dst));
        assert!(matches!(next(&events), OpEvent::Started { .. }));
        let OpEvent::Conflict { conflict, .. } = next(&events) else {
            panic!("expected a conflict");
        };
        assert_eq!(conflict.target, d.dst.join("a.txt"));
        // The question can name what keeping both would create.
        assert_eq!(conflict.keep_both, d.dst.join("a (1).txt"));
        // Still waiting: nothing has been written.
        assert_eq!(names(&d.dst), ["a.txt"]);
        ops.resolve(
            id,
            Resolution {
                choice: ConflictChoice::KeepBoth,
                apply_to_all: false,
            },
        );

        assert!(matches!(finished(&events, id), Finished::Done(outcome) if outcome.completed));
        assert_eq!(read(d.dst.join("a.txt")), "old");
        assert_eq!(read(d.dst.join("a (1).txt")), "new");
    }

    #[test]
    fn cancelling_while_a_question_is_open_ends_the_operation() {
        let d = dirs();
        file(d.src.join("a.txt"), "new");
        file(d.dst.join("a.txt"), "old");
        let (ops, events) = operations(RealFs);

        let id = ops.start(copy(&[d.src.join("a.txt")], &d.dst));
        assert!(matches!(next(&events), OpEvent::Started { .. }));
        assert!(matches!(next(&events), OpEvent::Conflict { .. }));
        ops.cancel(id);

        assert!(matches!(finished(&events, id), Finished::Done(outcome) if !outcome.completed));
        assert_eq!(read(d.dst.join("a.txt")), "old");
        assert_eq!(names(&d.dst), ["a.txt"]);
    }

    /// A copy that asked about `a.txt`, was paused and got its answer: it
    /// waits before `b.txt`.
    fn paused_copy(d: &super::super::tests::Dirs) -> (Operations, flume::Receiver<OpEvent>, OpId) {
        file(d.src.join("a.txt"), "new");
        file(d.src.join("b.txt"), "b");
        file(d.dst.join("a.txt"), "old");
        let (ops, events) = operations(RealFs);
        let id = ops.start(copy(&[d.src.join("a.txt"), d.src.join("b.txt")], &d.dst));
        assert!(matches!(next(&events), OpEvent::Started { .. }));
        assert!(matches!(next(&events), OpEvent::Conflict { .. }));
        ops.pause(id, true);
        ops.resolve(
            id,
            Resolution {
                choice: ConflictChoice::Skip,
                apply_to_all: false,
            },
        );
        let quiet = Duration::from_millis(100);
        while let Ok(event) = events.recv_timeout(quiet) {
            assert!(matches!(event, OpEvent::Progress { .. }), "{event:?}");
        }
        assert_eq!(names(&d.dst), ["a.txt"], "it waits");
        (ops, events, id)
    }

    #[test]
    fn a_paused_operation_waits_and_goes_on_where_it_was() {
        let d = dirs();
        let (ops, events, id) = paused_copy(&d);
        ops.pause(id, false);
        assert!(matches!(finished(&events, id), Finished::Done(outcome) if outcome.completed));
        assert_eq!(names(&d.dst), ["a.txt", "b.txt"]);
    }

    #[test]
    fn a_paused_operation_can_be_stopped_and_ends_with_its_runner() {
        let d = dirs();
        let (ops, events, id) = paused_copy(&d);
        ops.cancel(id);
        assert!(matches!(finished(&events, id), Finished::Done(outcome) if !outcome.completed));
        assert_eq!(names(&d.dst), ["a.txt"]);
        let d = dirs();
        let (ops, events, id) = paused_copy(&d);
        drop(ops);
        assert!(matches!(finished(&events, id), Finished::Done(outcome) if !outcome.completed));
    }

    #[test]
    fn a_failing_entry_waits_for_skip_or_retry() {
        let d = dirs();
        file(d.src.join("a.txt"), "content");
        let (ops, events) = operations(FaultFs::failing_at(0, Fault::Error));

        let id = ops.start(copy(&[d.src.join("a.txt")], &d.dst));
        assert!(matches!(next(&events), OpEvent::Started { .. }));
        let OpEvent::Failed { path, message, .. } = next(&events) else {
            panic!("expected a failure");
        };
        assert_eq!(path, d.src.join("a.txt"));
        assert!(message.contains("injected fault"), "{message}");
        ops.recover(id, Recovery::Retry);

        assert!(matches!(
            finished(&events, id),
            Finished::Done(outcome) if outcome.completed && outcome.skipped.is_empty()
        ));
        assert_eq!(read(d.dst.join("a.txt")), "content");
    }

    #[test]
    fn a_refused_request_ends_with_the_reason_and_is_not_offered_for_undo() {
        let d = dirs();
        let (ops, events) = operations(RealFs);

        let id = ops.start(Request::CreateDir {
            parent: d.src.clone(),
            name: "a/b".into(),
        });
        assert!(matches!(next(&events), OpEvent::Started { .. }));

        assert!(matches!(
            finished(&events, id),
            Finished::Refused(message) if message.contains("cannot contain")
        ));
        assert!(ops.undoable().is_none());
        assert!(ops.undo().is_none());
    }

    #[test]
    fn undo_reverts_the_latest_operation_and_then_the_one_before() {
        let d = dirs();
        file(d.src.join("a.txt"), "a");
        let before = (tree(&d.src), tree(&d.dst));
        let (ops, events) = operations(RealFs);
        let run_to_end = |request: Request| {
            let id = ops.start(request);
            assert!(matches!(next(&events), OpEvent::Started { .. }));
            assert!(matches!(finished(&events, id), Finished::Done(_)));
        };
        run_to_end(Request::Rename {
            path: d.src.join("a.txt"),
            new_name: "b.txt".into(),
        });
        run_to_end(move_(&[d.src.join("b.txt")], &d.dst));
        assert!(matches!(ops.undoable(), Some(Request::Move { .. })));

        for expected in ["Move", "Rename"] {
            let id = ops.undo().unwrap();
            let OpEvent::Started {
                request,
                undo: true,
                ..
            } = next(&events)
            else {
                panic!("expected the start of an undo");
            };
            assert!(format!("{request:?}").starts_with(expected), "{request:?}");
            assert!(matches!(finished(&events, id), Finished::Undone { .. }));
        }

        assert_eq!((tree(&d.src), tree(&d.dst)), before);
        assert!(ops.undo().is_none());
    }

    #[test]
    fn a_refused_undo_says_why_and_stays_on_offer() {
        let d = dirs();
        file(d.src.join("a.txt"), "moved");
        let (ops, events) = operations(RealFs);
        let id = ops.start(move_(&[d.src.join("a.txt")], &d.dst));
        assert!(matches!(next(&events), OpEvent::Started { .. }));
        assert!(matches!(finished(&events, id), Finished::Done(_)));
        fs::write(d.src.join("a.txt"), "in the way").unwrap();

        let id = ops.undo().unwrap();
        assert!(matches!(next(&events), OpEvent::Started { undo: true, .. }));

        assert!(matches!(
            finished(&events, id),
            Finished::UndoFailed(message) if message.contains("something else is now at")
        ));
        assert!(ops.undoable().is_some());
        assert_eq!(read(d.dst.join("a.txt")), "moved");
    }

    #[test]
    fn an_operation_whose_listener_went_away_stops_at_its_next_question() {
        let d = dirs();
        file(d.src.join("a.txt"), "new");
        file(d.dst.join("a.txt"), "old");
        let (ops, events) = operations(RealFs);
        // The operation's thread holds the shared state while it lives.
        let shared = Arc::downgrade(&ops.shared);

        ops.start(copy(&[d.src.join("a.txt")], &d.dst));
        assert!(matches!(next(&events), OpEvent::Started { .. }));
        assert!(matches!(next(&events), OpEvent::Conflict { .. }));
        drop(ops);
        drop(events);

        // Dropping the runner cancels the operation; wait for its thread to
        // let go of the shared state.
        let deadline = Instant::now() + TIMEOUT;
        while shared.strong_count() > 0 {
            assert!(
                Instant::now() < deadline,
                "the operation thread is still alive"
            );
            thread::yield_now();
        }
        assert_eq!(read(d.dst.join("a.txt")), "old");
    }

    #[test]
    fn streaming_progress_with_unknown_total_is_throttled() {
        let (events_tx, events_rx) = flume::unbounded();
        let (_answers_tx, answers_rx) = flume::unbounded();
        let mut controller = ChannelController {
            id: OpId(1),
            events: events_tx,
            answers: answers_rx,
            gate: Gate::default(),
            last_progress: None,
        };
        let mut progress = Progress::default();
        for chunk in 1..=200_u64 {
            progress.bytes_done = chunk * 64 * 1024;
            controller.progress(&progress);
        }
        let sent = events_rx.drain().count();
        assert!(
            sent <= 2,
            "unknown-total progress must be throttled, got {sent} events"
        );
    }
}
