//! What the application's file operations show, and in what order
//! (W-124): the progress line, the question in front and what answering it
//! means, the latest notice and when it goes, what an operation left out,
//! the entries an extraction or compression made, and what waits on the
//! clipboard. Free of any toolkit and of real clocks: the core's operation
//! events and the time they arrived are its input, and what it returns
//! tells the interface what to start and when to come back.
//!
//! The board never touches a file. What it decides to do comes back as a
//! [`Launch`] or a [`Reply`] for the core's operation engine (D-011).

use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use jiff::{Timestamp, tz::TimeZone};
use rustphin_core::ops::{
    Change, ConflictChoice, Finished, OpEvent, OpId, Progress, Recovery, Request, Resolution,
    Skipped,
};
use rustphin_platform::clipboard::FileClip;

use crate::{
    operations::{
        Listed, Notice, Problems, activity, activity_icon, activity_verb, cut_sets, droppable,
        fraction, past, pick_up_notice, plain, result_notice, upper_first,
    },
    questions::{self, Answer, Question},
    reports::{Report, Reports, again},
    transfer::{self, Card, Meter},
};

/// How long an operation may run before its progress is shown. Most finish
/// sooner and would only flash on screen.
pub const QUIET_PERIOD: Duration = Duration::from_millis(300);
/// How long an operation runs before its end is worth a notification.
pub const LONG: Duration = Duration::from_secs(10);
/// How long a message about a finished operation stays.
pub const NOTICE_TIME: Duration = Duration::from_secs(6);
/// Where administrator runners number their operations from.
const ADMIN_FIRST_ID: u64 = 1 << 62;

/// The first operation number of the `run`th administrator runner, so its
/// operations are told apart from the user's own and from earlier runs.
pub fn admin_first_id(run: u64) -> u64 {
    ADMIN_FIRST_ID + (run << 40)
}

/// Whether `id` belongs to an administrator runner.
pub fn is_admin(id: OpId) -> bool {
    id.as_u64() >= ADMIN_FIRST_ID
}

/// An operation in progress.
#[derive(Debug)]
struct Running {
    id: OpId,
    request: Request,
    label: String,
    done: String,
    undo: bool,
    started: Instant,
    progress: Progress,
    icon: String,
    verb: &'static str,
    meter: Meter,
    /// Since when it is paused.
    paused: Option<Instant>,
}

impl Running {
    fn shown(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.started) >= QUIET_PERIOD
    }

    /// Whether it is paused; `None` when it cannot be.
    fn pause_state(&self) -> Option<bool> {
        (!self.undo && rustphin_core::ops::can_pause(&self.request))
            .then_some(self.paused.is_some())
    }
}

/// The progress line of the operation shown.
#[derive(Debug, Clone, PartialEq)]
pub struct ProgressLine {
    /// What it is doing: "Copying 3 items to “x”".
    pub label: String,
    /// Counts and speed.
    pub detail: String,
    /// The Lucide icon beside the line.
    pub icon: String,
    /// How far it is, when that is known.
    pub fraction: Option<f32>,
    /// The operation.
    pub id: OpId,
    /// Whether it is paused; `None` when it cannot be.
    pub paused: Option<bool>,
}

/// Words for an operation's progress line and final notice, given when it
/// starts, instead of the ones its request would get.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Words {
    /// The progress line: "Emptying the trash".
    pub label: String,
    /// What it did, in lower case: "emptied the trash".
    pub done: String,
    /// Its notice stays until dismissed.
    pub lasting: bool,
}

/// An operation to start through the active runner.
#[derive(Debug)]
pub struct Launch {
    /// What to do.
    pub request: Request,
    /// Its words, for [`OperationBoard::describe`] once it has an id.
    pub words: Option<Words>,
    /// Asked for in a window acting as administrator: it runs through the
    /// administrator's runner (D-028).
    pub admin: bool,
}

impl Launch {
    fn plain(request: Request, admin: bool) -> Self {
        Self {
            request,
            words: None,
            admin,
        }
    }
}

/// What answering the question in front means.
#[derive(Debug)]
pub enum Reply {
    /// Tell operation `id` how to settle its conflict.
    Resolve(OpId, Resolution),
    /// Tell operation `id` how to go on after a failure.
    Recover(OpId, Recovery),
    /// Give operation `id` a password, or none to stop.
    Password(OpId, Option<String>),
    /// Start an operation.
    Start(Launch),
}

/// A notice's timer: give it back to [`OperationBoard::expire`] once
/// `after` has passed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub struct Expiry {
    /// How long the notice stays.
    pub after: Duration,
    serial: u64,
}

/// What the interface has to arrange after an event.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub struct FollowUp {
    /// Look again after this long: an operation may then be shown.
    pub redraw_after: Option<Duration>,
    /// A notice to take away later.
    pub expiry: Option<Expiry>,
}

/// The state of every file operation the interface shows.
#[derive(Debug, Default)]
pub struct OperationBoard {
    running: Vec<Running>,
    questions: VecDeque<Question>,
    notice: Option<Notice>,
    notice_serial: u64,
    problems: Option<Problems>,
    reports: Reports,
    wall: Timestamp,
    words: HashMap<OpId, Words>,
    reveal: HashSet<OpId>,
    created: (u64, Vec<PathBuf>),
    news: Option<String>,
    admin_changes: u64,
    changes: u64,
    clip: Option<FileClip>,
    /// The clipboard holds a picture, not files.
    clip_image: bool,
    cut_paths: HashSet<PathBuf>,
    cut_folders: HashSet<PathBuf>,
    clip_serial: u64,
    told_unshared: bool,
    /// Entries that the user collected from any folder (I-20).
    tray: Vec<PathBuf>,
    /// The operation that takes the tray's entries, and which.
    emptying: HashMap<OpId, Vec<PathBuf>>,
    /// The serial of the last notice about a saved file.
    kept: u64,
    /// The serial of the last notice that said why an operation was refused.
    refused: u64,
    /// The cut files of a paste that was refused.
    refused_cut: Option<FileClip>,
    /// The cut files that running pastes move.
    moving: HashMap<OpId, FileClip>,
}

impl OperationBoard {
    /// An empty board.
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes an event of the core's operation engine, arrived at `now`.
    pub fn on_event(&mut self, event: OpEvent, now: Instant) -> FollowUp {
        match event {
            OpEvent::Started { id, request, undo } => {
                if !undo
                    && matches!(
                        request,
                        Request::Extract { .. }
                            | Request::ExtractMembers { .. }
                            | Request::Compress { .. }
                            | Request::Link { .. }
                    )
                {
                    self.reveal.insert(id);
                }
                let (label, done) = match self.words.get(&id) {
                    Some(words) => (words.label.clone(), words.done.clone()),
                    None => (activity(&request, undo), past(&request)),
                };
                self.running.push(Running {
                    id,
                    request: request.clone(),
                    label,
                    done,
                    undo,
                    started: now,
                    progress: Progress::default(),
                    icon: activity_icon(&request).lucide_name(),
                    verb: activity_verb(&request),
                    meter: Meter::new(),
                    paused: None,
                });
                FollowUp {
                    redraw_after: Some(QUIET_PERIOD),
                    expiry: None,
                }
            }
            OpEvent::Progress { id, progress } => {
                if let Some(running) = self.running.iter_mut().find(|running| running.id == id) {
                    // The last steps before it stands still are reported late.
                    running
                        .meter
                        .observe(&progress, running.paused.unwrap_or(now));
                    running.progress = progress;
                }
                FollowUp::default()
            }
            OpEvent::Conflict { id, conflict } => {
                self.questions
                    .push_back(Question::Conflict { id, conflict });
                FollowUp::default()
            }
            OpEvent::Failed { id, path, message } => {
                self.questions.push_back(Question::Failed {
                    id,
                    path,
                    message: plain(&message),
                });
                FollowUp::default()
            }
            OpEvent::Password { id, archive, wrong } => {
                self.questions
                    .push_back(Question::Password { id, archive, wrong });
                FollowUp::default()
            }
            OpEvent::Finished { id, result } => FollowUp {
                redraw_after: None,
                expiry: self.finish(id, &result, now),
            },
        }
    }

