//! The window's own title bar (W-096, W-114c2b) and its resize edges, on
//! RUNE: the logo, the centred title, Minimise, Maximise or Restore, Close.
//! Dragging the bar moves the window and a double click maximises it (RUNE's
//! `window_drag`); a right-click opens KWin's window menu. RUNE cannot resize
//! a window from its edges, so a press on the right or bottom edge asks KWin's
//! "Window Resize" (docs/history/plans.md, decision B). KWin then moves the
//! bottom-right corner with the pointer until the button is released, so
//! there are no bands on the top and left edges, which would move the wrong
//! corner.

use rune::{Color, Cursor, El, Tx, el, icon, row, text};
use rustphin_view::metrics::{size, space};

use crate::{app::Ui, icons, theme::Theme};

/// The title bar, `title` centred in it.
/// `mark` is Rustphin's icon, once the window has its images (W-217);
/// `maximised` is the window's own state, for the middle button (W-221c).
pub fn title_bar(t: &Theme, title: &str, mark: Option<rune::Image>, maximised: bool) -> El {
    let (restore, says) = if maximised {
        (&icons::COPY, "Restore")
    } else {
        (&icons::SQUARE, "Maximise")
    };
    row()
        .key("chrome/title-bar")
        .w_full()
        .h(size::TITLE_BAR)
        .fill(t.chrome)
        .center_y()
        .window_drag()
        .on_secondary_press(|_: &mut Ui, _, _: &mut Tx| window_menu())
        .child(
            el().w(size::WINDOW_BUTTON * 3.0)
                .pl(space::MD)
                .center_y()
                .child(match mark {
                    Some(mark) => el()
                        .key("chrome/mark")
                        .role("img")
                        .label("Rustphin")
                        .size(size::ICON, size::ICON)
                        .pixels(mark.pixels()),
                    None => icon(&icons::FOLDER_OPEN, size::ICON).color(t.accent),
                }),
        )
        .child(
            el().grow(1.0).shrink().center().child(
                text(title.to_owned())
                    .font(t.body())
                    .color(t.text_muted)
                    .truncate_middle(),
            ),
        )
        .child(
            row()
                .w(size::WINDOW_BUTTON * 3.0)
                .h_full()
                .child(
                    // RUNE minimises a borderless window itself since
                    // anomalyco/rune#1998 (W-221c; KWin was asked before).
                    window_button(t, "minimise", &icons::MINUS, "Minimise")
                        .on_press(|_: &mut Ui, tx: &mut Tx| tx.minimize()),
                )
                .child(
                    window_button(t, "maximise", restore, says)
                        .on_press(|_: &mut Ui, tx: &mut Tx| tx.toggle_maximized()),
                )
                .child(
                    window_button(t, "close", &icons::X, "Close")
                        .on_press(|s: &mut Ui, tx: &mut Tx| close(s, tx)),
                ),
        )
}

/// Close: asks first when the window has several tabs and Settings,
/// Confirmations say so, as the Qt window does.
pub fn close(s: &mut Ui, tx: &mut Tx) {
    let tabs = s.tabs.workspace().len();
    if tabs > 1 && crate::prefs::with(|store| store.settings().confirmations().close_tabs) {
        s.close_asked = Some(rustphin_view::questions::close_window(tabs));
    } else {
        tx.close_window();
    }
}

fn window_button(
    t: &Theme,
    key: &'static str,
    glyph: &'static rune::Icon,
    label: &'static str,
) -> El {
    el().key(format!("chrome/{key}"))
        .w(size::WINDOW_BUTTON)
        .h_full()
        .center()
        .role("button")
        .label(label)
        .help(label)
        .focusable(true)
        .hover(t.hover)
        .child(icon(glyph, size::ICON).color(t.text_muted))
}

/// Asks KWin for its window menu, which it opens for the active window.
fn window_menu() {
    if let Err(error) = rustphin_platform::window_menu::open() {
        eprintln!("rustphin: {error}");
    }
}

/// Bands along the window's right and bottom edges that resize it, drawn over
/// `content`.
pub fn resize_edges(content: El) -> El {
    let band = |key: &'static str, cursor: Cursor| {
        el().key(format!("chrome/edge-{key}"))
            .cursor(cursor)
            .fill(Color::TRANSPARENT)
            // At the press itself (`on_press` runs on release), so KWin
            // takes over while the button is still held.
            .on_drag(|_: &mut Ui, drag, _: &mut Tx| {
                if drag.phase == rune::Phase::Down
                    && let Err(error) = rustphin_platform::window_menu::resize()
                {
                    eprintln!("rustphin: {error}");
                }
            })
    };
    let edge = size::RESIZE_EDGE;
    el().w_full()
        .h_full()
        .child(content)
        .child(
            band("bottom", Cursor::ResizeRow)
                .pin(Some(0.0), None, Some(0.0), Some(0.0))
                .h(edge),
        )
        .child(
            band("right", Cursor::ResizeColumn)
                .pin(None, Some(0.0), Some(0.0), Some(0.0))
                .w(edge),
        )
}
