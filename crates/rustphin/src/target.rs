//! The element keys that name a pane's parts and the places panel's rows,
//! and what a picked element's path names: the one owner of a format that
//! drops, the keyboard and focus all read.

use std::hash::{Hash as _, Hasher as _};

use rustphin_view::places_panel::Row;

/// The key of the part `part` of the pane numbered `serial`.
pub fn pane_part(serial: u32, part: &str) -> String {
    format!("pane/{serial}/{part}")
}

/// How the last part of a location bar's folder key begins.
const CRUMB: &str = "crumb-";

/// The key of the folder numbered `at` in the location bar's trail.
pub fn crumb(at: usize) -> String {
    format!("toolbar/{CRUMB}{at}")
}

/// The key of the "…" that hides the folder numbered `at` and those above.
pub fn hidden(at: usize) -> String {
    format!("toolbar/{CRUMB}more-{at}")
}

/// What names a row of the places panel whatever its index.
pub fn place_id(row: &Row) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    row.hash(&mut hasher);
    hasher.finish()
}

/// The key of the places panel's `row`. It names the row, not its index:
/// RUNE animates one key's content into the next commit's, so a key by
/// index turned a heading into the place that took its index (W-192).
pub fn place(row: &Row) -> String {
    format!("place/{:x}", place_id(row))
}

/// What an element's path (its keys from the window down) points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// The places panel's row with this [`place_id`].
    Place(u64),
    /// A pane, and the entry id of the row under the point when there is
    /// one (rows are keyed by entry id in the details view).
    Pane {
        /// The pane's serial number.
        serial: u32,
        /// The entry id of the row, when a row was picked.
        entry: Option<u32>,
    },
    /// The folder with this number in the location bar's trail.
    Crumb(usize),
    /// The "…" of the location bar, which hides the folder with this number
    /// and those above it.
    Hidden(usize),
    /// The tab with this key.
    Tab(u32),
    /// The tray.
    Tray,
    /// Anything else.
    Elsewhere,
}

/// `path` with its keys as written: RUNE writes a key holding `/` as one
/// segment, `#!` then the key with `%` and `/` escaped as `%25` and `%2F`.
pub fn unescaped(path: &str) -> String {
    path.split('/')
        .map(|segment| match segment.strip_prefix("#!") {
            Some(key) => key.replace("%2F", "/").replace("%25", "%"),
            None => segment.to_owned(),
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// What the element at `path` points at.
pub fn target(path: &str) -> Target {
    let path = unescaped(path);
    let parts: Vec<&str> = path.split('/').collect();
    let after = |name: &str| {
        parts
            .iter()
            .position(|part| *part == name)
            .and_then(|at| parts.get(at + 1))
            .copied()
    };
    if let Some(id) = after("place").and_then(|id| u64::from_str_radix(id, 16).ok()) {
        return Target::Place(id);
    }
    if let Some(at) = parts.iter().find_map(|part| part.strip_prefix(CRUMB)) {
        return match at.strip_prefix("more-") {
            Some(at) => at.parse().map_or(Target::Elsewhere, Target::Hidden),
            None => at.parse().map_or(Target::Elsewhere, Target::Crumb),
        };
    }
    if parts.contains(&"tray") {
        return Target::Tray;
    }
    let tab = |pair: &[&str]| (pair[0] == "tabs").then(|| pair[1].parse().ok())?;
    if let Some(key) = parts.windows(2).find_map(tab) {
        return Target::Tab(key);
    }
    let number = |name: &str| after(name).and_then(|next| next.parse::<u32>().ok());
    match number("pane") {
        Some(serial) => Target::Pane {
            serial,
            entry: number("rows"),
        },
        None => Target::Elsewhere,
    }
}

/// Whether `key` is a pane's text field: its filter or a name being edited.
pub fn is_pane_field(key: &str) -> bool {
    key.starts_with("pane/") && (key.ends_with("/filter") || key.ends_with("/rename"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picked_path_names_its_place_pane_and_row() {
        let music = Row::Place("1/0".into());
        assert_eq!(
            target(&format!("#0/window/places/places/rows/{}/x", place(&music))),
            Target::Place(place_id(&music))
        );
        let row = format!("#0/{}/7", pane_part(2, "list-ab12/rows"));
        assert_eq!(
            target(&row),
            Target::Pane {
                serial: 2,
                entry: Some(7)
            }
        );
        assert_eq!(
            target(&pane_part(2, "list")),
            Target::Pane {
                serial: 2,
                entry: None
            }
        );
        assert_eq!(target("#0/window/toolbar"), Target::Elsewhere);
    }

    #[test]
    fn a_picked_path_names_its_folder_in_the_location_bar_or_its_tab() {
        let picked = |key: &str| target(&format!("#0/window/#2/{}/#0", rune::path_segment(key)));
        assert_eq!(picked(&crumb(12)), Target::Crumb(12));
        assert_eq!(picked(&hidden(3)), Target::Hidden(3));
        assert_eq!(
            target("#0/window/tabs/#0/#!tabs%2Frow/#!tabs%2F7%2Fslot/#!tabs%2F7"),
            Target::Tab(7)
        );
        assert_eq!(picked("tabs/new"), Target::Elsewhere);
        assert_eq!(picked("tray/clear"), Target::Tray);
    }

    /// RUNE writes a key holding `/` as one escaped segment (since its
    /// `dev` of 2026-11-23): drops landed nowhere until paths were decoded.
    #[test]
    fn a_path_as_rune_writes_it_names_the_same_row() {
        let list = rune::path_segment(&pane_part(2, "list-ab12/rows"));
        assert!(list.starts_with("#!"), "escaped: {list}");
        let picked = format!("#0/window/{}/7/#1", list);
        assert_eq!(
            target(&picked),
            Target::Pane {
                serial: 2,
                entry: Some(7)
            }
        );
        let music = Row::Place("1/0".into());
        let place = rune::path_segment(&place(&music));
        assert_eq!(
            target(&format!("#0/window/places/{place}/#0")),
            Target::Place(place_id(&music))
        );
        assert_eq!(unescaped(&rune::path_segment("50%/a")), "50%/a");
    }

    #[test]
    fn only_a_pane_s_filter_and_rename_are_its_fields() {
        assert!(is_pane_field(&pane_part(1, "filter")));
        assert!(is_pane_field(&pane_part(1, "rename")));
        assert!(!is_pane_field(&pane_part(1, "list")));
        assert!(!is_pane_field("places/rename"));
    }
}
