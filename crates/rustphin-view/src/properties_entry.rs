//! One entry's Properties window as both interfaces show it (W-114f, W-170,
//! W-173f), free of any toolkit: the facts read, the folder's size as it is
//! measured, the access and group the user picks until Apply, the four
//! checksums and the pasted one, and everything the window draws as one
//! [`View`]. The interfaces read the entry, measure the folder and
//! calculate the checksums on their own threads and hand the results here.

use std::{
    io,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use jiff::tz::TimeZone;
use rustphin_core::{combine_mode, display_name, ops::Request, with_bit};
use rustphin_platform::{
    checksum::Algorithm,
    properties::{Facts, FolderSize, Group, Kind, Picture},
    uri::{file_uri, percent_encode},
};

use crate::{
    properties::{
        PERMISSION_CLASSES, SizeLine, bit, first_size, permissions, size_text, time_text,
    },
    properties_window::{
        self as window, ACCESS_CHOICES, ALGORITHMS, Pasted, Row, Section, Verdict, access,
        algorithm_name, pending_note, progress_text, runs, size_rows, verdict, with_access,
        with_runs,
    },
};

/// Where one checksum stands.
#[derive(Debug, Default)]
pub enum Sum {
    /// Not asked for.
    #[default]
    Idle,
    /// Being calculated: bytes read so far, and its stop.
    Running(Arc<AtomicU64>, Arc<AtomicBool>),
    /// The result, in lowercase hexadecimal.
    Done(String),
    /// Why it failed.
    Failed(String),
}

/// A checksum to calculate on another thread: which, and its counter and
/// stop, which [`EntryProperties`] watches.
#[derive(Debug, Clone)]
pub struct Calculation {
    /// Its place in [`ALGORITHMS`].
    pub at: usize,
    /// The checksum.
    pub algorithm: Algorithm,
    /// Bytes read so far.
    pub done: Arc<AtomicU64>,
    /// Set to stop it.
    pub stop: Arc<AtomicBool>,
}

/// What reading the entry found, with what the interface knows of its type.
#[derive(Debug, Clone)]
pub struct Read {
    /// The entry's facts.
    pub facts: Facts,
    /// Whether it is a folder, or a link to one.
    pub folder: bool,
    /// Its type.
    pub mime: String,
    /// The type shown: "PNG image", "Symbolic link".
    pub kind: String,
    /// A picture's header.
    pub picture: Option<Picture>,
    /// The user's groups.
    pub groups: Vec<Group>,
}

/// The application a file opens with, as the interface names and draws it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpensWith {
    /// Its name.
    pub name: String,
    /// Its icon, as the interface reaches it (a `file:` URI, a path).
    pub icon: String,
}

/// One entry's Properties.
#[derive(Debug)]
pub struct EntryProperties {
    path: PathBuf,
    read: Read,
    size: SizeLine,
    mode: u32,
    original: u32,
    group: u32,
    original_group: u32,
    /// The change is for everything in the folder too (W-289).
    inside: bool,
    sums: [Sum; 4],
    pasted: String,
    /// The calculation the pasted text started, stopped if the text turns
    /// into another kind (typing passes through 32 and 40 digits).
    started_by_paste: Option<usize>,
    cancel: Arc<AtomicBool>,
    seen: Arc<AtomicU64>,
}

impl EntryProperties {
    /// The Properties of the entry at `path`, as `read` found it.
    pub fn new(path: PathBuf, read: Read) -> Self {
        Self {
            path,
            size: first_size(&read.facts),
            mode: read.facts.mode,
            original: read.facts.mode,
            group: read.facts.group_id,
            original_group: read.facts.group_id,
            inside: false,
            read,
            sums: Default::default(),
            pasted: String::new(),
            started_by_paste: None,
            cancel: Arc::new(AtomicBool::new(false)),
            seen: Arc::new(AtomicU64::new(0)),
        }
    }

    /// The entry.
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// Whether the entry is a folder, or a link to one.
    pub fn folder(&self) -> bool {
        self.read.folder
    }

    /// Its type.
    pub fn mime(&self) -> &str {
        &self.read.mime
    }