    fn finish(&mut self, id: OpId, result: &Finished, now: Instant) -> Option<Expiry> {
        self.changes += 1;
        if let Some(taken) = self.emptying.remove(&id) {
            self.untray(&taken, result);
        }
        let cut = self.moving.remove(&id);
        if matches!(result, Finished::Refused(_)) && self.clip.is_none() && !self.clip_image {
            self.refused_cut = cut;
        }
        if self.reveal.remove(&id)
            && let Finished::Done(outcome) = result
        {
            let made: Vec<PathBuf> = outcome
                .changes
                .iter()
                .filter_map(|change| match change {
                    Change::Copied { to: path, .. } | Change::Created { path, .. } => {
                        Some(path.clone())
                    }
                    _ => None,
                })
                .collect();
            if !made.is_empty() {
                self.created = (self.created.0 + 1, made);
            }
        }
        if is_admin(id) {
            self.admin_changes += 1;
        }
        let finished = self
            .running
            .iter()
            .position(|running| running.id == id)
            .map(|index| self.running.remove(index));
        // Questions it can no longer hear the answer to.
        self.questions
            .retain(|question| question.asker() != Some(id));
        let lasting = self.words.remove(&id).is_some_and(|words| words.lasting);
        let (done, undo) = finished
            .as_ref()
            .map_or(("", false), |running| (running.done.as_str(), running.undo));
        let notice = result_notice(done, undo, result);
        if let Some(running) = &finished {
            let report = report(running, notice.as_ref(), result, now, self.wall);
            // Stopping it was the user's own doing: that is no news.
            let stopped = matches!(result, Finished::Done(outcome) if !outcome.completed);
            if (report.took >= LONG || report.is_error) && !stopped {
                self.news = Some(report.text.clone());
            }
            self.reports.push(report);
        }
        let Some(notice) = notice else {
            // Undo and Redo on an earlier notice would now act on this one,
            // and a refusal is over once the next try worked (F-05).
            if self.notice.as_ref().is_some_and(|notice| {
                notice.offers_undo || notice.offers_redo || self.refused == self.notice_serial
            }) {
                self.dismiss();
            }
            return None;
        };
        let problems = match result {
            Finished::Done(outcome) if !outcome.skipped.is_empty() => Some(Problems {
                title: finished
                    .as_ref()
                    .map(|running| running.label.clone())
                    .unwrap_or_default(),
                entries: outcome
                    .skipped
                    .iter()
                    .map(|left| Skipped {
                        path: left.path.clone(),
                        reason: plain(&left.reason),
                    })
                    .collect(),
            }),
            _ => None,
        };
        let expires = !notice.is_error && !lasting;
        let expiry = self.present(notice, expires);
        if matches!(result, Finished::Refused(_)) {
            self.refused = self.notice_serial;
        }
        self.problems = problems;
        expiry
    }

    fn present(&mut self, mut notice: Notice, expires: bool) -> Option<Expiry> {
        notice.text = plain(&notice.text);
        self.notice_serial += 1;
        self.problems = None;
        self.notice = Some(notice);
        expires.then_some(Expiry {
            after: NOTICE_TIME,
            serial: self.notice_serial,
        })
    }

    /// Gives operation `id`, just started, the words of its progress line
    /// and notice.
    pub fn describe(&mut self, id: OpId, words: Words) {
        self.words.insert(id, words);
    }

    /// Shows `text` as the latest message; an error stays until dismissed.
    pub fn say(&mut self, text: String, is_error: bool) -> Option<Expiry> {
        self.present(
            Notice {
                text,
                is_error,
                offers_undo: false,
                offers_redo: false,
                success: false,
            },
            !is_error,
        )
    }

    /// Says why a saved file is kept as it is. Several such files are named
    /// one after the other, not only the last (F-10).
    pub fn say_kept(&mut self, text: String) {
        let earlier = self
            .notice
            .as_ref()
            .filter(|_| self.kept == self.notice_serial);
        let text = match earlier {
            Some(notice) => format!("{} {text}", notice.text),
            None => text,
        };
        let _lasts = self.say(text, true);
        self.kept = self.notice_serial;
    }

    /// Shows `text`, which reports no error, until [`Self::withdraw`] is
    /// called with the returned ticket or a later message replaces it.
    pub fn say_until_withdrawn(&mut self, text: String) -> u64 {
        let _lasts = self.present(
            Notice {
                text,
                is_error: false,
                offers_undo: false,
                offers_redo: false,
                success: false,
            },
            false,
        );
        self.notice_serial
    }

    /// How many operations ended: each may have changed what is inside a
    /// folder shown, deeper than its watch sees.
    pub fn changes(&self) -> u64 {
        self.changes
    }

    /// Removes the message shown under `ticket`, unless a later one
    /// replaced it.
    pub fn withdraw(&mut self, ticket: u64) {
        if self.notice_serial == ticket {
            self.notice = None;
        }
    }

    /// Takes away the message `expiry` was given for, and what its
    /// operation left out, unless a later message replaced it.
    pub fn expire(&mut self, expiry: Expiry) {
        if self.notice_serial == expiry.serial {
            self.notice = None;
            self.problems = None;
        }
    }

    /// Dismisses the message shown.
    pub fn dismiss(&mut self) {
        self.notice = None;
        self.problems = None;
    }

    /// Says that there is nothing to redo.
    pub fn nothing_to_redo(&mut self) -> Option<Expiry> {
        self.say("There is nothing to redo.".to_owned(), false)
    }

    /// The time of day the next events arrive at, for their reports.
    pub fn set_wall_clock(&mut self, wall: Timestamp) {
        self.wall = wall;
    }

    /// The finished operations.
    pub fn reports(&self) -> &Reports {
        &self.reports
    }

    /// Forgets the finished operations.
    pub fn clear_reports(&mut self) {
        self.reports.clear();
    }

    /// Does what report `number` left out once more.
    pub fn try_again(&mut self, number: u64) -> Option<Launch> {
        let (request, admin) = self.reports.take_again(number)?;
        Some(Launch::plain(request, admin))
    }

    /// Says that there is nothing to undo.
    pub fn nothing_to_undo(&mut self) -> Option<Expiry> {
        self.say("There is nothing to undo.".to_owned(), false)
    }

    /// Pauses the operation `id` at `now`, or lets it go on when it is
    /// paused. Gives what to tell its runner; `None` for one that is over or
    /// cannot be paused.
    pub fn toggle_pause(&mut self, id: OpId, now: Instant) -> Option<bool> {
        let running = self.running.iter_mut().find(|running| running.id == id)?;
        running.pause_state()?;
        if let Some(since) = running.paused.take() {
            running.meter.skip(now.saturating_duration_since(since));
            return Some(false);
        }
        running.meter.advance(now);
        running.paused = Some(now);
        Some(true)
    }

    /// The operations that "Pause or resume" is for: those running, or when
    /// all that can be are paused, those paused.
    pub fn to_toggle(&self) -> Vec<OpId> {
        let any_runs = self
            .running
            .iter()
            .any(|running| running.pause_state() == Some(false));
        self.running
            .iter()
            .filter(|running| running.pause_state() == Some(!any_runs))
            .map(|running| running.id)
            .collect()
    }

    /// The latest finished operation, to tell the user about while they look
    /// at another window: one that ran for [`LONG`] or longer, or went wrong
    /// (W-287). Asked once for each.
    pub fn take_news(&mut self) -> Option<String> {
        self.news.take()
    }

    /// The operation to stop: `id`, or else the oldest running.
    pub fn to_cancel(&self, id: Option<OpId>) -> Option<OpId> {
        id.or_else(|| self.running.first().map(|running| running.id))
    }

    /// Moves `paths` to the trash, after asking when `ask`; as
    /// administrator, where there is no trash, asks to delete for good.
    pub fn trash(
        &mut self,
        paths: Vec<PathBuf>,
        listed: Vec<Listed>,
        ask: bool,
        admin: bool,
    ) -> Option<Launch> {
        if paths.is_empty() {
            return None;
        }
        if admin {
            self.questions.push_back(Question::ConfirmDelete {
                paths,
                listed,
                admin,
            });
        } else if ask {
            self.questions
                .push_back(Question::ConfirmTrash { paths, listed });
        } else {
            return Some(Launch::plain(Request::Trash { paths }, false));
        }
        None
    }

    /// Asks before deleting `paths` for good, as administrator when asked
    /// in a window acting as one (`admin`).
    pub fn delete(&mut self, paths: Vec<PathBuf>, listed: Vec<Listed>, admin: bool) {
        if !paths.is_empty() {
            self.questions.push_back(Question::ConfirmDelete {
                paths,
                listed,
                admin,
            });
        }
    }

    /// Empties the trash, `entries` entries made of `paths`, after asking
    /// when `ask`.
    pub fn empty_trash(&mut self, entries: usize, paths: Vec<PathBuf>, ask: bool) -> TrashEmptying {
        if paths.is_empty() {
            TrashEmptying::Said(self.say("The trash is already empty.".to_owned(), false))
        } else if ask {
            self.questions
                .push_back(Question::ConfirmEmpty { entries, paths });
            TrashEmptying::Asked
        } else {
            TrashEmptying::Start(emptying(paths))
        }
    }

    /// Copies or moves `sources` dropped on `into` as `copy` says, as
    /// administrator when dropped in a window acting as one (`admin`). When
    /// no key said which, the window's drop menu asked (W-213).
    pub fn drop_files(
        &self,
        sources: Vec<PathBuf>,
        into: PathBuf,
        copy: bool,
        admin: bool,
    ) -> Launch {
        if copy {
            Launch::plain(Request::Copy { sources, into }, admin)
        } else {
            Launch::plain(Request::Move { sources, into }, admin)
        }
    }

