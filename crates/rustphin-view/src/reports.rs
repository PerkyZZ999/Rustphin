//! The finished operations of this run (W-272): what each did, when, what it
//! left out and how to try that again. They are kept in memory only and go
//! when Rustphin ends or the user clears them.

use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    time::Duration,
};

use jiff::{Timestamp, tz::TimeZone};
use rustphin_core::ops::{Request, Skipped};

/// A finished operation.
#[derive(Debug, Clone)]
pub struct Report {
    /// What happened, a full sentence.
    pub text: String,
    /// The Lucide icon beside it.
    pub icon: &'static str,
    /// Whether something went wrong.
    pub is_error: bool,
    /// When it ended.
    pub ended: Timestamp,
    /// How long it ran.
    pub took: Duration,
    /// What it left out, and why.
    pub left_out: Vec<Skipped>,
    /// What does the left-out part once more, when that part is known.
    pub again: Option<Request>,
    /// It ran as administrator.
    pub admin: bool,
}

/// A report as the Operations dialog shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    /// Which report, for its buttons.
    pub number: u64,
    /// What happened, a full sentence.
    pub text: String,
    /// The Lucide icon beside it.
    pub icon: &'static str,
    /// Whether something went wrong.
    pub is_error: bool,
    /// "14:32, took 3 s".
    pub when: String,
    /// Each entry left out, and why.
    pub left_out: Vec<(String, String)>,
    /// The left-out part can be tried again.
    pub can_retry: bool,
}

/// The finished operations, latest first.
#[derive(Debug, Default)]
pub struct Reports {
    kept: VecDeque<(u64, Report)>,
    next: u64,
}

impl Reports {
    /// Operations remembered; older ones are forgotten.
    pub const LIMIT: usize = 50;

    /// Remembers `report` as the latest.
    pub fn push(&mut self, report: Report) {
        self.kept.truncate(Self::LIMIT - 1);
        self.kept.push_front((self.next, report));
        self.next += 1;
    }

    /// Forgets every report.
    pub fn clear(&mut self) {
        self.kept.clear();
    }

    /// Whether nothing has finished since the start or the last clearing.
    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }

    /// The reports, latest first, with times in `zone`.
    pub fn shown(&self, zone: &TimeZone) -> Vec<Shown> {
        self.kept
            .iter()
            .map(|(number, report)| Shown {
                number: *number,
                text: report.text.clone(),
                icon: report.icon,
                is_error: report.is_error,
                when: when(report, zone),
                left_out: report
                    .left_out
                    .iter()
                    .map(|entry| (entry.path.display().to_string(), entry.reason.clone()))
                    .collect(),
                can_retry: report.again.is_some(),
            })
            .collect()
    }

    /// Takes what report `number` can try again: it is offered once.
    pub fn take_again(&mut self, number: u64) -> Option<(Request, bool)> {
        let (_, report) = self.kept.iter_mut().find(|(at, _)| *at == number)?;
        Some((report.again.take()?, report.admin))
    }

    /// Report `number` as text for the clipboard.
    pub fn as_text(&self, number: u64, zone: &TimeZone) -> Option<String> {
        let (_, report) = self.kept.iter().find(|(at, _)| *at == number)?;
        let mut text = format!("{}\n{}\n", report.text, when(report, zone));
        for entry in &report.left_out {
            text.push_str(&format!("{}: {}\n", entry.path.display(), entry.reason));
        }
        Some(text)
    }
}

/// "14:32", and how long it took when that was a second or more.
fn when(report: &Report, zone: &TimeZone) -> String {
    let at = zone.to_datetime(report.ended).strftime("%H:%M").to_string();
    let seconds = report.took.as_secs();
    match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
        (0, 0, 0) => at,
        (0, 0, s) => format!("{at}, took {s} s"),
        (0, m, s) => format!("{at}, took {m} min {s} s"),
        (h, m, _) => format!("{at}, took {h} h {m} min"),
    }
}

