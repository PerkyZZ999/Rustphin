//! Carries out the command table's commands (`rustphin_view::commands`) in
//! the RUNE window: from a key, and later from the palette, menus and the
//! toolbar's command buttons. A command this build does not carry out yet
//! is declined, so its key goes on to the list (W-173e, W-173f).

use rune::{KeyEvent, Tx};
use rustphin_view::commands::{Action, Focus, PaneCommand, WindowCommand, pressed};

use crate::app::Ui;

/// Runs what `ev` runs with the keyboard at `focus`; false when nothing
/// took it.
pub fn key(s: &mut Ui, ev: &KeyEvent, focus: Focus, tx: &mut Tx) -> bool {
    let action = crate::keys::sequence(ev).and_then(|sequence| pressed(&sequence, focus));
    action.is_some_and(|action| run(s, action, tx))
}

/// Carries out `action`; false when this build does not carry it out yet.
pub fn run(s: &mut Ui, action: Action, tx: &mut Tx) -> bool {
    match action {
        Action::Pane(command) => pane(s, command, tx),
        Action::Window(command) => window(s, command, tx),
        // The places panel's keyboard comes with its remaining steps.
        Action::Places(_) => false,
    }
}

fn pane(s: &mut Ui, command: PaneCommand, tx: &mut Tx) -> bool {
    use PaneCommand as P;
    let pane = s.pane_mut();
    match command {
        P::Back => {
            pane.back();
        }
        P::Forward => {
            pane.forward();
        }
        P::Up => {
            pane.up();
        }
        P::Home => {
            if let Some(home) = rustphin_platform::xdg::home() {
                pane.open(home);
            }
        }
        P::Reload => {
            pane.reload();
        }
        // Opening files comes with the desktop exchange (W-173g).
        P::Activate => {
            pane.open_focused();
        }
        P::Show(mode) => pane.set_mode(mode),
        P::ToggleHidden => pane.toggle_hidden(),
        P::ToggleFoldersFirst => pane.toggle_folders_first(),
        P::ZoomIn => pane.zoom_by(1),
        P::ZoomOut => pane.zoom_by(-1),
        P::ZoomReset => pane.zoom_by(0),
        P::SortBy(key) => pane.sort_by(key),
        P::SelectAll => pane.select_all(),
        P::InvertSelection => pane.invert_selection(),
        // Escape: the filter first, then the selection, as in Dolphin.
        P::ClearSelection if pane.filter_open() => pane.close_filter(),
        P::ClearSelection => pane.clear_selection(),
        P::Move { step, extend } => pane.step(step, extend, tx),
        _ => return false,
    }
    true
}

fn window(s: &mut Ui, command: WindowCommand, tx: &mut Tx) -> bool {
    use WindowCommand as W;
    match command {
        W::EditLocation => crate::toolbar::edit_location(s),
        W::ShowFilter => s.pane_mut().show_filter(tx),
        W::Quit => tx.quit(),
        W::NewTab => crate::tabs_view::new_tab(s),
        W::CloseTab => {
            let row = s.tabs.workspace().active_index();
            crate::tabs_view::close_tab(s, row, tx);
        }
        W::ReopenClosedTab => {
            s.tabs.reopen();
        }
        W::NextTab => s.tabs.cycle(1),
        W::PreviousTab => s.tabs.cycle(-1),
        W::MoveTabLeft => s.tabs.shift(-1),
        W::MoveTabRight => s.tabs.shift(1),
        W::ActivateTab(number) => {
            s.tabs.activate_number(usize::from(number));
        }
        W::ToggleSplit => s.tabs.toggle_split(),
        W::OpenPalette => crate::palette::open(s),
        W::FocusOtherView => s.tabs.focus_other(),
        // Tab: the other view; the places panel's turn comes with its
        // keyboard.
        W::OtherPane if s.tabs.workspace().active().is_split() => s.tabs.focus_other(),
        _ => return false,
    }
    true
}