    /// The folder to measure, with the stop and the counter of what was
    /// found; `None` unless the entry is a folder itself (not a link).
    pub fn to_measure(&self) -> Option<(PathBuf, Arc<AtomicBool>, Arc<AtomicU64>)> {
        (self.read.folder && self.read.facts.kind == Kind::Directory).then(|| {
            (
                self.path.clone(),
                Arc::clone(&self.cancel),
                Arc::clone(&self.seen),
            )
        })
    }

    /// The folder's measured size; nothing changes when it was stopped.
    pub fn measured(&mut self, measured: io::Result<FolderSize>) {
        self.size = match measured {
            Ok(size) if !size.cancelled => SizeLine::Folder {
                bytes: size.bytes,
                unreadable: size.unreadable,
                items: size.items,
            },
            Ok(_) => return,
            Err(error) => SizeLine::Failed(format!("Could not measure: {error}.")),
        };
    }

    /// Whether something is measured or calculated, so that its progress
    /// is shown again.
    pub fn busy(&self) -> bool {
        self.size == SizeLine::Calculating
            || self.sums.iter().any(|sum| matches!(sum, Sum::Running(..)))
    }

    /// Class `class` (0 owner, 1 group, 2 others) may do the access choice
    /// at `index` of [`ACCESS_CHOICES`].
    pub fn choose_access(&mut self, class: u8, index: usize) {
        if let (true, Some(&choice)) = (class <= 2, ACCESS_CHOICES.get(index)) {
            self.mode = with_access(self.mode, class, choice, self.read.folder);
        }
    }

    /// Allow running the file as a program, or not.
    pub fn set_runs(&mut self, on: bool) {
        self.mode = with_runs(self.mode, on);
    }

    /// One box of Advanced: class `class` may read, write or run (`which`
    /// 0, 1, 2).
    pub fn set_bit(&mut self, class: u8, which: u8, on: bool) {
        if class <= 2 && which <= 2 {
            self.mode = with_bit(self.mode, bit(class, which), on);
        }
    }

    /// The group at `index` of the user's groups.
    pub fn choose_group(&mut self, index: usize) {
        if let Some(group) = self.read.groups.get(index) {
            self.group = group.id;
        }
    }

    /// Everything in the folder gets the same permissions, or not.
    pub fn set_inside(&mut self, on: bool) {
        self.inside = on && self.read.facts.kind == Kind::Directory;
    }

    /// Whether changes wait for Apply.
    pub fn dirty(&self) -> bool {
        self.mode_waits() || self.group != self.original_group
    }

    fn mode_waits(&self) -> bool {
        let editable = permissions(&self.read.facts, self.mode).editable;
        editable && (self.inside || self.mode != self.original)
    }

    /// Apply: the requests that make the changes, for the operation engine
    /// (D-011); the changes then count as made.
    pub fn apply(&mut self) -> Vec<Request> {
        if !self.dirty() {
            return Vec::new();
        }
        let mut requests = Vec::new();
        let inside = std::mem::take(&mut self.inside);
        if inside || self.mode != self.original {
            let mode = combine_mode(self.mode, self.original);
            requests.push(Request::SetMode {
                path: self.path.clone(),
                mode,
                inside,
            });
            self.original = mode;
            self.mode = mode;
        }
        if self.group != self.original_group {
            requests.push(Request::SetGroup {
                path: self.path.clone(),
                group: self.group,
                inside,
            });
            self.original_group = self.group;
        }
        requests
    }

