//! Controls the RUNE window draws in several places, as the Qt build's
//! `OutlinedButton.qml`, `IconButton.qml` and `FloatingSurface.qml` draw
//! them: buttons (outlined, primary, destructive), icon buttons, and the
//! floating surface of menus, the palette and dialogs.

use rune::{Color, El, Tx, col, el, icon, row, text};

/// Rounds an element's corners as a squircle (D-053).
pub trait Squircle {
    /// Corners of `radius` points on Apple's continuous curve.
    fn squircle(self, radius: f32) -> Self;
}

impl Squircle for El {
    fn squircle(self, radius: f32) -> Self {
        self.radius(radius).continuous_corners()
    }
}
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
        .squircle(size::RADIUS)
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
    if style != Style::Plain {
        // On a fill the ring is white and inside it (DESIGN.md).
        button = button.focus_ring(2.0, -2.0, t.on_button);
    }
    button
        .focusable(true)
        .hover(lit)
        .press_scale(0.97)
        .on_press(move |s: &mut S, tx: &mut Tx| act(s, tx))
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
        .squircle(size::RADIUS)
        .role("button")
        .label(label.to_owned())
        .help(tip.to_owned())
        .focusable(true)
        .hover(t.hover)
        .press_scale(0.97)
        .on_press(move |s: &mut S, tx: &mut Tx| act(s, tx))
        .child(icon(glyph, size::ICON).color(t.text))
}

/// DESIGN.md's focus ring on whatever takes the keyboard, in place of RUNE's
/// own: 3 px of a half clear system blue (W-202). Set on every run of a view.
pub fn focus_rings<S: 'static>(t: &Theme, cx: &mut rune::Cx<S>) {
    cx.focus_ring(2.0, 0.0, t.accent);
}

/// [`button`] in a dialog: while it shows the keyboard's ring Enter presses
/// it, ahead of the dialog's own Enter.
pub fn dialog_button<S: 'static>(
    t: &Theme,
    key: impl Into<String>,
    label: &str,
    glyph: Option<&'static rune::Icon>,
    style: Style,
    enabled: bool,
    act: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let act = std::rc::Rc::new(act);
    let press = act.clone();
    let button = button(t, key, label, glyph, style, enabled, move |s, tx| {
        press(s, tx)
    });
    if enabled {
        enter_presses(button, act)
    } else {
        button
    }
}

/// [`icon_button`] in a dialog, pressed by Enter as [`dialog_button`] is.
pub fn dialog_icon_button<S: 'static>(
    t: &Theme,
    key: impl Into<String>,
    glyph: &'static rune::Icon,
    label: &str,
    tip: &str,
    act: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let act = std::rc::Rc::new(act);
    let press = act.clone();
    enter_presses(
        icon_button(t, key, glyph, label, tip, move |s, tx| press(s, tx)),
        act,
    )
}

