//! The location bar's bounded worker and its keyboard-operated list.

use crate::widgets::Squircle;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering::Relaxed},
};

use rune::{Color, El, Key, KeyEvent, Mods, Tx, col, el, row, text};
use rustphin_view::{
    location_completion::{Query, Suggestion},
    metrics::{size, space},
};

use super::editing_here;
use crate::app::Ui;

pub const LIST: &str = "location-suggestions";

/// At most one directory read per window and only the newest query waiting.
#[derive(Default)]
pub(super) struct Completion {
    generation: u64,
    running: Option<Arc<AtomicBool>>,
    pending: Option<Query>,
    pub(super) rows: Vec<Suggestion>,
    pub(super) selected: Option<usize>,
}

impl Completion {
    pub(super) fn clear(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        if let Some(stop) = &self.running {
            stop.store(true, Relaxed);
        }
        self.pending = None;
        self.rows.clear();
        self.selected = None;
    }

    fn publish(&mut self, generation: u64, rows: Vec<Suggestion>) {
        if generation == self.generation {
            self.rows = rows;
        }
    }
}

impl Drop for Completion {
    fn drop(&mut self) {
        if let Some(stop) = &self.running {
            stop.store(true, Relaxed);
        }
    }
}

pub(super) fn changed(s: &mut Ui) {
    s.location.completion.clear();
    if !editing_here(s) || s.admin() {
        return;
    }
    let Some(edit) = &s.location.editing else {
        return;
    };
    let home = rustphin_platform::xdg::home();
    let base = s
        .pane()
        .location_path()
        .unwrap_or_else(|| std::path::Path::new(""));
    s.location.completion.pending = Query::new(&edit.text, base, home.as_deref())
        .filter(|query| crate::remote::root_of(&query.parent).is_none());
    start(s);
}

fn start(s: &mut Ui) {
    let completion = &mut s.location.completion;
    if completion.running.is_some() {
        return;
    }
    let Some(query) = completion.pending.take() else {
        return;
    };
    let stop = Arc::new(AtomicBool::new(false));
    completion.running = Some(Arc::clone(&stop));
    let generation = completion.generation;
    let poster = s.poster();
    if let Err(error) = std::thread::Builder::new()
        .name("rustphin-location".to_owned())
        .spawn(move || {
            // An unfinished path can name a missing or unreadable parent.
            // The normal submit path reports the error if the user opens it.
            let rows = rustphin_platform::directory_completion::folders(
                &query.parent,
                &query.prefix,
                || stop.load(Relaxed),
            )
            .unwrap_or_default()
            .into_iter()
            .map(|name| query.suggestion(name))
            .collect();
            poster.post(move |s| arrived(s, generation, rows));
        })
    {
        eprintln!("rustphin: location completion worker could not start: {error}");
        s.location.completion.running = None;
    }
}

fn arrived(s: &mut Ui, generation: u64, rows: Vec<Suggestion>) {
    s.location.completion.running = None;
    if !editing_here(s) || !s.location.editing.as_ref().is_some_and(|edit| edit.focused) {
        s.location.completion.clear();
        return;
    }
    s.location.completion.publish(generation, rows);
    start(s);
}

pub(super) fn key(s: &mut Ui, key: &KeyEvent, tx: &mut Tx) -> bool {
    if key.mods != Mods::default() {
        return false;
    }
    let completion = &mut s.location.completion;
    let count = completion.rows.len();
    match key.key {
        Key::Down if count > 0 => {
            completion.selected = Some(completion.selected.map_or(0, |at| (at + 1) % count));
        }
        Key::Up if count > 0 => {
            completion.selected = Some(
                completion
                    .selected
                    .map_or(count - 1, |at| (at + count - 1) % count),
            );
        }
        Key::Tab if count > 0 => {
            let at = completion.selected.unwrap_or(0);
            if let Some(edit) = &mut s.location.editing {
                edit.replace_text(completion.rows[at].input.clone());
            }
            completion.clear();
        }
        Key::Enter => {
            let Some(at) = completion.selected else {
                return false;
            };
            open(s, at, tx);
        }
        Key::Escape if count > 0 => completion.clear(),
        Key::Escape => {
            s.location.close();
            tx.blur();
        }
        _ => return false,
    }
    true
}

fn open(s: &mut Ui, at: usize, tx: &mut Tx) {
    if editing_here(s)
        && let Some(suggestion) = s.location.completion.rows.get(at)
    {
        let path = suggestion.path.clone();
        s.location.close();
        tx.blur();
        s.pane_mut().open(path);
    }
}

pub(super) fn row_key(index: usize) -> String {
    format!("location-suggestion-{index}")
}

/// The solid suggestion surface is laid over the pane, under Location.
pub fn suggestions(s: &Ui, anchor: Option<[f32; 4]>) -> Option<El> {
    let [left, top, width, height] = anchor?;
    if !s.location.suggesting() || !editing_here(s) {
        return None;
    }
    let t = &s.theme;
    let completion = &s.location.completion;
    let generation = completion.generation;
    let rows = completion
        .rows
        .iter()
        .enumerate()
        .map(|(index, suggestion)| {
            let selected = completion.selected == Some(index);
            row()
                .key(row_key(index))
                .w_full()
                .h(size::MENU_ROW)
                .center_y()
                .gap(space::SM)
                .pr(space::SM)
                .squircle(size::RADIUS)
                .fill(if selected {
                    t.selection
                } else {
                    Color::TRANSPARENT
                })
                .hover(if selected { t.selection_hover } else { t.hover })
                .role("option")
                .label(suggestion.label.clone())
                .focus_selected(selected)
                .on_press(move |s: &mut Ui, tx: &mut rune::Tx| {
                    if s.location.completion.generation == generation {
                        open(s, index, tx);
                    }
                })
                .child(el().w(size::SELECTION_BAR).h_full().fill(if selected {
                    t.accent
                } else {
                    Color::TRANSPARENT
                }))
                .child(
                    text(&suggestion.label)
                        .font(t.body())
                        .color(if selected { t.on_selection } else { t.text })
                        .truncate()
                        .grow(1.0),
                )
        });
    Some(
        col()
            .key(LIST)
            .absolute(left, top + height + space::XS)
            .w(width)
            .px(space::XS)
            .py(space::XS)
            .squircle(size::RADIUS_LG)
            .fill(t.raised)
            .border(size::HAIRLINE, t.border_accent)
            .preserve_focus_on_press(true)
            .role("listbox")
            .label("Folder suggestions")
            .children(rows),
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::path::Path;

    use super::*;

    #[test]
    fn location_completion_discards_a_result_after_the_field_changes() {
        let mut completion = Completion::default();
        let base = Path::new("/fixture");
        let old = Query::new("Doc", base, None).unwrap();
        let old_generation = completion.generation;

        completion.clear();
        let new = Query::new("Pic", base, None).unwrap();
        completion.publish(
            completion.generation,
            vec![new.suggestion("Pictures".into())],
        );
        completion.publish(old_generation, vec![old.suggestion("Documents".into())]);

        let offered: Vec<_> = completion
            .rows
            .iter()
            .map(|row| row.label.as_str())
            .collect();
        assert_eq!(offered, ["Pictures"]);
    }
}
