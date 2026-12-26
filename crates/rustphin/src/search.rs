//! The active pane's recursive search, by filename or contents, and its
//! streamed results.

use crate::widgets::Squircle;
use std::{
    borrow::Cow,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

use rune::{
    Color, Cx, El, Key, KeyEvent, Mods, ScrollSpec, TextEdit, Tx, col, el, icon, row, text,
    text_input,
};
use rustphin_platform::filename_search::{self, End, Hit};
use rustphin_view::{
    filename_search::{Age, Filters, Kind, Size, Which, status},
    metrics::{size, space},
    questions::Style,
};

use crate::{app::Ui, icons, tabs::At};

pub const FIELD: &str = "filename-search-field";
const LIST: &str = "filename-search-results";
const ROWS: &str = "filename-search-rows";
const LIMIT: usize = 1_000;
const BATCH: usize = 32;
const PUBLISH_EVERY: Duration = Duration::from_millis(80);

/// One results view and at most one scan in flight per window.
#[derive(Default)]
pub struct Search {
    panel: Option<Panel>,
    generation: u64,
    running: Option<Arc<AtomicBool>>,
}

struct Panel {
    at: At,
    root: PathBuf,
    field: TextEdit,
    filters: Filters,
    hits: Vec<Hit>,
    selected: Option<usize>,
    end: Option<End>,
}

impl Search {
    fn stop(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        if let Some(running) = &self.running {
            running.store(true, Relaxed);
        }
    }

    fn append(&mut self, generation: u64, mut hits: Vec<Hit>) {
        if generation == self.generation
            && let Some(panel) = &mut self.panel
        {
            panel.hits.append(&mut hits);
        }
    }

    #[cfg(test)]
    pub fn done(&self) -> bool {
        self.panel.as_ref().is_some_and(|panel| panel.end.is_some())
    }

    #[cfg(test)]
    pub fn matches(&self) -> usize {
        self.panel.as_ref().map_or(0, |panel| panel.hits.len())
    }
}

impl Drop for Search {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn active(s: &Ui) -> bool {
    s.search.panel.as_ref().is_some_and(|panel| {
        panel.at == s.tabs.active_at()
            && s.pane().location_path() == Some(panel.root.as_path())
            && !s.admin()
    })
}

pub fn open(s: &mut Ui, tx: &mut Tx) {
    if !active(s) {
        let Some(root) = s.pane().location().filter(|path| {
            !s.admin() && s.pane().trash_dir().is_none() && crate::remote::root_of(path).is_none()
        }) else {
            s.say(
                "Open an ordinary local folder to search it.".to_owned(),
                false,
            );
            return;
        };
        s.search.stop();
        s.search.panel = Some(Panel {
            at: s.tabs.active_at(),
            root,
            field: TextEdit::default(),
            filters: Filters::default(),
            hits: Vec::new(),
            selected: None,
            end: None,
        });
    }
    if let Some(panel) = &mut s.search.panel {
        let end = panel.field.text.len();
        panel.field.set_selection(0, end);
        panel.field.focused = true;
    }
    s.keyboard_in_places = false;
    tx.focus(FIELD, false);
}

pub fn close(s: &mut Ui, tx: &mut Tx) {
    s.search.stop();
    s.search.panel = None;
    if tx.focused() == Some(FIELD) {
        tx.blur();
    }
}

/// A pane switch or navigation retires both the search and its replies.
pub fn follow(s: &mut Ui, tx: &mut Tx) -> bool {
    if s.search.panel.is_some() && !active(s) {
        close(s, tx);
        return true;
    }
    false
}

fn changed(s: &mut Ui, tx: &mut Tx) {
    tx.scroll_to_y(LIST, 0.0);
    again(s);
}

/// Searches again for what the panel asks now.
fn again(s: &mut Ui) {
    s.search.stop();
    if let Some(panel) = &mut s.search.panel {
        panel.hits.clear();
        panel.selected = None;
        panel.end = None;
    }
    start(s);
}

/// Searches again with `filters`.
pub fn filter(s: &mut Ui, filters: Filters, tx: &mut Tx) {
    if let Some(panel) = &mut s.search.panel {
        panel.filters = filters;
        changed(s, tx);
        tx.focus(FIELD, false);
    }
}

fn start(s: &mut Ui) {
    if s.search.running.is_some() || !active(s) {
        return;
    }
    let Some(panel) = &s.search.panel else { return };
    let (filters, words) = (panel.filters, panel.field.text.clone());
    let now = jiff::Timestamp::now().as_second();
    // The types are read at the start; until then a type holds nothing.
    let types = crate::types::get().map(Arc::as_ref);
    let of_type = move |name: &[u8], folder: bool| {
        types.is_some_and(|types| filters.kind.holds(types.mime(name, folder), folder))
    };
    if filters.query(&words, now, &of_type).is_none() {
        return;
    }
    let root = panel.root.clone();
    let generation = s.search.generation;
    let poster = s.poster();
    let stop = Arc::new(AtomicBool::new(false));
    s.search.running = Some(Arc::clone(&stop));
    if let Err(error) = std::thread::Builder::new()
        .name("rustphin-filename-search".to_owned())
        .spawn(move || {
            let Some(query) = filters.query(&words, now, &of_type) else {
                return;
            };
            let mut batch = Vec::new();
            let mut last = None;
            let end = filename_search::walk(
                &root,
                &query,
                LIMIT,
                || stop.load(Relaxed),
                |hit| {
                    batch.push(hit);
                    if batch.len() == BATCH
                        || last.is_none_or(|last: Instant| last.elapsed() >= PUBLISH_EVERY)
                    {
                        let hits = std::mem::take(&mut batch);
                        poster.post(move |s| s.search.append(generation, hits));
                        last = Some(Instant::now());
                    }
                },
            );
            poster.post(move |s| {
                s.search.running = None;
                if generation == s.search.generation {
                    s.search.append(generation, batch);
                    if let Some(panel) = &mut s.search.panel {
                        panel.end = Some(end);
                    }
                } else {
                    // A newer edit is waiting for the old directory read to stop.
                    start(s);
                }
            });
        })
    {
        eprintln!("rustphin: filename search worker could not start: {error}");
        s.search.running = None;
        if let Some(panel) = &mut s.search.panel {
            panel.end = Some(End::Unavailable);
        }
    }
}

fn reveal(s: &mut Ui, tx: &mut Tx) {
    if !active(s) {
        return;
    }
    let Some(hit) = s
        .search
        .panel
        .as_ref()
        .and_then(|panel| panel.hits.get(panel.selected.unwrap_or(0)))
    else {
        return;
    };
    let folder = hit.parent.clone();
    let name = hit.name.as_encoded_bytes().to_vec();
    close(s, tx);
    let pane = s.pane_mut();
    if pane.close_filter() && pane.location_path() == Some(folder.as_path()) {
        pane.state_mut().select_on_arrival(vec![name]);
    } else {
        crate::properties::reveal_in(s, folder, name);
    }
}

fn pick(s: &mut Ui, tx: &mut Tx, row: usize) {
    if let Some(panel) = &mut s.search.panel
        && row < panel.hits.len()
    {
        panel.selected = Some(row);
        tx.scroll_into_view(format!("{ROWS}/{row}"));
    }
}

fn field_key(s: &mut Ui, key: &KeyEvent, tx: &mut Tx) -> bool {
    if key.mods != Mods::default() {
        return false;
    }
    match key.key {
        Key::Escape => close(s, tx),
        Key::Enter => reveal(s, tx),
        Key::Up | Key::Down => {
            if let Some(panel) = &s.search.panel {
                let last = panel.hits.len().saturating_sub(1);
                let row = match panel.selected {
                    None if key.key == Key::Up => last,
                    Some(row) if key.key == Key::Up => row.saturating_sub(1),
                    None => 0,
                    Some(row) => (row + 1).min(last),
                };
                pick(s, tx, row);
            }
        }
        _ => return false,
    }
    true
}

pub fn view(s: &Ui, cx: &mut Cx<Ui>, at: At) -> Option<El> {
    let panel = s.search.panel.as_ref()?;
    if at != panel.at || !active(s) {
        return None;
    }
    let t = &s.theme;
    let count = panel.hits.len();
    let filters = panel.filters;
    let hint = if filters.contents {
        "Search inside files"
    } else {
        "Search filenames"
    };
    let mut field = text_input(&panel.field, t.body())
        .key(FIELD)
        .single_line()
        .grow(1.0)
        .color(t.text)
        .label(hint)
        .placeholder(hint, t.text_muted)
        .on_edit(|s: &mut Ui| match &mut s.search.panel {
            Some(panel) => &mut panel.field,
            None => s.location.spare(),
        })
        .on_input_change(changed)
        .on_input_key(field_key);
    if let Some(selected) = panel.selected {
        field = field.active_descendant(format!("{ROWS}/{selected}"));
    }
    let (border_width, border) = if panel.field.focused {
        (2.0, t.accent)
    } else {
        (size::HAIRLINE, t.border_strong)
    };
    let header = row()
        .w_full()
        .min_h(size::FILTER_BAR)
        .px(space::SM)
        .gap(space::SM)
        .center_y()
        .fill(t.chrome)
        .child(
            row()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .h(size::FILTER_FIELD)
                .px(space::SM)
                .center_y()
                .fill(t.content)
                .squircle(size::RADIUS)
                .border(border_width, border)
                .child(field),
        )
        .child(crate::widgets::button(
            t,
            "filename-search/reveal",
            "Show in Folder",
            None,
            Style::Plain,
            count > 0,
            reveal,
        ))
        .child(crate::widgets::button(
            t,
            "filename-search/close",
            "Close search",
            None,
            Style::Plain,
            true,
            close,
        ));
    // What narrows the search, under the field.
    let narrowing = row()
        .key("filename-search/filters")
        .w_full()
        .px(space::SM)
        .pb(space::SM)
        .gap(space::SM)
        .center_y()
        .flex_wrap()
        .fill(t.chrome)
        .child(crate::op_dialogs::segments(
            s,
            "filename-search/look",
            "Search in",
            &["Names", "Contents"],
            usize::from(filters.contents),
            |s: &mut Ui, at| {
                if let Some(panel) = &mut s.search.panel {
                    panel.filters.contents = at == 1;
                }
                again(s);
            },
        ))
        .children(
            [
                (
                    Which::Kind,
                    "Type",
                    filters.kind.words(),
                    filters.kind != Kind::Any,
                ),
                (
                    Which::Size,
                    "Size",
                    filters.size.words(),
                    filters.size != Size::Any,
                ),
                (
                    Which::Age,
                    "Modified",
                    filters.age.words(),
                    filters.age != Age::Any,
                ),
            ]
            .map(|filter| filter_button(s, cx, filters, filter)),
        );
    let list = col()
        .key(LIST)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(
            col()
                .key(ROWS)
                .w_full()
                .role("listbox")
                .label("Search results")
                .growth(rune::GrowthSpec::default())
                .virtual_rows(
                    count,
                    size::PALETTE_ROW,
                    |_: &Ui, row| Cow::Owned(row.to_string()),
                    result_row,
                )
                .virtual_rows_version((s.search.generation, panel.selected)),
        );
    let status = status(&panel.field.text, filters, count, panel.end);
    Some(
        col()
            .key("filename-search")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .fill(t.content)
            .on_key(|s: &mut Ui, key, tx| {
                if key.key != Key::Escape || key.mods != Mods::default() {
                    return false;
                }
                close(s, tx);
                true
            })
            .child(header)
            .child(narrowing)
            .child(list)
            .child(
                row()
                    .w_full()
                    .min_h(size::STATUS)
                    .px(space::SM)
                    .center_y()
                    .fill(t.chrome)
                    .role("status")
                    .label(status.clone())
                    .child(text(status).font(t.small()).color(t.text_muted).wrap()),
            ),
    )
}

/// The button of one filter: what it lets through, and its menu under it.
fn filter_button(
    s: &Ui,
    cx: &mut Cx<Ui>,
    now: Filters,
    (which, name, words, on): (Which, &str, &'static str, bool),
) -> El {
    let t = &s.theme;
    let key = format!("filename-search/{name}");
    let [x, y, _, h] = cx.layout(&key).unwrap_or_default();
    let ink = if on { t.on_selection } else { t.text };
    row()
        .key(key)
        .h(size::BUTTON)
        .px(space::MD)
        .gap(space::SM)
        .center_y()
        .squircle(size::RADIUS)
        .fill(if on { t.selection } else { Color::TRANSPARENT })
        .border(size::HAIRLINE, if on { t.accent } else { t.border_strong })
        .hover(if on { t.selection_hover } else { t.hover })
        .role("button")
        .label(format!("{name}: {words}"))
        .focusable(true)
        .on_press(move |s: &mut Ui| {
            crate::menu::open_search_filter(s, now, which, x, y + h);
        })
        .child(text(words).font(t.body()).color(ink))
        .child(icon(&icons::CHEVRON_DOWN, size::ICON_SMALL).color(t.text_muted))
}

fn result_row(s: &Ui, index: usize) -> El {
    let Some(panel) = &s.search.panel else {
        return el();
    };
    let Some(hit) = panel.hits.get(index) else {
        return el();
    };
    let selected = panel.selected == Some(index);
    let generation = s.search.generation;
    let t = &s.theme;
    let name = hit.name.to_string_lossy();
    let parent = hit
        .parent
        .strip_prefix(&panel.root)
        .ok()
        .filter(|path| !path.as_os_str().is_empty());
    let mut detail = parent.map_or(
        Cow::Borrowed("Current folder"),
        std::path::Path::to_string_lossy,
    );
    if let Some(line) = &hit.line {
        detail = format!("{detail} \u{b7} line {}: {}", line.number, line.words).into();
    }
    row()
        .w_full()
        .h(size::PALETTE_ROW)
        .gap(space::SM)
        .pr(space::SM)
        .center_y()
        .squircle(size::RADIUS)
        .fill(if selected {
            t.selection
        } else {
            Color::TRANSPARENT
        })
        .hover(if selected { t.selection_hover } else { t.hover })
        .role("option")
        .label(name.as_ref())
        .description(detail.as_ref())
        .focus_selected(selected)
        .preserve_focus_on_press(true)
        .on_press(move |s: &mut Ui, tx: &mut rune::Tx| {
            if active(s) && generation == s.search.generation {
                pick(s, tx, index);
                tx.focus(FIELD, false);
            }
        })
        .child(el().w(size::SELECTION_BAR).h_full().fill(if selected {
            t.accent
        } else {
            Color::TRANSPARENT
        }))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(
                    text(name)
                        .font(t.body())
                        .color(if selected { t.on_selection } else { t.text })
                        .truncate(),
                )
                .child(
                    text(detail)
                        .font(t.small())
                        .color(if selected {
                            t.on_selection
                        } else {
                            t.text_muted
                        })
                        .truncate_middle(),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filename_search_discards_batches_posted_for_older_queries() {
        let mut search = Search::default();
        let root = PathBuf::from("/fixture");
        search.panel = Some(Panel {
            at: At { tab: 1, side: 0 },
            root: root.clone(),
            field: TextEdit::new("second"),
            filters: Filters::default(),
            hits: Vec::new(),
            selected: None,
            end: None,
        });
        let previous = search.generation;
        search.stop();
        search.append(
            search.generation,
            vec![Hit {
                parent: root.clone(),
                name: "second".into(),
                line: None,
            }],
        );
        search.append(
            previous,
            vec![Hit {
                parent: root,
                name: "first".into(),
                line: None,
            }],
        );
        assert_eq!(search.matches(), 1);
    }
}
