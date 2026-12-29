//! The details view's columns beside the name (W-188, R-024): what each
//! shows, which are on and in what order, and which fit a pane.

use jiff::tz::TimeZone;
use rustphin_core::{Metadata, SortKey, UNKNOWN_ID};

use crate::{format, metrics::size};

/// A column beside the name, which is always first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    /// The type in words.
    Type,
    /// The size.
    Size,
    /// When the content last changed.
    Modified,
    /// When it was made, where the filesystem records it.
    Created,
    /// When it was last read, as far as the mount records it.
    Accessed,
    /// The permission bits as `rwxr-xr-x`.
    Permissions,
    /// The account that owns it.
    Owner,
    /// Its group.
    Group,
    /// The entries directly inside a folder (W-241).
    Items,
    /// The rating and the tags (I-05).
    Tags,
}

impl Column {
    /// Every column, in the order Settings lists those that are off.
    pub const ALL: [Self; 10] = [
        Self::Type,
        Self::Size,
        Self::Modified,
        Self::Created,
        Self::Accessed,
        Self::Permissions,
        Self::Owner,
        Self::Group,
        Self::Items,
        Self::Tags,
    ];

    /// How settings name it.
    pub fn id(self) -> &'static str {
        match self {
            Self::Items => "items",
            Self::Tags => "tags",
            // Every other column sorts.
            _ => self.sort().map_or("", sort_id),
        }
    }

    /// The column settings name `id`.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|column| column.id() == id)
    }

    /// Its Settings switch, as `settings_form::apply` is told.
    pub fn setting(self) -> &'static str {
        match self {
            Self::Type => "column-type",
            Self::Size => "column-size",
            Self::Modified => "column-modified",
            Self::Created => "column-created",
            Self::Accessed => "column-accessed",
            Self::Permissions => "column-permissions",
            Self::Owner => "column-owner",
            Self::Group => "column-group",
            Self::Items => "column-items",
            Self::Tags => "column-tags",
        }
    }

    /// Its heading.
    pub fn title(self) -> &'static str {
        match self {
            Self::Type => "Type",
            Self::Size => "Size",
            Self::Modified => "Modified",
            Self::Created => "Created",
            Self::Accessed => "Accessed",
            Self::Permissions => "Permissions",
            Self::Owner => "Owner",
            Self::Group => "Group",
            Self::Items => "Items",
            Self::Tags => "Tags",
        }
    }

    /// What its heading sorts by; Items and Tags sort by nothing.
    pub fn sort(self) -> Option<SortKey> {
        Some(match self {
            Self::Type => SortKey::Type,
            Self::Size => SortKey::Size,
            Self::Modified => SortKey::Modified,
            Self::Created => SortKey::Created,
            Self::Accessed => SortKey::Accessed,
            Self::Permissions => SortKey::Permissions,
            Self::Owner => SortKey::Owner,
            Self::Group => SortKey::Group,
            Self::Items | Self::Tags => return None,
        })
    }

    /// Its width.
    pub fn width(self) -> f32 {
        match self {
            Self::Type | Self::Tags => size::COLUMN_TYPE,
            Self::Size | Self::Items => size::COLUMN_SIZE,
            Self::Modified | Self::Created | Self::Accessed => size::COLUMN_DATE,
            Self::Permissions => size::COLUMN_PERMISSIONS,
            Self::Owner | Self::Group => size::COLUMN_ACCOUNT,
        }
    }

    /// What it shows of an entry with `metadata`, where that needs nothing
    /// else: the type and the account names need the desktop's databases
    /// and are the interface's to look up.
    pub fn words(self, folder: bool, metadata: Option<Metadata>, zone: &TimeZone) -> String {
        if self == Self::Size {
            return format::size_column(folder, metadata.map(|found| found.size));
        }
        let Some(found) = metadata else {
            return String::new();
        };
        match self {
            Self::Modified => format::timestamp(found.modified, zone),
            // An unknown time is out of range, and so shows as nothing.
            Self::Created => format::timestamp(found.created, zone),
            Self::Accessed => format::timestamp(found.accessed, zone),
            Self::Permissions if found.mode != UNKNOWN_ID => {
                rustphin_core::symbolic_mode(found.mode)
            }
            _ => String::new(),
        }
    }
}

/// The columns that are on, left to right.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Columns(Vec<Column>);

impl Default for Columns {
    /// Type, Size and Modified, as the maintainer chose (W-187).
    fn default() -> Self {
        Self(vec![Column::Type, Column::Size, Column::Modified])
    }
}

impl Columns {
    /// The columns `ids` name, in their order; unknown and repeated ones
    /// are dropped. An empty list is the name alone.
    pub fn from_ids(ids: &[String]) -> Self {
        let mut on = Vec::new();
        for column in ids.iter().filter_map(|id| Column::from_id(id)) {
            if !on.contains(&column) {
                on.push(column);
            }
        }
        Self(on)
    }

    /// How settings save them.
    pub fn to_ids(&self) -> Vec<String> {
        self.0.iter().map(|column| column.id().to_owned()).collect()
    }

    /// Left to right.
    pub fn shown(&self) -> &[Column] {
        &self.0
    }

    /// Those on in their order, then the others, as Settings lists them.
    pub fn listed(&self) -> Vec<(Column, bool)> {
        let off = Column::ALL
            .into_iter()
            .filter(|column| !self.0.contains(column));
        self.0
            .iter()
            .map(|&column| (column, true))
            .chain(off.map(|column| (column, false)))
            .collect()
    }

