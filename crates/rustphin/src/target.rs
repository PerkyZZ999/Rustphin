//! The element keys that name a pane's parts and the places panel's rows,
//! and what a picked element's path names: the one owner of a format that
//! drops, the keyboard and focus all read.

/// The key of the part `part` of the pane numbered `serial`.
pub fn pane_part(serial: u32, part: &str) -> String {
    format!("pane/{serial}/{part}")
}

/// The key of the places panel's row `at`.
pub fn place(at: usize) -> String {
    format!("places/{at}")
}

/// What an element's path (its keys from the window down) points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// The places panel's row at this index.
    Place(usize),
    /// A pane, and the entry id of the row under the point when there is
    /// one (rows are keyed by entry id in the details view).
    Pane {
        /// The pane's serial number.
        serial: u32,
        /// The entry id of the row, when a row was picked.
        entry: Option<u32>,
    },
    /// Anything else.
    Elsewhere,
}

/// What the element at `path` points at.
pub fn target(path: &str) -> Target {
    let parts: Vec<&str> = path.split('/').collect();
    let after = |name: &str| {
        parts
            .iter()
            .position(|part| *part == name)
            .and_then(|at| parts.get(at + 1))
            .and_then(|next| next.parse::<u32>().ok())
    };
    if let Some(at) = after("places") {
        return Target::Place(at as usize);
    }
    match after("pane") {
        Some(serial) => Target::Pane {
            serial,
            entry: after("rows"),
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
        assert_eq!(
            target(&format!("#0/window/{}/x", place(3))),
            Target::Place(3)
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
    fn only_a_pane_s_filter_and_rename_are_its_fields() {
        assert!(is_pane_field(&pane_part(1, "filter")));
        assert!(is_pane_field(&pane_part(1, "rename")));
        assert!(!is_pane_field(&pane_part(1, "list")));
        assert!(!is_pane_field("places/rename"));
    }
}
