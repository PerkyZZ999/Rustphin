//! The Columns view (W-245), Miller columns: beside the folder a pane
//! shows, read-only columns of the folders above it, and of the folder
//! focused in it. The pane's own folder stays the one that Paste, New
//! Folder and the location bar act on. Each side column is read on a
//! worker thread and forgotten once no pane shows it.

use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    ffi::OsString,
    path::{Path, PathBuf},
};

use rune::{Color, El, col, el, icon, row, text};
use rustphin_core::natural_cmp;
use rustphin_view::{
    layout::ViewMode,
    metrics::{size, space},
};

use crate::{app::Ui, icons, pane::Pane, tabs::At};

/// The most columns of folders above the pane's folder.
pub const ABOVE: usize = 2;

/// The side columns read, by folder.
#[derive(Default)]
pub struct Columns {
    read: HashMap<PathBuf, Listing>,
}

enum Listing {
    Reading,
    /// The entries, and which of them are not hidden.
    Read(Vec<Item>, Vec<usize>),
    Failed,
}

struct Item {
    name: OsString,
    folder: bool,
    /// The row key: the name, lossily.
    key: String,
}

/// The folders above `pane`'s folder that show as columns, top first, at
/// most `room` of them.
pub fn above(pane: &Pane, room: usize) -> Vec<PathBuf> {
    let Some(location) = pane.location() else {
        return Vec::new();
    };
    let mut above: Vec<PathBuf> = location
        .ancestors()
        .skip(1)
        .take(room.min(ABOVE))
        .map(Path::to_path_buf)
        .collect();
    above.reverse();
    above
}

/// The folder focused in `pane`, whose entries show in the next column.
pub fn next(pane: &Pane) -> Option<PathBuf> {
    let row = pane.focus_row()?;
    let snapshot = pane.snapshot()?;
    (row < snapshot.len() && snapshot.is_container(row)).then(|| snapshot.entry_path(row))
}

/// Reads the columns that the shown panes in the Columns view want, and
/// forgets the others; true when that changed something.
pub fn follow(s: &mut Ui) -> bool {
    let tab = s.tabs.active_at().tab;
    let wanted: HashSet<PathBuf> = s
        .tabs
        .ats()
        .into_iter()
        .filter(|at| at.tab == tab)
        .map(|at| s.tabs.at(at))
        .filter(|pane| pane.mode() == ViewMode::Columns)
        .flat_map(|pane| above(pane, ABOVE).into_iter().chain(next(pane)))
        .collect();
    let before = s.miller.read.len();
    s.miller.read.retain(|path, _| wanted.contains(path));
    let mut changed = s.miller.read.len() != before;
    let poster = s.poster();
    for path in wanted {
        if s.miller.read.contains_key(&path) {
            continue;
        }
        s.miller.read.insert(path.clone(), Listing::Reading);
        changed = true;
        let folder = path.clone();
        poster.spawn(
            "columns",
            move || rustphin_platform::directory_completion::entries(&folder, false).ok(),
            move |s: &mut Ui, found| {
                if let Some(listing) = s.miller.read.get_mut(&path) {
                    *listing = match found {
                        Some(found) => {
                            let items = sorted(found);
                            let unhidden = (0..items.len())
                                .filter(|&i| !items[i].name.as_encoded_bytes().starts_with(b"."))
                                .collect();
                            Listing::Read(items, unhidden)
                        }
                        None => Listing::Failed,
                    };
                }
            },
        );
    }
    changed
}

/// Folders first, then by name as the pane sorts by default.
fn sorted(found: Vec<(OsString, bool)>) -> Vec<Item> {
    let mut items: Vec<Item> = found
        .into_iter()
        .map(|(name, folder)| Item {
            key: name.to_string_lossy().into_owned(),
            name,
            folder,
        })
        .collect();
    items.sort_by(|a, b| {
        b.folder
            .cmp(&a.folder)
            .then_with(|| natural_cmp(a.name.as_encoded_bytes(), b.name.as_encoded_bytes()))
    });
    items
}