    /// Calculate: the checksum at `at` starts, unless it runs already.
    pub fn calculate(&mut self, at: usize) -> Option<Calculation> {
        let algorithm = *ALGORITHMS.get(at)?;
        if matches!(self.sums[at], Sum::Running(..)) {
            return None;
        }
        let done = Arc::new(AtomicU64::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        self.sums[at] = Sum::Running(Arc::clone(&done), Arc::clone(&stop));
        Some(Calculation {
            at,
            algorithm,
            done,
            stop,
        })
    }

    /// The checksum at `at` was calculated (`None`: it was stopped).
    pub fn calculated(&mut self, at: usize, result: io::Result<Option<String>>) {
        // A stop already put the slot back.
        if !matches!(self.sums.get(at), Some(Sum::Running(..))) {
            return;
        }
        self.sums[at] = match result {
            Ok(Some(sum)) => Sum::Done(sum),
            Ok(None) => Sum::Idle,
            Err(error) => Sum::Failed(format!("Could not read the file: {error}.")),
        };
    }

    /// Stop: the checksum at `at` stops and is forgotten.
    pub fn stop_sum(&mut self, at: usize) {
        let Some(sum) = self.sums.get_mut(at) else {
            return;
        };
        if let Sum::Running(_, stop) = sum {
            stop.store(true, Ordering::Relaxed);
        }
        *sum = Sum::Idle;
    }

    /// The text of "Check a download": a checksum Rustphin knows starts its
    /// calculation, unless it is known already; one the text started
    /// before stops when the text turns into another kind.
    pub fn paste(&mut self, text: &str) -> Option<Calculation> {
        let wanted = match window::pasted(text) {
            Pasted::Sum(algorithm, _) => ALGORITHMS.iter().position(|a| *a == algorithm),
            _ => None,
        };
        text.clone_into(&mut self.pasted);
        if let Some(earlier) = self
            .started_by_paste
            .filter(|earlier| Some(*earlier) != wanted)
        {
            self.started_by_paste = None;
            if matches!(self.sums[earlier], Sum::Running(..)) {
                self.stop_sum(earlier);
            }
        }
        let at = wanted.filter(|at| matches!(self.sums[*at], Sum::Idle | Sum::Failed(_)))?;
        self.started_by_paste = Some(at);
        self.calculate(at)
    }

    /// The window closes: the measurement and every calculation stop.
    pub fn close(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        for at in 0..self.sums.len() {
            self.stop_sum(at);
        }
    }

    /// Everything the window shows, as it is now.
    pub fn view(&self, opens_with: Option<OpensWith>, zone: &TimeZone) -> View {
        let facts = &self.read.facts;
        let folder = self.read.folder;
        let tabs = window::tabs(facts, folder)
            .into_iter()
            .map(|tab| TabView {
                id: format!("{tab:?}"),
                label: tab.label(),
                icon: tab.icon(),
            })
            .collect();
        let size = size_text(&self.size, self.seen.load(Ordering::Relaxed));
        let dates = [
            ("Created", facts.created),
            ("Modified", facts.modified),
            ("Accessed", facts.accessed),
        ]
        .into_iter()
        .map(|(label, time)| Dated {
            label,
            value: time_text(time, zone),
        })
        .collect();
        let parent = self.path.parent().map(PathBuf::from).unwrap_or_default();
        let shown = permissions(facts, self.mode);
        let classes = (0..3u8)
            .map(|class| {
                let chosen = access(self.mode, class, folder);
                let who = match class {
                    0 => facts.owner.clone(),
                    1 => self
                        .read
                        .groups
                        .iter()
                        .find(|group| group.id == self.group)
                        .map_or_else(|| facts.group.clone(), |group| group.name.clone()),
                    _ => String::new(),
                };
                let at = usize::from(class);
                ClassView {
                    name: PERMISSION_CLASSES[at],
                    who,
                    choice: ACCESS_CHOICES
                        .iter()
                        .position(|c| *c == chosen)
                        .map_or(-1, |at| at as i64),
                    custom: chosen.label(folder),
                    changed: access(self.original, class, folder) != chosen,
                    bits: shown.classes[at].bits,
                }
            })
            .collect();
        // The group list: the user's groups, with the file's own first when
        // the user is not in it.
        let mut groups: Vec<String> = self.read.groups.iter().map(|g| g.name.clone()).collect();
        let group_index = self.read.groups.iter().position(|g| g.id == self.group);
        let group_editable = facts.owned_by_user && group_index.is_some() && shown.editable;
        if group_index.is_none() {
            groups.insert(0, facts.group.clone());
        }
        let pasted = window::pasted(&self.pasted);
        let sums = ALGORITHMS
            .iter()
            .zip(&self.sums)
            .map(|(algorithm, sum)| {
                let (state, value, fraction) = match sum {
                    Sum::Idle => (SumState::Idle, String::new(), 0.),
                    Sum::Running(done, _) => {
                        let done = done.load(Ordering::Relaxed);
                        let total = facts.size.unwrap_or(0);
                        let fraction = if total == 0 {
                            0.
                        } else {
                            done as f64 / total as f64
                        };
                        (
                            SumState::Running,
                            progress_text(done, total),
                            fraction.min(1.),
                        )
                    }
                    Sum::Done(sum) => (SumState::Done, sum.clone(), 1.),
                    Sum::Failed(why) => (SumState::Failed, why.clone(), 0.),
                };
                SumView {
                    name: algorithm_name(*algorithm),
                    state,
                    value,
                    fraction,
                }
            })
            .collect();
        let calculated =
            match &pasted {
                Pasted::Sum(algorithm, _) => ALGORITHMS
                    .iter()
                    .position(|a| a == algorithm)
                    .and_then(|at| match &self.sums[at] {
                        Sum::Done(sum) => Some(sum.as_str()),
                        _ => None,
                    }),
                _ => None,
            };
        let target = facts
            .target
            .as_ref()
            .map(|target| display_name(target.as_os_str().as_encoded_bytes()).into_owned());
        let details = window::details(
            self.read.picture.as_ref(),
            &self.read.kind,
            &self.read.mime,
            facts.size,
            &time_text(facts.modified, zone),
            target.as_deref(),
        );
        let mode_changed = self.mode_waits();
        let group_changed = self.group != self.original_group;
        View {
            tabs,
            folder,
            opens_with: opens_with.filter(|_| !folder),
            location: display_name(parent.as_os_str().as_encoded_bytes()).into_owned(),
            location_uri: file_uri(&parent),
            name_key: self
                .path
                .file_name()
                .map(|name| percent_encode(name.as_encoded_bytes()))
                .unwrap_or_default(),
            size: size_rows(&size, facts),
            dates,
            points_to: target.unwrap_or_default(),
            access: AccessView {
                classes,
                choices: ACCESS_CHOICES
                    .iter()
                    .map(|choice| choice.label(folder))
                    .collect(),
                runs: runs(self.mode),
                runs_shown: facts.kind == Kind::File,
                inside: (facts.kind == Kind::Directory).then_some(self.inside),
                runs_changed: runs(self.mode) != runs(self.original),
                words: shown.words,
                editable: shown.editable,
                note: shown.note,
            },
            owner: facts.owner.clone(),
            owner_note: if facts.owned_by_user {
                "Only an administrator can give it to another user."
            } else {
                "Only its owner or an administrator can change its group."
            },
            groups,
            group_index: group_index.map_or(0, |at| at as i64),
            group_editable,
            group_changed,
            pending: pending_note(mode_changed, group_changed),
            dirty: mode_changed || group_changed,
            sums,
            verdict: verdict(&pasted, calculated),
            details,
        }
    }
}

/// Everything the Properties window shows.
#[derive(Debug, Clone, PartialEq)]
pub struct View {
    /// The tabs the entry has.
    pub tabs: Vec<TabView>,
    /// Whether it is a folder, or a link to one.
    pub folder: bool,
    /// The application a file opens with; `None` for a folder or a type
    /// with none.
    pub opens_with: Option<OpensWith>,
    /// The folder holding it, for display.
    pub location: String,
    /// That folder's `file:` URI.
    pub location_uri: String,
    /// Its name, percent-encoded, to select it there.
    pub name_key: String,
    /// General's Size section.
    pub size: Vec<Row>,
    /// Created, Modified, Accessed.
    pub dates: Vec<Dated>,
    /// A link's target, for display; empty for anything else.
    pub points_to: String,
    /// The Permissions tab's Access section.
    pub access: AccessView,
    /// The owner's name.
    pub owner: String,
    /// What changing the owner takes.
    pub owner_note: &'static str,
    /// The groups offered.
    pub groups: Vec<String>,
    /// The chosen group's place among them.
    pub group_index: i64,
    /// Whether the group may be changed.
    pub group_editable: bool,
    /// Whether the group changed since Apply.
    pub group_changed: bool,
    /// How many changes wait for Apply, or nothing.
    pub pending: String,
    /// Whether changes wait for Apply.
    pub dirty: bool,
    /// The four checksums, in [`ALGORITHMS`]' order.
    pub sums: Vec<SumView>,
    /// How the pasted checksum compares.
    pub verdict: Option<Verdict>,
    /// The Details tab's sections.
    pub details: Vec<Section>,
}

/// A tab of the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabView {
    /// Its name in the program: "General".
    pub id: String,
    /// Its words.
    pub label: &'static str,
    /// Its Lucide icon.
    pub icon: &'static str,
}

