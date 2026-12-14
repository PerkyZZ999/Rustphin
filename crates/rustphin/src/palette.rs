//! The command palette on RUNE (Ctrl+Shift+P, mockup 12, W-173e), as the
//! Qt `Palette.qml` shows it: a modal floating surface under the toolbar
//! with a search field and up to seven results; Up, Down, Tab and Shift+Tab
//! move, Enter runs, Escape or a press outside closes. Every command, the
//! window's tabs and places and the recent folders are offered
//! (`rustphin_view::palette::candidates`) and ranked on another thread by
//! the core's fuzzy matching.

use crate::widgets::Squircle;
use std::{borrow::Cow, sync::Arc};

use rune::{El, Key, KeyEvent, TextEdit, Tx, col, el, icon, row, text, text_input};
use rustphin_core::SearchQuery;
use rustphin_view::{
    commands::COMMANDS,
    metrics::{size, space},
    palette::{
        Candidate, Results, Target, candidates, result_icon, service_candidates, split_label,
    },
    places_panel::is_shown,
};

use crate::{app::Ui, icons};

/// Results shown before the list scrolls.
const SHOWN: usize = 7;
/// The results' scroll viewport.
const LIST: &str = "palette/list";
/// The search field.
pub const FIELD: &str = "palette/field";

/// The open palette.
pub struct Palette {
    /// What is typed.
    pub field: TextEdit,
    candidates: Arc<Vec<Candidate>>,
    results: Results,
    /// What the recent folders' worker or the last action says.
    status: Option<String>,
}

impl Palette {
    /// The rows shown, best first, as indices into the candidates.
    #[cfg(test)]
    pub fn results(&self) -> &[usize] {
        &self.results.indices
    }

    /// The highlighted row's label, once its query is answered.
    #[cfg(test)]
    pub fn chosen_label(&self) -> Option<&str> {
        self.chosen().map(|candidate| candidate.label.as_str())
    }

    /// The highlighted row's candidate, once its query is answered.
    fn chosen(&self) -> Option<&Candidate> {
        self.results
            .chosen()
            .and_then(|index| self.candidates.get(index))
    }
}

/// Opens the palette with everything it offers now, all of it listed; the
/// modal gives its field the keyboard.
pub fn open(s: &mut Ui) {
    if s.records_history() {
        crate::history::start();
    }
    let (recent, status) = crate::history::snapshot();
    let tabs: Vec<_> = s
        .tabs
        .workspace()
        .tabs()
        .map(|tab| {
            let slot = tab.active();
            (
                slot.title().to_owned(),
                slot.folder().map(ToOwned::to_owned),
            )
        })
        .collect();
    let places: Vec<_> = s
        .places
        .panel
        .places()
        .iter()
        .filter(|place| is_shown(place, false))
        .filter_map(|place| Some((place.title.clone(), place.path.clone()?)))
        .collect();
    let mut offered = candidates(&tabs, &places, recent.paths());
    s.services_asked += 1;
    let asked = s.services_asked;
    if let Some(query) = crate::services::query(s, s.tabs.active_at()) {
        match query.at_once() {
            Some(rows) => offered.extend(service_candidates(&rows.choices())),
            // A long selection, or files to look into: they join the list
            // when known.
            None => s.poster().spawn(
                "rustphin-palette-actions",
                move || query.answer(),
                move |ui, rows| {
                    if ui.services_asked != asked {
                        return;
                    }
                    if let Some(palette) = ui.palette.as_mut() {
                        Arc::make_mut(&mut palette.candidates)
                            .extend(service_candidates(&rows.choices()));
                        search(ui);
                    }
                },
            ),
        }
    }
    crate::services::refresh();
    let mut field = TextEdit::new(String::new());
    field.focused = true;
    s.palette = Some(Palette {
        field,
        candidates: Arc::new(offered),
        results: Results::default(),
        status,
    });
    search(s);
}

/// Closes the palette.
fn close(s: &mut Ui) {
    s.palette = None;
}

