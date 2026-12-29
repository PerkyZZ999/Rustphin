//! What Find duplicates shows (I-10): files with the same content in
//! groups, which of them the user chose, and the words around them. Nothing
//! is chosen in advance, and one file of each group always stays.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use rustphin_platform::duplicates::{Copies, Found, Step};

use crate::format::{self, count, plural};

/// A line of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line {
    /// The heading of the group with this number.
    Group(usize),
    /// A file, by its group and its number in it.
    File(usize, usize),
}

/// The groups found and the user's choice.
#[derive(Debug, Clone, Default)]
pub struct Duplicates {
    groups: Vec<Copies>,
    lines: Vec<Line>,
    chosen: HashSet<PathBuf>,
    unreadable: u64,
}

impl Duplicates {
    /// What a search found, with nothing chosen.
    pub fn new(found: Found) -> Self {
        let mut all = Self {
            groups: found.groups,
            unreadable: found.unreadable,
            ..Self::default()
        };
        all.lay_out();
        all
    }

    fn lay_out(&mut self) {
        self.lines = (0..self.groups.len())
            .flat_map(|group| {
                let files = 0..self.groups[group].files.len();
                std::iter::once(Line::Group(group))
                    .chain(files.map(move |file| Line::File(group, file)))
            })
            .collect();
    }

    /// The lines of the list.
    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// The groups.
    pub fn groups(&self) -> &[Copies] {
        &self.groups
    }

    /// The chosen files.
    pub fn chosen(&self) -> &HashSet<PathBuf> {
        &self.chosen
    }

    /// The file on line `line`.
    pub fn file(&self, line: usize) -> Option<&Path> {
        match *self.lines.get(line)? {
            Line::Group(_) => None,
            Line::File(group, file) => Some(&self.groups[group].files[file].path),
        }
    }

    /// The next line with a file from `line`, up or down.
    pub fn step(&self, line: usize, down: bool) -> usize {
        let is_file = |line: &usize| self.file(*line).is_some();
        let next = if down {
            (line + 1..self.lines.len()).find(is_file)
        } else {
            (0..line).rev().find(is_file)
        };
        next.unwrap_or(line)
    }

    /// Chooses the file on `line`, or takes the choice back. False when it is
    /// the last one of its group that stays.
    pub fn toggle(&mut self, line: usize) -> bool {
        let Some(&Line::File(group, file)) = self.lines.get(line) else {
            return true;
        };
        let files = &self.groups[group].files;
        let path = &files[file].path;
        if self.chosen.remove(path) {
            return true;
        }
        let stay = files
            .iter()
            .filter(|file| !self.chosen.contains(&file.path));
        if stay.count() < 2 {
            return false;
        }
        self.chosen.insert(path.clone());
        true
    }

    /// Chooses every file but the oldest of each group.
    pub fn choose_newer(&mut self) {
        let newer = self.groups.iter().flat_map(|group| &group.files[1..]);
        self.chosen = newer.map(|file| file.path.clone()).collect();
    }

    /// Chooses nothing.
    pub fn clear(&mut self) {
        self.chosen.clear();
    }

    /// Takes out the files that `gone` says are no longer there, and groups
    /// with one file left.
    pub fn forget(&mut self, gone: impl Fn(&Path) -> bool) {
        for group in &mut self.groups {
            group.files.retain(|file| !gone(&file.path));
        }
        self.groups.retain(|group| group.files.len() > 1);
        self.chosen.retain(|path| !gone(path));
        self.lay_out();
    }

    /// "3 files of 1.2 MiB": the heading of a group.
    pub fn heading(&self, group: usize) -> String {
        let group = &self.groups[group];
        format!(
            "{} files of {}",
            count(group.files.len()),
            format::size(group.size)
        )
    }

