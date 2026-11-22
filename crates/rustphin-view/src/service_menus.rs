//! Service menus in the context menu and the palette (S15, R-022, D-045):
//! where each action goes and what kinds of entries a selection holds. The
//! files are found, read and matched by `rustphin_platform::service_menus`.

use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
    sync::Arc,
};

use rustphin_platform::service_menus::{Action, Item, Priority, Selected, ServiceMenu};

use crate::{
    icons::Icon,
    menu::{MenuCommand, MenuEntry},
};

/// Files looked into for one selection; the rest whose name tells no type
/// count as plain files.
pub const LOOKED_INTO: usize = 64;

/// An action as a menu row or a palette row holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceChoice {
    /// `rustphin_platform::service_menus::Action::id`.
    pub id: String,
    /// The words on the row.
    pub name: String,
    /// The action's own icon, when the theme has it.
    pub icon: Option<Arc<Path>>,
}

/// The rows the service menus add to a selection's context menu.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServiceRows {
    /// In the menu itself, after Open with.
    pub top: Vec<MenuEntry>,
    /// In Actions, however few (D-045).
    pub actions: Vec<MenuEntry>,
}

impl ServiceRows {
    /// Every action, each once, in the menu's order: the palette's rows.
    pub fn choices(&self) -> Vec<ServiceChoice> {
        fn add(entries: &[MenuEntry], found: &mut Vec<ServiceChoice>) {
            for entry in entries {
                match entry {
                    MenuEntry::Item {
                        command: MenuCommand::Service(choice),
                        ..
                    } => found.push(choice.clone()),
                    MenuEntry::Submenu { items, .. } => add(items, found),
                    _ => {}
                }
            }
        }
        let mut found = Vec::new();
        add(&self.top, &mut found);
        add(&self.actions, &mut found);
        let mut seen = HashSet::new();
        found.retain(|choice| seen.insert(choice.id.clone()));
        found
    }
}

/// One list of rows being gathered: the actions outside a submenu, and
/// those of each submenu by its name.
#[derive(Default)]
struct Gathered<'a> {
    single: Vec<&'a Item>,
    submenus: BTreeMap<&'a str, Vec<&'a Item>>,
}

/// Where the actions of `menus` go: top-level ones in the menu, the others
/// in Actions, Important ones first; in each, submenus before single
/// actions, sorted by name between separators (SERVICE_MENUS_PLAN.md).
/// `icon` finds an action's icon file.
pub fn rows(menus: &[&ServiceMenu], icon: impl Fn(&Action) -> Option<Arc<Path>>) -> ServiceRows {
    let mut lists: [Gathered<'_>; 3] = Default::default();
    for menu in menus {
        let list = &mut lists[match menu.priority {
            Priority::TopLevel => 0,
            Priority::Important => 1,
            Priority::Normal => 2,
        }];
        match &menu.submenu {
            Some(name) => list.submenus.entry(name).or_default(),
            None => &mut list.single,
        }
        .extend(&menu.items);
    }
    let [top, important, normal] = lists;
    let mut rows = ServiceRows::default();
    place(top, &mut rows.top, &icon);
    place(important, &mut rows.actions, &icon);
    place(normal, &mut rows.actions, &icon);
    rows
}

fn place(
    list: Gathered<'_>,
    into: &mut Vec<MenuEntry>,
    icon: &impl Fn(&Action) -> Option<Arc<Path>>,
) {
    let mut submenus: Vec<_> = list.submenus.into_iter().collect();
    submenus.sort_by_key(|(name, _)| name.to_lowercase());
    for (name, items) in submenus {
        let items = sorted(&items, icon);
        if !items.is_empty() {
            into.push(MenuEntry::Submenu {
                label: name.to_owned(),
                icon: Icon::Menu,
                items,
            });
        }
    }
    into.extend(sorted(&list.single, icon));
}

/// Items sorted by name between their separators, with no separator at
/// either end or beside another.
fn sorted(items: &[&Item], icon: &impl Fn(&Action) -> Option<Arc<Path>>) -> Vec<MenuEntry> {
    let mut entries = Vec::new();
    for group in items.split(|item| matches!(item, Item::Separator)) {
        let mut actions: Vec<&Action> = group
            .iter()
            .filter_map(|item| match item {
                Item::Action(action) => Some(action),
                Item::Separator => None,
            })
            .collect();
        if actions.is_empty() {
            continue;
        }
        actions.sort_by_key(|action| (action.name.to_lowercase(), &action.id));
        if !entries.is_empty() {
            entries.push(MenuEntry::Separator);
        }
        entries.extend(actions.into_iter().map(|action| MenuEntry::Item {
            label: action.name.clone(),
            command: MenuCommand::Service(ServiceChoice {
                id: action.id.clone(),
                name: action.name.clone(),
                icon: icon(action),
            }),
            enabled: true,
        }));
    }
    entries
}

/// A selection as service menus match it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Kinds {
    /// The kinds its names tell, each once.
    pub known: Vec<Selected>,
    /// Entries (by their index in what was given) to tell by their content,
    /// at most [`LOOKED_INTO`].
    pub unknown: Vec<usize>,
}