/// Ranks the candidates for what is typed, on another thread; the answer
/// is shown unless something newer was typed meanwhile.
fn search(s: &mut Ui) {
    let poster = s.poster();
    let Some(palette) = s.palette.as_mut() else {
        return;
    };
    let generation = palette.results.begin();
    let query = SearchQuery::new(&palette.field.text);
    let candidates = Arc::clone(&palette.candidates);
    poster.spawn(
        "rustphin-palette",
        move || query.rank(candidates.iter().map(|c| c.search.as_str()), usize::MAX),
        move |ui, ranked| {
            if let Some(palette) = ui.palette.as_mut() {
                palette.results.complete(generation, ranked);
            }
        },
    );
}

/// Moves the highlight and keeps it in view.
fn move_by(s: &mut Ui, delta: isize, tx: &mut Tx) {
    if let Some(palette) = s.palette.as_mut() {
        palette.results.move_by(delta);
        // By key path: RUNE's scope is one segment, and these keys have
        // slashes.
        tx.scroll_into_view(format!("palette/rows/{}", palette.results.selected));
    }
}

/// Runs the highlighted result; clearing the history keeps the palette
/// open to say so.
pub fn confirm(s: &mut Ui, tx: &mut Tx) {
    let Some(target) = s
        .palette
        .as_ref()
        .and_then(|p| p.chosen())
        .map(|c| c.target.clone())
    else {
        return;
    };
    if let Target::ClearHistory = target {
        crate::history::clear();
        if let Some(palette) = s.palette.as_mut() {
            palette.status = Some("Recent folders cleared.".to_owned());
        }
        return;
    }
    close(s);
    match target {
        Target::Command(index) => {
            // A command that does not apply here does nothing, as in Qt.
            if let Some(command) = COMMANDS.get(index) {
                crate::commands::run(s, command.action, tx);
            }
        }
        Target::Tab(row) => s.tabs.activate(row),
        Target::Service(id) => crate::menu::run_service(s, id),
        Target::Folder(path) => s.pane_mut().open(path),
        Target::Remote(address) => crate::launch::launch(
            s,
            crate::launch::Launch::Remote {
                address,
                new_tab: false,
            },
        ),
        Target::ClearHistory => {}
    }
}

/// The palette over the window, when it is open: a scrim, and the surface
/// under the toolbar.
pub fn view(s: &Ui, window_width: f32) -> Option<El> {
    let palette = s.palette.as_ref()?;
    let t = &s.theme;
    let top = if s.own_title_bar() {
        size::TITLE_BAR
    } else {
        0.0
    } + size::TOOLBAR;
    let width = size::PALETTE.min(window_width - 2.0 * space::LG).max(0.0);
    let field = row()
        .key("palette/field-box")
        .w_full()
        .h(size::PALETTE_FIELD)
        .px(space::MD)
        .gap(space::SM)
        .center_y()
        .squircle(size::RADIUS)
        .fill(t.content)
        .border(2.0, t.accent)
        .child(icon(&icons::SEARCH, size::ICON).color(t.text_muted))
        .child(
            text_input(&palette.field, t.body())
                .key(FIELD)
                .single_line()
                .grow(1.0)
                .color(t.text)
                .placeholder(
                    "Search actions, places, tabs and recent folders…",
                    t.text_muted,
                )
                .label("Search")
                .on_edit(|s: &mut Ui| match s.palette.as_mut() {
                    Some(palette) => &mut palette.field,
                    None => s.location.spare(),
                })
                .on_input_change(|s: &mut Ui, _| search(s))
                .on_input_key(|s: &mut Ui, key: &KeyEvent, tx: &mut Tx| field_key(s, key, tx)),
        );
    let count = palette.results.indices.len();
    let list = col()
        .key(LIST)
        .w_full()
        .h(count.min(SHOWN) as f32 * size::PALETTE_ROW)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        .child(
            col()
                .key("palette/rows")
                .w_full()
                .growth(rune::GrowthSpec::default())
                .role("listbox")
                .label("Results")
                .virtual_rows(
                    count,
                    size::PALETTE_ROW,
                    |_: &Ui, row| Cow::Owned(row.to_string()),
                    result_row,
                )
                .virtual_rows_version((palette.results.generation, palette.results.selected)),
        );
    let note = if count == 0 && !palette.results.pending {
        Some(rustphin_view::palette::no_results(&palette.field.text))
    } else {
        palette.status.clone()
    };
    let mut card = col()
        .key("palette")
        .w_full()
        .px(space::SM)
        .py(space::SM)
        .gap(space::SM)
        .squircle(size::RADIUS_LG)
        .fill(t.raised)
        .border(1.0, t.border_accent)
        .role("dialog")
        .label("Command palette")
        .modal(true, close)
        .child(field)
        .child(list);
    if let Some(note) = note {
        card = card.child(text(note).font(t.small()).color(t.text_muted).wrap());
    }
    // The halo just outside the surface (FloatingSurface.qml, D-038).
    let halo = el()
        .transition(crate::motion::drop_in())
        .w(width + 4.0)
        .px(2.0)
        .py(2.0)
        .squircle(size::RADIUS_LG + 2.0)
        .border(2.0, t.glow)
        .child(card);
    Some(
        col()
            .key("palette/scrim")
            .transition(crate::motion::scrim())
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .fill(t.scrim)
            .items_center()
            .pt(top)
            .child(halo),
    )
}