    /// What was found and what is chosen, in words.
    pub fn status(&self) -> String {
        let mut words = if self.groups.is_empty() {
            "No duplicate files.".to_owned()
        } else {
            let extra = |group: &Copies| group.files.len() - 1;
            let copies: usize = self.groups.iter().map(extra).sum();
            let bytes = self
                .groups
                .iter()
                .map(|group| group.size * extra(group) as u64);
            format!(
                "{} extra {} {}.",
                count(copies),
                plural(copies, "copy uses", "copies use"),
                format::size(bytes.sum())
            )
        };
        if self.unreadable > 0 {
            let missed = usize::try_from(self.unreadable).unwrap_or(usize::MAX);
            words.push_str(&format!(
                " {} {} could not be read.",
                count(missed),
                plural(missed, "file or folder", "files or folders")
            ));
        }
        words.push_str(" Hidden files are left out.");
        if !self.chosen.is_empty() {
            let of = |group: &Copies| {
                let chosen = group
                    .files
                    .iter()
                    .filter(|file| self.chosen.contains(&file.path));
                group.size * chosen.count() as u64
            };
            words.push_str(&format!(
                " Chosen: {}, {}.",
                count(self.chosen.len()),
                format::size(self.groups.iter().map(of).sum())
            ));
        }
        words
    }
}

/// How far a search is, in words.
pub fn progress(step: Option<Step>) -> String {
    match step {
        None => "Reading the folder\u{2026}".to_owned(),
        Some(Step::Listing(files)) => format!(
            "Reading the folder\u{2026} {} files so far.",
            count(files as usize)
        ),
        Some(Step::Comparing(done, total)) => format!(
            "Comparing files of the same size\u{2026} {} of {}.",
            count(done as usize),
            count(total as usize)
        ),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use rustphin_platform::duplicates::Copy;

    use super::*;

    fn found() -> Duplicates {
        let files = |names: &[&str]| {
            let file = |name: &&str| Copy {
                path: name.into(),
                modified: 0,
            };
            names.iter().map(file).collect()
        };
        Duplicates::new(Found {
            groups: vec![
                Copies {
                    size: 2_048,
                    files: files(&["/a", "/b", "/c"]),
                },
                Copies {
                    size: 1_024,
                    files: files(&["/d", "/e"]),
                },
            ],
            unreadable: 0,
        })
    }

    #[test]
    fn one_file_of_each_group_always_stays() {
        let mut all = found();
        assert!(all.chosen().is_empty(), "nothing in advance");
        assert!(all.toggle(1) && all.toggle(2));
        assert!(!all.toggle(3), "the last one");
        assert_eq!(all.chosen().len(), 2);
        assert!(all.toggle(1), "taken back");
        assert!(all.toggle(3), "now another one stays");
        all.choose_newer();
        let mut chosen: Vec<_> = all.chosen().iter().collect();
        chosen.sort();
        assert_eq!(chosen, [Path::new("/b"), Path::new("/c"), Path::new("/e")]);
    }

    #[test]
    fn the_words_count_what_the_copies_waste_and_what_is_chosen() {
        let mut all = found();
        assert_eq!(
            all.status(),
            "3 extra copies use 5.0 KiB. Hidden files are left out."
        );
        assert_eq!(all.heading(0), "3 files of 2.0 KiB");
        all.toggle(1);
        assert!(all.status().ends_with("Chosen: 1, 2.0 KiB."));
        all.forget(|path| path == Path::new("/a") || path == Path::new("/e"));
        assert_eq!(
            all.status(),
            "1 extra copy uses 2.0 KiB. Hidden files are left out."
        );
        assert_eq!(
            all.lines(),
            [Line::Group(0), Line::File(0, 0), Line::File(0, 1)]
        );
        all.forget(|_| true);
        assert!(all.status().starts_with("No duplicate files."));
    }

    #[test]
    fn the_keyboard_goes_from_file_to_file() {
        let all = found();
        assert_eq!(all.step(0, true), 1);
        assert_eq!(all.step(3, true), 5, "over the heading");
        assert_eq!(all.step(5, false), 3);
        assert_eq!((all.step(1, false), all.step(6, true)), (1, 6));
    }
}
