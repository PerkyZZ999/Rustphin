//! Show in groups: the sections that the sort key makes of a folder's
//! entries, as in Dolphin, and the lines of a list that has a heading above
//! each section.

use std::{
    ops::{Range, RangeInclusive},
    sync::Arc,
};

use jiff::{Timestamp, tz::TimeZone};
use rustphin_core::{Metadata, SortKey, UNKNOWN_TIME};

use crate::layout::{Motion, PAGE_LINES, Step, target_row};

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

/// The sections of a list, by the first row of each, with their headings,
/// laid out `lanes` entries to a line (one in Details, a row of icons in
/// Icons). Empty when the list shows no groups.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sections {
    starts: Vec<usize>,
    labels: Vec<String>,
    /// The number of rows.
    len: usize,
    lanes: usize,
    /// The line of each section's heading.
    firsts: Vec<usize>,
}

/// One line of a list in groups.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    /// The heading of section `n`.
    Heading(usize),
    /// The entries in these rows: one in Details, a row of icons in Icons.
    Entries(Range<usize>),
}

impl Sections {
    /// The sections of `rows`, which are in the order that `key` and
    /// `folders_first` made, one entry to a line. Keys with no groups
    /// (permissions, owner, group) make none. `now` and `zone` decide what
    /// today is.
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
        let mut today = Today::new(zone, now);
        let mut last = None;
        for (row, facts) in rows.into_iter().enumerate() {
            // Fast path for Type sorting: avoid allocating a new uppercased
            // String when consecutive entries share the same ASCII extension.
            if key == SortKey::Type
                && !(facts.container && folders_first)
                && let Some(Category::Extension(prev)) = &last
                && prev.is_ascii()
                && let Some(dot) = facts.name.iter().rposition(|&byte| byte == b'.')
                && dot > 0
                && dot + 1 < facts.name.len()
            {
                let ext = &facts.name[dot + 1..];
                if ext.is_ascii() && prev.as_bytes().eq_ignore_ascii_case(ext) {
                    sections.len = row + 1;
                    continue;
                }
            }
            let category = category(&facts, key, folders_first, &mut today);
            if last.as_ref() != Some(&category) {
                sections.starts.push(row);
                sections.labels.push(category.label());
                last = Some(category);
            }
            sections.len = row + 1;
        }
        sections.in_lanes(1)
    }

    /// The same sections, `lanes` entries to a line.
    pub fn in_lanes(mut self, lanes: usize) -> Self {
        self.lanes = lanes.max(1);
        let mut line = 0;
        self.firsts = (0..self.starts.len())
            .map(|n| {
                let first = line;
                line += 1 + self.size(n).div_ceil(self.lanes);
                first
            })
            .collect();
        self
    }

    /// Entries to a line.
    pub fn lanes(&self) -> usize {
        self.lanes.max(1)
    }

    /// Whether the list shows no headings.
    pub fn is_empty(&self) -> bool {
        self.starts.is_empty()
    }

    /// The heading of section `n`.
    pub fn label(&self, n: usize) -> &str {
        self.labels.get(n).map_or("", String::as_str)
    }

    fn size(&self, n: usize) -> usize {
        self.starts.get(n + 1).unwrap_or(&self.len) - self.starts[n]
    }

    /// The number of lines: the headings and the lines of entries.
    pub fn lines(&self) -> usize {
        match self.firsts.last() {
            Some(&last) => last + 1 + self.size(self.firsts.len() - 1).div_ceil(self.lanes()),
            None => self.len.div_ceil(self.lanes()),
        }
    }

    /// The line of the heading of each section.
    pub fn heading_lines(&self) -> impl Iterator<Item = usize> + '_ {
        self.firsts.iter().copied()
    }

    /// What line `line` shows.
    pub fn line(&self, line: usize) -> Line {
        let Some(n) = self
            .firsts
            .partition_point(|&first| first <= line)
            .checked_sub(1)
        else {
            let start = line * self.lanes();
            return Line::Entries(start.min(self.len)..(start + self.lanes()).min(self.len));
        };
        if self.firsts[n] == line {
            return Line::Heading(n);
        }
        let end = self.starts[n] + self.size(n);
        let start = (self.starts[n] + (line - self.firsts[n] - 1) * self.lanes()).min(end);
        Line::Entries(start..(start + self.lanes()).min(end))
    }

    /// The line that shows row `row`.
    pub fn line_of(&self, row: usize) -> usize {
        match self
            .starts
            .partition_point(|&start| start <= row)
            .checked_sub(1)
        {
            Some(n) => self.firsts[n] + 1 + (row - self.starts[n]) / self.lanes(),
            None => row / self.lanes(),
        }
    }

    /// The rows shown on `lines`.
    pub fn rows(&self, lines: Range<usize>) -> Range<usize> {
        let first_row = |line: usize| {
            if line >= self.lines() {
                return self.len;
            }
            match self.line(line) {
                Line::Entries(rows) => rows.start,
                Line::Heading(n) => self.starts[n],
            }
        };
        let start = first_row(lines.start);
        start..first_row(lines.end).max(start)
    }

    /// The top of line `line`, when a line of entries is `height` high and
    /// a heading `heading` high.
    pub fn top(&self, line: usize, height: f32, heading: f32) -> f32 {
        let headings = self.firsts.partition_point(|&first| first < line);
        line as f32 * height - headings as f32 * (height - heading)
    }

    /// The line at `y`, as [`Self::top`] lays the lines out.
    pub fn line_at(&self, y: f32, height: f32, heading: f32) -> usize {
        let lines = self.lines();
        let (mut low, mut high) = (0, lines);
        while low < high {
            let middle = (low + high) / 2;
            if self.top(middle + 1, height, heading) <= y {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        low.min(lines.saturating_sub(1))
    }

    /// The row a key moves the focus to from `from`, in a list in groups:
    /// Up and Down go to the same place in the line above or below, over
    /// the headings; the other keys move through the entries in order.
    pub fn step(&self, from: Option<usize>, step: Step) -> Option<usize> {
        let lines = |by: isize| -> Option<usize> {
            let from = from?;
            let line = self.line_of(from);
            let column = match self.line(line) {
                Line::Entries(rows) => from - rows.start,
                Line::Heading(_) => 0,
            };
            let mut at = line;
            let mut moved = 0;
            while moved < by.unsigned_abs() {
                let next = at.checked_add_signed(by.signum())?;
                if next >= self.lines() {
                    break;
                }
                at = next;
                if matches!(self.line(at), Line::Entries(_)) {
                    moved += 1;
                }
            }
            match self.line(at) {
                Line::Entries(rows) if !rows.is_empty() => {
                    Some(rows.start + column.min(rows.len() - 1))
                }
                _ => Some(from),
            }
        };
        let motion = match (step, from) {
            (Step::Up, Some(_)) => return lines(-1),
            (Step::Down, Some(_)) => return lines(1),
            (Step::PageUp, Some(_)) => return lines(-PAGE_LINES),
            (Step::PageDown, Some(_)) => return lines(PAGE_LINES),
            (Step::First, _) => Motion::First,
            (Step::Last, _) => Motion::Last,
            (Step::Up | Step::Left | Step::PageUp, _) => Motion::By(-1),
            (Step::Down | Step::Right | Step::PageDown, _) => Motion::By(1),
        };
        target_row(from, self.len, motion)
    }

    /// The rows a rubber band touches: on lines `lines`, in the icon
    /// columns `columns`.
    pub fn band(&self, lines: RangeInclusive<usize>, columns: RangeInclusive<usize>) -> Vec<usize> {
        lines
            .filter_map(|line| match self.line(line) {
                Line::Entries(rows) => Some(rows),
                Line::Heading(_) => None,
            })
            .flat_map(|rows| {
                let start = rows.start;
                columns
                    .clone()
                    .map(move |column| start + column)
                    .filter(move |row| rows.contains(row))
            })
            .collect()
    }
}

/// The group of one row.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Category {
    Folders,
    AsciiLetter(u8),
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
            Self::AsciiLetter(letter) => String::from(*letter as char),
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

/// The dates that the day groups start at, precomputed as Unix-second
/// thresholds so classifying 500,000 rows avoids per-row timezone conversions.
struct Today {
    zone: TimeZone,
    today: jiff::civil::Date,
    week_start: jiff::civil::Date,
    yesterday: Option<jiff::civil::Date>,
    /// Precomputed inclusive Unix-second boundaries in `zone`, present whenever
    /// all six civil dates convert cleanly.
    bounds: Option<DateBounds>,
    /// Cached `[start, end)` Unix-second range for the most recent older year.
    cached_year: Option<(i64, i64, i16)>,
}

#[derive(Debug, Clone, Copy)]
struct DateBounds {
    tomorrow_start: i64,
    today_start: i64,
    yesterday_start: i64,
    week_start: i64,
    month_start: i64,
    year_start: i64,
}

fn day_start_second(date: jiff::civil::Date, zone: &TimeZone) -> Option<i64> {
    zone.to_ambiguous_timestamp(date.at(0, 0, 0, 0))
        .compatible()
        .ok()
        .map(Timestamp::as_second)
}

impl Today {
    fn new(zone: &TimeZone, now: Timestamp) -> Self {
        let today = now.to_zoned_datetime(zone.clone()).date();
        let week_start = today
            .checked_sub(jiff::Span::new().days(i64::from(today.weekday().to_monday_zero_offset())))
            .unwrap_or(today);
        let yesterday = today.yesterday().ok();
        let bounds = (|| -> Option<DateBounds> {
            let tomorrow = today.tomorrow().ok()?;
            let yesterday = yesterday?;
            let month = jiff::civil::Date::new(today.year(), today.month(), 1).ok()?;
            let year = jiff::civil::Date::new(today.year(), 1, 1).ok()?;
            Some(DateBounds {
                tomorrow_start: day_start_second(tomorrow, zone)?,
                today_start: day_start_second(today, zone)?,
                yesterday_start: day_start_second(yesterday, zone)?,
                week_start: day_start_second(week_start, zone)?,
                month_start: day_start_second(month, zone)?,
                year_start: day_start_second(year, zone)?,
            })
        })();
        Self {
            zone: zone.clone(),
            today,
            week_start,
            yesterday,
            bounds,
            cached_year: None,
        }
    }

    fn category(&mut self, seconds: i64) -> Category {
        if seconds == UNKNOWN_TIME {
            return Category::UnknownDate;
        }
        if let Some(bounds) = self.bounds {
            if seconds >= bounds.tomorrow_start {
                return if Timestamp::from_second(seconds).is_ok() {
                    Category::Day(Day::Future)
                } else {
                    Category::UnknownDate
                };
            }
            if seconds >= bounds.today_start {
                return Category::Day(Day::Today);
            }
            if seconds >= bounds.yesterday_start {
                return Category::Day(Day::Yesterday);
            }
            if seconds >= bounds.week_start {
                return Category::Day(Day::ThisWeek);
            }
            if seconds >= bounds.month_start {
                return Category::Day(Day::ThisMonth);
            }
            if seconds >= bounds.year_start {
                return Category::Day(Day::ThisYear);
            }
            if let Some((start, end, year)) = self.cached_year
                && seconds >= start
                && seconds < end
            {
                return Category::Year(year);
            }
            let Some(day) = Timestamp::from_second(seconds)
                .ok()
                .map(|instant| self.zone.to_datetime(instant).date())
            else {
                return Category::UnknownDate;
            };
            let year = day.year();
            if let (Ok(jan1), Ok(next_jan1)) = (
                jiff::civil::Date::new(year, 1, 1),
                year.checked_add(1)
                    .map_or(Err(()), |y| jiff::civil::Date::new(y, 1, 1).map_err(|_| ())),
            ) && let (Some(start), Some(end)) = (
                day_start_second(jan1, &self.zone),
                day_start_second(next_jan1, &self.zone),
            ) {
                self.cached_year = Some((start, end, year));
            }
            return Category::Year(year);
        }
        self.category_slow(seconds)
    }

    fn category_slow(&self, seconds: i64) -> Category {
        let Some(day) = (seconds != UNKNOWN_TIME)
            .then(|| Timestamp::from_second(seconds).ok())
            .flatten()
            .map(|instant| self.zone.to_datetime(instant).date())
        else {
            return Category::UnknownDate;
        };
        let today = self.today;
        let day = if day > today {
            Day::Future
        } else if day == today {
            Day::Today
        } else if self.yesterday == Some(day) {
            Day::Yesterday
        } else if day >= self.week_start {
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

fn category(
    facts: &RowFacts<'_>,
    key: SortKey,
    folders_first: bool,
    today: &mut Today,
) -> Category {
    if facts.container && (folders_first || key == SortKey::Size) {
        return Category::Folders;
    }
    match key {
        SortKey::Modified => {
            today.category(facts.metadata.as_ref().map_or(UNKNOWN_TIME, |m| m.modified))
        }
        SortKey::Created => {
            today.category(facts.metadata.as_ref().map_or(UNKNOWN_TIME, |m| m.created))
        }
        SortKey::Accessed => {
            today.category(facts.metadata.as_ref().map_or(UNKNOWN_TIME, |m| m.accessed))
        }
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
            let rest = facts
                .name
                .iter()
                .position(|&byte| byte != b'.')
                .map_or(&[][..], |idx| &facts.name[idx..]);
            match rest.first().copied() {
                Some(byte) if byte.is_ascii() => {
                    if byte.is_ascii_alphabetic() {
                        Category::AsciiLetter(byte.to_ascii_uppercase())
                    } else if byte.is_ascii_digit() {
                        Category::Digits
                    } else {
                        Category::Other
                    }
                }
                Some(_) => {
                    let name = String::from_utf8_lossy(rest);
                    match name.chars().next() {
                        Some(first) if first.is_alphabetic() => {
                            Category::Letter(first.to_uppercase().collect())
                        }
                        Some(first) if first.is_ascii_digit() => Category::Digits,
                        _ => Category::Other,
                    }
                }
                None => Category::Other,
            }
        }
    }
}

/// The sections of a list at the icons to a line last drawn. It holds the
/// sections it was made from: an address alone can come back for others once
/// the first are freed (F-19).
#[derive(Debug, Default)]
pub struct Laid {
    from: Arc<Sections>,
    laid: Arc<Sections>,
}

impl Laid {
    /// `sections` with `lanes` entries to a line, made again only when either
    /// changed.
    pub fn of(&mut self, sections: &Arc<Sections>, lanes: usize) -> Arc<Sections> {
        if !Arc::ptr_eq(&self.from, sections) || self.laid.lanes() != lanes.max(1) {
            self.laid = Arc::new(sections.as_ref().clone().in_lanes(lanes));
            self.from = Arc::clone(sections);
        }
        Arc::clone(&self.laid)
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

    /// Sections by name of `names`, on their own allocation.
    fn by_name(names: &[&str]) -> Arc<Sections> {
        let rows = names.iter().map(|name| file(name, 0));
        Arc::new(Sections::of(
            rows,
            SortKey::Name,
            true,
            &TimeZone::UTC,
            now(),
        ))
    }

    /// F-19: freed sections give their address to the next ones, so an
    /// address does not say that a layout still fits.
    #[test]
    fn a_layout_is_never_reused_for_the_sections_of_another_folder() {
        let mut laid = Laid::default();
        let long = by_name(&["a", "b", "c", "d"]);
        let of_one = by_name(&["x"]).as_ref().clone();
        assert_eq!(laid.of(&long, 3).lines(), 8);
        // The allocator gives the freed block to the next one of its size.
        drop(long);
        let short = Arc::new(of_one);
        assert_eq!(laid.of(&short, 3).lines(), 2);
    }

    #[test]
    fn a_layout_is_made_once_for_the_same_sections_and_width() {
        let mut laid = Laid::default();
        let sections = by_name(&["a", "a2", "a3", "a4"]);
        let first = laid.of(&sections, 2);
        assert!(Arc::ptr_eq(&first, &laid.of(&sections, 2)));
        assert_eq!(laid.of(&sections, 4).lines(), 2);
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
        assert_eq!(sections.lines(), 7);
        let lines: Vec<Line> = (0..7).map(|line| sections.line(line)).collect();
        assert_eq!(
            lines,
            [
                Line::Heading(0),
                Line::Entries(0..1),
                Line::Entries(1..2),
                Line::Heading(1),
                Line::Entries(2..3),
                Line::Heading(2),
                Line::Entries(3..4),
            ]
        );
        for row in 0..4 {
            assert_eq!(
                sections.line(sections.line_of(row)),
                Line::Entries(row..row + 1)
            );
        }
        assert_eq!(sections.heading_lines().collect::<Vec<_>>(), [0, 3, 5]);
        assert_eq!(sections.rows(2..5), 1..3);
        assert_eq!(sections.rows(0..99), 0..4);
        let none = Sections::default();
        assert_eq!((none.lines(), none.line_of(2)), (0, 2));
    }

    fn icons() -> Sections {
        // A: 5 entries, B: 1, three to a line.
        let rows = ["a1", "a2", "a3", "a4", "a5", "b"].map(|name| file(name, 0));
        Sections::of(rows, SortKey::Name, false, &TimeZone::UTC, now()).in_lanes(3)
    }

    #[test]
    fn icon_lines_start_each_section_on_a_new_line_under_a_short_heading() {
        let sections = icons();
        // A, a1 a2 a3, a4 a5, B, b
        assert_eq!(sections.lines(), 5);
        assert_eq!(sections.line(2), Line::Entries(3..5));
        assert_eq!(sections.line(4), Line::Entries(5..6));
        assert_eq!(sections.line_of(4), 2);
        assert_eq!(sections.rows(2..4), 3..5);
        // Lines 100 high, headings 30: B's heading starts at 30 + 200.
        assert_eq!(sections.top(3, 100.0, 30.0), 230.0);
        assert_eq!(sections.line_at(229.0, 100.0, 30.0), 2);
        assert_eq!(sections.line_at(250.0, 100.0, 30.0), 3);
        assert_eq!(sections.line_at(9_999.0, 100.0, 30.0), 4);
        assert_eq!(sections.band(1..=4, 1..=2), [1, 2, 4]);
    }

    #[test]
    fn up_and_down_keep_the_column_and_pass_over_headings() {
        let sections = icons();
        assert_eq!(sections.step(Some(1), Step::Down), Some(4), "a2 to a5");
        assert_eq!(
            sections.step(Some(2), Step::Down),
            Some(4),
            "a3 to the last of the line"
        );
        assert_eq!(
            sections.step(Some(4), Step::Down),
            Some(5),
            "over heading B"
        );
        assert_eq!(sections.step(Some(5), Step::Up), Some(3), "back to a4");
        assert_eq!(
            sections.step(Some(5), Step::Down),
            Some(5),
            "the last line stays"
        );
        assert_eq!(sections.step(Some(4), Step::Right), Some(5));
        assert_eq!(sections.step(None, Step::Down), Some(0));
    }

    #[test]
    fn precomputed_date_thresholds_match_exact_zoned_classification() {
        let zones = [
            TimeZone::UTC,
            TimeZone::fixed(jiff::tz::offset(-5)),
            TimeZone::fixed(jiff::tz::offset(9)),
        ];
        // Exercise year start (Jan 1), week crossing month boundary (Dec 1,
        // Dec 2), Monday (Dec 7), mid-week (Dec 9), and leap-year boundary.
        let anchors = [
            "2026-01-01T00:30:00Z",
            "2026-01-02T12:00:00Z",
            "2026-12-01T08:00:00Z",
            "2026-12-02T08:00:00Z",
            "2026-12-07T12:00:00Z",
            "2026-12-09T12:00:00Z",
        ];
        for zone in &zones {
            for anchor in anchors {
                let ts: Timestamp = anchor.parse().unwrap();
                let mut today = Today::new(zone, ts);
                let base = ts.as_second();
                // Sample hourly around the anchor, daily across 2 years, plus extremes.
                for hours in -48..=48 {
                    let s = base + hours * 3600;
                    assert_eq!(today.category(s), today.category_slow(s));
                }
                for days in -800..=30 {
                    let s = base + days * 86_400;
                    assert_eq!(today.category(s), today.category_slow(s));
                }
                for edge in [UNKNOWN_TIME, i64::MIN, i64::MAX] {
                    assert_eq!(today.category(edge), today.category_slow(edge));
                }
            }
        }
    }

    #[test]
    fn type_sections_group_mixed_case_ascii_and_unicode_extensions() {
        let rows = [
            file("a.txt", 0),
            file("b.TXT", 0),
            file("c.Txt", 0),
            file("d.rs", 0),
            file("e", 0),
            file("f.é", 0),
            file("g.É", 0),
        ];
        let sections = Sections::of(rows, SortKey::Type, false, &TimeZone::UTC, now());
        assert_eq!(labels(&sections), ["TXT", "RS", "No extension", "É"]);
    }
}
