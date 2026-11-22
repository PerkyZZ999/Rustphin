//! Change icon… in the places panel (W-209): the hundred icons offered,
//! half for development, the internet and computers, and the choice being
//! made. What is chosen is kept in Rustphin's own groups file (D-008).

/// Icons of one kind, under a heading.
#[derive(Debug)]
pub struct Section {
    /// The heading.
    pub title: &'static str,
    /// The icons, by Lucide's names, in whole rows of [`COLUMNS`].
    pub icons: &'static [&'static str],
}

/// The icons in a row of the picker.
pub const COLUMNS: usize = 10;

/// Every icon offered, by kind.
pub const SECTIONS: &[Section] = &[
    Section {
        title: "Development",
        icons: &[
            "code",
            "terminal",
            "square-terminal",
            "file-code",
            "folder-code",
            "braces",
            "binary",
            "bug",
            "git-branch",
            "git-pull-request",
            "git-merge",
            "package",
            "boxes",
            "blocks",
            "database",
            "workflow",
            "bot",
            "webhook",
            "flask-conical",
            "regex",
        ],
    },
    Section {
        title: "Internet",
        icons: &[
            "globe",
            "wifi",
            "network",
            "cloud",
            "cloud-download",
            "server",
            "rss",
            "mail",
            "at-sign",
            "radio-tower",
        ],
    },
    Section {
        title: "Computers",
        icons: &[
            "monitor",
            "laptop",
            "pc-case",
            "cpu",
            "memory-stick",
            "microchip",
            "circuit-board",
            "hard-drive",
            "usb",
            "keyboard",
            "mouse",
            "printer",
            "smartphone",
            "tablet",
            "bluetooth",
            "router",
            "cable",
            "power",
            "settings",
            "wrench",
        ],
    },
    Section {
        title: "Files and work",
        icons: &[
            "folder",
            "folder-open",
            "folder-heart",
            "file-text",
            "archive",
            "bookmark",
            "briefcase",
            "building-2",
            "calendar",
            "chart-column",
            "clipboard-list",
            "credit-card",
            "graduation-cap",
            "book-open",
            "notebook-pen",
            "presentation",
            "receipt",
            "wallet",
            "scale",
            "library",
        ],
    },
    Section {
        title: "Media and play",
        icons: &[
            "image",
            "camera",
            "film",
            "music",
            "headphones",
            "mic",
            "palette",
            "brush",
            "gamepad-2",
            "dices",
        ],
    },
    Section {
        title: "Life",
        icons: &[
            "house",
            "heart",
            "star",
            "users",
            "baby",
            "paw-print",
            "leaf",
            "tree-pine",
            "sun",
            "moon",
            "coffee",
            "utensils",
            "shopping-cart",
            "car",
            "plane",
            "map-pin",
            "gift",
            "dumbbell",
            "rocket",
            "key-round",
        ],
    },
];

/// Every icon offered, as the picker lays them out.
pub fn all() -> impl Iterator<Item = &'static str> {
    SECTIONS
        .iter()
        .flat_map(|section| section.icons.iter().copied())
}

/// The offered icon of this name; `None` for a name this build does not
/// offer (the file is hand-edited, or a later Rustphin's).
pub fn find(name: &str) -> Option<&'static str> {
    all().find(|icon| *icon == name)
}

/// An icon's name as read: "git-pull-request" is "Git pull request", and
/// the number Lucide ends a variant with is left out.
pub fn label(name: &str) -> String {
    let words: Vec<&str> = name
        .split('-')
        .filter(|word| !word.chars().all(|c| c.is_ascii_digit()))
        .collect();
    let mut label = words.join(" ");
    if let Some(first) = label.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    label
}

/// Where an arrow key takes the choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// To the icon before.
    Left,
    /// To the icon after.
    Right,
    /// To the icon above, across headings.
    Up,
    /// To the icon below, across headings.
    Down,
}

/// What an icon is being changed for, and what is chosen so far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconPicker {
    key: String,
    name: String,
    usual: &'static str,
    chosen: Option<&'static str>,
}

