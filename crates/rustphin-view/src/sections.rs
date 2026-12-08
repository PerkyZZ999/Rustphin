//! Show in groups: the sections that the sort key makes of a folder's
//! entries, as in Dolphin, and the lines of a list that has a heading above
//! each section.

use std::ops::Range;

use jiff::{Timestamp, tz::TimeZone};
use rustphin_core::{Metadata, SortKey, UNKNOWN_TIME};

/// What the pane knows about one row, in the displayed order.
#[derive(Debug, Clone, Copy)]
pub struct RowFacts<'a> {
    /// The entry's name, as bytes.
    pub name: &'a [u8],
    /// A folder, or a link to a folder.
    pub container: bool,
    /// Size and times, when the listing loaded them.
    pub metadata: Option<Metadata>,
}

/// The sections of a list, by the first row of each, with their headings.
/// Empty when the list shows no groups: then each line is one row.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sections {
    starts: Vec<usize>,
    labels: Vec<String>,
}

/// One line of a list in groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line {
    /// The heading of section `n`.
    Heading(usize),
    /// The entry in this row.
    Entry(usize),
}

impl Sections {
    /// The sections of `rows`, which are in the order that `key` and
    /// `folders_first` made. Keys with no groups (permissions, owner, group)
    /// make none. `now` and `zone` decide what today is.
    pub fn of<'a>(
        rows: impl IntoIterator<Item = RowFacts<'a>>,
        key: SortKey,
        folders_first: bool,
        zone: &TimeZone,
        now: Timestamp,
    ) -> Self {
        let mut sections = Self::default();
        if matches!(key, SortKey::Permissions | SortKey::Owner | SortKey::Group) {
            return sections;
        }
        let today = Today::new(zone, now);
        let mut last = None;
        for (row, facts) in rows.into_iter().enumerate() {
            let category = category(&facts, key, folders_first, &today);
            if last.as_ref() != Some(&category) {
                sections.starts.push(row);
                sections.labels.push(category.label());
                last = Some(category);
            }
        }
        sections
    }

    /// Whether the list shows no headings.
    pub fn is_empty(&self) -> bool {
        self.starts.is_empty()
    }

    /// The heading of section `n`.
    pub fn label(&self, n: usize) -> &str {
        self.labels.get(n).map_or("", String::as_str)
    }

    /// The number of lines for `len` rows: the rows and the headings.
    pub fn lines(&self, len: usize) -> usize {
        len + self.starts.len()
    }

    /// The line of the heading of each section.
    pub fn heading_lines(&self) -> impl Iterator<Item = usize> + '_ {
        self.starts.iter().enumerate().map(|(n, start)| start + n)
    }

    /// What line `line` shows.
    pub fn line(&self, line: usize) -> Line {
        let (mut low, mut high) = (0, self.starts.len());
        while low < high {
            let middle = (low + high) / 2;
            if self.starts[middle] + middle <= line {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        match low.checked_sub(1) {
            Some(n) if self.starts[n] + n == line => Line::Heading(n),
            _ => Line::Entry(line - low),
        }
    }

    /// The line that shows row `row`.
    pub fn line_of(&self, row: usize) -> usize {
        row + self.starts.partition_point(|&start| start <= row)
    }

    /// The rows shown on `lines`, out of `len` rows.
    pub fn rows(&self, lines: Range<usize>, len: usize) -> Range<usize> {
        let first_row = |line: usize| {
            if line >= self.lines(len) {
                return len;
            }
            match self.line(line) {
                Line::Entry(row) => row,
                Line::Heading(n) => self.starts[n],
            }
        };
        let start = first_row(lines.start);
        start..first_row(lines.end).max(start)
    }
}

/// The group of one row.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Category {
    Folders,
    Letter(String),
    Digits,
    Other,
    Day(Day),
    Year(i16),
    UnknownDate,
    Size(SizeRange),
    Extension(String),
    NoExtension,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Day {
    Future,
    Today,
    Yesterday,
    ThisWeek,
    ThisMonth,
    ThisYear,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SizeRange {
    Small,
    Medium,
    Large,
    Huge,
}

impl Category {
    fn label(&self) -> String {
        match self {
            Self::Folders => "Folders".to_owned(),
            Self::Letter(letter) => letter.clone(),
            Self::Digits => "0 to 9".to_owned(),
            Self::Other => "Other".to_owned(),
            Self::Day(day) => match day {
                Day::Future => "In the future",
                Day::Today => "Today",
                Day::Yesterday => "Yesterday",
                Day::ThisWeek => "Earlier this week",
                Day::ThisMonth => "Earlier this month",
                Day::ThisYear => "Earlier this year",
            }
            .to_owned(),
            Self::Year(year) => year.to_string(),
            Self::UnknownDate => "Unknown date".to_owned(),
            Self::Size(range) => match range {
                SizeRange::Small => "Up to 1 MiB",
                SizeRange::Medium => "1 MiB to 100 MiB",
                SizeRange::Large => "100 MiB to 1 GiB",
                SizeRange::Huge => "Over 1 GiB",
            }
            .to_owned(),
            Self::Extension(extension) => extension.clone(),
            Self::NoExtension => "No extension".to_owned(),
        }
    }
}

/// The dates that the day groups start at.
struct Today {
    zone: TimeZone,
    today: jiff::civil::Date,
}

impl Today {
    fn new(zone: &TimeZone, now: Timestamp) -> Self {
        Self {
            zone: zone.clone(),
            today: now.to_zoned_datetime(zone.clone()).date(),
        }
    }

    fn category(&self, seconds: i64) -> Category {
        let Some(day) = (seconds != UNKNOWN_TIME)
            .then(|| Timestamp::from_second(seconds).ok())
            .flatten()
            .map(|instant| instant.to_zoned_datetime(self.zone.clone()).date())
        else {
            return Category::UnknownDate;
        };
        let today = self.today;
        let week_start = today
            .checked_sub(jiff::Span::new().days(i64::from(today.weekday().to_monday_zero_offset())))
            .unwrap_or(today);
        let day = if day > today {
            Day::Future
        } else if day == today {
            Day::Today
        } else if today.yesterday().ok() == Some(day) {
            Day::Yesterday
        } else if day >= week_start {
            Day::ThisWeek
        } else if (day.year(), day.month()) == (today.year(), today.month()) {
            Day::ThisMonth
        } else if day.year() == today.year() {
            Day::ThisYear
        } else {
            return Category::Year(day.year());
        };
        Category::Day(day)
    }
}

fn category(facts: &RowFacts<'_>, key: SortKey, folders_first: bool, today: &Today) -> Category {
    if facts.container && (folders_first || key == SortKey::Size) {
        return Category::Folders;
    }
    let time = |pick: fn(&Metadata) -> i64| {
        today.category(facts.metadata.as_ref().map_or(UNKNOWN_TIME, pick))
    };
    match key {
        SortKey::Modified => time(|metadata| metadata.modified),
        SortKey::Created => time(|metadata| metadata.created),
        SortKey::Accessed => time(|metadata| metadata.accessed),
        SortKey::Size => {
            const MIB: u64 = 1024 * 1024;
            Category::Size(match facts.metadata.map_or(0, |metadata| metadata.size) {
                size if size <= MIB => SizeRange::Small,
                size if size <= 100 * MIB => SizeRange::Medium,
                size if size <= 1024 * MIB => SizeRange::Large,
                _ => SizeRange::Huge,
            })
        }
        SortKey::Type => {
            let name = facts.name;
            match name.iter().rposition(|&byte| byte == b'.') {
                Some(dot) if dot > 0 && dot + 1 < name.len() => {
                    Category::Extension(String::from_utf8_lossy(&name[dot + 1..]).to_uppercase())
                }
                _ => Category::NoExtension,
            }
        }
        _ => {
            let name = String::from_utf8_lossy(facts.name);
            match name.trim_start_matches('.').chars().next() {
                Some(first) if first.is_alphabetic() => {
                    Category::Letter(first.to_uppercase().collect())
                }
                Some(first) if first.is_ascii_digit() => Category::Digits,
                _ => Category::Other,
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn file(name: &str, modified: i64) -> RowFacts<'_> {
        RowFacts {
            name: name.as_bytes(),
            container: false,
            metadata: Some(Metadata {
                created: UNKNOWN_TIME,
                accessed: UNKNOWN_TIME,
                mode: 0,
                uid: 0,
                gid: 0,
                size: 0,
                modified,
            }),
        }
    }

    fn labels(sections: &Sections) -> Vec<&str> {
        (0..sections.starts.len())
            .map(|n| sections.label(n))
            .collect()
    }

    /// Wednesday 2026-12-09 12:00 UTC.
    fn now() -> Timestamp {
        "2026-12-09T12:00:00Z".parse().unwrap()
    }

    fn at(date: &str) -> i64 {
        format!("{date}Z").parse::<Timestamp>().unwrap().as_second()
    }

    #[test]
    fn modified_dates_group_into_days_this_year_and_older_years() {
        let rows = [
            file("a", at("2026-12-09T08:00:00")),
            file("b", at("2026-12-08T23:00:00")),
            file("c", at("2026-12-07T09:00:00")),
            file("d", at("2026-12-06T09:00:00")),
            file("e", at("2026-03-01T09:00:00")),
            file("f", at("2025-12-31T09:00:00")),
            file("g", UNKNOWN_TIME),
        ];
        let sections = Sections::of(rows, SortKey::Modified, false, &TimeZone::UTC, now());
        assert_eq!(
            labels(&sections),
            [
                "Today",
                "Yesterday",
                "Earlier this week",
                "Earlier this month",
                "Earlier this year",
                "2025",
                "Unknown date"
            ]
        );
    }

    #[test]
    fn names_group_by_first_letter_and_folders_first_make_their_own_group() {
        let mut folder = file("Music", 0);
        folder.container = true;
        let rows = [
            folder,
            file("apple", 0),
            file("Avocado", 0),
            file(".bashrc", 0),
            file("7zip", 0),
            file("_tmp", 0),
        ];
        let sections = Sections::of(rows, SortKey::Name, true, &TimeZone::UTC, now());
        assert_eq!(labels(&sections), ["Folders", "A", "B", "0 to 9", "Other"]);
        let by_owner = Sections::of(rows, SortKey::Owner, true, &TimeZone::UTC, now());
        assert!(by_owner.is_empty());
    }

    #[test]
    fn lines_put_one_heading_above_each_section() {
        let rows = [file("a1", 0), file("a2", 0), file("b", 0), file("c", 0)];
        let sections = Sections::of(rows, SortKey::Name, false, &TimeZone::UTC, now());
        // A, a1, a2, B, b, C, c
        assert_eq!(sections.lines(4), 7);
        let lines: Vec<Line> = (0..7).map(|line| sections.line(line)).collect();
        assert_eq!(
            lines,
            [
                Line::Heading(0),
                Line::Entry(0),
                Line::Entry(1),
                Line::Heading(1),
                Line::Entry(2),
                Line::Heading(2),
                Line::Entry(3),
            ]
        );
        for row in 0..4 {
            assert_eq!(sections.line(sections.line_of(row)), Line::Entry(row));
        }
        assert_eq!(sections.heading_lines().collect::<Vec<_>>(), [0, 3, 5]);
        assert_eq!(sections.rows(2..5, 4), 1..3);
        assert_eq!(sections.rows(0..99, 4), 0..4);
        let none = Sections::default();
        assert_eq!((none.lines(4), none.line_of(2)), (4, 2));
        assert_eq!(none.line(2), Line::Entry(2));
    }
}