/// The kinds of `entries`, each `(type by name, is a folder)`.
pub fn kinds<'a>(entries: impl IntoIterator<Item = (&'a str, bool)>) -> Kinds {
    let mut kinds = Kinds::default();
    let mut seen = HashSet::new();
    for (index, (mime, directory)) in entries.into_iter().enumerate() {
        let unknown = !directory && mime == rustphin_platform::mime::UNKNOWN;
        if unknown && kinds.unknown.len() < LOOKED_INTO {
            kinds.unknown.push(index);
        } else if seen.insert((mime, directory)) {
            kinds.known.push(Selected {
                mime: mime.to_owned(),
                directory,
            });
        }
    }
    kinds
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn menu(entry: &str, actions: &[&str]) -> ServiceMenu {
        let mut text = format!(
            "[Desktop Entry]\nMimeType=all/all;\n{entry}\nActions={}\n",
            actions.join(";")
        );
        for name in actions.iter().filter(|name| **name != "_SEPARATOR_") {
            text.push_str(&format!(
                "[Desktop Action {name}]\nName={name}\nExec=run %F\n"
            ));
        }
        let file = format!("/menus/{}.desktop", actions.join("-"));
        rustphin_platform::service_menus::parse(Path::new(&file), text.as_bytes()).unwrap()
    }

    /// The rows as words: `Name[a, b]` for a submenu, `-` for a separator.
    fn words(entries: &[MenuEntry]) -> Vec<String> {
        entries
            .iter()
            .map(|entry| match entry {
                MenuEntry::Item { label, .. } => label.clone(),
                MenuEntry::Submenu { label, items, .. } => {
                    format!("{label}[{}]", words(items).join(", "))
                }
                MenuEntry::Separator => "-".to_owned(),
            })
            .collect()
    }

    fn placed(menus: &[ServiceMenu]) -> ServiceRows {
        rows(&menus.iter().collect::<Vec<_>>(), |_| None)
    }

    #[test]
    fn top_level_actions_are_in_the_menu_and_a_single_other_one_still_in_actions() {
        let rows = placed(&[
            menu("X-KDE-Priority=TopLevel", &["Rotate"]),
            menu("", &["Count"]),
        ]);
        assert_eq!(words(&rows.top), ["Rotate"]);
        assert_eq!(words(&rows.actions), ["Count"]);
    }

    #[test]
    fn important_actions_come_first_and_submenus_before_single_actions() {
        let rows = placed(&[
            menu("", &["Alpha"]),
            menu("X-KDE-Submenu=Send to", &["Phone"]),
            menu("X-KDE-Priority=Important", &["Zeta"]),
            menu("X-KDE-Submenu=convert", &["PNG"]),
            menu("X-KDE-Submenu=Send to", &["Email"]),
        ]);
        assert_eq!(
            words(&rows.actions),
            ["Zeta", "convert[PNG]", "Send to[Email, Phone]", "Alpha"]
        );
    }

    #[test]
    fn a_top_level_submenu_stands_in_the_menu() {
        let rows = placed(&[menu(
            "X-KDE-Priority=TopLevel\nX-KDE-Submenu=Tools",
            &["One"],
        )]);
        assert_eq!(words(&rows.top), ["Tools[One]"]);
        assert!(rows.actions.is_empty());
    }

    #[test]
    fn actions_sort_by_name_between_their_separators() {
        let rows = placed(&[menu(
            "",
            &[
                "_SEPARATOR_",
                "b",
                "A",
                "_SEPARATOR_",
                "_SEPARATOR_",
                "d",
                "c",
                "_SEPARATOR_",
            ],
        )]);
        assert_eq!(words(&rows.actions), ["A", "b", "-", "c", "d"]);
    }

    #[test]
    fn the_palette_gets_every_action_in_submenus_too() {
        let rows = placed(&[
            menu("X-KDE-Priority=TopLevel", &["Rotate"]),
            menu("X-KDE-Submenu=Send to", &["Phone"]),
        ]);
        let names: Vec<String> = rows.choices().into_iter().map(|c| c.name).collect();
        assert_eq!(names, ["Rotate", "Phone"]);
    }

    #[test]
    fn a_selection_s_kinds_are_each_said_once() {
        let kinds = kinds([
            ("image/png", false),
            ("application/octet-stream", false),
            ("image/png", false),
            ("inode/directory", true),
        ]);
        let known: Vec<&str> = kinds.known.iter().map(|kind| kind.mime.as_str()).collect();
        assert_eq!(known, ["image/png", "inode/directory"]);
        assert_eq!(kinds.unknown, [1]);
    }

    #[test]
    fn only_so_many_files_are_looked_into_and_the_rest_are_still_files() {
        let kinds = kinds(std::iter::repeat_n(
            ("application/octet-stream", false),
            LOOKED_INTO + 3,
        ));
        assert_eq!(kinds.unknown.len(), LOOKED_INTO);
        assert_eq!(
            kinds.known,
            [Selected {
                mime: "application/octet-stream".into(),
                directory: false
            }]
        );
    }
}
