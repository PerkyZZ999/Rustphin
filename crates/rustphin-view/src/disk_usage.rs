//! Disk Usage of one folder (W-276): the ranking of its entries by the space
//! they have on the disk, the words that say how complete it is, and the map
//! that draws each entry as an area.
//!
//! A [`Tally`] lives on the thread that measures. The interface gets a
//! [`Ranking`], which never changes.

use std::cmp::Reverse;

use rustphin_core::{FolderCount, display_name};
use rustphin_platform::disk_usage::{Part, PartKind};

use crate::format;

/// The most entries that a ranking lists; the smaller ones share one line.
pub const LISTED: usize = 1000;

/// The smallest tile of the map, in square points: 24 points a side.
const TILE_MIN: f32 = crate::metrics::size::TARGET_MIN * crate::metrics::size::TARGET_MIN;

/// How far the measuring is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    /// Folders are still being measured.
    Measuring,
    /// Every folder has been measured.
    Complete,
    /// The user stopped it, so the sizes are partial.
    Stopped,
}

/// The space of a folder's entries while it is measured.
#[derive(Debug)]
pub struct Tally {
    parts: Vec<(Part, Option<FolderCount>)>,
    unreadable: u64,
}

/// One entry of a [`Ranking`].
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// Its number, the same in every ranking of the folder.
    pub id: usize,
    /// [`Self::id`] as the interface keys its row.
    pub key: String,
    /// Its name, as the filesystem has it.
    pub name: Vec<u8>,
    /// Its name for display.
    pub shown: String,
    /// It is a folder that Disk Usage can go into.
    pub folder: bool,
    /// Its bytes on the disk, so far.
    pub bytes: u64,
    /// Its size in words, with what is not known yet: "1.2 GiB…".
    pub size: String,
    /// Its part of the total, 0 to 1.
    pub share: f32,
    /// [`Self::share`] in words: "34%".
    pub percent: String,
    /// What the size leaves out, when it leaves something out.
    pub note: Option<String>,
}

/// The entries of a folder, the largest first.
#[derive(Debug, Clone, PartialEq)]
pub struct Ranking {
    /// The largest entries, at most [`LISTED`].
    pub entries: Vec<Entry>,
    /// How many smaller entries there are, and their bytes.
    pub rest: Option<(usize, u64)>,
    /// The bytes of all entries.
    pub total: u64,
    /// The total and how complete it is, in words.
    pub status: String,
    /// How far the measuring is.
    pub progress: Progress,
}

impl Ranking {
    /// Takes out the entry with this name, which is gone from the folder,
    /// and shares the rest anew.
    pub fn remove(&mut self, name: &[u8]) {
        let Some(at) = self.entries.iter().position(|entry| entry.name == name) else {
            return;
        };
        let before = format::size(self.total);
        self.total = self.total.saturating_sub(self.entries.remove(at).bytes);
        for entry in &mut self.entries {
            entry.share = share(entry.bytes, self.total);
            entry.percent = percent(entry.share);
        }
        self.status = self.status.replacen(&before, &format::size(self.total), 1);
    }
}

impl Tally {
    /// The entries of a listing, its folders not measured yet.
    pub fn new(parts: Vec<Part>, unreadable: u64) -> Self {
        Self {
            parts: parts.into_iter().map(|part| (part, None)).collect(),
            unreadable,
        }
    }

    /// Takes in what the walk found.
    pub fn count(&mut self, found: &[(u32, FolderCount)]) {
        for &(id, count) in found {
            if let Some((part, known)) = self.parts.get_mut(id as usize) {
                if let FolderCount::Counting(total) | FolderCount::Counted(total) = count {
                    part.bytes = total.bytes;
                }
                *known = Some(count);
            }
        }
    }

    /// The entries by size. `over` says that no more is coming.
    pub fn ranking(&self, over: bool) -> Ranking {
        let folders = || {
            self.parts
                .iter()
                .filter(|(p, _)| p.kind == PartKind::Folder)
        };
        let measured = folders()
            .filter(|(_, count)| {
                matches!(
                    count,
                    Some(FolderCount::Counted(_) | FolderCount::NotCounted)
                )
            })
            .count();
        let folders = folders().count();
        let progress = match (measured == folders, over) {
            (true, _) => Progress::Complete,
            (false, true) => Progress::Stopped,
            (false, false) => Progress::Measuring,
        };
        let total = self.parts.iter().map(|(part, _)| part.bytes).sum();
        let mut order: Vec<usize> = (0..self.parts.len()).collect();
        let by = |&at: &usize| {
            let part = &self.parts[at].0;
            (Reverse(part.bytes), part.name.as_slice())
        };
        let mut rest = None;
        if order.len() > LISTED {
            order.select_nth_unstable_by(LISTED, |a, b| by(a).cmp(&by(b)));
            let smaller = order.split_off(LISTED);
            let bytes = smaller.iter().map(|&at| self.parts[at].0.bytes).sum();
            rest = Some((smaller.len(), bytes));
        }
        order.sort_unstable_by(|a, b| by(a).cmp(&by(b)));
        Ranking {
            entries: order
                .into_iter()
                .map(|at| self.entry(at, total, progress))
                .collect(),
            rest,
            total,
            status: self.status(progress, total, measured, folders),
            progress,
        }
    }

