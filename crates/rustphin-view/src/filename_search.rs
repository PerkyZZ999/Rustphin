//! What a recursive search looks for and the words of its status,
//! independent of the toolkit.

use rustphin_core::NameFilter;
use rustphin_platform::{
    content_search::Contents,
    filename_search::{End, OfType, Query},
};

use crate::{
    icons::Icon,
    menu::{Command, MenuEntry, RowIcon},
};

/// The type of entry wanted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    /// Any entry.
    #[default]
    Any,
    /// Folders only.
    Folders,
    /// Texts, PDFs and office documents.
    Documents,
    /// Pictures.
    Pictures,
    /// Videos.
    Videos,
    /// Music and other sound.
    Audio,
}

/// The size of file wanted, in the decimal megabytes the words say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Size {
    /// Any size, folders too.
    #[default]
    Any,
    /// Under 1 MB.
    Small,
    /// 1 to 100 MB.
    Medium,
    /// Over 100 MB.
    Large,
}

/// How long ago an entry was last modified, at most.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Age {
    /// Any time.
    #[default]
    Any,
    /// The last 24 hours.
    Day,
    /// The last 7 days.
    Week,
    /// The last 30 days.
    Month,
    /// The last 365 days.
    Year,
}

const MB: u64 = 1_000_000;

impl Kind {
    const ALL: [Self; 6] = [
        Self::Any,
        Self::Folders,
        Self::Documents,
        Self::Pictures,
        Self::Videos,
        Self::Audio,
    ];

    /// Its words, on the button and in the menu.
    pub fn words(self) -> &'static str {
        match self {
            Self::Any => "Any type",
            Self::Folders => "Folders",
            Self::Documents => "Documents",
            Self::Pictures => "Pictures",
            Self::Videos => "Videos",
            Self::Audio => "Audio",
        }
    }

    /// Whether an entry of type `mime`, a folder or not, is of this kind.
    pub fn holds(self, mime: &str, folder: bool) -> bool {
        let group = |group: &str| !folder && mime.starts_with(group);
        match self {
            Self::Any => true,
            Self::Folders => folder,
            Self::Pictures => group("image/"),
            Self::Videos => group("video/"),
            Self::Audio => group("audio/"),
            Self::Documents => {
                group("text/")
                    || !folder
                        && [
                            "application/pdf",
                            "application/rtf",
                            "application/epub+zip",
                            "application/msword",
                            "application/vnd.ms-",
                            "application/vnd.oasis.opendocument",
                            "application/vnd.openxmlformats-officedocument",
                        ]
                        .iter()
                        .any(|start| mime.starts_with(start))
            }
        }
    }
}

impl Size {
    const ALL: [Self; 4] = [Self::Any, Self::Small, Self::Medium, Self::Large];

    /// Its words, on the button and in the menu.
    pub fn words(self) -> &'static str {
        match self {
            Self::Any => "Any size",
            Self::Small => "Under 1 MB",
            Self::Medium => "1 to 100 MB",
            Self::Large => "Over 100 MB",
        }
    }

    fn bytes(self) -> Option<std::ops::RangeInclusive<u64>> {
        match self {
            Self::Any => None,
            Self::Small => Some(0..=MB - 1),
            Self::Medium => Some(MB..=100 * MB),
            Self::Large => Some(100 * MB + 1..=u64::MAX),
        }
    }
}

impl Age {
    const ALL: [Self; 5] = [Self::Any, Self::Day, Self::Week, Self::Month, Self::Year];

    /// Its words, on the button and in the menu.
    pub fn words(self) -> &'static str {
        match self {
            Self::Any => "Any date",
            Self::Day => "Last 24 hours",
            Self::Week => "Last 7 days",
            Self::Month => "Last 30 days",
            Self::Year => "Last 365 days",
        }
    }

    fn since(self, now: i64) -> Option<i64> {
        let days = match self {
            Self::Any => return None,
            Self::Day => 1,
            Self::Week => 7,
            Self::Month => 30,
            Self::Year => 365,
        };
        Some(now - days * 24 * 60 * 60)
    }
}

/// Where the text is looked for, and what narrows the search.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Filters {
    /// Look inside files, not at names.
    pub contents: bool,
    /// The type wanted.
    pub kind: Kind,
    /// The size wanted.
    pub size: Size,
    /// The age wanted.
    pub age: Age,
}