    /// Answers the question in front and takes it away.
    pub fn answer(
        &mut self,
        answer: Answer,
        apply_to_all: bool,
        password: Option<String>,
    ) -> Option<Reply> {
        let question = self.questions.pop_front()?;
        Some(match (question, answer) {
            (Question::Conflict { id, .. }, answer) => {
                let choice = match answer {
                    Answer::Cancel => ConflictChoice::Cancel,
                    Answer::Skip => ConflictChoice::Skip,
                    Answer::Replace => ConflictChoice::Overwrite,
                    Answer::Accept | Answer::Copy | Answer::Open | Answer::Run => {
                        ConflictChoice::KeepBoth
                    }
                };
                Reply::Resolve(
                    id,
                    Resolution {
                        choice,
                        apply_to_all,
                    },
                )
            }
            (Question::Failed { id, .. }, answer) => Reply::Recover(
                id,
                match answer {
                    Answer::Accept => Recovery::Retry,
                    Answer::Skip => Recovery::Skip,
                    _ => Recovery::Cancel,
                },
            ),
            (Question::Password { id, .. }, Answer::Accept) => Reply::Password(id, password),
            (Question::Password { id, .. }, _) => Reply::Password(id, None),
            (Question::ConfirmDelete { paths, admin, .. }, Answer::Accept) => {
                Reply::Start(Launch::plain(Request::Delete { paths }, admin))
            }
            (Question::ConfirmTrash { paths, .. }, Answer::Accept) => {
                Reply::Start(Launch::plain(Request::Trash { paths }, false))
            }
            (Question::ConfirmEmpty { paths, .. }, Answer::Accept) => Reply::Start(emptying(paths)),
            _ => return None,
        })
    }

    /// Takes what the clipboard holds now, files or a picture (`image`);
    /// `true` when that changed.
    pub fn clip_read(&mut self, clip: Option<FileClip>, image: bool) -> bool {
        let image = image && clip.is_none();
        if self.clip == clip {
            return std::mem::replace(&mut self.clip_image, image) != image;
        }
        self.clip_image = image;
        self.set_clip(clip);
        true
    }

    /// Records `clip`, just written to the clipboard, and says so; `shared`
    /// when other applications can paste it.
    pub fn picked_up(&mut self, clip: FileClip, shared: bool) -> Option<Expiry> {
        let text = pick_up_notice(&clip, shared, self.told_unshared);
        self.told_unshared = true;
        self.clip_image = false;
        self.set_clip(Some(clip));
        self.say(text, false)
    }

    /// What pasting `clip` into `into` starts. A move happens once, so a
    /// cut clip is gone afterwards, as in other file managers. Pasted in a
    /// window acting as administrator (`admin`), it runs with those rights.
    pub fn paste(&mut self, clip: FileClip, into: PathBuf, admin: bool) -> Launch {
        let sources = clip.paths;
        if clip.cut {
            self.set_clip(None);
            Launch::plain(Request::Move { sources, into }, admin)
        } else {
            Launch::plain(Request::Copy { sources, into }, admin)
        }
    }

    /// The entries in the tray, in the order they came.
    pub fn tray(&self) -> &[PathBuf] {
        &self.tray
    }

    /// Puts `paths` in the tray, each once.
    pub fn collect(&mut self, paths: Vec<PathBuf>) {
        let mut held: HashSet<PathBuf> = self.tray.iter().cloned().collect();
        let new = paths.into_iter().filter(|path| held.insert(path.clone()));
        self.tray.extend(new);
    }

    /// Takes `path` out of the tray; the entry itself stays where it is.
    pub fn put_back(&mut self, path: &Path) {
        self.tray.retain(|held| held != path);
    }

    /// Empties the tray; the entries stay where they are.
    pub fn clear_tray(&mut self) {
        self.tray.clear();
    }

    /// The entries in the tray that no operation takes yet: a second press
    /// must not copy them again.
    pub fn waiting_in_tray(&self) -> Vec<PathBuf> {
        let taken: HashSet<&PathBuf> = self.emptying.values().flatten().collect();
        let waiting = self.tray.iter().filter(|path| !taken.contains(path));
        waiting.cloned().collect()
    }

    /// What moving or copying the tray's waiting entries into `into` starts,
    /// or `None` when none of them can go there.
    pub fn empty_tray(&self, into: PathBuf, moving: bool, admin: bool) -> Option<Launch> {
        let sources = droppable(self.waiting_in_tray(), &into);
        let request = match moving {
            _ if sources.is_empty() => return None,
            true => Request::Move { sources, into },
            false => Request::Copy { sources, into },
        };
        Some(Launch::plain(request, admin))
    }

    /// The operation `id` takes the entries `taken` of the tray.
    pub fn takes_tray(&mut self, id: OpId, taken: Vec<PathBuf>) {
        self.emptying.insert(id, taken);
    }

    /// Takes out of the tray what went through; what was left out stays.
    fn untray(&mut self, taken: &[PathBuf], result: &Finished) {
        let Finished::Done(outcome) = result else {
            return;
        };
        let moved: HashSet<&Path> = outcome
            .changes
            .iter()
            .filter_map(|change| match change {
                Change::Moved { from, .. } => Some(from.as_path()),
                _ => None,
            })
            .collect();
        let gone = |path: &PathBuf| {
            let left_out = outcome
                .skipped
                .iter()
                .any(|left| left.path.starts_with(path));
            let done = outcome.completed || moved.contains(path.as_path());
            done && !left_out && taken.contains(path)
        };
        self.tray.retain(|path| !gone(path));
    }

    /// The paste `id` moves the cut files `clip`.
    pub fn moves_cut(&mut self, id: OpId, clip: FileClip) {
        self.moving.insert(id, clip);
    }

    /// The cut files of a paste that was refused, once: nothing moved, so
    /// they belong on the clipboard again (F-14).
    pub fn take_refused_cut(&mut self) -> Option<FileClip> {
        self.refused_cut.take()
    }

    fn set_clip(&mut self, clip: Option<FileClip>) {
        (self.cut_paths, self.cut_folders) = cut_sets(clip.as_ref());
        self.clip = clip;
        self.clip_serial += 1;
    }

    /// Whether any entries are currently cut (fast check before building paths).
    pub fn has_cut(&self) -> bool {
        !self.cut_paths.is_empty()
    }

    /// Whether `path` was cut and waits to be pasted somewhere.
    pub fn is_cut(&self, path: &Path) -> bool {
        path.parent()
            .is_some_and(|folder| self.cut_folders.contains(folder))
            && self.cut_paths.contains(path)
    }

    /// Views select what the operation `id`, just started, makes.
    pub fn reveal_made(&mut self, id: OpId) {
        self.reveal.insert(id);
    }

    /// What pasting links to the files of `clip` into `into` starts. The
    /// files stay on the clipboard, also when they were cut.
    pub fn paste_links(clip: FileClip, into: PathBuf) -> Launch {
        Launch::plain(
            Request::Link {
                sources: clip.paths,
                into,
            },
            false,
        )
    }

    /// What pasting a picture of these `bytes` as `path` starts.
    pub fn paste_image(path: &Path, bytes: Vec<u8>, admin: bool) -> Option<Launch> {
        let request = Request::CreateFromTemplate {
            parent: path.parent()?.to_owned(),
            name: path.file_name()?.to_owned(),
            template: rustphin_core::ops::Template::Contents(bytes.into()),
        };
        Some(Launch::plain(request, admin))
    }

    /// Whether anything is on the clipboard to paste: files or a picture.
    pub fn can_paste(&self) -> bool {
        self.clip.is_some() || self.clip_image
    }

    /// Whether files are on the clipboard, to make links to.
    pub fn can_link(&self) -> bool {
        self.clip.is_some()
    }

    /// Counts changes to the clipboard, so panes redraw cut entries.
    pub fn clip_serial(&self) -> u64 {
        self.clip_serial
    }

    /// What the latest extraction or compression made, numbered so views
    /// select it once (W-111, D-032).
    pub fn created(&self) -> (u64, &[PathBuf]) {
        (self.created.0, &self.created.1)
    }

    /// How many administrator operations have finished: KDE's helper
    /// cannot watch folders, so views re-read when this changes.
    pub fn admin_changes(&self) -> u64 {
        self.admin_changes
    }

    /// How many operations are running, shown or not.
    pub fn running_count(&self) -> usize {
        self.running.len()
    }

    /// Measures every running operation's speed up to `now`, and says how
    /// long to wait before the next call; nothing once none is running.
    /// Speeds and times remaining change only here and with progress.
    pub fn tick(&mut self, now: Instant) -> Option<Duration> {
        for running in &mut self.running {
            running.meter.advance(running.paused.unwrap_or(now));
        }
        (!self.running.is_empty()).then_some(transfer::SAMPLE)
    }

    /// The progress line of the oldest operation that has run long enough
    /// by `now` to be worth showing.
    pub fn progress(&self, now: Instant) -> Option<ProgressLine> {
        self.running
            .iter()
            .find(|running| running.shown(now))
            .map(|running| ProgressLine {
                label: running.label.clone(),
                detail: if running.paused.is_some() {
                    transfer::paused_figures(&running.progress)
                } else {
                    transfer::figures(&running.progress, &running.meter)
                },
                icon: running.icon.clone(),
                fraction: fraction(&running.progress),
                id: running.id,
                paused: running.pause_state(),
            })
    }

