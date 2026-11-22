//! Controls the RUNE window draws in several places, as the Qt build's
//! `OutlinedButton.qml`, `IconButton.qml` and `FloatingSurface.qml` draw
//! them: buttons (outlined, primary, destructive), icon buttons, and the
//! floating surface of menus, the palette and dialogs.

use rune::{Color, El, Tx, col, el, icon, row, text};
use rustphin_view::{
    metrics::{size, space},
    questions::Style,
};

use crate::theme::Theme;

/// The halo just outside a floating surface (D-038).
pub const HALO: f32 = 2.0;

/// A button with words, and an icon before them when `glyph` is given:
/// outlined, or filled for the primary or a destructive action.
pub fn button<S: 'static>(
    t: &Theme,
    key: impl Into<String>,
    label: &str,
    glyph: Option<&'static rune::Icon>,
    style: Style,
    enabled: bool,
    act: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let (fill, lit, ink, border) = match style {
        Style::Plain => (Color::TRANSPARENT, t.hover, t.text, 1.0),
        Style::Primary => (t.button_primary, t.button_primary_hover, t.on_button, 0.0),
        Style::Destructive => (
            t.button_destructive,
            t.button_destructive_hover,
            t.on_button,
            0.0,
        ),
    };
    let ink = if enabled { ink } else { t.text_disabled };
    let mut button = row()
        .key(key.into())
        .h(size::BUTTON)
        .px(space::MD)
        .gap(space::SM)
        .center_y()
        .radius(size::RADIUS)
        .fill(fill)
        .border(border, t.border_strong)
        .role("button")
        .label(label.to_owned())
        .disabled(!enabled);
    if let Some(glyph) = glyph {
        button = button.child(icon(glyph, size::ICON).color(ink));
    }
    button = button.child(text(label.to_owned()).font(t.body()).color(ink));
    if !enabled {
        return if style == Style::Plain {
            button
        } else {
            button.dim(0.5)
        };
    }
    button
        .focusable(true)
        .hover(lit)
        .press_scale(0.97)
        .on_press_tx(move |s: &mut S, tx: &mut Tx| act(s, tx))
}

/// A square button showing only `glyph`, with a tooltip.
pub fn icon_button<S: 'static>(
    t: &Theme,
    key: impl Into<String>,
    glyph: &'static rune::Icon,
    label: &str,
    tip: &str,
    act: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    el().key(key.into())
        .size(size::TOOL_BUTTON, size::TOOL_BUTTON)
        .center()
        .radius(size::RADIUS)
        .role("button")
        .label(label.to_owned())
        .help(tip.to_owned())
        .focusable(true)
        .hover(t.hover)
        .press_scale(0.97)
        .on_press_tx(move |s: &mut S, tx: &mut Tx| act(s, tx))
        .child(icon(glyph, size::ICON).color(t.text))
}

/// `words` with rolling digits, as an odometer (W-174c): each digit is an
/// element of its own, keyed by its place from the right and its value, so
/// a digit that changes rolls while the rest stay. For figures in the
/// monospaced data font, where every character has the same width.
pub fn rolling(key: &str, words: &str, font: rune::TextStyle, color: Color) -> El {
    let count = words.chars().count();
    row()
        .min_w(0.0)
        .shrink()
        .clip_rounded(0.0)
        .children(words.chars().enumerate().map(|(index, character)| {
            let glyph = text(character.to_string()).font(font).color(color);
            if character.is_ascii_digit() {
                el().key(format!("{key}/{}/{character}", count - index))
                    .transition(crate::motion::roll())
                    .child(glyph)
            } else {
                glyph
            }
        }))
}

/// A hairline across its container.
pub fn divider(t: &Theme) -> El {
    el().w_full().h(size::HAIRLINE).fill(t.border)
}

/// A titled group of lines, as Settings and Properties draw them: the
/// title and a quieter note over the lines, on a panel when `panelled`.
pub fn section(t: &Theme, title: &str, note: &str, panelled: bool, lines: Vec<El>) -> El {
    let mut head = col().w_full();
    if !title.is_empty() {
        head = head.child(
            text(title.to_owned())
                .font(t.strong())
                .color(t.text)
                .role("heading"),
        );
    }
    if !note.is_empty() {
        head = head.child(
            text(note.to_owned())
                .font(t.small())
                .color(t.text_muted)
                .wrap(),
        );
    }
    let mut panel = col().w_full().radius(size::RADIUS);
    if panelled {
        panel = panel.fill(t.panel).border(1.0, t.border);
    }
    col()
        .w_full()
        .gap(space::SM)
        .child(head)
        .child(panel.children(lines))
}

/// A dialog's card: a floating surface around `content`, `width` wide
/// inside its halo, announced as a dialog named `label`, scaling in as it
/// opens (W-174f). Callers add `.modal()` and their keys.
pub fn dialog_card(
    t: &Theme,
    key: impl Into<String>,
    width: f32,
    label: impl Into<String>,
    content: El,
) -> El {
    surface(t, key, content)
        .w(width + 2.0 * HALO)
        .role("dialog")
        .label(label.into())
        .transition(crate::motion::dialog())
}

/// `card` centred over the window on a scrim that fades in and out.
pub fn on_scrim(t: &Theme, key: impl Into<String>, card: El) -> El {
    col()
        .key(key.into())
        .transition(crate::motion::scrim())
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(t.scrim)
        .items_center()
        .justify_center()
        .child(card)
}

/// A floating surface around `content`: solid, outlined in royal blue,
/// with a soft halo just outside (D-017, D-038).
pub fn surface(t: &Theme, key: impl Into<String>, content: El) -> El {
    el().key(key.into())
        .px(HALO)
        .py(HALO)
        .radius(size::RADIUS + HALO)
        .border(HALO, t.glow)
        .child(
            col()
                .w_full()
                .radius(size::RADIUS)
                .fill(t.raised)
                .border(1.0, t.border_accent)
                .child(content),
        )
}