/// A date of the entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dated {
    /// "Created", "Modified", "Accessed".
    pub label: &'static str,
    /// The date and time, or that it is not known.
    pub value: String,
}

/// The Access section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessView {
    /// Owner, Group, Others.
    pub classes: Vec<ClassView>,
    /// The drop-down's choices.
    pub choices: Vec<&'static str>,
    /// Whether the file may be run as a program.
    pub runs: bool,
    /// Whether that box is offered (files only).
    pub runs_shown: bool,
    /// Whether everything in the folder gets the same; `None` for no folder.
    pub inside: Option<bool>,
    /// Whether that box changed since Apply.
    pub runs_changed: bool,
    /// The permissions in words.
    pub words: String,
    /// Whether the user may change them.
    pub editable: bool,
    /// Why not, or what else to know.
    pub note: String,
}

/// What one class of users may do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassView {
    /// "Owner", "Group", "Others".
    pub name: &'static str,
    /// The owner's or the group's name; empty for others.
    pub who: String,
    /// The choice's place in the drop-down; -1 for a custom one.
    pub choice: i64,
    /// The choice in words, custom ones too.
    pub custom: &'static str,
    /// Whether it changed since Apply.
    pub changed: bool,
    /// Read, write, run (or enter).
    pub bits: [bool; 3],
}