/// The field's keys: moving through the results, running one, closing.
fn field_key(s: &mut Ui, key: &KeyEvent, tx: &mut Tx) -> bool {
    match key.key {
        Key::Up => move_by(s, -1, tx),
        Key::Down => move_by(s, 1, tx),
        Key::Tab => move_by(s, if key.mods.shift { -1 } else { 1 }, tx),
        Key::Enter => confirm(s, tx),
        Key::Escape => close(s),
        _ => return false,
    }
    true
}

/// Result `row`: its icon, its name over where it is or what it acts on,
/// and its key.
fn result_row(s: &Ui, row_at: usize) -> El {
    let t = &s.theme;
    let Some(palette) = s.palette.as_ref() else {
        return el();
    };
    let Some(candidate) = palette
        .results
        .indices
        .get(row_at)
        .and_then(|index| palette.candidates.get(*index))
    else {
        return el();
    };
    let chosen = palette.results.selected == row_at;
    let (category, name) = split_label(&candidate.label);
    let trail = rustphin_view::palette::trail(category, &candidate.detail);
    let described = if category.is_empty() {
        candidate.detail.clone()
    } else {
        format!("{category}, {}", candidate.detail)
    };
    let ink = if chosen { t.on_selection } else { t.text };
    let quiet = if chosen { t.on_selection } else { t.text_muted };
    let glyph =
        icons::by_name(&result_icon(&candidate.label).lucide_name()).unwrap_or(&icons::COMMAND);
    let generation = palette.results.generation;
    let mut line = row()
        .w_full()
        .h(size::PALETTE_ROW)
        .squircle(size::RADIUS)
        .fill(if chosen {
            t.selection
        } else {
            rune::Color::TRANSPARENT
        })
        .hover(if chosen { t.selection_hover } else { t.hover })
        .role("option")
        .label(candidate.label.clone())
        .description(format!("{described}. Select, then press Enter to run."))
        .focus_selected(chosen)
        .on_press(move |s: &mut Ui, tx: &mut Tx| {
            if let Some(palette) = s.palette.as_mut()
                && palette.results.select(generation, row_at)
            {
                confirm(s, tx);
            }
        });
    // The edge is always there, so choosing a row moves none of its text.
    line = line.child(el().w(size::SELECTION_BAR).h_full().fill(if chosen {
        t.accent
    } else {
        rune::Color::TRANSPARENT
    }));
    let mut inside = row()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .px(space::MD)
        .gap(space::MD)
        .center_y()
        .child(icon(glyph, size::PALETTE_ICON).color(quiet))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(text(name.to_owned()).font(t.body()).color(ink).truncate())
                .child(
                    text(trail)
                        .font(t.small_data())
                        .color(quiet)
                        .truncate_middle(),
                ),
        );
    if !candidate.shortcut.is_empty() {
        inside = inside.child(
            text(candidate.shortcut.clone())
                .font(t.small_data())
                .color(quiet),
        );
    }
    line.child(inside)
}
