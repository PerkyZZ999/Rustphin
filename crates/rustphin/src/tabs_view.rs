//! The tab strip and a tab's page on RUNE, as the Qt window's
//! `TabStrip.qml` and `TabPage.qml` draw them (W-114e, W-173e): each tab
//! with its folder's icon and name and a close button (always on the active
//! tab, on hover on the others, never on tabs too narrow for it), "+" for a
//! new tab; tabs keep their width while they fit, shrink evenly to the
//! narrowest, then the strip scrolls. A press activates a tab, a middle
//! click closes it, a drag sideways moves it. The page shows the active
//! tab's pane, or its two panes side by side.

use crate::widgets::Squircle;
use rune::{Cx, El, Phase, Tx, col, el, icon, row, text};
use rustphin_view::{
    metrics::{size, space},
    workspace::{WorkspaceTab, tab_width},
};

use crate::{app::Ui, icons, tabs::At};

/// The strip's key, to read its width.
const STRIP: &str = "tabs";

/// The tab strip.
pub fn strip(s: &Ui, cx: &mut Cx<Ui>) -> El {
    let t = &s.theme;
    let workspace = s.tabs.workspace();
    let available = cx.layout_size(STRIP).map_or(f32::MAX, |[w, _]| w);
    let width = tab_width(available, workspace.len());
    let active = workspace.active_index();
    let tabs = row()
        .key("tabs/row")
        .h_full()
        .shrink()
        .min_w(0.0)
        .scroll_x()
        .children(
            workspace
                .tabs()
                .enumerate()
                .map(|(row_at, tab)| tab_el(s, tab, row_at == active, width)),
        );
    let add = el()
        .key("tabs/new")
        .size(size::TAB_ADD, size::TAB_ADD)
        .center()
        .role("button")
        .label("New tab")
        .help("New tab (Ctrl+T)")
        .hover(t.hover)
        .on_press(|s: &mut Ui| new_tab(s))
        .child(icon(&icons::PLUS, size::ICON).color(t.text_muted));
    col()
        .key(STRIP)
        .w_full()
        .h(size::TABS)
        .fill(t.chrome_raised)
        .role("tablist")
        // One Tab stop; the arrow keys go from tab to tab, Space shows it.
        .focus_group()
        .label("Tabs")
        .child(row().w_full().grow(1.0).child(tabs).child(add))
        .child(crate::widgets::divider(t))
}

/// Opens a tab where the active pane is, and shows it (Ctrl+T, "+").
pub fn new_tab(s: &mut Ui) {
    let folder = s
        .pane()
        .location()
        .or_else(rustphin_platform::xdg::home)
        .unwrap_or_else(|| "/".into());
    s.tabs.open(folder, true);
}

/// Closes the tab at `row`; the window's last tab closes the window.
pub fn close_tab(s: &mut Ui, row: usize, tx: &mut Tx) {
    if s.tabs.close(row) == rustphin_view::workspace::Closing::LastTab {
        tx.close_window();
    }
}

/// Moves the tab at `row` to a window of its own. Its history stays behind.
pub fn to_new_window(s: &mut Ui, row: usize) {
    match s.tabs.take(row) {
        Some(tab) => crate::launch::launch(s, crate::launch::Launch::Window(tab)),
        None => s.say("This is the window's only tab.".to_owned(), false),
    }
}

/// Whether a tab pulled `dy` points up or down is off the strip. The
/// window's only tab stays.
fn torn(s: &Ui, dy: f32) -> bool {
    dy.abs() > size::TABS * 1.5 && s.tabs.workspace().len() > 1
}