impl Filters {
    /// Whether the type, size or age leaves anything out.
    pub fn narrow(self) -> bool {
        Self {
            contents: false,
            ..self
        } != Self::default()
    }

    /// The search for `text`; `None` when it asks for nothing. Names need no
    /// text when a filter is set: all videos over 100 MB is a search. `now`
    /// is in seconds since 1970; `of_type` answers for [`Self::kind`].
    pub fn query<'a>(self, text: &str, now: i64, of_type: OfType<'a>) -> Option<Query<'a>> {
        let (text, tags, stars) = without_marks(text);
        let marked = !tags.is_empty() || stars.is_some();
        let query = Query {
            name: NameFilter::new(&text).filter(|_| !self.contents),
            contents: Contents::new(&text).filter(|_| self.contents),
            tags,
            stars,
            of_type: (self.kind != Kind::Any).then_some(of_type),
            size: self.size.bytes(),
            since: self.age.since(now),
        };
        (query.name.is_some()
            || query.contents.is_some()
            || !self.contents && (self.narrow() || marked))
            .then_some(query)
    }
}

/// `text` without its words such as `tag:sea` and `rating:4`, and what they
/// ask for: tags in lower case, and the least stars.
fn without_marks(text: &str) -> (String, Vec<String>, Option<u8>) {
    let (mut rest, mut tags, mut stars) = (Vec::new(), Vec::new(), None);
    for word in text.split_whitespace() {
        let asked = |start: &str| {
            let (name, value) = word.split_once(':')?;
            (name.eq_ignore_ascii_case(start) && !value.is_empty()).then_some(value)
        };
        let rating = asked("rating").and_then(|stars| stars.parse::<u8>().ok());
        if let Some(tag) = asked("tag") {
            tags.push(tag.to_lowercase());
        } else if let Some(rating @ 1..=5) = rating {
            stars = Some(rating);
        } else {
            rest.push(word);
        }
    }
    if tags.is_empty() && stars.is_none() {
        // As typed: a name can hold 2 spaces.
        return (text.trim().to_owned(), tags, stars);
    }
    (rest.join(" "), tags, stars)
}

/// One of the filters' menus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    /// The type.
    Kind,
    /// The size.
    Size,
    /// The age.
    Age,
}

/// A row of a filter's menu: the filters as they are once it is chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choice {
    /// The filters with this choice made.
    pub filters: Filters,
    icon: Icon,
}

impl Command for Choice {
    fn shortcut(&self) -> Option<String> {
        None
    }

    fn row_icon(&self) -> RowIcon {
        RowIcon::Symbol(self.icon)
    }
}

/// The menu of `which`, with a check mark on the choice that holds now.
pub fn filter_menu(now: Filters, which: Which) -> Vec<MenuEntry<Choice>> {
    let row = |label: &str, filters: Filters, icon: Icon| MenuEntry::Item {
        label: label.to_owned(),
        command: Choice {
            filters,
            icon: if filters == now { Icon::Check } else { icon },
        },
        enabled: true,
    };
    match which {
        Which::Kind => Kind::ALL
            .into_iter()
            .map(|kind| {
                let icon = match kind {
                    Kind::Any => Icon::File,
                    Kind::Folders => Icon::Folder,
                    Kind::Documents => Icon::FileText,
                    Kind::Pictures => Icon::Image,
                    Kind::Videos => Icon::Film,
                    Kind::Audio => Icon::Music,
                };
                row(kind.words(), Filters { kind, ..now }, icon)
            })
            .collect(),
        Which::Size => Size::ALL
            .into_iter()
            .map(|size| row(size.words(), Filters { size, ..now }, Icon::HardDrive))
            .collect(),
        Which::Age => Age::ALL
            .into_iter()
            .map(|age| row(age.words(), Filters { age, ..now }, Icon::Clock))
            .collect(),
    }
}