/// Where a checksum stands, as the window shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SumState {
    /// Not asked for: Calculate.
    Idle,
    /// Being calculated: its progress and Stop.
    Running,
    /// Known: its value and Copy.
    Done,
    /// Failed: why, and Try again.
    Failed,
}

/// One checksum's line.
#[derive(Debug, Clone, PartialEq)]
pub struct SumView {
    /// "SHA256".
    pub name: &'static str,
    /// Where it stands.
    pub state: SumState,
    /// Its value, its progress in words or why it failed.
    pub value: String,
    /// How far it is, 0 to 1.
    pub fraction: f64,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn facts(kind: Kind, mode: u32) -> Facts {
        Facts {
            kind,
            target: None,
            size: Some(1_000),
            modified: None,
            accessed: None,
            created: None,
            mode,
            owner: "alex".to_owned(),
            group: "alex".to_owned(),
            group_id: 1000,
            owned_by_user: true,
            on_disk: None,
        }
    }

    fn entry(kind: Kind, mode: u32) -> EntryProperties {
        EntryProperties::new(
            PathBuf::from("/home/alex/notes.txt"),
            Read {
                facts: facts(kind, mode),
                folder: kind == Kind::Directory,
                mime: "text/plain".to_owned(),
                kind: "Plain text document".to_owned(),
                picture: None,
                groups: vec![
                    Group {
                        id: 1000,
                        name: "alex".to_owned(),
                    },
                    Group {
                        id: 998,
                        name: "wheel".to_owned(),
                    },
                ],
            },
        )
    }

    #[test]
    fn changes_wait_for_apply_which_asks_the_engine_for_them() {
        let mut props = entry(Kind::File, 0o100_644);
        assert!(!props.dirty());
        props.choose_access(2, 2);
        props.choose_group(1);
        let view = props.view(None, &TimeZone::UTC);
        assert!(view.dirty);
        assert_eq!(view.pending, pending_note(true, true));
        assert!(view.group_changed && view.access.classes[2].changed);
        let requests = props.apply();
        assert_eq!(
            requests,
            vec![
                Request::SetMode {
                    path: PathBuf::from("/home/alex/notes.txt"),
                    mode: 0o640,
                    inside: false,
                },
                Request::SetGroup {
                    path: PathBuf::from("/home/alex/notes.txt"),
                    group: 998,
                    inside: false,
                },
            ]
        );
        assert!(!props.dirty(), "applied changes no longer wait");
        assert!(props.apply().is_empty());
    }