impl IconPicker {
    /// A picker for the item kept as `key` and shown as `name`, whose icon
    /// without a choice is `usual` and whose choice now is `chosen`.
    pub fn new(
        key: String,
        name: String,
        usual: &'static str,
        chosen: Option<&'static str>,
    ) -> Self {
        Self {
            key,
            name,
            usual,
            chosen,
        }
    }

    /// What the choice is kept under.
    pub fn key(&self) -> &str {
        &self.key
    }

    /// The dialog's title.
    pub fn title(&self) -> String {
        format!("Change the icon of \u{201c}{}\u{201d}", self.name)
    }

    /// The icon chosen; `None` for the usual one.
    pub fn chosen(&self) -> Option<&'static str> {
        self.chosen
    }

    /// The icon the item would show.
    pub fn shown(&self) -> &'static str {
        self.chosen.unwrap_or(self.usual)
    }

    /// The choice in words.
    pub fn says(&self) -> String {
        match self.chosen {
            Some(icon) => label(icon),
            None => format!("Default ({})", label(self.usual)),
        }
    }

    /// Chooses `icon`; `None` for the usual one.
    pub fn choose(&mut self, icon: Option<&'static str>) {
        self.chosen = icon;
    }

    /// An arrow key: the choice moves and stops at the edges, starting on
    /// the first icon.
    pub fn step(&mut self, step: Step) {
        let icons: Vec<&'static str> = all().collect();
        let at = self
            .chosen
            .and_then(|chosen| icons.iter().position(|icon| *icon == chosen));
        let to = match (at, step) {
            (None, _) => Some(0),
            (Some(at), Step::Left) => at.checked_sub(1),
            (Some(at), Step::Right) => Some(at + 1),
            (Some(at), Step::Up) => at.checked_sub(COLUMNS),
            (Some(at), Step::Down) => Some(at + COLUMNS),
        };
        if let Some(icon) = to.and_then(|to| icons.get(to)) {
            self.chosen = Some(icon);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn a_hundred_different_icons_half_of_them_technical_in_whole_rows() {
        assert_eq!(all().count(), 100);
        assert_eq!(all().collect::<HashSet<_>>().len(), 100, "none twice");
        let technical: usize = SECTIONS
            .iter()
            .filter(|s| ["Development", "Internet", "Computers"].contains(&s.title))
            .map(|s| s.icons.len())
            .sum();
        assert_eq!(technical, 50);
        for section in SECTIONS {
            assert_eq!(section.icons.len() % COLUMNS, 0, "{}", section.title);
        }
    }

    #[test]
    fn arrows_walk_the_grid_across_headings_and_stop_at_its_edges() {
        let icons: Vec<_> = all().collect();
        let mut picker = IconPicker::new("1".into(), "Code".into(), "folder", None);
        picker.step(Step::Down);
        assert_eq!(picker.chosen(), Some(icons[0]), "starts on the first");
        picker.step(Step::Up);
        picker.step(Step::Left);
        assert_eq!(picker.chosen(), Some(icons[0]), "the first edge holds");
        picker.step(Step::Down);
        picker.step(Step::Down);
        assert_eq!(picker.chosen(), Some(icons[20]), "into the next section");
        picker.step(Step::Right);
        assert_eq!(picker.chosen(), Some(icons[21]));
        picker.step(Step::Up);
        assert_eq!(picker.chosen(), Some(icons[11]));
        picker.choose(Some(icons[99]));
        picker.step(Step::Right);
        picker.step(Step::Down);
        assert_eq!(picker.chosen(), Some(icons[99]), "the last edge holds");
    }

    #[test]
    fn the_choice_is_said_in_words_and_can_go_back_to_the_usual_icon() {
        let mut picker = IconPicker::new("1".into(), "Code".into(), "folder", None);
        assert_eq!(
            (picker.shown(), picker.says().as_str()),
            ("folder", "Default (Folder)")
        );
        picker.choose(find("git-pull-request"));
        assert_eq!(picker.says(), "Git pull request");
        picker.choose(find("gamepad-2"));
        assert_eq!(picker.says(), "Gamepad");
        picker.choose(None);
        assert_eq!(picker.shown(), "folder");
        assert_eq!(find("no-such-icon"), None);
    }
}