    fn entry(&self, at: usize, total: u64, progress: Progress) -> Entry {
        let (part, count) = &self.parts[at];
        let folder = part.kind == PartKind::Folder;
        let stopped = progress == Progress::Stopped;
        let (size, note) = match (part.kind, count) {
            (PartKind::File, _) => (format::size(part.bytes), None),
            (PartKind::Mount, _) => (
                "\u{2014}".to_owned(),
                Some("Another filesystem is mounted here. It is not counted.".to_owned()),
            ),
            (PartKind::Folder, None) if stopped => (
                "\u{2014}".to_owned(),
                Some("Not measured: the measuring was stopped.".to_owned()),
            ),
            (PartKind::Folder, Some(FolderCount::Counting(total))) if stopped => (
                format!("{}+", format::size(total.bytes)),
                Some(format!(
                    "At least {}: the measuring was stopped.",
                    format::size(total.bytes)
                )),
            ),
            (PartKind::Folder, None) => ("\u{2026}".to_owned(), None),
            (PartKind::Folder, Some(FolderCount::NotCounted)) => (
                "\u{2014}".to_owned(),
                Some("This folder could not be read.".to_owned()),
            ),
            (PartKind::Folder, count) => (
                format::folder_size(*count),
                format::folder_size_note(*count),
            ),
        };
        let share = share(part.bytes, total);
        Entry {
            id: at,
            key: at.to_string(),
            shown: display_name(&part.name).into_owned(),
            name: part.name.clone(),
            folder,
            bytes: part.bytes,
            size,
            share,
            percent: percent(share),
            note,
        }
    }

    fn status(&self, progress: Progress, total: u64, measured: usize, folders: usize) -> String {
        let total = format::size(total);
        let done = format!(
            "{} of {} {}",
            format::count(measured),
            format::count(folders),
            format::plural(folders, "folder", "folders")
        );
        let missed = self.unreadable
            + self
                .parts
                .iter()
                .map(|(_, count)| match count {
                    Some(FolderCount::Counting(total) | FolderCount::Counted(total)) => {
                        total.unreadable
                    }
                    Some(FolderCount::NotCounted) => 1,
                    None => 0,
                })
                .sum::<u64>();
        let missed = usize::try_from(missed).unwrap_or(usize::MAX);
        let mut words = match progress {
            Progress::Measuring => format!("Measuring\u{2026} {total} so far, {done} done."),
            Progress::Stopped => {
                format!("Stopped after {done}. The sizes are partial: at least {total}.")
            }
            Progress::Complete if missed > 0 => format!("At least {total} on the disk."),
            Progress::Complete => format!("{total} on the disk."),
        };
        if missed > 0 {
            words.push_str(&format!(
                " {} {} could not be read.",
                format::count(missed),
                format::plural(missed, "folder or file", "folders or files")
            ));
        }
        words
    }
}

#[allow(clippy::cast_precision_loss)] // A share is drawn in whole percent.
fn share(bytes: u64, total: u64) -> f32 {
    if total == 0 {
        return 0.0;
    }
    (bytes as f64 / total as f64) as f32
}

fn percent(share: f32) -> String {
    if share > 0.0 && share < 0.01 {
        return "<1%".to_owned();
    }
    // Rounded down, so that 100% means all of it.
    format!("{}%", (share * 100.0 + 0.001).floor())
}

/// An area of the map.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tile {
    /// The position in [`Ranking::entries`]; none for the area that the
    /// smaller entries share.
    pub entry: Option<usize>,
    /// Left, top, width and height in points.
    pub rect: [f32; 4],
}