    /// W-289: ticked, it waits for Apply though the folder itself keeps its
    /// permissions, and goes for one Apply only.
    #[test]
    fn a_folder_s_permissions_can_be_given_to_everything_in_it() {
        let mut props = entry(Kind::Directory, 0o040_750);
        assert_eq!(props.view(None, &TimeZone::UTC).access.inside, Some(false));
        props.set_inside(true);
        let view = props.view(None, &TimeZone::UTC);
        assert_eq!(view.access.inside, Some(true));
        assert_eq!(view.pending, pending_note(true, false));
        props.choose_group(1);
        let requests = props.apply();
        assert!(
            matches!(
                requests[..],
                [
                    Request::SetMode {
                        mode: 0o750,
                        inside: true,
                        ..
                    },
                    Request::SetGroup {
                        group: 998,
                        inside: true,
                        ..
                    },
                ]
            ),
            "{requests:?}"
        );
        assert!(!props.dirty());
        let mut file = entry(Kind::File, 0o100_640);
        file.set_inside(true);
        assert_eq!(file.view(None, &TimeZone::UTC).access.inside, None);
        assert!(!file.dirty());
    }

    #[test]
    fn advanced_boxes_and_running_change_the_mode() {
        let mut props = entry(Kind::File, 0o100_644);
        props.set_runs(true);
        assert!(props.view(None, &TimeZone::UTC).access.runs);
        props.set_bit(1, 1, true);
        assert_eq!(
            props.view(None, &TimeZone::UTC).access.classes[1].bits,
            [true, true, true]
        );
        let before = props.view(None, &TimeZone::UTC);
        props.set_bit(3, 0, false);
        props.set_bit(0, 3, false);
        props.choose_access(3, 0);
        props.choose_group(9);
        assert_eq!(
            props.view(None, &TimeZone::UTC),
            before,
            "nothing outside the ranges changes"
        );
    }

    #[test]
    fn a_pasted_checksum_starts_its_calculation_and_another_kind_stops_it() {
        let mut props = entry(Kind::File, 0o100_644);
        let md5 = props.paste(&"a".repeat(32)).unwrap();
        assert_eq!(md5.algorithm, ALGORITHMS[0]);
        // Typing on passes through SHA1's length: MD5 stops, SHA1 starts.
        let sha1 = props.paste(&"a".repeat(40)).unwrap();
        assert!(md5.stop.load(Ordering::Relaxed));
        assert_eq!(sha1.at, 1);
        props.calculated(1, Ok(Some("a".repeat(40))));
        let view = props.view(None, &TimeZone::UTC);
        assert_eq!(view.sums[1].state, SumState::Done);
        assert!(view.verdict.unwrap().matches);
        // Known already: pasting it again starts nothing.
        assert!(props.paste(&"b".repeat(40)).is_none());
    }

    #[test]
    fn a_stopped_calculation_is_forgotten_and_a_failed_one_says_why() {
        let mut props = entry(Kind::File, 0o100_644);
        let sum = props.calculate(2).unwrap();
        assert!(props.busy());
        assert!(props.calculate(2).is_none(), "one calculation at a time");
        props.stop_sum(2);
        assert!(sum.stop.load(Ordering::Relaxed));
        // Its late result is dropped.
        props.calculated(2, Ok(Some("late".to_owned())));
        assert_eq!(
            props.view(None, &TimeZone::UTC).sums[2].state,
            SumState::Idle
        );
        props.calculate(3).unwrap();
        props.calculated(3, Err(io::Error::other("gone")));
        let view = props.view(None, &TimeZone::UTC);
        assert_eq!(view.sums[3].state, SumState::Failed);
        assert_eq!(view.sums[3].value, "Could not read the file: gone.");
        assert!(!props.busy());
    }

    #[test]
    fn a_folder_is_measured_and_closing_stops_it() {
        let mut props = entry(Kind::Directory, 0o40_755);
        let (path, cancel, _) = props.to_measure().unwrap();
        assert_eq!(path, PathBuf::from("/home/alex/notes.txt"));
        assert!(props.busy());
        let view = props.view(
            Some(OpensWith {
                name: "Editor".to_owned(),
                icon: String::new(),
            }),
            &TimeZone::UTC,
        );
        assert_eq!(view.opens_with, None, "a folder opens with nothing");
        props.measured(Ok(FolderSize {
            bytes: 10,
            unreadable: 0,
            items: 2,
            cancelled: true,
        }));
        assert!(props.busy(), "a stopped measurement changes nothing");
        props.measured(Ok(FolderSize {
            bytes: 10,
            unreadable: 0,
            items: 2,
            cancelled: false,
        }));
        assert!(!props.busy());
        props.close();
        assert!(cancel.load(Ordering::Relaxed));
        assert!(entry(Kind::File, 0o100_644).to_measure().is_none());
    }
}
