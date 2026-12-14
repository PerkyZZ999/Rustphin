//! The Folders panel (F7, W-242), as Dolphin's: the tree of
//! `rustphin_view::folder_tree`, which follows the active pane. Each open
//! folder is read on a worker thread.

use crate::widgets::Squircle;
use std::{borrow::Cow, path::PathBuf};

use rune::{Color, El, col, el, icon, row, text};
use rustphin_view::{
    folder_tree::{Fold, FolderTree},
    metrics::{size, space},
};

use crate::{app::Ui, icons};

/// The panel's tree, while the panel is shown.
pub struct Folders {
    pub tree: FolderTree,
    /// Bumped at each change, so the list asks for its keys again.
    version: u64,
}

/// Shows the panel, or hides it and forgets the tree.
pub fn toggle(s: &mut Ui) {
    s.folders = match s.folders.take() {
        Some(_) => None,
        None => Some(Folders {
            tree: FolderTree::new(PathBuf::from("/"), false),
            version: 0,
        }),
    };
    follow(s);
}

/// Follows the active pane's folder and starts the reads the tree wants;
/// true when the panel changed.
pub fn follow(s: &mut Ui) -> bool {
    let location = s.pane().location();
    let hidden = s.pane().options().show_hidden;
    let poster = s.poster();
    let Some(folders) = &mut s.folders else {
        return false;
    };
    // Hidden folders show as the active pane shows hidden entries.
    let mut changed = folders.tree.show_hidden(hidden);
    if let Some(location) = location
        && folders.tree.current() != Some(location.as_path())
    {
        let home = rustphin_platform::xdg::home();
        folders.tree.follow(&location, home.as_deref());
        changed = true;
    }
    for path in folders.tree.wanted() {
        changed = true;
        let folder = path.clone();
        poster.spawn(
            "folders",
            move || {
                // shortcut: a folder past SUBFOLDER_LIMIT shows its first folders only,
                // with no word that more exist; say so if anyone meets one.
                rustphin_platform::directory_completion::subfolders(&folder).ok()
            },
            move |s: &mut Ui, found| {
                if let Some(folders) = &mut s.folders {
                    folders.tree.read(&path, found);
                    folders.version += 1;
                }
            },
        );
    }
    if changed {
        folders.version += 1;
    }
    changed
}

fn toggle_row(s: &mut Ui, path: &std::path::Path) {
    if let Some(folders) = &mut s.folders {
        folders.tree.toggle(path);
        follow(s);
    }
}

/// The panel, when it is shown: it fills the side column below the places.
pub fn view(s: &Ui) -> Option<El> {
    let folders = s.folders.as_ref()?;
    let t = &s.theme;
    // Named once it shows: the list reveals a row when the name changes.
    let current = folders.tree.current_row().map(|row| row.key.as_str());
    let rows = col()
        .key("folders/rows")
        .w_full()
        .py(space::XS)
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            folders.tree.rows().len(),
            size::PLACE_ROW,
            |s: &Ui, index| {
                let key = s
                    .folders
                    .as_ref()
                    .and_then(|folders| folders.tree.rows().get(index));
                Cow::Borrowed(key.map_or("", |row| row.key.as_str()))
            },
            tree_row,
        )
        .virtual_rows_version(folders.version)
        // The folder shown scrolls into view, as in Dolphin.
        .reveal_selected(true)
        .virtual_selected_row(current);
    let top = if s.places_visible() { 1.0 } else { 0.0 };
    let panel = col()
        .key("folders")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(t.chrome)
        .border_sides([top, 1.0, 0.0, 0.0], t.border)
        .role("tree")
        .label("Folders")
        .scroll(rune::ScrollSpec::default())
        .child(rows);
    Some(rune_kit::ScrollBar::scroll_bar_styled(
        panel,
        crate::widgets::scroll_bar(t),
    ))
}

fn tree_row(s: &Ui, index: usize) -> El {
    let Some(row_of) = s
        .folders
        .as_ref()
        .and_then(|folders| folders.tree.rows().get(index).map(|row| (folders, row)))
    else {
        return el();
    };
    let (folders, line) = row_of;
    let t = &s.theme;
    let current = folders.tree.current() == Some(line.path.as_path());
    let ink = if current { t.on_selection } else { t.text };
    let open = matches!(line.fold, Fold::Open | Fold::Reading);
    let chevron = match line.fold {
        Fold::Leaf => el().w(size::ICON).h(size::ICON),
        fold => {
            let path = line.path.clone();
            el().w(size::ICON)
                .h(size::ICON)
                .center()
                .role("button")
                .label(if fold == Fold::Closed {
                    "Expand"
                } else {
                    "Collapse"
                })
                .on_press(move |s: &mut Ui| toggle_row(s, &path))
                .child(
                    icon(
                        if open {
                            &icons::CHEVRON_DOWN
                        } else {
                            &icons::CHEVRON_RIGHT
                        },
                        size::ICON_SMALL,
                    )
                    .color(if current {
                        t.on_selection
                    } else {
                        t.text_muted
                    }),
                )
        }
    };
    let path = line.path.clone();
    let depth = line.depth as f32;
    // As in Places: the fill sits 8 px inside the panel, and the whole
    // row takes presses.
    let mut item = row()
        .w_full()
        .h(size::PLACE_ROW)
        .px(space::SM)
        .center_y()
        .hover_group()
        .role("treeitem")
        .label(line.name.clone())
        .focus_selected(current)
        .on_press(move |s: &mut Ui| {
            if s.pane().location().as_deref() != Some(path.as_path()) {
                s.pane_mut().open(path.clone());
            }
        });
    if line.fold != Fold::Leaf {
        item = item.expanded(open);
    }
    let fill = row()
        .key("fill")
        .grow(1.0)
        .h_full()
        .pl(space::XS + depth * space::LG)
        .pr(space::XS)
        .gap(space::XS)
        .center_y()
        .squircle(size::RADIUS)
        .fill(if current {
            t.selection
        } else {
            Color::TRANSPARENT
        });
    let fill = if current {
        fill
    } else {
        fill.group_fill(t.hover)
    };
    item.child(
        fill.child(chevron)
            .child(
                icon(
                    if open {
                        &icons::FOLDER_OPEN
                    } else {
                        &icons::FOLDER
                    },
                    size::PLACE_ICON,
                )
                .color(if current {
                    t.on_selection
                } else {
                    t.text_muted
                }),
            )
            .child(
                text(line.name.clone())
                    .font(t.body())
                    .color(ink)
                    .truncate()
                    .grow(1.0),
            ),
    )
}
