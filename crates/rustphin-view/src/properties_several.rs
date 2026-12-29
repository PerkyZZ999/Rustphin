//! The Properties of several entries together (I-03): how many there are,
//! their total size, and the permissions that they share.

use std::path::{Path, PathBuf};

use jiff::tz::TimeZone;
use rustphin_core::{EntryKind, FileInfo, ops::Request};
use rustphin_platform::properties::FolderSize;

use crate::{
    format::{self, count, plural},
    operations::folder_name,
    properties_window::{ACCESS_CHOICES, Access, access, with_access},
};

/// The classes of users, in the order of their bits.
pub const CLASSES: [&str; 3] = ["Owner", "Group", "Others"];

/// Several entries, as read.
#[derive(Debug, Clone)]
pub struct Several {
    entries: Vec<(PathBuf, FileInfo)>,
    /// Entries that could not be read.
    unread: usize,
    /// What the folders hold, once counted.
    folders: Option<FolderSize>,
    chosen: [Option<Access>; 3],
}

impl Several {
    /// The entries at the paths of `read`, with what could be read of each.
    pub fn new(read: Vec<(PathBuf, std::io::Result<FileInfo>)>) -> Self {
        let all = read.len();
        let entries: Vec<_> = read
            .into_iter()
            .filter_map(|(path, info)| Some((path, info.ok()?)))
            .collect();
        Self {
            unread: all - entries.len(),
            entries,
            folders: None,
            chosen: [None; 3],
        }
    }

    /// The folders whose content has to be counted.
    pub fn to_measure(&self) -> Vec<PathBuf> {
        self.of_kind(true).map(|(path, _)| path.clone()).collect()
    }

    /// Takes what is in the folders.
    pub fn measured(&mut self, inside: FolderSize) {
        self.folders = Some(inside);
    }

    fn of_kind(&self, folders: bool) -> impl Iterator<Item = &(PathBuf, FileInfo)> {
        self.entries
            .iter()
            .filter(move |(_, info)| (info.kind == EntryKind::Directory) == folders)
    }

    /// "5 items".
    pub fn title(&self) -> String {
        let all = self.entries.len() + self.unread;
        format!("{} {}", count(all), plural(all, "item", "items"))
    }

    /// The facts, each with its label.
    pub fn facts(&self, zone: &TimeZone) -> Vec<(&'static str, String)> {
        let (files, folders) = (self.of_kind(false).count(), self.of_kind(true).count());
        let some = |n: usize, one: &str, many: &str| {
            (n > 0).then(|| format!("{} {}", count(n), plural(n, one, many)))
        };
        let parts = [
            some(files, "file", "files"),
            some(folders, "folder", "folders"),
            some(
                self.unread,
                "entry that cannot be read",
                "entries that cannot be read",
            ),
        ];
        let kinds: Vec<String> = parts.into_iter().flatten().collect();
        let own: u64 = self.of_kind(false).map(|(_, info)| info.size).sum();
        let size = match (folders, &self.folders) {
            (0, _) => format::size_exact(own),
            (_, None) => "Counting\u{2026}".to_owned(),
            (_, Some(inside)) => {
                let size = format::size_exact(own + inside.bytes);
                match inside.unreadable {
                    0 => size,
                    n => format!(
                        "{size}, without {} {} that cannot be read",
                        count(n as usize),
                        plural(n as usize, "entry", "entries")
                    ),
                }
            }
        };
        let mut facts = vec![("Contains", kinds.join(", ")), ("Size", size)];
        let mut places: Vec<&Path> = self
            .entries
            .iter()
            .filter_map(|(path, _)| path.parent())
            .collect();
        places.sort_unstable();
        places.dedup();
        match places[..] {
            [] => {}
            [place] => facts.push(("Location", place.display().to_string())),
            _ => facts.push(("Location", format!("{} folders", count(places.len())))),
        }
        let times = self.entries.iter().map(|(_, info)| info.modified_ns);
        if let (Some(first), Some(last)) = (times.clone().min(), times.max()) {
            let shown = |ns: i128| format::timestamp(ns.div_euclid(1_000_000_000) as i64, zone);
            let (first, last) = (shown(first), shown(last));
            let modified = if first == last {
                first
            } else {
                format!("{first} to {last}")
            };
            facts.push(("Modified", modified));
        }
        facts
    }

    /// Whether there is an entry whose permissions can change: a link has none.
    pub fn has_permissions(&self) -> bool {
        self.changeable().next().is_some()
    }

    fn changeable(&self) -> impl Iterator<Item = &(PathBuf, FileInfo)> {
        self.entries
            .iter()
            .filter(|(_, info)| info.kind != EntryKind::Symlink)
    }