/// The map of `ranking` on `width` by `height` points: areas as large as the
/// entries' space, close to square, the largest at the top left. Entries too
/// small to point at share the last area.
#[allow(clippy::cast_precision_loss)] // Areas in points.
pub fn tiles(ranking: &Ranking, width: f32, height: f32) -> Vec<Tile> {
    let whole = width * height;
    if ranking.total == 0 || whole <= 0.0 {
        return Vec::new();
    }
    let area = |bytes: u64| (bytes as f64 / ranking.total as f64) as f32 * whole;
    let mut areas: Vec<(Option<usize>, f32)> = ranking
        .entries
        .iter()
        .enumerate()
        .map(|(at, entry)| (Some(at), area(entry.bytes)))
        .take_while(|&(_, area)| area >= TILE_MIN)
        .collect();
    let drawn: u64 = ranking.entries[..areas.len()].iter().map(|e| e.bytes).sum();
    if ranking.total > drawn {
        areas.push((None, area(ranking.total - drawn)));
    }
    squarified(&areas, [0.0, 0.0, width, height])
}

/// Lays `areas` out in `room` in rows along its shorter side, each row
/// taking areas while that brings them closer to squares (Bruls, Huizing and
/// van Wijk, "Squarified treemaps").
fn squarified(mut areas: &[(Option<usize>, f32)], mut room: [f32; 4]) -> Vec<Tile> {
    // The longest side over the shortest of the worst area in a row.
    let worst = |row: &[(Option<usize>, f32)], side: f32| {
        let sum: f32 = row.iter().map(|&(_, area)| area).sum();
        let thick = sum / side;
        row.iter()
            .map(|&(_, area)| {
                let long = area / thick;
                (long / thick).max(thick / long)
            })
            .fold(0.0, f32::max)
    };
    let mut tiles = Vec::with_capacity(areas.len());
    while !areas.is_empty() {
        let [x, y, w, h] = room;
        let side = w.min(h);
        let mut count = 1;
        while count < areas.len() && worst(&areas[..=count], side) <= worst(&areas[..count], side) {
            count += 1;
        }
        let (row, others) = areas.split_at(count);
        let thick = if others.is_empty() {
            w.max(h)
        } else {
            row.iter().map(|&(_, area)| area).sum::<f32>() / side
        };
        let mut along = 0.0;
        for &(entry, area) in row {
            let long = area / thick;
            tiles.push(Tile {
                entry,
                rect: if w < h {
                    [x + along, y, long, thick]
                } else {
                    [x, y + along, thick, long]
                },
            });
            along += long;
        }
        room = if w < h {
            [x, y + thick, w, (h - thick).max(0.0)]
        } else {
            [x + thick, y, (w - thick).max(0.0), h]
        };
        areas = others;
    }
    tiles
}

/// A way to go on the map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Toward {
    /// To the left.
    Left,
    /// To the right.
    Right,
    /// Up.
    Up,
    /// Down.
    Down,
}

