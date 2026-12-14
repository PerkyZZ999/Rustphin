//! Change icon… in the places panel (W-209): the hundred icons over the
//! window, by kind. The icons offered and the choice are
//! `rustphin_view::place_icons`'; what is applied, the places panel keeps.

use crate::widgets::Squircle;
use rune::{El, Key, KeyEvent, Tx, col, el, icon, row, text};
use rustphin_view::{
    metrics::{size, space},
    place_icons::{COLUMNS, IconPicker, SECTIONS, Step, label},
    questions::Style,
};

use crate::{app::Ui, icons, widgets};

/// The dialog's key.
pub const KEY: &str = "place-icon";

/// The picker open.
pub struct Open {
    picker: IconPicker,
    /// The choice it opened on is still to be scrolled into view.
    reveal: bool,
}

/// Shows `picker` over the window.
pub fn open(s: &mut Ui, picker: IconPicker) {
    s.place_icon = Some(Open {
        picker,
        reveal: true,
    });
}

/// Scrolls the choice a picker just opened on into view.
pub fn poll(s: &mut Ui, tx: &mut Tx) -> bool {
    let Some(open) = s.place_icon.as_mut() else {
        return false;
    };
    if !std::mem::take(&mut open.reveal) {
        return false;
    }
    if let Some(chosen) = open.picker.chosen() {
        tx.scroll_into_view(tile_key(chosen));
    }
    true
}

fn tile_key(name: &str) -> String {
    format!("{KEY}/icon/{name}")
}

fn apply(s: &mut Ui) {
    if let Some(open) = s.place_icon.take() {
        let effects = s
            .places
            .panel
            .set_icon(open.picker.key(), open.picker.chosen());
        crate::places::apply(s, effects);
    }
}

fn cancel(s: &mut Ui) {
    s.place_icon = None;
}

fn choose(s: &mut Ui, icon: Option<&'static str>) {
    if let Some(open) = s.place_icon.as_mut() {
        open.picker.choose(icon);
    }
}

fn key(s: &mut Ui, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let step = match ev.key {
        Key::Enter => {
            apply(s);
            return true;
        }
        Key::Left => Step::Left,
        Key::Right => Step::Right,
        Key::Up => Step::Up,
        Key::Down => Step::Down,
        _ => return false,
    };
    if let Some(open) = s.place_icon.as_mut() {
        open.picker.step(step);
        if let Some(chosen) = open.picker.chosen() {
            tx.scroll_into_view(tile_key(chosen));
        }
    }
    true
}

fn tile(t: &crate::theme::Theme, name: &'static str, chosen: bool) -> El {
    let glyph = icons::by_name(name).unwrap_or(&icons::FOLDER);
    let mut tile = el()
        .key(tile_key(name))
        .size(size::ICON_CHOICE, size::ICON_CHOICE)
        .center()
        .squircle(size::RADIUS)
        .role("listitem")
        .label(label(name))
        .checked(chosen)
        .help(label(name))
        .on_drag(move |s: &mut Ui, drag, _| {
            if drag.phase == rune::Phase::Up && !drag.cancelled() {
                choose(s, Some(name));
                // A double click applies it at once.
                if drag.clicks == 2 {
                    apply(s);
                }
            }
        })
        .child(icon(glyph, size::PALETTE_ICON).color(if chosen { t.on_selection } else { t.text }));
    tile = if chosen {
        tile.fill(t.selection).border(2.0, t.accent)
    } else {
        tile.hover(t.hover)
    };
    tile
}

/// The picker, over a window `window` points across and high.
pub fn view(s: &Ui, window: [f32; 2]) -> Option<El> {
    let picker = &s.place_icon.as_ref()?.picker;
    let t = &s.theme;
    let shown = picker.chosen();
    let sections = SECTIONS.iter().map(|section| {
        let lines = section.icons.chunks(COLUMNS).map(|line| {
            row()
                .gap(space::XS)
                .children(line.iter().map(|name| tile(t, name, shown == Some(*name))))
        });
        col()
            .gap(space::XS)
            .child(
                row().h(size::ROW).center_y().child(
                    text(section.title)
                        .font(t.small())
                        .color(t.text_muted)
                        .role("heading"),
                ),
            )
            .children(lines)
    });
    // Between the title, the choice in words and the buttons.
    let around = size::DIALOG_TITLE + 2.0 * size::LINE + 4.0 * space::LG;
    let grid = col()
        .key("place-icon/grid")
        .w_full()
        .h(size::ICON_PICKER_GRID.min((window[1] - around).max(size::ICON_CHOICE)))
        .items_center()
        .fill(t.content)
        .role("list")
        .label("Icons")
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        .child(col().gap(space::SM).pb(space::MD).children(sections));
    let glyph = icons::by_name(picker.shown()).unwrap_or(&icons::FOLDER);
    let title = picker.title();
    let content = col()
        .w_full()
        .child(
            row()
                .w_full()
                .h(size::DIALOG_TITLE)
                .pl(space::LG)
                .pr(space::XS)
                .gap(space::SM)
                .center_y()
                .child(icon(&icons::PALETTE, size::ICON).color(t.text))
                .child(
                    text(title.clone())
                        .font(t.title())
                        .color(t.text)
                        .truncate_middle()
                        .grow(1.0)
                        .shrink()
                        .role("heading"),
                )
                .child(widgets::dialog_icon_button(
                    t,
                    "place-icon/cancel-x",
                    &icons::X,
                    "Cancel",
                    "Cancel (Esc)",
                    |s: &mut Ui, _| cancel(s),
                )),
        )
        .child(
            row()
                .w_full()
                .h(size::LINE)
                .px(space::LG)
                .gap(space::SM)
                .center_y()
                .child(icon(glyph, size::PALETTE_ICON).color(t.text))
                .child(
                    text(picker.says())
                        .font(t.body())
                        .color(t.text)
                        .truncate()
                        .grow(1.0)
                        .shrink(),
                ),
        )
        .child(grid)
        .child(
            row()
                .w_full()
                .h(size::LINE)
                .px(space::MD)
                .gap(space::SM)
                .center_y()
                .fill(t.chrome)
                .corners([0.0, 0.0, size::RADIUS_LG, size::RADIUS_LG])
                .continuous_corners()
                .child(widgets::dialog_button(
                    t,
                    "place-icon/default",
                    "Use default",
                    Some(&icons::ROTATE_CCW),
                    Style::Plain,
                    shown.is_some(),
                    |s: &mut Ui, _| choose(s, None),
                ))
                .child(el().grow(1.0))
                .child(widgets::dialog_button(
                    t,
                    "place-icon/cancel",
                    "Cancel (Esc)",
                    None,
                    Style::Plain,
                    true,
                    |s: &mut Ui, _| cancel(s),
                ))
                .child(widgets::dialog_button(
                    t,
                    "place-icon/apply",
                    "Apply (Enter)",
                    None,
                    Style::Primary,
                    true,
                    |s: &mut Ui, _| apply(s),
                )),
        );
    let card = widgets::dialog_card(
        t,
        KEY,
        size::DIALOG.min(window[0] - 2.0 * space::LG),
        title,
        content,
    )
    .description(format!(
        "{}. Arrows choose, Enter applies, Escape cancels.",
        picker.says()
    ))
    .on_key(key);
    let card = widgets::modal(card).modal(false, cancel);
    Some(widgets::on_scrim(t, "place-icon/scrim", card))
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_icon_offered_is_bundled() {
        for name in rustphin_view::place_icons::all() {
            assert!(crate::icons::by_name(name).is_some(), "{name}");
        }
    }
}