    /// Which of [`ACCESS_CHOICES`] all entries give class `class`, with the
    /// user's choice; `None` when they differ.
    pub fn shared(&self, class: u8) -> Option<usize> {
        let now = self.chosen[usize::from(class)].or_else(|| {
            let of = |(_, info): &(PathBuf, FileInfo)| {
                access(info.mode, class, info.kind == EntryKind::Directory)
            };
            let first = self.changeable().next().map(of)?;
            self.changeable()
                .all(|entry| of(entry) == first)
                .then_some(first)
        });
        ACCESS_CHOICES
            .iter()
            .position(|choice| Some(*choice) == now)
    }

    /// Gives class `class` the choice numbered `index` on every entry.
    pub fn choose(&mut self, class: u8, index: usize) {
        self.chosen[usize::from(class)] = ACCESS_CHOICES.get(index).copied();
    }

    /// The change to the permissions, when there is one.
    pub fn request(&self) -> Option<Request> {
        let modes: Vec<(PathBuf, u32)> = self
            .changeable()
            .filter_map(|(path, info)| {
                let folder = info.kind == EntryKind::Directory;
                let mode = (0..3u8).fold(info.mode, |mode, class| {
                    match self.chosen[usize::from(class)] {
                        Some(choice) => with_access(mode, class, choice, folder),
                        None => mode,
                    }
                });
                (mode != info.mode).then(|| (path.clone(), mode))
            })
            .collect();
        (!modes.is_empty()).then_some(Request::SetModes { modes })
    }

    /// What Apply will do.
    pub fn note(&self) -> String {
        match self.request() {
            Some(Request::SetModes { modes }) => match modes.as_slice() {
                [(path, _)] => format!("Changes the permissions of {}.", folder_name(path)),
                many => format!("Changes the permissions of {} items.", count(many.len())),
            },
            _ => "What is inside folders keeps its permissions.".to_owned(),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn entry(
        path: &str,
        kind: EntryKind,
        size: u64,
        mode: u32,
    ) -> (PathBuf, std::io::Result<FileInfo>) {
        let info = FileInfo {
            kind,
            size,
            modified_ns: 0,
            device: 1,
            inode: 1,
            mode,
        };
        (path.into(), Ok(info))
    }

    fn several() -> Several {
        Several::new(vec![
            entry("/a/x", EntryKind::File, 1_000, 0o644),
            entry("/a/y", EntryKind::File, 24, 0o600),
            entry("/a/dir", EntryKind::Directory, 4_096, 0o755),
            entry("/a/link", EntryKind::Symlink, 5, 0o777),
            ("/a/gone".into(), Err(std::io::ErrorKind::NotFound.into())),
        ])
    }

    fn fact(several: &Several, label: &str) -> String {
        let facts = several.facts(&TimeZone::UTC);
        facts
            .into_iter()
            .find(|(name, _)| *name == label)
            .unwrap()
            .1
    }

    #[test]
    fn the_facts_count_and_add_up_everything_selected() {
        let mut several = several();
        assert_eq!(several.title(), "5 items");
        assert_eq!(
            fact(&several, "Contains"),
            "3 files, 1 folder, 1 entry that cannot be read"
        );
        assert_eq!(fact(&several, "Location"), "/a");
        assert_eq!(fact(&several, "Size"), "Counting\u{2026}");
        assert_eq!(several.to_measure(), [PathBuf::from("/a/dir")]);
        several.measured(FolderSize {
            bytes: 2_048,
            unreadable: 1,
            items: 3,
            cancelled: false,
        });
        // The folder's own 4,096 bytes are not content.
        assert_eq!(
            fact(&several, "Size"),
            format!(
                "{}, without 1 entry that cannot be read",
                format::size_exact(1_029 + 2_048)
            )
        );
    }

    #[test]
    fn a_choice_changes_only_its_class_and_only_what_differs() {
        let mut several = several();
        assert_eq!(several.shared(0), Some(0), "all owners may write");
        assert_eq!(several.shared(1), None, "the groups differ");
        assert!(several.request().is_none(), "nothing chosen");
        several.choose(1, 1);
        assert_eq!(several.shared(1), Some(1));
        let modes = |several: &Several| match several.request() {
            Some(Request::SetModes { modes }) => modes,
            other => panic!("{other:?}"),
        };
        // x and dir already let the group read.
        assert_eq!(modes(&several), [("/a/y".into(), 0o640)]);
        assert_eq!(
            several.note(),
            "Changes the permissions of \u{201c}y\u{201d}."
        );
        several.choose(1, 0);
        assert_eq!(
            modes(&several),
            [
                ("/a/x".into(), 0o664),
                ("/a/y".into(), 0o660),
                ("/a/dir".into(), 0o775)
            ],
            "a link has no permissions of its own"
        );
    }
}