/// The key of the row of columns of `pane`.
pub fn key(pane: &Pane) -> String {
    format!("{}/columns", pane.list_key())
}

/// The columns around the pane's own list `list`, which keeps the
/// pane's folder; `width` is the pane's.
pub fn view(s: &Ui, at: At, list: El, width: f32) -> El {
    let pane = s.tabs.at(at);
    let room = ((width - size::MILLER_ACTIVE - size::MILLER_COLUMN) / size::MILLER_COLUMN)
        .floor()
        .max(0.0) as usize;
    let location = pane.location();
    let mut columns = row().w_full().grow(1.0).min_h(0.0);
    for folder in above(pane, room) {
        // The folder on the way to the pane's is marked in its parent.
        let on_path = location
            .as_deref()
            .and_then(|location| location.strip_prefix(&folder).ok())
            .and_then(|below| below.components().next())
            .map(|part| part.as_os_str().to_owned());
        columns = columns.child(side(s, at, folder, on_path));
    }
    columns = columns.child(
        col()
            .w(size::MILLER_ACTIVE)
            .h_full()
            .min_h(0.0)
            .border_sides([0.0, 1.0, 0.0, 0.0], s.theme.border)
            .child(list),
    );
    match next(pane) {
        Some(folder) => columns.child(side(s, at, folder, None).grow(1.0)),
        None => columns.child(el().grow(1.0).h_full().fill(s.theme.content)),
    }
}

/// One read-only column of `folder`, marking `marked`.
fn side(s: &Ui, at: At, folder: PathBuf, marked: Option<OsString>) -> El {
    let t = &s.theme;
    let key = format!("columns/{}", folder.to_string_lossy());
    let shell = col()
        .key(key.clone())
        .w(size::MILLER_COLUMN)
        .h_full()
        .min_h(0.0)
        .fill(t.content)
        .border_sides([0.0, 1.0, 0.0, 0.0], t.border)
        .role("list")
        .label(
            rustphin_core::display_name(
                folder
                    .file_name()
                    .unwrap_or(folder.as_os_str())
                    .as_encoded_bytes(),
            )
            .into_owned(),
        );
    // A hidden folder on the way to the pane's shows all the same.
    let extra = on_path_hidden(s, at, &folder, marked.as_ref());
    let count = shown(s, at, &folder) + usize::from(extra.is_some());
    let words = match s.miller.read.get(&folder) {
        Some(Listing::Read(..)) if count > 0 => None,
        Some(Listing::Read(..)) => Some("This folder is empty"),
        Some(Listing::Failed) => Some("This folder cannot be read"),
        Some(Listing::Reading) | None => Some("Reading\u{2026}"),
    };
    if let Some(words) = words {
        return shell.child(
            el().padding(space::MD)
                .child(text(words).font(t.body()).color(t.text_muted).wrap()),
        );
    }
    let Some(Listing::Read(items, _)) = s.miller.read.get(&folder) else {
        return shell;
    };
    let marked_key = marked
        .as_ref()
        .and_then(|name| index_of(items, name))
        .map(|i| items[i].key.clone());
    let rows_folder = folder.clone();
    let key_folder = folder.clone();
    let rows = col()
        .key(format!("{key}/rows"))
        .w_full()
        .py(space::XS)
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            count,
            size::PLACE_ROW,
            move |s: &Ui, i| {
                let item = item_at(s, at, &key_folder, i, extra);
                Cow::Borrowed(item.map_or("", |item| item.key.as_str()))
            },
            move |s: &Ui, i| side_row(s, at, &rows_folder, i, marked.as_ref(), extra),
        )
        .reveal_selected(true)
        .virtual_selected_row(marked_key.as_deref());
    shell.scroll(rune::ScrollSpec::default()).child(rows)
}

