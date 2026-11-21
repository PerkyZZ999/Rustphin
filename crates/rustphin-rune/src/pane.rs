//! One browsing pane on RUNE (W-173c; the full item views are W-173d): the
//! folder's entries from the core's snapshots as a details list, built only
//! where it shows (`virtual_rows`, keyed by the core's entry id so a row keeps
//! its identity across sorts and live updates).

use std::{borrow::Cow, path::PathBuf, sync::Arc};

use rune::{Color, El, GrowthSpec, ScrollSpec, Tx, col, el, icon, row, text};
use rustphin_core::{DirectoryModel, ModelEvent, RealFs, Snapshot};
use rustphin_view::metrics::{size, space};

use crate::{app::Ui, icons, theme::Theme};

/// The list's scroll viewport, for scroll requests.
pub const LIST: &str = "pane/list";

/// A pane: the model it asks, the snapshot it shows, and what is selected.
#[derive(Default)]
pub struct Pane {
    model: Option<DirectoryModel>,
    incoming: Option<flume::Receiver<Arc<Snapshot>>>,
    snapshot: Option<Arc<Snapshot>>,
    /// The selected entry, by the core's entry id (stable across sorts).
    selected: Option<u32>,
    /// Why the model could not start, said in the status line.
    error: Option<String>,
}

impl Pane {
    /// Starts the pane's model and opens `folder`. `wake` is called from the
    /// model's thread whenever a snapshot is ready.
    pub fn start(&mut self, folder: PathBuf, wake: rune::Waker) {
        match DirectoryModel::new(Arc::new(RealFs)) {
            Ok((mut model, events)) => {
                let (sender, incoming) = flume::unbounded();
                let spawned = std::thread::Builder::new()
                    .name("rustphin-pane".into())
                    .spawn(move || {
                        while let Ok(event) = events.recv() {
                            if let ModelEvent::Snapshot(snapshot) = event {
                                if sender.send(snapshot).is_err() {
                                    break;
                                }
                                wake();
                            }
                        }
                    });
                if let Err(error) = spawned {
                    self.error = Some(format!("The folder cannot be listed: {error}"));
                    return;
                }
                model.open(folder);
                self.model = Some(model);
                self.incoming = Some(incoming);
            }
            Err(error) => self.error = Some(format!("The folder cannot be listed: {error}")),
        }
    }

    /// Takes the newest snapshot; true when the view must change.
    pub fn take_snapshots(&mut self) -> bool {
        let Some(incoming) = &self.incoming else {
            return false;
        };
        let newest = incoming.try_iter().last();
        let changed = newest.is_some();
        if let Some(snapshot) = newest {
            self.snapshot = Some(snapshot);
        }
        changed
    }

    /// The folder whose entries are shown, if any: the snapshot's, not the
    /// model's, so the title never names a folder before its entries show.
    pub fn location(&self) -> Option<PathBuf> {
        self.snapshot.as_ref().map(|s| s.path().to_owned())
    }

    /// Opens `folder` in the pane.
    pub fn open(&mut self, folder: PathBuf) {
        if let Some(model) = self.model.as_mut() {
            self.selected = None;
            model.open(folder);
        }
    }

    /// Goes to the parent folder; false at the root.
    pub fn up(&mut self) -> bool {
        let went = self.model.as_mut().and_then(DirectoryModel::up).is_some();
        if went {
            self.selected = None;
        }
        went
    }

    /// Goes back in the pane's history; false when there is nothing back.
    pub fn back(&mut self) -> bool {
        self.model.as_mut().and_then(DirectoryModel::back).is_some()
    }

    /// Opens the selected entry if it is a folder; true when it was.
    pub fn open_selected(&mut self) -> bool {
        let Some((snapshot, id)) = self.snapshot.clone().zip(self.selected) else {
            return false;
        };
        let Some(row) = snapshot.row_of_entry(id) else {
            return false;
        };
        if !snapshot.is_container(row) {
            return false;
        }
        self.open(snapshot.entry_path(row));
        true
    }