/// The entry of the tile that is nearest to the entry `from` in a direction;
/// `from` when there is none.
pub fn neighbour(tiles: &[Tile], from: usize, toward: Toward) -> usize {
    let Some(here) = tiles.iter().find(|tile| tile.entry == Some(from)) else {
        return tiles.iter().find_map(|tile| tile.entry).unwrap_or(from);
    };
    let sides = |[x, y, w, h]: [f32; 4]| match toward {
        // Along the way: near edge, far edge. Across it: start, end.
        Toward::Right => [x, x + w, y, y + h],
        Toward::Left => [-x - w, -x, y, y + h],
        Toward::Down => [y, y + h, x, x + w],
        Toward::Up => [-y - h, -y, x, x + w],
    };
    let [_, edge, start, end] = sides(here.rect);
    let middle = (start + end) / 2.0;
    tiles
        .iter()
        .filter_map(|tile| {
            let [near, _, a, b] = sides(tile.rect);
            // Half a point for rounding.
            (near >= edge - 0.5).then(|| {
                let beside = (a - end).max(start - b).max(0.0);
                let off = (a - middle).max(middle - b).max(0.0);
                (tile.entry, (near - edge).max(0.0) + 2.0 * beside, off)
            })
        })
        .filter_map(|(entry, distance, off)| Some((entry?, distance, off)))
        .min_by(|a, b| a.1.total_cmp(&b.1).then(a.2.total_cmp(&b.2)))
        .map_or(from, |(entry, ..)| entry)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use rustphin_core::FolderTotal;

    use super::*;

    fn part(name: &str, kind: PartKind, bytes: u64) -> Part {
        Part {
            name: name.as_bytes().to_vec(),
            kind,
            bytes,
        }
    }

    fn total(bytes: u64, unreadable: u64) -> FolderTotal {
        FolderTotal {
            bytes,
            items: 1,
            unreadable,
            direct: 1,
        }
    }

    fn files(sizes: &[u64]) -> Ranking {
        let parts = sizes
            .iter()
            .enumerate()
            .map(|(at, &bytes)| part(&format!("f{at:04}"), PartKind::File, bytes))
            .collect();
        Tally::new(parts, 0).ranking(true)
    }

    fn names(ranking: &Ranking) -> Vec<&str> {
        ranking.entries.iter().map(|e| e.shown.as_str()).collect()
    }

    const MIB: u64 = 1 << 20;

    #[test]
    fn an_entry_that_is_gone_leaves_the_total_and_the_shares() {
        let part = |name: &str, bytes| Part {
            name: name.into(),
            kind: PartKind::File,
            bytes,
        };
        let parts = vec![part("a", 6 << 20), part("b", 3 << 20), part("c", 1 << 20)];
        let mut ranking = Tally::new(parts, 0).ranking(true);
        assert_eq!(ranking.status, "10.0 MiB on the disk.");
        ranking.remove(b"a");
        assert_eq!(ranking.status, "4.0 MiB on the disk.");
        let percents: Vec<_> = ranking.entries.iter().map(|e| e.percent.as_str()).collect();
        assert_eq!(percents, ["75%", "25%"]);
        ranking.remove(b"no such name");
        assert_eq!(ranking.total, 4 << 20);
    }

    #[test]
    fn entries_rank_by_space_and_keep_their_number_as_folders_grow() {
        let mut tally = Tally::new(
            vec![
                part("small", PartKind::File, MIB),
                part("folder", PartKind::Folder, 0),
                part("big", PartKind::File, 3 * MIB),
            ],
            0,
        );
        let first = tally.ranking(false);
        assert_eq!(names(&first), ["big", "small", "folder"]);
        assert_eq!(first.entries[2].size, "\u{2026}");
        assert_eq!(first.progress, Progress::Measuring);
        tally.count(&[(1, FolderCount::Counting(total(4 * MIB, 0)))]);
        let next = tally.ranking(false);
        assert_eq!(names(&next), ["folder", "big", "small"]);
        assert_eq!(next.entries[0].id, first.entries[2].id);
        assert_eq!(next.entries[0].percent, "50%");
        assert!(next.status.contains("so far"), "{}", next.status);
        tally.count(&[(1, FolderCount::Counted(total(4 * MIB, 0)))]);
        let last = tally.ranking(true);
        assert_eq!(last.progress, Progress::Complete);
        assert_eq!(last.status, "8.0 MiB on the disk.");
    }

    #[test]
    fn a_partial_result_says_what_is_missing() {
        let mut tally = Tally::new(
            vec![
                part("done", PartKind::Folder, 0),
                part("half", PartKind::Folder, 0),
                part("waiting", PartKind::Folder, 0),
                part("closed", PartKind::Folder, 0),
                part("usb", PartKind::Mount, 0),
            ],
            0,
        );
        tally.count(&[
            (0, FolderCount::Counted(total(5 * MIB, 2))),
            (1, FolderCount::Counting(total(3 * MIB, 0))),
            (3, FolderCount::NotCounted),
        ]);
        let ranking = tally.ranking(true);
        assert_eq!(ranking.progress, Progress::Stopped);
        assert_eq!(
            ranking.status,
            "Stopped after 2 of 4 folders. The sizes are partial: at least 8.0 MiB. \
             3 folders or files could not be read."
        );
        let entry = |name: &str| ranking.entries.iter().find(|e| e.shown == name).unwrap();
        assert_eq!(entry("done").size, "5.0 MiB+");
        assert_eq!(entry("half").size, "3.0 MiB+");
        assert!(entry("half").note.as_ref().unwrap().contains("stopped"));
        assert!(entry("waiting").note.as_ref().unwrap().contains("stopped"));
        assert!(entry("closed").note.as_ref().unwrap().contains("read"));
        assert!(entry("usb").note.as_ref().unwrap().contains("mounted"));
        assert!(entry("done").folder && !entry("usb").folder);
    }

    #[test]
    fn entries_beyond_the_listed_ones_share_one_line_and_lose_no_byte() {
        let sizes: Vec<u64> = (1..=LISTED as u64 + 500).collect();
        let ranking = files(&sizes);
        assert_eq!(ranking.entries.len(), LISTED);
        assert_eq!(ranking.entries[0].bytes, LISTED as u64 + 500);
        assert_eq!(ranking.entries[LISTED - 1].bytes, 501);
        assert_eq!(ranking.rest, Some((500, (1..=500).sum())));
        assert_eq!(ranking.total, sizes.iter().sum::<u64>());
    }

    #[test]
    fn a_percentage_is_never_rounded_to_all_or_nothing() {
        assert_eq!(percent(0.0), "0%");
        assert_eq!(percent(0.000_1), "<1%");
        assert_eq!(percent(0.996), "99%");
        assert_eq!(percent(1.0), "100%");
        // 0.29 is a little less in binary.
        assert_eq!(percent(0.29), "29%");
    }

    #[test]
    fn areas_fill_the_map_in_proportion_without_overlap() {
        let ranking = files(&[600, 300, 200, 200, 100, 50, 30, 20]);
        for (w, h) in [(600.0, 400.0), (300.0, 500.0)] {
            let tiles = tiles(&ranking, w, h);
            assert_eq!(tiles.len(), ranking.entries.len());
            for tile in &tiles {
                let [x, y, tw, th] = tile.rect;
                assert!(x >= -0.01 && y >= -0.01 && x + tw <= w + 0.1 && y + th <= h + 0.1);
                let share = ranking.entries[tile.entry.unwrap()].share;
                assert!((tw * th / (w * h) - share).abs() < 0.001, "{tile:?}");
                assert!((tw / th).max(th / tw) < 4.0, "close to square: {tile:?}");
            }
            for (at, a) in tiles.iter().enumerate() {
                for b in &tiles[at + 1..] {
                    let across = (a.rect[0] + a.rect[2]).min(b.rect[0] + b.rect[2])
                        - a.rect[0].max(b.rect[0]);
                    let down = (a.rect[1] + a.rect[3]).min(b.rect[1] + b.rect[3])
                        - a.rect[1].max(b.rect[1]);
                    assert!(across < 0.1 || down < 0.1, "{a:?} on {b:?}");
                }
            }
        }
    }

    #[test]
    fn entries_too_small_to_point_at_share_the_last_area() {
        let mut sizes = vec![100_000];
        sizes.extend([1; 1500]);
        let ranking = files(&sizes);
        let tiles = tiles(&ranking, 400.0, 300.0);
        assert_eq!(tiles.len(), 2);
        assert_eq!((tiles[0].entry, tiles[1].entry), (Some(0), None));
        let [.., w, h] = tiles[1].rect;
        let share = 1500.0 / 101_500.0;
        assert!((w * h / 120_000.0 - share).abs() < 0.001);
        assert!(super::tiles(&files(&[0, 0]), 400.0, 300.0).is_empty());
    }

    #[test]
    fn the_arrows_reach_every_area_of_the_map() {
        let sizes: Vec<u64> = (1..30).map(|n: u64| 40_000 / (n * n) + 300).collect();
        let ranking = files(&sizes);
        let tiles = tiles(&ranking, 736.0, 400.0);
        let mut reached = vec![0];
        let mut at = 0;
        while at < reached.len() {
            for toward in [Toward::Left, Toward::Right, Toward::Up, Toward::Down] {
                let next = neighbour(&tiles, reached[at], toward);
                if !reached.contains(&next) {
                    reached.push(next);
                }
            }
            at += 1;
        }
        reached.sort_unstable();
        let drawn: Vec<usize> = tiles.iter().filter_map(|tile| tile.entry).collect();
        assert_eq!(reached, drawn);
    }

    #[test]
    fn an_arrow_goes_to_the_area_beside_and_stays_at_the_edge() {
        let tile = |entry, rect| Tile {
            entry: Some(entry),
            rect,
        };
        let tiles = [
            tile(0, [0.0, 0.0, 50.0, 100.0]),
            tile(1, [50.0, 0.0, 50.0, 40.0]),
            tile(2, [50.0, 40.0, 50.0, 60.0]),
        ];
        assert_eq!(neighbour(&tiles, 0, Toward::Right), 2);
        assert_eq!(neighbour(&tiles, 1, Toward::Down), 2);
        assert_eq!(neighbour(&tiles, 2, Toward::Up), 1);
        assert_eq!(neighbour(&tiles, 1, Toward::Left), 0);
        assert_eq!(neighbour(&tiles, 0, Toward::Left), 0);
        assert_eq!(neighbour(&tiles, 1, Toward::Up), 1);
        // An entry with no area of its own: the first one that has.
        assert_eq!(neighbour(&tiles, 9, Toward::Up), 0);
    }
}