/// Describes the query's progress or why it ended.
pub fn status(query: &str, filters: Filters, count: usize, end: Option<End>) -> String {
    if query.trim().is_empty() && (filters.contents || !filters.narrow()) {
        return if filters.contents {
            "Type a word or phrase to look for inside the files of this folder and its subfolders."
        } else {
            "Type part of a name, or tag:sea or rating:4, to search this folder and its subfolders."
        }
        .to_owned();
    }
    match end {
        None if count == 0 => "Searching\u{2026}".to_owned(),
        None => format!("Searching\u{2026} {count} found"),
        Some(End::Complete) if count == 0 => match (filters.narrow(), filters.contents) {
            (true, _) => "No matches. Try other words, or a wider type, size or date.",
            (false, true) => "No file holds this text. Try other words.",
            (false, false) => "No matching filenames. Try a different name.",
        }
        .to_owned(),
        Some(End::Complete) if count == 1 => "1 match".to_owned(),
        Some(End::Complete) => format!("{count} matches"),
        Some(End::Limited) => format!(
            "Showing the first {count} matches. Narrow the search for more specific results."
        ),
        Some(End::Partial) => {
            format!("{count} found. Some files or folders could not be searched.")
        }
        Some(End::Unsupported) => "Choose an ordinary local folder to search.".to_owned(),
        Some(End::Unavailable) => {
            "This folder could not be searched. Reopen it or choose another folder.".to_owned()
        }
        Some(End::Cancelled) => "Search stopped.".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    #[test]
    fn words_can_ask_for_tags_and_stars() {
        let parts = |text: &str| without_marks(text);
        let tags = |tags: &[&str]| tags.iter().map(|tag| (*tag).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            parts(" two  spaces "),
            ("two  spaces".to_owned(), vec![], None)
        );
        assert_eq!(
            parts("img Tag:Sea rating:4 tag:sun jpg"),
            ("img jpg".to_owned(), tags(&["sea", "sun"]), Some(4))
        );
        assert_eq!(
            parts("tag: rating:9 a:b"),
            ("tag: rating:9 a:b".to_owned(), vec![], None)
        );
        let any = |_: &[u8], _: bool| true;
        assert!(Filters::default().query("tag:sea", NOW, &any).is_some());
    }

    #[test]
    fn a_search_needs_text_or_for_names_a_filter() {
        let any = |_: &[u8], _: bool| true;
        let none = Filters::default();
        let videos = Filters {
            kind: Kind::Videos,
            ..none
        };
        let inside = Filters {
            contents: true,
            ..videos
        };
        assert!(none.query("  ", NOW, &any).is_none());
        assert!(inside.query("", NOW, &any).is_none());
        assert!(videos.query("", NOW, &any).is_some());
        let both = |query: Option<Query<'_>>| {
            query.map(|query| (query.name.is_some(), query.contents.is_some()))
        };
        assert_eq!(both(none.query("a", NOW, &any)), Some((true, false)));
        assert_eq!(both(inside.query("a", NOW, &any)), Some((false, true)));
    }

    #[test]
    fn sizes_leave_no_gap_and_ages_count_back_from_now() {
        let any = |_: &[u8], _: bool| true;
        let query = |size, age| {
            Filters {
                size,
                age,
                ..Filters::default()
            }
            .query("a", NOW, &any)
        };
        for bytes in [0, 999_999, 1_000_000, 100_000_000, 100_000_001, u64::MAX] {
            let holding = Size::ALL
                .into_iter()
                .filter_map(Size::bytes)
                .filter(|range| range.contains(&bytes))
                .count();
            assert_eq!(holding, 1, "{bytes}");
        }
        let week = query(Size::Any, Age::Week).and_then(|query| query.since);
        assert_eq!(week, Some(NOW - 604_800));
    }

    #[test]
    fn a_kind_holds_the_types_its_name_says() {
        let documents = [
            "text/plain",
            "application/pdf",
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        ];
        assert!(
            documents
                .iter()
                .all(|mime| Kind::Documents.holds(mime, false))
        );
        assert!(!Kind::Documents.holds("application/zip", false));
        assert!(Kind::Folders.holds("inode/directory", true));
        assert!(
            !Kind::Pictures.holds("image/png", true),
            "a folder named .png"
        );
    }

    #[test]
    fn a_filter_s_menu_checks_the_choice_that_holds_and_keeps_the_others() {
        let now = Filters {
            size: Size::Large,
            age: Age::Day,
            ..Filters::default()
        };
        let rows: Vec<_> = filter_menu(now, Which::Size)
            .into_iter()
            .filter_map(|entry| match entry {
                MenuEntry::Item { command, .. } => Some(command),
                _ => None,
            })
            .collect();
        assert_eq!(rows.len(), 4);
        assert!(rows.iter().all(|row| row.filters.age == Age::Day));
        let checked: Vec<_> = rows.iter().filter(|row| row.icon == Icon::Check).collect();
        assert_eq!(checked.len(), 1);
        assert_eq!(checked[0].filters, now);
    }
}