/// The request that does the `left_out` part of `request` once more.
///
/// Only when every entry left out is one the user picked: a file deep inside
/// a copied folder cannot be named by itself without losing its place.
/// Deleting for good is never offered: each deletion is confirmed anew.
pub fn again(request: &Request, left_out: &[Skipped]) -> Option<Request> {
    let part = |picked: &[PathBuf]| -> Option<Vec<PathBuf>> {
        let paths: Vec<PathBuf> = left_out.iter().map(|entry| entry.path.clone()).collect();
        let known = |path: &Path| picked.iter().any(|one| one == path);
        (!paths.is_empty() && paths.iter().all(|path| known(path))).then_some(paths)
    };
    match request {
        Request::Copy { sources, into } => part(sources).map(|sources| Request::Copy {
            sources,
            into: into.clone(),
        }),
        Request::Move { sources, into } => part(sources).map(|sources| Request::Move {
            sources,
            into: into.clone(),
        }),
        Request::Trash { paths } => part(paths).map(|paths| Request::Trash { paths }),
        _ => None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn left_out(paths: &[&str]) -> Vec<Skipped> {
        paths
            .iter()
            .map(|path| Skipped {
                path: path.into(),
                reason: "Permission denied".to_owned(),
            })
            .collect()
    }

    fn report(text: &str, took: u64) -> Report {
        Report {
            text: text.to_owned(),
            icon: "circle-check",
            is_error: false,
            ended: Timestamp::from_second(1_800_000_000).unwrap(),
            took: Duration::from_secs(took),
            left_out: left_out(&["/a/x"]),
            again: Some(Request::Trash {
                paths: vec!["/a/x".into()],
            }),
            admin: true,
        }
    }

    #[test]
    fn the_latest_report_comes_first_and_old_ones_are_forgotten() {
        let mut reports = Reports::default();
        for number in 0..Reports::LIMIT + 5 {
            reports.push(report(&format!("Copied {number}."), 0));
        }
        let shown = reports.shown(&TimeZone::UTC);
        assert_eq!(shown.len(), Reports::LIMIT);
        assert_eq!(shown[0].text, format!("Copied {}.", Reports::LIMIT + 4));
        reports.clear();
        assert!(reports.is_empty());
    }

    #[test]
    fn a_report_says_when_it_ended_and_how_long_a_slow_one_took() {
        let at = |took| when(&report("x", took), &TimeZone::UTC);
        assert_eq!(at(0), "08:00");
        assert_eq!(at(3), "08:00, took 3 s");
        assert_eq!(at(125), "08:00, took 2 min 5 s");
        assert_eq!(at(7_260), "08:00, took 2 h 1 min");
    }

    #[test]
    fn a_report_copies_as_text_with_each_entry_left_out() {
        let mut reports = Reports::default();
        reports.push(report("Copied 2 items, with problems.", 3));
        assert_eq!(
            reports.as_text(0, &TimeZone::UTC).unwrap(),
            "Copied 2 items, with problems.\n08:00, took 3 s\n/a/x: Permission denied\n"
        );
        assert_eq!(reports.as_text(7, &TimeZone::UTC), None);
    }

    #[test]
    fn trying_again_is_offered_once_with_the_same_rights() {
        let mut reports = Reports::default();
        reports.push(report("Moved.", 0));
        assert!(reports.shown(&TimeZone::UTC)[0].can_retry);
        let (_, admin) = reports.take_again(0).unwrap();
        assert!(admin);
        assert!(reports.take_again(0).is_none());
        assert!(!reports.shown(&TimeZone::UTC)[0].can_retry);
    }

    #[test]
    fn only_picked_entries_are_tried_again_and_nothing_is_deleted_again() {
        let copy = Request::Copy {
            sources: vec!["/a/x".into(), "/a/y".into(), "/a/dir".into()],
            into: "/b".into(),
        };
        assert_eq!(
            again(&copy, &left_out(&["/a/y"])),
            Some(Request::Copy {
                sources: vec!["/a/y".into()],
                into: "/b".into(),
            })
        );
        assert_eq!(again(&copy, &left_out(&["/a/y", "/a/dir/deep"])), None);
        assert_eq!(again(&copy, &[]), None);
        let delete = Request::Delete {
            paths: vec!["/a/x".into()],
        };
        assert_eq!(again(&delete, &left_out(&["/a/x"])), None);
    }
}