    /// A card for each operation that has run long enough by `now` to be
    /// worth showing, oldest first: the transfer dialog (W-149).
    pub fn transfers(&self, now: Instant) -> Vec<Card> {
        self.running
            .iter()
            .filter(|running| running.shown(now))
            .map(|running| Card {
                id: running.id.as_u64().to_string(),
                label: running.label.clone(),
                icon: running.icon.clone(),
                fraction: fraction(&running.progress).unwrap_or(-1.),
                done: transfer::done_text(&running.progress),
                pace: if running.paused.is_some() {
                    transfer::PAUSED.to_owned()
                } else {
                    transfer::pace_text(&running.meter)
                },
                current: transfer::current_text(&running.progress),
                graph: running.meter.graph(),
                paused: running.pause_state(),
            })
            .collect()
    }

    /// The question in front, as it is put.
    pub fn question(&self, zone: &TimeZone) -> Option<questions::Shown> {
        let question = self.questions.front()?;
        let verb = question.asker().map_or("change", |id| {
            self.running
                .iter()
                .find(|running| running.id == id)
                .map_or("change", |running| running.verb)
        });
        Some(questions::show(question, verb, zone))
    }

    /// The latest message, if not yet dismissed.
    pub fn notice(&self) -> Option<&Notice> {
        self.notice.as_ref()
    }

    /// What the operation behind the notice left out.
    pub fn problems(&self) -> Option<&Problems> {
        self.problems.as_ref()
    }
}

/// The report of `running`, ended with `result` at `now`. Creating and
/// renaming give no notice, but are reported like the rest.
fn report(
    running: &Running,
    notice: Option<&Notice>,
    result: &Finished,
    now: Instant,
    ended: Timestamp,
) -> Report {
    let left_out = match result {
        Finished::Done(outcome) => outcome.skipped.clone(),
        _ => Vec::new(),
    };
    Report {
        text: notice.map_or_else(
            || format!("{}.", upper_first(&running.done)),
            |notice| notice.text.clone(),
        ),
        icon: notice.map_or("circle-check", Notice::icon),
        is_error: notice.is_some_and(|notice| notice.is_error),
        ended,
        took: now.saturating_duration_since(running.started),
        again: again(&running.request, &left_out),
        left_out,
        admin: is_admin(running.id),
    }
}

/// What emptying the trash comes to.
#[derive(Debug)]
pub enum TrashEmptying {
    /// It was already empty; the message may expire.
    Said(Option<Expiry>),
    /// The user is asked first.
    Asked,
    /// Start it now.
    Start(Launch),
}

fn emptying(paths: Vec<PathBuf>) -> Launch {
    Launch {
        request: Request::Delete { paths },
        words: Some(Words {
            label: "Emptying the trash".to_owned(),
            done: "emptied the trash".to_owned(),
            lasting: false,
        }),
        admin: false,
    }
}