    /// Moves the selection `by` rows (negative: up), clamped to the list.
    pub fn move_selection(&mut self, by: isize, tx: &mut Tx) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        if snapshot.is_empty() {
            return;
        }
        let current = self.selected.and_then(|id| snapshot.row_of_entry(id));
        let row = match current {
            Some(row) => row.saturating_add_signed(by).min(snapshot.len() - 1),
            None => 0,
        };
        let id = snapshot.entry_id(row);
        self.selected = Some(id);
        tx.scroll_into_view(id.to_string());
    }

    /// The path of the entry `id`, while it is listed.
    pub fn path_of(&self, id: u32) -> Option<PathBuf> {
        let snapshot = self.snapshot.as_ref()?;
        snapshot
            .row_of_entry(id)
            .map(|row| snapshot.entry_path(row))
    }

    /// The status line: the count, or what is happening.
    pub fn status(&self) -> String {
        if let Some(error) = &self.error {
            return error.clone();
        }
        match &self.snapshot {
            None => "Opening…".to_owned(),
            Some(s) if s.is_loading() => format!("{} items so far…", s.len()),
            Some(s) if s.is_empty() => "This folder is empty".to_owned(),
            Some(s) if s.len() == 1 => "1 item".to_owned(),
            Some(s) => format!("{} items", s.len()),
        }
    }

    /// The list, built only where it shows.
    pub fn view(&self, t: &Theme) -> El {
        let count = self.snapshot.as_ref().map_or(0, |s| s.len());
        let generation = self.snapshot.as_ref().map_or(0, |s| s.generation());
        let rows = col()
            .key("pane/rows")
            .w_full()
            .px(space::XS)
            .growth(GrowthSpec::default())
            .role("list")
            .label("Folder contents")
            .virtual_rows(count, size::ROW, row_key, entry_row)
            .virtual_rows_version(generation);
        col()
            .key(LIST)
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .fill(t.content)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(rows)
    }
}

fn row_key(s: &Ui, i: usize) -> Cow<'_, str> {
    match s.pane.snapshot.as_ref() {
        Some(snapshot) => Cow::Owned(snapshot.entry_id(i).to_string()),
        None => Cow::Borrowed(""),
    }
}

fn entry_row(s: &Ui, i: usize) -> El {
    let t = &s.theme;
    let Some(snapshot) = s.pane.snapshot.as_ref() else {
        return el();
    };
    let id = snapshot.entry_id(i);
    // Names are bytes; this lossy text is for drawing only.
    let name = String::from_utf8_lossy(snapshot.name(i)).into_owned();
    let folder = snapshot.is_container(i);
    let selected = s.pane.selected == Some(id);
    let ink = if selected { t.on_selection } else { t.text };
    row()
        .w_full()
        .h(size::ROW)
        .px(space::SM)
        .gap(space::SM)
        .center_y()
        .radius(rustphin_view::metrics::size::RADIUS)
        .fill(if selected {
            t.selection
        } else {
            Color::TRANSPARENT
        })
        .hover(t.hover)
        .role("listitem")
        .label(name.clone())
        .on_press(move |s: &mut Ui| s.pane.selected = Some(id))
        .on_drag(move |s: &mut Ui, drag, _| {
            // The first move past the threshold hands the drag to the desktop.
            if drag.phase == rune::Phase::Move && drag.data == 0.0 {
                drag.data = 1.0;
                if let Some(path) = s.pane.path_of(id) {
                    s.desktop.drag_out(&[path]);
                }
            }
        })
        .on_double_press(move |s: &mut Ui| {
            s.pane.selected = Some(id);
            s.pane.open_selected();
        })
        .child(
            icon(
                if folder { &icons::FOLDER } else { &icons::FILE },
                size::ICON,
            )
            .color(if selected {
                t.on_selection
            } else {
                t.text_muted
            }),
        )
        .child(
            text(name)
                .font(t.name())
                .color(ink)
                .truncate_middle()
                .grow(1.0)
                .shrink(),
        )
}