/// RUNE presses a focused button on Space only and leaves Enter to the
/// dialog's default: on a focused Cancel that deleted for good (W-202).
fn enter_presses<S: 'static>(
    button: El,
    act: std::rc::Rc<impl Fn(&mut S, &mut Tx) + 'static>,
) -> El {
    button.on_key(move |s: &mut S, ev: &rune::KeyEvent, tx: &mut Tx| {
        let plain_enter = ev.key == rune::Key::Enter && ev.mods == rune::Mods::default();
        // Focus a click left shows no ring: Enter is the default's then.
        if !plain_enter || !tx.focus_visible() {
            return false;
        }
        act(s, tx);
        true
    })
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

/// DESIGN.md's `scrollbar-thumb`: `size::SCROLLBAR` thick (`SCROLLBAR_HOVER`
/// under the pointer or held), `SCROLLBAR_INSET` from the edge it runs
/// along, `text-muted` at half opacity and 65 % under the pointer or held,
/// no track, shown whenever there is more than fits.
/// Drawn over the viewport's end edge, which the rows' padding leaves
/// clear: `rune-kit` would draw it beside the viewport otherwise, outside.
pub fn scroll_bar(t: &Theme) -> rune_kit::ScrollBarStyle {
    rune_kit::ScrollBarStyle::native(t.text_muted.alpha(0.5), t.text_muted.alpha(0.65))
        .webkit_parts(
            size::SCROLLBAR + 2.0 * size::SCROLLBAR_INSET,
            size::SCROLLBAR_INSET,
            size::SCROLLBAR_INSET,
        )
        .hover_width(size::SCROLLBAR_HOVER)
        .always_visible()
        .inside()
}

/// One option `at` of `count` in a segmented control (DESIGN.md,
/// "Segmented controls"), `height` high, around `content`: the chosen one
/// on `selection` with a 2 px marker inset 8 px from each end. The first
/// and last options round their outer corners; a hairline seam stands
/// before every option but the first. The caller adds the role, label,
/// state and press. [`segments`] draws the contour around them.
pub fn segment(t: &Theme, at: usize, count: usize, on: bool, height: f32, content: El) -> El {
    let (start, end) = (at == 0, at + 1 == count);
    let round = |outer: bool| if outer { size::RADIUS } else { 0.0 };
    let mut option = col()
        .h(height)
        .corners([round(start), round(end), round(end), round(start)])
        .continuous_corners()
        .child(content);
    if !start {
        option = option.child(
            el().pin(Some(0.0), Some(0.0), None, Some(0.0))
                .w(size::HAIRLINE)
                .fill(t.border_strong)
                .inert(),
        );
    }
    if on {
        option.fill(t.selection).child(
            el().pin(Some(space::SM), None, Some(space::SM), Some(0.0))
                .h(size::SELECTION_BAR)
                .fill(t.accent)
                .inert(),
        )
    } else {
        option.hover(t.hover)
    }
}

/// The options of a segmented control in one 8 px squircle contour on
/// `content`, the outline drawn over their fills.
pub fn segments(t: &Theme, options: impl IntoIterator<Item = El>) -> El {
    row()
        .squircle(size::RADIUS)
        .fill(t.content)
        .children(options)
        .child(
            el().absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .squircle(size::RADIUS)
                .border(1.0, t.border_strong)
                .inert(),
        )
}

/// A toolbar separator: a 1 px accent line, an icon tall, centred in the
/// 4 px between two groups (`docs/DESIGN.md`, Toolbar).
pub fn tool_separator(t: &Theme, height: f32) -> El {
    row().w(space::XS).h(height).center().child(
        el().key("toolbar/separator")
            .w(size::HAIRLINE)
            .h(size::ICON)
            .fill(t.accent)
            .inert(),
    )
}

/// A text field's box `shell`, around the field `field`: a press on its icon
/// or its margins puts the keyboard in the field too (W-274).
pub fn field_box<S: 'static>(shell: El, field: impl Into<String>) -> El {
    let field = field.into();
    shell
        // No control of its own to a screen reader: the field is.
        .role("none")
        .on_press(move |_: &mut S, tx: &mut Tx| tx.focus(field.clone(), false))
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
    let mut panel = col().w_full().squircle(size::RADIUS_LG);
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

/// `card` as a modal that opens with the keyboard on the card itself, where
/// its own keys are read. RUNE starts a modal on a control inside it, never
/// on the modal (W-221b): on a dialog's first button, which Enter would then
/// press. So the modal is a wrapper of the card's size.
pub fn modal(card: El) -> El {
    el().child(card.focusable(true).autofocus())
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
        .squircle(size::RADIUS_LG + HALO)
        .border(HALO, t.glow)
        .child(
            col()
                .w_full()
                .squircle(size::RADIUS_LG)
                .fill(t.raised)
                .child(content)
                // Over the content: a dialog's footer has a fill of its own.
                .child(
                    el().absolute(0.0, 0.0)
                        .w_full()
                        .h_full()
                        .squircle(size::RADIUS_LG)
                        .border(1.0, t.border_accent)
                        .inert(),
                ),
        )
}