/// The names of what an operation made (`made`) that sit directly in
/// `folder`: what a view of that folder selects once they show.
pub fn made_in(made: &[PathBuf], folder: &Path) -> Vec<Vec<u8>> {
    made.iter()
        .filter(|path| path.parent() == Some(folder))
        .filter_map(|path| path.file_name())
        .map(|name| name.as_encoded_bytes().to_vec())
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    #[test]
    fn a_view_selects_only_what_was_made_directly_in_its_folder() {
        use std::os::unix::ffi::OsStrExt as _;
        let odd = std::ffi::OsStr::from_bytes(b"caf\xe9.zip");
        let made = vec![
            PathBuf::from("/srv/out.zip"),
            PathBuf::from("/srv").join(odd),
            PathBuf::from("/srv/deeper/inner.txt"),
            PathBuf::from("/elsewhere/out.zip"),
        ];
        assert_eq!(
            super::made_in(&made, Path::new("/srv")),
            [b"out.zip".to_vec(), b"caf\xe9.zip".to_vec()]
        );
        assert!(super::made_in(&made, Path::new("/nowhere")).is_empty());
    }

    use rustphin_core::{
        EntryKind, FileInfo,
        ops::{Conflict, Outcome, Skipped},
    };

    use super::*;

    fn id(number: u64) -> OpId {
        OpId::from_u64(number)
    }

    fn info() -> FileInfo {
        FileInfo {
            kind: EntryKind::File,
            size: 1,
            modified_ns: 0,
            device: 0,
            inode: 0,
            mode: 0o644,
        }
    }

    fn copy(into: &str) -> Request {
        Request::Copy {
            sources: vec!["/a/report.pdf".into()],
            into: into.into(),
        }
    }

    fn started(id: OpId, request: Request) -> OpEvent {
        OpEvent::Started {
            id,
            request,
            undo: false,
        }
    }

    fn conflict(id: OpId, name: &str) -> OpEvent {
        OpEvent::Conflict {
            id,
            conflict: Conflict {
                source: Path::new("/a").join(name),
                target: Path::new("/b").join(name),
                source_info: info(),
                target_info: info(),
                keep_both: Path::new("/b").join(format!("{name} (1)")),
                can_overwrite: true,
            },
        }
    }

    fn finished(id: OpId, changes: Vec<Change>, skipped: &[&str]) -> OpEvent {
        OpEvent::Finished {
            id,
            result: Finished::Done(Outcome {
                completed: true,
                changes,
                skipped: skipped
                    .iter()
                    .map(|path| Skipped {
                        path: path.into(),
                        reason: "Permission denied".to_owned(),
                    })
                    .collect(),
                bare: 0,
            }),
        }
    }

    fn cancelled(id: OpId) -> OpEvent {
        OpEvent::Finished {
            id,
            result: Finished::Done(Outcome {
                completed: false,
                changes: Vec::new(),
                skipped: Vec::new(),
                bare: 0,
            }),
        }
    }

    fn title(board: &OperationBoard) -> Option<String> {
        board.question(&TimeZone::UTC).map(|shown| shown.title)
    }

    fn notice(board: &OperationBoard) -> Option<String> {
        board.notice().map(|notice| notice.text.clone())
    }

    #[test]
    fn a_quiet_operation_takes_away_a_notice_whose_undo_meant_an_earlier_one() {
        let now = Instant::now();
        let rename = || Request::Rename {
            path: "/a/x".into(),
            new_name: "y".into(),
        };
        let mut board = OperationBoard::new();
        let _ = board.on_event(started(id(1), copy("/b")), now);
        let copied = vec![Change::Copied {
            to: "/b/report.pdf".into(),
            info: info(),
        }];
        let _ = board.on_event(finished(id(1), copied, &[]), now);
        assert!(board.notice().unwrap().offers_undo);
        let _ = board.on_event(started(id(2), rename()), now);
        let _ = board.on_event(finished(id(2), Vec::new(), &[]), now);
        assert_eq!(notice(&board), None);

        // A message without either button stays.
        let _ = board.say("Connected.".to_owned(), false);
        let _ = board.on_event(started(id(3), rename()), now);
        let _ = board.on_event(finished(id(3), Vec::new(), &[]), now);
        assert_eq!(notice(&board).as_deref(), Some("Connected."));
    }

    #[test]
    fn every_finished_operation_is_reported_also_a_quiet_one() {
        let start = Instant::now();
        let mut board = OperationBoard::new();
        board.set_wall_clock(Timestamp::from_second(1_800_000_000).unwrap());
        let rename = Request::Rename {
            path: "/a/x".into(),
            new_name: "y".into(),
        };
        let _ = board.on_event(started(id(1), rename), start);
        let _ = board.on_event(finished(id(1), Vec::new(), &[]), start);
        assert_eq!(notice(&board), None, "a rename shows in the list itself");
        let _ = board.on_event(started(id(2), copy("/b")), start);
        let _ = board.on_event(
            finished(id(2), Vec::new(), &["/a/report.pdf"]),
            start + Duration::from_secs(4),
        );

        let shown = board.reports().shown(&TimeZone::UTC);
        assert_eq!(shown.len(), 2);
        assert!(shown[0].is_error);
        assert_eq!(shown[0].when, "08:00, took 4 s");
        assert_eq!(shown[0].left_out[0].0, "/a/report.pdf");
        assert!(shown[1].text.starts_with("Renamed"), "{}", shown[1].text);

        // The notice goes; the report stays.
        board.dismiss();
        assert_eq!(board.reports().shown(&TimeZone::UTC).len(), 2);
        let launch = board.try_again(shown[0].number).unwrap();
        assert_eq!(launch.request, copy("/b"));
        assert!(!launch.admin);
    }

    #[test]
    fn a_conflict_is_asked_until_answered_and_the_answer_goes_to_its_operation() {
        let now = Instant::now();
        let mut board = OperationBoard::new();
        let _ = board.on_event(started(id(1), copy("/b")), now);
        let _ = board.on_event(conflict(id(1), "photo.jpg"), now);
        assert_eq!(
            title(&board).as_deref(),
            Some("\u{201c}photo.jpg\u{201d} already exists")
        );

        let reply = board.answer(Answer::Replace, true, None);
        let Some(Reply::Resolve(asker, resolution)) = reply else {
            panic!("expected a resolution, got {reply:?}");
        };
        assert_eq!(asker, id(1));
        assert_eq!(resolution.choice, ConflictChoice::Overwrite);
        assert!(resolution.apply_to_all);
        assert_eq!(title(&board), None);
    }

    #[test]
    fn a_question_goes_when_its_operation_ends_without_an_answer() {
        let now = Instant::now();
        let mut board = OperationBoard::new();
        let _ = board.on_event(started(id(1), copy("/b")), now);
        let _ = board.on_event(conflict(id(1), "photo.jpg"), now);

        let _ = board.on_event(cancelled(id(1)), now);

        assert_eq!(title(&board), None);
        assert_eq!(board.running_count(), 0);
        assert!(notice(&board).unwrap().starts_with("Stopped"));
    }

    #[test]
    fn questions_of_two_operations_are_asked_in_turn_and_each_ends_with_its_own() {
        let now = Instant::now();
        let mut board = OperationBoard::new();
        let _ = board.on_event(started(id(1), copy("/b")), now);
        let _ = board.on_event(started(id(2), copy("/c")), now);
        let _ = board.on_event(conflict(id(1), "first"), now);
        let _ = board.on_event(conflict(id(2), "second"), now);
        let _ = board.on_event(conflict(id(1), "third"), now);
        assert_eq!(
            title(&board).as_deref(),
            Some("\u{201c}first\u{201d} already exists")
        );

        let reply = board.answer(Answer::Skip, false, None);
        assert!(matches!(reply, Some(Reply::Resolve(asker, _)) if asker == id(1)));
        assert_eq!(
            title(&board).as_deref(),
            Some("\u{201c}second\u{201d} already exists")
        );

        // The second operation ends: its question goes, the first's stays.
        let _ = board.on_event(cancelled(id(2)), now);
        assert_eq!(
            title(&board).as_deref(),
            Some("\u{201c}third\u{201d} already exists")
        );
        let reply = board.answer(Answer::Accept, false, None);
        let Some(Reply::Resolve(asker, resolution)) = reply else {
            panic!("expected a resolution, got {reply:?}");
        };
        assert_eq!(asker, id(1));
        assert_eq!(resolution.choice, ConflictChoice::KeepBoth);
        assert!(board.answer(Answer::Accept, false, None).is_none());
    }

    #[test]
    fn a_notice_goes_on_its_own_timer_but_not_on_one_it_outlived() {
        let mut board = OperationBoard::new();
        let first = board.say("Copied 1 item.".to_owned(), false).unwrap();
        assert_eq!(first.after, NOTICE_TIME);
        let second = board.say("Moved 2 items.".to_owned(), false).unwrap();

        board.expire(first);
        assert_eq!(notice(&board).as_deref(), Some("Moved 2 items."));

        board.expire(second);
        assert_eq!(notice(&board), None);
    }

    #[test]
    fn errors_and_lasting_notices_have_no_timer() {
        let now = Instant::now();
        let mut board = OperationBoard::new();
        assert_eq!(board.say("It broke.".to_owned(), true), None);

        let _ = board.on_event(started(id(1), copy("/b")), now);
        board.describe(
            id(1),
            Words {
                label: "Restoring".to_owned(),
                done: "restored the files".to_owned(),
                lasting: true,
            },
        );
        let follow_up = board.on_event(finished(id(1), Vec::new(), &[]), now);
        assert_eq!(follow_up.expiry, None);
        assert!(board.notice().is_some());
    }

    #[test]
    fn a_withdrawn_message_goes_unless_a_newer_one_replaced_it() {
        let mut board = OperationBoard::new();
        let ticket = board.say_until_withdrawn("Connecting…".to_owned());
        assert_eq!(notice(&board).as_deref(), Some("Connecting…"));
        assert!(!board.notice().unwrap().is_error);
        board.withdraw(ticket);
        assert_eq!(notice(&board), None);

        let ticket = board.say_until_withdrawn("Connecting…".to_owned());
        let _ = board.say("Could not connect.".to_owned(), true);
        board.withdraw(ticket);
        assert_eq!(notice(&board).as_deref(), Some("Could not connect."));
    }

    #[test]
    fn what_an_extraction_made_is_revealed_once() {
        let now = Instant::now();
        let mut board = OperationBoard::new();
        let before = board.created().0;
        let extract = Request::Extract {
            archive: "/a/photos.zip".into(),
            into: "/a".into(),
            layout: rustphin_core::ops::Layout::Here,
            trash_archive: false,
        };
        let _ = board.on_event(started(id(1), extract), now);
        let _ = board.on_event(started(id(2), copy("/a")), now);
        let made = Change::Copied {
            to: "/a/photos".into(),
            info: info(),
        };
        let _ = board.on_event(finished(id(1), vec![made.clone()], &[]), now);
        assert_eq!(
            board.created(),
            (before + 1, &[PathBuf::from("/a/photos")][..])
        );

        // A copy, or the same operation reported again, reveals nothing new.
        let pasted = Change::Copied {
            to: "/a/report.pdf".into(),
            info: info(),
        };
        let _ = board.on_event(finished(id(2), vec![pasted], &[]), now);
        let _ = board.on_event(finished(id(1), vec![made], &[]), now);
        assert_eq!(board.created().0, before + 1);
    }

    #[test]
    fn an_undo_reveals_nothing() {
        // Kept as it was before W-124: only extraction and compression
        // select what they made; an undo leaves the selection alone.
        let now = Instant::now();
        let mut board = OperationBoard::new();
        let _ = board.on_event(
            OpEvent::Started {
                id: id(1),
                request: Request::Compress {
                    sources: vec!["/a/x".into()],
                    archive: "/a/x.zip".into(),
                    format: rustphin_core::archive::Format::Zip,
                    level: rustphin_core::archive::Level::Normal,
                },
                undo: true,
            },
            now,
        );
        let restored = Change::Copied {
            to: "/a/x".into(),
            info: info(),
        };
        let _ = board.on_event(finished(id(1), vec![restored], &[]), now);
        assert_eq!(board.created().0, 0);
    }

    #[test]
    fn what_an_operation_left_out_stays_with_its_notice_only() {
        let now = Instant::now();
        let mut board = OperationBoard::new();
        let _ = board.on_event(started(id(1), copy("/b")), now);
        let follow_up = board.on_event(finished(id(1), Vec::new(), &["/a/secret"]), now);
        let problems = board.problems().unwrap();
        assert_eq!(
            problems.title,
            "Copying \u{201c}report.pdf\u{201d} to \u{201c}b\u{201d}"
        );
        assert_eq!(problems.entries.len(), 1);
        assert_eq!(problems.entries[0].path, PathBuf::from("/a/secret"));
        // Something was left out: an error, which stays until dismissed.
        assert!(board.notice().unwrap().is_error);
        assert_eq!(follow_up.expiry, None);

        // A later operation's problems replace them.
        let _ = board.on_event(started(id(2), copy("/c")), now);
        let _ = board.on_event(finished(id(2), Vec::new(), &["/a/one", "/a/two"]), now);
        let problems = board.problems().unwrap();
        assert_eq!(
            problems.title,
            "Copying \u{201c}report.pdf\u{201d} to \u{201c}c\u{201d}"
        );
        assert_eq!(problems.entries.len(), 2);

        // The next message takes them away, and so does dismissing.
        let _ = board.say("Copied to the clipboard.".to_owned(), false);
        assert!(board.problems().is_none());
        let _ = board.on_event(started(id(3), copy("/b")), now);
        let _ = board.on_event(finished(id(3), Vec::new(), &["/a/two"]), now);
        assert!(board.problems().is_some());
        board.dismiss();
        assert!(board.problems().is_none());
        assert!(board.notice().is_none());
    }

    #[test]
    fn a_finished_operation_without_a_notice_leaves_the_problems_shown() {
        let now = Instant::now();
        let mut board = OperationBoard::new();
        let _ = board.on_event(started(id(1), copy("/b")), now);
        let _ = board.on_event(finished(id(1), Vec::new(), &["/a/secret"]), now);
        // Creating succeeds silently, so it takes nothing away.
        let create = Request::CreateDir {
            parent: "/b".into(),
            name: "new".into(),
        };
        let _ = board.on_event(started(id(2), create), now);
        let _ = board.on_event(finished(id(2), Vec::new(), &[]), now);
        assert!(board.problems().is_some());
    }

    #[test]
    fn pasting_a_cut_clip_moves_it_once() {
        let mut board = OperationBoard::new();
        let cut = FileClip {
            paths: vec!["/a/report.pdf".into()],
            cut: true,
        };
        let serial = board.clip_serial();
        let _ = board.picked_up(cut.clone(), true);
        assert!(board.is_cut(Path::new("/a/report.pdf")));
        assert!(board.can_paste());
        assert!(board.clip_serial() > serial);

        let launch = board.paste(cut, "/b".into(), false);
        assert!(
            matches!(launch.request, Request::Move { ref into, .. } if into == Path::new("/b"))
        );
        assert!(!board.is_cut(Path::new("/a/report.pdf")));
        assert!(!board.can_paste());
    }

    #[test]
    fn the_tray_keeps_what_an_operation_left_out() {
        let paths = |names: &[&str]| names.iter().map(PathBuf::from).collect::<Vec<_>>();
        let mut board = OperationBoard::new();
        board.collect(paths(&["/a/x", "/b/dir"]));
        board.collect(paths(&["/a/x", "/c/z", "/b/here"]));
        assert_eq!(board.tray(), paths(&["/a/x", "/b/dir", "/c/z", "/b/here"]));

        let launch = board.empty_tray("/b".into(), false, false).unwrap();
        let taken = paths(&["/a/x", "/c/z"]);
        assert_eq!(
            launch.request,
            Request::Copy {
                sources: taken.clone(),
                into: "/b".into()
            },
            "what is there already does not go"
        );

        // Part of a folder was left out, and another entry refused.
        let now = Instant::now();
        let end = |board: &mut OperationBoard, taken: Vec<PathBuf>, event| {
            board.takes_tray(id(1), taken);
            let _ = board.on_event(started(id(1), copy("/x")), now);
            let _ = board.on_event(event, now);
        };
        let all = board.tray().to_vec();
        let left_out = finished(id(1), Vec::new(), &["/b/dir/deep", "/c/z"]);
        end(&mut board, all, left_out);
        assert_eq!(board.tray(), paths(&["/b/dir", "/c/z"]));

        let result = Finished::Refused("no".to_owned());
        end(&mut board, taken, OpEvent::Finished { id: id(1), result });
        assert_eq!(board.tray().len(), 2, "nothing went");
        board.put_back(Path::new("/c/z"));
        assert_eq!(board.tray(), paths(&["/b/dir"]));
        board.clear_tray();
        assert!(board.tray().is_empty() && board.empty_tray("/q".into(), true, false).is_none());
    }

    /// F-05: the refusal stayed after the next name was free.
    #[test]
    fn a_refusal_goes_when_the_next_operation_succeeds_quietly() {
        let now = Instant::now();
        let rename = || Request::Rename {
            path: "/a/x".into(),
            new_name: "y".into(),
        };
        let mut board = OperationBoard::new();
        let _ = board.on_event(started(id(1), rename()), now);
        let result = Finished::Refused("“y” already exists".to_owned());
        let _ = board.on_event(OpEvent::Finished { id: id(1), result }, now);
        assert!(board.notice().is_some());
        let _ = board.on_event(started(id(2), rename()), now);
        let _ = board.on_event(finished(id(2), Vec::new(), &[]), now);
        assert!(board.notice().is_none());
    }

    /// F-10: the last of them hid the others.
    #[test]
    fn each_saved_file_that_is_kept_is_named() {
        let mut board = OperationBoard::new();
        let _ = board.say("Something else.".to_owned(), true);
        board.say_kept("The settings are damaged.".to_owned());
        board.say_kept("The place groups are damaged.".to_owned());
        assert_eq!(
            board.notice().unwrap().text,
            "The settings are damaged. The place groups are damaged."
        );
    }

    /// F-14: the next paste said that the clipboard holds no files.
    #[test]
    fn a_refused_paste_gives_the_cut_files_back() {
        let cut = FileClip {
            paths: vec!["/a/docs".into()],
            cut: true,
        };
        let paste = |board: &mut OperationBoard, result| {
            let launch = board.paste(cut.clone(), "/a/docs".into(), false);
            board.moves_cut(id(1), cut.clone());
            let now = Instant::now();
            let _ = board.on_event(started(id(1), launch.request), now);
            let _ = board.on_event(OpEvent::Finished { id: id(1), result }, now);
        };
        let refused = || Finished::Refused("no".to_owned());

        let mut board = OperationBoard::new();
        paste(&mut board, refused());
        assert_eq!(board.take_refused_cut(), Some(cut.clone()));
        assert_eq!(board.take_refused_cut(), None, "once");

        paste(&mut board, Finished::Done(Outcome::default()));
        assert_eq!(board.take_refused_cut(), None, "it ran");

        // What another program copied since then stays.
        let launch = board.paste(cut.clone(), "/a/docs".into(), false);
        board.moves_cut(id(2), cut.clone());
        let _ = board.on_event(started(id(2), launch.request), Instant::now());
        let other = FileClip {
            paths: vec!["/other".into()],
            cut: false,
        };
        board.clip_read(Some(other), false);
        let result = refused();
        let _ = board.on_event(OpEvent::Finished { id: id(2), result }, Instant::now());
        assert_eq!(board.take_refused_cut(), None);
    }

    #[test]
    fn pasting_a_copied_clip_keeps_it_for_another_paste() {
        let mut board = OperationBoard::new();
        let copied = FileClip {
            paths: vec!["/a/report.pdf".into()],
            cut: false,
        };
        let _ = board.picked_up(copied.clone(), true);
        assert!(!board.is_cut(Path::new("/a/report.pdf")));

        let launch = board.paste(copied, "/b".into(), false);
        assert!(matches!(launch.request, Request::Copy { .. }));
        assert!(board.can_paste());
    }

    #[test]
    fn an_operation_is_shown_once_it_has_run_for_the_quiet_period() {
        let now = Instant::now();
        let mut board = OperationBoard::new();
        let follow_up = board.on_event(started(id(1), copy("/b")), now);
        assert_eq!(follow_up.redraw_after, Some(QUIET_PERIOD));
        assert_eq!(board.progress(now + QUIET_PERIOD / 2), None);
        let line = board.progress(now + QUIET_PERIOD).unwrap();
        assert_eq!(
            line.label,
            "Copying \u{201c}report.pdf\u{201d} to \u{201c}b\u{201d}"
        );
        assert_eq!(board.to_cancel(None), Some(id(1)));
    }

    fn progressed(id: OpId, bytes_done: u64, bytes_total: u64) -> OpEvent {
        OpEvent::Progress {
            id,
            progress: Progress {
                items_done: 1,
                items_total: 3,
                bytes_done,
                bytes_total,
                current: "/a/report.pdf".into(),
            },
        }
    }

    /// Feeds operation `id` `per_second` bytes in each of the `seconds`
    /// after `start`, ticking the board as the hub does.
    fn run_steadily(
        board: &mut OperationBoard,
        id: OpId,
        start: Instant,
        per_second: u64,
        seconds: u32,
    ) {
        let total = 100 * 1024 * 1024;
        let _ = board.on_event(progressed(id, 0, total), start);
        for second in 1..=seconds {
            let now = start + transfer::SAMPLE * second;
            let _ = board.on_event(progressed(id, per_second * u64::from(second), total), now);
            let _ = board.tick(now);
        }
    }

    #[test]
    fn the_board_asks_to_be_ticked_only_while_something_runs() {
        let now = Instant::now();
        let mut board = OperationBoard::new();
        assert_eq!(board.tick(now), None);

        let _ = board.on_event(started(id(1), copy("/b")), now);
        assert_eq!(board.tick(now), Some(transfer::SAMPLE));

        let _ = board.on_event(cancelled(id(1)), now);
        assert_eq!(board.tick(now), None);
    }

    /// W-286: the time of a pause counts neither for the speed nor for the
    /// time remaining.
    #[test]
    fn a_paused_copy_says_so_and_goes_on_at_the_speed_it_had() {
        const MIB: u64 = 1024 * 1024;
        let start = Instant::now();
        let mut board = OperationBoard::new();
        let _ = board.on_event(started(id(1), copy("/b")), start);
        run_steadily(&mut board, id(1), start, 10 * MIB, 5);
        let paused = start + transfer::SAMPLE * 5;
        let before = board.transfers(paused)[0].clone();
        assert_eq!(before.paused, Some(false));
        assert_eq!(board.toggle_pause(id(1), paused), Some(true));

        let later = paused + Duration::from_secs(600);
        let _ = board.tick(later);
        let line = board.progress(later).unwrap();
        assert_eq!(
            line.detail,
            "1 of 3 \u{b7} 50.0 MiB of 100.0 MiB \u{b7} Paused"
        );
        assert_eq!(line.paused, Some(true));
        assert_eq!(board.transfers(later)[0].pace, "Paused");

        assert_eq!(board.toggle_pause(id(1), later), Some(false));
        let _ = board.tick(later);
        assert_eq!(board.transfers(later)[0], before);
    }

    #[test]
    fn only_copies_and_moves_are_paused_all_together_or_one() {
        let now = Instant::now();
        let mut board = OperationBoard::new();
        let delete = Request::Delete {
            paths: vec!["/a/x".into()],
        };
        let _ = board.on_event(started(id(1), copy("/b")), now);
        let _ = board.on_event(started(id(2), delete), now);
        let _ = board.on_event(started(id(3), copy("/c")), now);
        assert_eq!(board.toggle_pause(id(2), now), None);
        assert_eq!(board.toggle_pause(id(9), now), None, "it is over");
        assert_eq!(board.to_toggle(), [id(1), id(3)]);
        let _ = board.toggle_pause(id(1), now);
        assert_eq!(board.to_toggle(), [id(3)], "the one that still runs");
        let _ = board.toggle_pause(id(3), now);
        assert_eq!(board.to_toggle(), [id(1), id(3)], "now to go on");
    }

    /// W-287.
    #[test]
    fn a_long_operation_is_news_once_and_a_short_or_stopped_one_is_not() {
        let now = Instant::now();
        let mut board = OperationBoard::new();
        let done = |id| OpEvent::Finished {
            id,
            result: Finished::Done(Outcome {
                completed: true,
                changes: vec![],
                skipped: vec![],
                bare: 0,
            }),
        };
        let mut ends = |event: OpEvent, after: Duration| {
            let _ = board.on_event(started(id(1), copy("/b")), now);
            let _ = board.on_event(event, now + after);
            (board.take_news(), board.take_news())
        };
        let (news, again) = ends(done(id(1)), LONG);
        assert!(news.unwrap().starts_with("Copied"));
        assert_eq!(again, None);
        assert_eq!(ends(done(id(1)), LONG / 2).0, None);
        assert_eq!(ends(cancelled(id(1)), LONG * 2).0, None);
        let refused = OpEvent::Finished {
            id: id(1),
            result: Finished::Refused("the disk is full".to_owned()),
        };
        assert!(
            ends(refused, Duration::ZERO)
                .0
                .unwrap()
                .contains("the disk is full")
        );
    }

    #[test]
    fn the_progress_line_tells_the_speed_and_then_the_time_remaining() {
        const MIB: u64 = 1024 * 1024;
        let now = Instant::now();
        let mut board = OperationBoard::new();
        let _ = board.on_event(started(id(1), copy("/b")), now);
        let _ = board.on_event(progressed(id(1), 0, 100 * MIB), now);
        let detail = |board: &OperationBoard, at| board.progress(at).unwrap().detail;
        assert_eq!(
            detail(&board, now + QUIET_PERIOD),
            "1 of 3 · 0 B of 100.0 MiB"
        );

        run_steadily(&mut board, id(1), now, 10 * MIB, 1);
        assert_eq!(
            detail(&board, now + transfer::SAMPLE),
            "1 of 3 · 10.0 MiB of 100.0 MiB · 10.0 MiB/s"
        );

        run_steadily(&mut board, id(1), now, 10 * MIB, 3);
        assert_eq!(
            detail(&board, now + transfer::SAMPLE * 3),
            "1 of 3 · 30.0 MiB of 100.0 MiB · 10.0 MiB/s · about 7 s left"
        );
    }

    #[test]
    fn a_tick_without_progress_slows_the_speed_shown() {
        const MIB: u64 = 1024 * 1024;
        let now = Instant::now();
        let mut board = OperationBoard::new();
        let _ = board.on_event(started(id(1), copy("/b")), now);
        run_steadily(&mut board, id(1), now, 10 * MIB, 3);

        let later = now + transfer::SAMPLE * 4;
        let _ = board.tick(later);
        assert_eq!(
            board.progress(later).unwrap().detail,
            "1 of 3 · 30.0 MiB of 100.0 MiB · 7.0 MiB/s · about 10 s left"
        );
    }

    #[test]
    fn every_operation_shown_has_its_own_card_until_it_ends() {
        const MIB: u64 = 1024 * 1024;
        let now = Instant::now();
        let mut board = OperationBoard::new();
        let _ = board.on_event(started(id(1), copy("/b")), now);
        let _ = board.on_event(started(id(2), copy("/c")), now);
        run_steadily(&mut board, id(1), now, 10 * MIB, 4);
        run_steadily(&mut board, id(2), now, 20 * MIB, 4);
        let later = now + transfer::SAMPLE * 4;

        let cards = board.transfers(later);
        assert_eq!(cards.len(), 2);
        assert_eq!(
            cards[0],
            Card {
                id: "1".to_owned(),
                label: "Copying \u{201c}report.pdf\u{201d} to \u{201c}b\u{201d}".to_owned(),
                icon: "copy".to_owned(),
                fraction: 0.4,
                done: "1 of 3 items · 40.0 MiB of 100.0 MiB".to_owned(),
                pace: "10.0 MiB/s · about 6 s left".to_owned(),
                current: "/a/report.pdf".to_owned(),
                graph: transfer::Graph {
                    points: vec![1.; 4],
                    peak: "Peak 10.0 MiB/s".to_owned(),
                    span: transfer::GRAPH_SAMPLES,
                },
                paused: Some(false),
            }
        );
        assert_eq!(cards[1].id, "2");
        assert_eq!(cards[1].pace, "20.0 MiB/s · about 1 s left");

        let _ = board.on_event(cancelled(id(1)), later);
        let cards = board.transfers(later);
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].id, "2");
    }

    #[test]
    fn an_operation_gets_a_card_only_after_the_quiet_period() {
        let now = Instant::now();
        let mut board = OperationBoard::new();
        let _ = board.on_event(started(id(1), copy("/b")), now);
        assert_eq!(board.transfers(now + QUIET_PERIOD / 2), Vec::new());

        let cards = board.transfers(now + QUIET_PERIOD);
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].fraction, -1.);
        assert_eq!(cards[0].current, "Preparing…");
        assert_eq!(cards[0].pace, "");
    }

    #[test]
    fn trashing_asks_first_when_set_to_and_deletes_for_good_as_administrator() {
        let mut board = OperationBoard::new();
        let paths = || vec![PathBuf::from("/a/old")];
        let listed = || vec![Listed::default()];

        let launch = board.trash(paths(), listed(), false, false).unwrap();
        assert!(matches!(launch.request, Request::Trash { .. }));

        assert!(board.trash(paths(), listed(), true, false).is_none());
        let reply = board.answer(Answer::Accept, false, None);
        assert!(matches!(
            reply,
            Some(Reply::Start(Launch {
                request: Request::Trash { .. },
                ..
            }))
        ));

        assert!(board.trash(paths(), listed(), false, true).is_none());
        let reply = board.answer(Answer::Accept, false, None);
        assert!(matches!(
            reply,
            Some(Reply::Start(Launch {
                request: Request::Delete { .. },
                ..
            }))
        ));
    }

    #[test]
    fn what_a_window_acting_as_administrator_asks_for_runs_as_administrator() {
        let mut board = OperationBoard::new();
        let paths = || vec![PathBuf::from("/etc/old")];
        let listed = || vec![Listed::default()];
        let started = |reply| match reply {
            Some(Reply::Start(launch)) => launch.admin,
            other => panic!("expected a start, got {other:?}"),
        };

        // Delete, asked first: the answer keeps the window's rights.
        assert!(board.trash(paths(), listed(), false, true).is_none());
        assert!(started(board.answer(Answer::Accept, false, None)));
        board.delete(paths(), listed(), true);
        assert!(started(board.answer(Answer::Accept, false, None)));
        board.delete(paths(), listed(), false);
        assert!(!started(board.answer(Answer::Accept, false, None)));

        // A drop and a paste.
        assert!(board.drop_files(paths(), "/b".into(), true, true).admin);
        assert!(!board.drop_files(paths(), "/b".into(), false, false).admin);
        let clip = || FileClip {
            paths: paths(),
            cut: false,
        };
        assert!(board.paste(clip(), "/b".into(), true).admin);
        assert!(!board.paste(clip(), "/b".into(), false).admin);

        // The trash is the user's own: moving there and emptying it never
        // run as administrator.
        assert!(!board.trash(paths(), listed(), false, false).unwrap().admin);
        assert!(board.trash(paths(), listed(), true, false).is_none());
        assert!(!started(board.answer(Answer::Accept, false, None)));
    }

    #[test]
    fn emptying_the_trash_is_described_as_such() {
        let now = Instant::now();
        let mut board = OperationBoard::new();
        let TrashEmptying::Start(launch) = board.empty_trash(1, vec!["/t/files/x".into()], false)
        else {
            panic!("expected to start");
        };
        board.describe(id(5), launch.words.unwrap());
        let _ = board.on_event(started(id(5), launch.request), now);
        assert_eq!(
            board.progress(now + QUIET_PERIOD).unwrap().label,
            "Emptying the trash"
        );

        assert!(matches!(
            board.empty_trash(0, Vec::new(), true),
            TrashEmptying::Said(Some(_))
        ));
        assert_eq!(
            notice(&board).as_deref(),
            Some("The trash is already empty.")
        );
    }

    #[test]
    fn administrator_operations_are_told_apart_and_counted() {
        let now = Instant::now();
        let mut board = OperationBoard::new();
        let admin = OpId::from_u64(admin_first_id(1));
        assert!(is_admin(admin));
        assert!(!is_admin(id(7)));

        let _ = board.on_event(started(id(7), copy("/b")), now);
        let _ = board.on_event(finished(id(7), Vec::new(), &[]), now);
        assert_eq!(board.admin_changes(), 0);
        let _ = board.on_event(started(admin, copy("/root")), now);
        let _ = board.on_event(finished(admin, Vec::new(), &[]), now);
        assert_eq!(board.admin_changes(), 1);
    }

    fn failed(id: OpId) -> OpEvent {
        OpEvent::Failed {
            id,
            path: "/a/report.pdf".into(),
            message: "Permission denied".to_owned(),
        }
    }

    fn password(id: OpId) -> OpEvent {
        OpEvent::Password {
            id,
            archive: "/a/locked.zip".into(),
            wrong: false,
        }
    }

    fn started_request(reply: Option<Reply>) -> Option<Request> {
        match reply {
            Some(Reply::Start(launch)) => Some(launch.request),
            _ => None,
        }
    }

    fn recovery(reply: Option<Reply>) -> Option<(OpId, Recovery)> {
        match reply {
            Some(Reply::Recover(asker, recovery)) => Some((asker, recovery)),
            _ => None,
        }
    }

    fn asked_failure(board: &mut OperationBoard) {
        let now = Instant::now();
        let _ = board.on_event(started(id(4), copy("/b")), now);
        let _ = board.on_event(failed(id(4)), now);
    }

    #[test]
    fn a_failure_answered_accept_is_tried_again() {
        let mut board = OperationBoard::new();
        asked_failure(&mut board);
        let reply = board.answer(Answer::Accept, false, None);
        assert_eq!(recovery(reply), Some((id(4), Recovery::Retry)));
    }

    #[test]
    fn a_failure_answered_skip_leaves_the_entry_out() {
        let mut board = OperationBoard::new();
        asked_failure(&mut board);
        let reply = board.answer(Answer::Skip, false, None);
        assert_eq!(recovery(reply), Some((id(4), Recovery::Skip)));
    }

    #[test]
    fn a_failure_answered_anything_else_stops_the_operation() {
        for answer in [Answer::Cancel, Answer::Replace, Answer::Copy] {
            let mut board = OperationBoard::new();
            asked_failure(&mut board);
            let reply = board.answer(answer, false, None);
            assert_eq!(
                recovery(reply),
                Some((id(4), Recovery::Cancel)),
                "{answer:?}"
            );
        }
    }

    #[test]
    fn a_password_given_goes_to_its_operation() {
        let mut board = OperationBoard::new();
        let _ = board.on_event(password(id(6)), Instant::now());
        let reply = board.answer(Answer::Accept, false, Some("secret".to_owned()));
        assert!(
            matches!(reply, Some(Reply::Password(asker, Some(ref given))) if asker == id(6) && given == "secret"),
            "{reply:?}"
        );
    }

    #[test]
    fn a_declined_password_question_sends_none() {
        let mut board = OperationBoard::new();
        let _ = board.on_event(password(id(6)), Instant::now());
        let reply = board.answer(Answer::Cancel, false, Some("typed".to_owned()));
        assert!(
            matches!(reply, Some(Reply::Password(asker, None)) if asker == id(6)),
            "{reply:?}"
        );
    }

    #[test]
    fn deleting_always_asks_first_and_starts_only_on_accept() {
        let mut board = OperationBoard::new();
        board.delete(vec!["/a/old".into()], vec![Listed::default()], false);
        assert!(title(&board).is_some(), "asked");
        assert_eq!(
            started_request(board.answer(Answer::Accept, false, None)),
            Some(Request::Delete {
                paths: vec!["/a/old".into()]
            })
        );
        board.delete(Vec::new(), Vec::new(), false);
        assert_eq!(title(&board), None, "nothing to delete, nothing asked");
    }

    #[test]
    fn a_confirmation_answered_other_than_accept_starts_nothing() {
        let paths = || vec![PathBuf::from("/a/old")];
        let listed = || vec![Listed::default()];
        for answer in [Answer::Cancel, Answer::Skip, Answer::Copy, Answer::Replace] {
            let mut board = OperationBoard::new();
            board.delete(paths(), listed(), false);
            assert!(
                board.answer(answer, false, None).is_none(),
                "delete {answer:?}"
            );
            assert!(board.trash(paths(), listed(), true, false).is_none());
            assert!(
                board.answer(answer, false, None).is_none(),
                "trash {answer:?}"
            );
            assert!(matches!(
                board.empty_trash(1, paths(), true),
                TrashEmptying::Asked
            ));
            assert!(
                board.answer(answer, false, None).is_none(),
                "empty {answer:?}"
            );
            assert_eq!(title(&board), None, "each question was taken away");
        }
    }

    #[test]
    fn emptying_the_trash_starts_when_accepted() {
        let mut board = OperationBoard::new();
        let _ = board.empty_trash(1, vec!["/t/files/x".into()], true);
        let Some(Reply::Start(launch)) = board.answer(Answer::Accept, false, None) else {
            panic!("not started");
        };
        assert_eq!(
            launch.request,
            Request::Delete {
                paths: vec!["/t/files/x".into()]
            }
        );
        assert_eq!(launch.words.unwrap().label, "Emptying the trash");
    }

    #[test]
    fn a_drop_with_a_known_choice_starts_at_once() {
        let sources = || vec![PathBuf::from("/a/report.pdf")];
        let board = OperationBoard::new();
        let copied = board.drop_files(sources(), "/b".into(), true, false);
        assert_eq!(
            copied.request,
            Request::Copy {
                sources: sources(),
                into: "/b".into()
            }
        );
        let moved = board.drop_files(sources(), "/b".into(), false, false);
        assert_eq!(
            moved.request,
            Request::Move {
                sources: sources(),
                into: "/b".into()
            }
        );
        assert_eq!(title(&board), None);
    }

    #[test]
    fn progress_goes_to_its_own_operation() {
        let now = Instant::now();
        let mut board = OperationBoard::new();
        let _ = board.on_event(started(id(1), copy("/b")), now);
        let _ = board.on_event(started(id(2), copy("/c")), now);
        let _ = board.on_event(
            OpEvent::Progress {
                id: id(2),
                progress: Progress {
                    items_done: 3,
                    items_total: 9,
                    ..Progress::default()
                },
            },
            now,
        );
        // The oldest is shown, and it has made no progress.
        let line = board.progress(now + QUIET_PERIOD).unwrap();
        assert_eq!(line.detail, "0 of 0");
        assert_eq!(board.running_count(), 2);
    }

    #[test]
    fn an_operation_that_left_nothing_out_shows_no_problems() {
        let now = Instant::now();
        let mut board = OperationBoard::new();
        let _ = board.on_event(started(id(1), copy("/b")), now);
        let _ = board.on_event(finished(id(1), Vec::new(), &[]), now);
        assert!(board.notice().is_some());
        assert!(board.problems().is_none());
    }

    #[test]
    fn nothing_to_undo_is_said_and_goes() {
        let mut board = OperationBoard::new();
        let expiry = board.nothing_to_undo().unwrap();
        assert_eq!(notice(&board).as_deref(), Some("There is nothing to undo."));
        board.expire(expiry);
        assert_eq!(notice(&board), None);
    }

    #[test]
    fn each_administrator_run_numbers_its_operations_apart() {
        let first = admin_first_id(0);
        let second = admin_first_id(1);
        assert!(is_admin(OpId::from_u64(first)));
        assert_eq!(second - first, 1 << 40);
    }

    #[test]
    fn reading_the_clipboard_says_whether_it_changed() {
        let mut board = OperationBoard::new();
        let clip = FileClip {
            paths: vec!["/a/report.pdf".into()],
            cut: true,
        };
        let serial = board.clip_serial();
        assert!(!board.clip_read(None, false), "nothing, as before");
        assert_eq!(board.clip_serial(), serial);
        assert!(board.clip_read(Some(clip.clone()), false));
        assert!(board.is_cut(Path::new("/a/report.pdf")));
        assert!(!board.clip_read(Some(clip), false), "the same clip again");
        assert!(board.clip_read(None, false));
        assert!(!board.can_paste());
        // A picture can be pasted, but no link leads to it.
        assert!(board.clip_read(None, true));
        assert!(!board.clip_read(None, true));
        assert!(board.can_paste() && !board.can_link());
    }

    #[test]
    fn only_the_cut_entries_themselves_are_cut() {
        let mut board = OperationBoard::new();
        let _ = board.clip_read(
            Some(FileClip {
                paths: vec!["/a/report.pdf".into()],
                cut: true,
            }),
            false,
        );
        assert!(board.is_cut(Path::new("/a/report.pdf")));
        // Same folder, another name; same name, another folder.
        assert!(!board.is_cut(Path::new("/a/other.pdf")));
        assert!(!board.is_cut(Path::new("/b/report.pdf")));
    }

    #[test]
    fn the_question_names_what_its_operation_does() {
        let now = Instant::now();
        let mut board = OperationBoard::new();
        let moving = Request::Move {
            sources: vec!["/a/report.pdf".into()],
            into: "/b".into(),
        };
        let _ = board.on_event(started(id(1), copy("/c")), now);
        let _ = board.on_event(started(id(2), moving), now);
        let _ = board.on_event(failed(id(2)), now);
        // The failing operation's own verb, not the oldest running one's.
        assert_eq!(
            title(&board).as_deref(),
            Some("Couldn't move \u{201c}report.pdf\u{201d}")
        );
    }
}