/// One tab of the strip.
fn tab_el(s: &Ui, tab: &WorkspaceTab, current: bool, width: f32) -> El {
    let t = &s.theme;
    let key = tab.key();
    let title = tab.active().title().to_owned();
    let ink = if current { t.text } else { t.text_muted };
    let mut inside = row()
        .w_full()
        .grow(1.0)
        .pl(space::MD)
        .pr(space::SM)
        .gap(space::XS)
        .center_y()
        .child(icon(&icons::FOLDER, size::ICON).color(ink))
        .child(
            // The tab's width is fixed, so the heavier weight moves nothing.
            text(title.clone())
                .font(if current { t.strong() } else { t.body() })
                .color(ink)
                .truncate()
                .grow(1.0)
                .shrink(),
        );
    if width >= size::TAB_CLOSE_SHOWN {
        let close = el()
            .key(format!("tabs/{key}/close"))
            .size(size::TAB_CLOSE, size::TAB_CLOSE)
            .center()
            .squircle(size::RADIUS)
            .role("button")
            .label("Close tab")
            .help("Close tab (Ctrl+W)")
            .hover(t.hover)
            .on_press(move |s: &mut Ui, tx: &mut Tx| {
                if let Some(row) = s.tabs.workspace().row_of(key) {
                    close_tab(s, row, tx);
                }
            })
            .child(icon(&icons::X, size::ICON_SMALL).color(ink));
        inside = inside.child(if current {
            close
        } else {
            close.group_opacity(0.0, 1.0)
        });
    }
    // The fill sits inside the tab, 4 px from each side; the whole tab
    // still takes presses and drags.
    let mut fill = el()
        .key(format!("tabs/{key}/fill"))
        .w_full()
        .h(size::TABS - 2. * space::XS)
        .squircle(size::RADIUS)
        .fill(if current {
            t.content
        } else {
            rune::Color::TRANSPARENT
        })
        .child(inside);
    if current {
        fill = fill.child(
            el().pin(Some(space::SM), Some(0.0), Some(space::SM), None)
                .h(size::SELECTION_BAR)
                .fill(t.accent),
        );
    } else {
        fill = fill.group_fill(t.hover);
    }
    let body = row()
        .key(format!("tabs/{key}"))
        .transition(crate::motion::grow())
        .w(width)
        .h_full()
        .px(space::XS)
        .center_y()
        .hover_group()
        .role("tab")
        .label(title)
        .focus_selected(current)
        .focusable(true)
        .on_press(move |s: &mut Ui| {
            if let Some(row) = s.tabs.workspace().row_of(key) {
                s.tabs.activate(row);
            }
        })
        .on_middle_press(move |s: &mut Ui, tx: &mut Tx| {
            if let Some(row) = s.tabs.workspace().row_of(key) {
                close_tab(s, row, tx);
            }
        })
        .on_secondary_press(move |s: &mut Ui, p: rune::PointerPress, _| {
            crate::menu::open_tab(s, key, p.x, p.y);
        })
        // Dragging a tab sideways moves it, a tab's width at a time. Let go
        // well off the strip, it gets a window of its own (I-07).
        .on_drag(move |s: &mut Ui, drag, _| {
            let Some(from) = s.tabs.workspace().row_of(key) else {
                return;
            };
            match drag.phase {
                Phase::Down => drag.data = from as f32,
                Phase::Move => {
                    let away = torn(s, drag.dy);
                    s.tearing = away.then_some(key);
                    if away {
                        return;
                    }
                    let last = s.tabs.workspace().len() - 1;
                    let steps = (drag.dx / width).round() as isize;
                    let to = (drag.data as isize + steps).clamp(0, last as isize) as usize;
                    if s.tabs.workspace().can_move(from, to) {
                        s.tabs.move_tab(from, to);
                    }
                }
                Phase::Up => {
                    s.tearing = None;
                    if !drag.escaped && torn(s, drag.dy) {
                        to_new_window(s, from);
                    }
                }
            }
        });
    // Keyed, so a tab being dragged keeps its element as it moves.
    row()
        .key(format!("tabs/{key}/slot"))
        .h_full()
        .dim(if s.tearing == Some(key) { 0.4 } else { 1.0 })
        .child(body.child(fill))
}

/// The active tab's page: its pane, or its two side by side.
pub fn page(s: &Ui, cx: &mut Cx<Ui>) -> El {
    let t = &s.theme;
    let tab = s.tabs.workspace().active();
    let key = tab.key();
    let mut page = row()
        .key(format!("page/{key}"))
        .w_full()
        .grow(1.0)
        .min_h(0.0);
    for side in 0..tab.panes().len() {
        if side > 0 {
            page = page.child(el().w(size::HAIRLINE).h_full().fill(t.border));
        }
        page = page.child(
            col()
                .key(format!("page/{key}/side/{side}"))
                // The second view of a split slides in from the trailing
                // edge (W-174e).
                .transition(if side > 0 {
                    crate::motion::slide_in()
                } else {
                    rune::Transition::none()
                })
                .grow(1.0)
                .w_frac(0.0)
                .min_w(0.0)
                .h_full()
                .child(crate::pane::view(s, cx, At { tab: key, side })),
        );
    }
    page
}