    /// Puts `column` on, after the others, or takes it off.
    pub fn set(&mut self, column: Column, on: bool) {
        if !on {
            self.0.retain(|&shown| shown != column);
        } else if !self.0.contains(&column) {
            self.0.push(column);
        }
    }

    /// Moves `column` one place left (-1) or right (1); the ends hold.
    pub fn shift(&mut self, column: Column, by: isize) {
        let Some(at) = self.0.iter().position(|&shown| shown == column) else {
            return;
        };
        if let Some(to) = at.checked_add_signed(by).filter(|&to| to < self.0.len()) {
            self.0.swap(at, to);
        }
    }

    /// The columns a pane `width` wide shows while the name keeps
    /// [`size::COLUMN_NAME_MIN`]: they leave from the right, so the order
    /// chosen is also what a narrow pane keeps.
    pub fn fitting(&self, width: f32) -> Self {
        let mut left = width - size::COLUMN_NAME_MIN;
        let fit = self.0.iter().copied().take_while(|column| {
            left -= column.width();
            left >= 0.
        });
        Self(fit.collect())
    }
}

/// How settings and folder views name a sort key.
pub fn sort_id(key: SortKey) -> &'static str {
    match key {
        SortKey::Name => "name",
        SortKey::Type => "type",
        SortKey::Size => "size",
        SortKey::Modified => "modified",
        SortKey::Created => "created",
        SortKey::Accessed => "accessed",
        SortKey::Permissions => "permissions",
        SortKey::Owner => "owner",
        SortKey::Group => "group",
    }
}

/// The sort key named `id`.
pub fn sort_from_id(id: &str) -> Option<SortKey> {
    if id == sort_id(SortKey::Name) {
        Some(SortKey::Name)
    } else {
        Column::from_id(id).and_then(Column::sort)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_narrow_pane_keeps_the_leftmost_columns_and_room_for_the_name() {
        let columns = Columns::default();
        let shown = |width: f32| columns.fitting(width).shown().to_vec();
        let name = size::COLUMN_NAME_MIN;
        let two = name + Column::Type.width() + Column::Size.width();
        let three = two + Column::Modified.width();
        assert_eq!(shown(three), [Column::Type, Column::Size, Column::Modified]);
        assert_eq!(shown(three - 1.), [Column::Type, Column::Size]);
        assert_eq!(shown(two - 1.), [Column::Type]);
        assert!(shown(name).is_empty());
        // A narrower column further right does not jump the one that left.
        let mut wide_first = Columns::default();
        wide_first.shift(Column::Modified, -1);
        let width = name + Column::Type.width() + Column::Size.width();
        assert_eq!(wide_first.fitting(width).shown(), [Column::Type]);
    }

    #[test]
    fn a_column_switched_on_joins_at_the_right_and_moves_within_the_ends() {
        let mut columns = Columns::default();
        columns.set(Column::Owner, true);
        columns.set(Column::Owner, true);
        assert_eq!(columns.to_ids(), ["type", "size", "modified", "owner"]);
        columns.shift(Column::Owner, -1);
        columns.shift(Column::Type, -1);
        columns.shift(Column::Modified, 1);
        assert_eq!(columns.to_ids(), ["type", "size", "owner", "modified"]);
        columns.set(Column::Type, false);
        assert_eq!(columns.to_ids(), ["size", "owner", "modified"]);
        let listed = columns.listed();
        assert_eq!(listed.len(), Column::ALL.len());
        assert_eq!(listed[0], (Column::Size, true));
        assert_eq!(listed[3], (Column::Type, false));
    }

    #[test]
    fn saved_names_read_back_without_repeats_or_strangers() {
        let saved = ["group", "colour", "type", "group", "name"].map(str::to_owned);
        assert_eq!(Columns::from_ids(&saved).to_ids(), ["group", "type"]);
        assert!(Columns::from_ids(&[]).shown().is_empty());
        for column in Column::ALL {
            assert_eq!(Column::from_id(column.id()), Some(column));
            assert_eq!(sort_from_id(column.id()), column.sort());
            assert_eq!(column.setting(), format!("column-{}", column.id()));
        }
        assert_eq!(sort_from_id("name"), Some(SortKey::Name));
        assert_eq!(sort_from_id("colour"), None);
    }

    #[test]
    fn a_fact_the_filesystem_does_not_keep_shows_as_nothing() {
        let zone = TimeZone::UTC;
        let unknown = Some(Metadata::default());
        for column in [Column::Created, Column::Accessed, Column::Permissions] {
            assert_eq!(column.words(false, unknown, &zone), "", "{column:?}");
            assert_eq!(column.words(false, None, &zone), "", "{column:?}");
        }
        let known = Some(Metadata {
            mode: 0o754,
            created: 1_791_811_845,
            accessed: 1_700_000_000,
            ..Metadata::default()
        });
        assert_eq!(Column::Permissions.words(false, known, &zone), "rwxr-xr--");
        assert_eq!(
            Column::Created.words(false, known, &zone),
            format::timestamp(1_791_811_845, &zone)
        );
        assert_eq!(
            Column::Accessed.words(false, known, &zone),
            format::timestamp(1_700_000_000, &zone)
        );
    }
}