/// How many entries the column of `folder` shows: hidden ones as the pane
/// at `at` does.
pub(crate) fn shown(s: &Ui, at: At, folder: &Path) -> usize {
    match s.miller.read.get(folder) {
        Some(Listing::Read(items, _)) if s.tabs.at(at).options().show_hidden => items.len(),
        Some(Listing::Read(_, unhidden)) => unhidden.len(),
        _ => 0,
    }
}

/// Where the folder `name` is among `items`, which are sorted folders
/// first: found by halves, as a column can hold many entries.
fn index_of(items: &[Item], name: &OsString) -> Option<usize> {
    items
        .binary_search_by(|item| {
            (!item.folder)
                .cmp(&false)
                .then_with(|| natural_cmp(item.name.as_encoded_bytes(), name.as_encoded_bytes()))
        })
        .ok()
}

/// The marked folder's place among the items, when it is hidden and the
/// pane at `at` leaves hidden entries out.
fn on_path_hidden(s: &Ui, at: At, folder: &Path, marked: Option<&OsString>) -> Option<usize> {
    let name = marked?;
    let Some(Listing::Read(items, _)) = s.miller.read.get(folder) else {
        return None;
    };
    (!s.tabs.at(at).options().show_hidden && name.as_encoded_bytes().starts_with(b"."))
        .then(|| index_of(items, name))
        .flatten()
}

/// The `i`th item that the column of `folder` shows, with the hidden item
/// `extra` among them.
fn item_at<'a>(
    s: &'a Ui,
    at: At,
    folder: &Path,
    i: usize,
    extra: Option<usize>,
) -> Option<&'a Item> {
    let Some(Listing::Read(items, unhidden)) = s.miller.read.get(folder) else {
        return None;
    };
    if s.tabs.at(at).options().show_hidden {
        return items.get(i);
    }
    let index = match extra {
        Some(extra) => {
            let before = unhidden.partition_point(|&j| j < extra);
            match i.cmp(&before) {
                std::cmp::Ordering::Less => *unhidden.get(i)?,
                std::cmp::Ordering::Equal => extra,
                std::cmp::Ordering::Greater => *unhidden.get(i - 1)?,
            }
        }
        None => *unhidden.get(i)?,
    };
    items.get(index)
}

fn side_row(
    s: &Ui,
    at: At,
    folder: &Path,
    i: usize,
    marked: Option<&OsString>,
    extra: Option<usize>,
) -> El {
    let Some(item) = item_at(s, at, folder, i, extra) else {
        return el();
    };
    let t = &s.theme;
    let current = marked == Some(&item.name);
    let ink = if current { t.on_selection } else { t.text };
    let path = folder.join(&item.name);
    let (folder, name, is_folder) = (folder.to_path_buf(), item.name.clone(), item.folder);
    row()
        .w_full()
        .h(size::PLACE_ROW)
        .px(space::SM)
        .gap(space::SM)
        .center_y()
        .hover(t.hover)
        .role("listitem")
        .label(item.key.clone())
        .focus_selected(current)
        .fill(if current {
            t.selection
        } else {
            Color::TRANSPARENT
        })
        // A folder opens in the pane; a file opens its folder, selected.
        .on_press(move |s: &mut Ui| {
            s.focus_pane(at);
            if is_folder {
                s.tabs.at_mut(at).open(path.clone());
            } else {
                let name = name.as_encoded_bytes().to_vec();
                crate::properties::reveal_in(s, folder.clone(), name);
            }
        })
        .child(
            icon(
                if item.folder {
                    &icons::FOLDER
                } else {
                    &icons::FILE
                },
                size::ICON,
            )
            .color(if current {
                t.on_selection
            } else {
                t.text_muted
            }),
        )
        .child(
            text(item.key.clone())
                .font(t.body())
                .color(ink)
                .truncate()
                .grow(1.0),
        )
}
