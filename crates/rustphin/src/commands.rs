//! Carries out the command table's commands (`rustphin_view::commands`) in
//! the RUNE window: from a key, and later from the palette, menus and the
//! toolbar's command buttons. A command this build does not carry out yet
//! is declined, so its key goes on to the list (W-173e, W-173f).

use rune::{KeyEvent, Tx};
use rustphin_view::commands::{Action, Focus, PaneCommand, WindowCommand, pressed};

use rustphin_view::selection_actions::SelectionAction;

use crate::{app::Ui, hub, pane_ops};

/// Runs what `ev` runs with the keyboard at `focus`; false when nothing
/// took it.
pub fn key(s: &mut Ui, ev: &KeyEvent, focus: Focus, tx: &mut Tx) -> bool {
    let action = crate::keys::sequence(ev).and_then(|sequence| pressed(&sequence, focus));
    action.is_some_and(|action| run(s, action, tx))
}

/// Carries out `action`; false when this build does not carry it out yet.
pub fn run(s: &mut Ui, action: Action, tx: &mut Tx) -> bool {
    if crate::search::active(s) {
        match action {
            Action::Pane(
                PaneCommand::Back
                | PaneCommand::Forward
                | PaneCommand::Up
                | PaneCommand::Home
                | PaneCommand::OpenTrash,
            )
            | Action::Window(WindowCommand::EditLocation | WindowCommand::ShowFilter) => {
                crate::search::close(s, tx);
            }
            Action::Pane(_)
            | Action::Window(
                WindowCommand::CopyToOtherView
                | WindowCommand::MoveToOtherView
                | WindowCommand::TrashActions,
            ) => {
                s.say(
                    "Close search or show a result in its folder to use file actions.".to_owned(),
                    false,
                );
                return true;
            }
            _ => {}
        }
    }
    match action {
        Action::Pane(command) => pane(s, command, tx),
        Action::Window(command) => window(s, command, tx),
        Action::Places(command) => match s.places.panel.run(command) {
            Some(effects) => {
                crate::places::apply(s, effects);
                true
            }
            None => false,
        },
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
        P::OpenTerminal => {
            if let Some(folder) = pane.location() {
                crate::launch::launch(s, crate::launch::Launch::Terminal(folder));
            }
        }
        P::Activate => crate::pane_ops::activate(s),
        P::Show(mode) => {
            pane.set_mode(mode);
            tx.motion(crate::motion::reflow());
        }
        P::Preview => return crate::preview::open(s, tx),
        P::ToggleHidden => pane.toggle_hidden(),
        P::ToggleFoldersFirst => pane.toggle_folders_first(),
        P::ToggleGroups => pane.toggle_groups(),
        P::ZoomIn => pane.zoom_by(1),
        P::ZoomOut => pane.zoom_by(-1),
        P::ZoomReset => pane.zoom_by(0),
        P::SortBy(key) => pane.sort_by(key),
        P::SelectAll => pane.select_all(),
        P::SelectPattern => {
            s.dialogs.asked = Some(rustphin_view::selection_actions::Dialog::SelectPattern(
                rustphin_view::dialogs::SelectPattern::default(),
            ));
        }
        P::InvertSelection => pane.invert_selection(),
        // Escape: the filter first, then the selection, as in Dolphin.
        P::ClearSelection if pane.filter_open() => {
            pane.close_filter();
        }
        P::ClearSelection => pane.clear_selection(),
        P::Move { step, extend } => pane.step(step, extend, tx),
        P::NewFolder => return pane_ops::act(s, SelectionAction::NewFolder),
        P::NewFile => return pane_ops::act(s, SelectionAction::NewFile),
        P::Duplicate => return pane_ops::act(s, SelectionAction::Duplicate),
        P::MoveToTrash => return pane_ops::act(s, SelectionAction::MoveToTrash),
        P::DeletePermanently => return pane_ops::act(s, SelectionAction::DeletePermanently),
        P::DiskUsage => pane_ops::disk_usage(s),
        P::EditTags => pane_ops::edit_tags(s),
        P::FindDuplicates => pane_ops::find_duplicates(s),
        P::BrowseArchive => crate::archive_browser::open(s),
        P::Extract(how) => return pane_ops::act(s, SelectionAction::Extract(how)),
        P::Compress(how) => return pane_ops::act(s, SelectionAction::Compress(how)),
        P::Rename if s.pane().trash_dir().is_some() => {}
        P::Rename => pane_ops::begin_rename(s),
        P::OpenTrash => pane_ops::open_trash(s),
        P::RestoreTrash => pane_ops::restore(s),
        P::EmptyTrash => pane_ops::empty_trash(s),
        P::Copy => pane_ops::pick_up(s, false),
        P::Cut => pane_ops::pick_up(s, true),
        P::Paste => pane_ops::paste(s),
        P::PasteLink => pane_ops::paste_links(s),
        P::AddToTray => pane_ops::add_to_tray(s),
        P::CopyLocation => pane_ops::copy_location(s),
        P::Properties => pane_ops::properties(s),
        P::RecoverRenames => {
            if let Some(directory) = s.pane().location() {
                hub::start(
                    rustphin_core::ops::Request::RecoverRenameBatch { directory },
                    s.admin(),
                );
            }
        }
    }
    true
}

fn window(s: &mut Ui, command: WindowCommand, tx: &mut Tx) -> bool {
    use WindowCommand as W;
    match command {
        W::EditLocation => {
            let was_editing = s.location.editing.is_some();
            crate::toolbar::edit_location(s);
            if was_editing && s.location.editing.is_none() {
                tx.blur();
            }
        }
        W::Undo => hub::undo(s.admin()),
        W::Redo => hub::redo(s.admin()),
        W::StopOperations => hub::cancel(None),
        W::PauseOperations => hub::toggle_pause(None),
        W::ShowOperations => crate::ops_view::show_operations(s),
        W::OpenSettings => crate::launch::launch(s, crate::launch::Launch::Settings),
        W::CopyToOtherView => pane_ops::to_other_view(s, false),
        W::MoveToOtherView => pane_ops::to_other_view(s, true),
        W::ShowProblems => crate::ops_view::show_problems(s),
        W::DismissNotice => hub::dismiss_notice(),
        W::TrashActions => {
            let at = s.tabs.active_at();
            let [x, y, ..] = s.pane().list_rect();
            crate::menu::open_trash(s, at, x + rustphin_view::metrics::space::LG, y);
        }
        W::ShowFilter => s.pane_mut().show_filter(tx),
        W::SearchNames => crate::search::open(s, tx),
        W::Quit => tx.quit(),
        W::NewTab => crate::tabs_view::new_tab(s),
        W::CloseTab => {
            let row = s.tabs.workspace().active_index();
            crate::tabs_view::close_tab(s, row, tx);
        }
        W::NewWindow => {
            let here = s.tabs.workspace().here();
            crate::launch::launch(s, crate::launch::Launch::Window(here));
        }
        W::DuplicateTab => {
            let row = s.tabs.workspace().active_index();
            s.tabs.duplicate(row);
        }
        W::MoveTabToNewWindow => {
            let row = s.tabs.workspace().active_index();
            crate::tabs_view::to_new_window(s, row);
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
        // Tab: the left view, the right one when split, the places panel.
        W::OtherPane => other_pane(s),
        W::FocusPlaces if s.narrow() && s.places_drawer.is_none() => s.toggle_drawer(),
        W::FocusPlaces if s.places_visible() => crate::places::take_keyboard(s),
        W::TogglePreviewPanel => crate::preview_panel::toggle(s, tx),
        W::ToggleSidebar if s.narrow() => s.toggle_drawer(),
        W::ToggleSidebar => {
            s.places_shown = !s.places_shown;
            s.keyboard_in_places = false;
        }
        W::ToggleFolders => crate::folders::toggle(s),
        W::AddPlace => {
            if let Some(folder) = s.pane().location() {
                let effects = s.places.panel.add_folder(folder, None);
                crate::places::apply(s, effects);
            }
        }
        _ => return false,
    }
    true
}

/// Tab: the keyboard goes on to the next of the left view, the right view
/// of a split and the places panel, round again (W-076).
fn other_pane(s: &mut Ui) {
    use rustphin_view::workspace::{FocusStop, next_focus};
    let at = s.tabs.active_at();
    let split = s.tabs.workspace().active().is_split();
    let from = match (s.keyboard_in_places, at.side) {
        (true, _) => FocusStop::Places,
        (false, 0) => FocusStop::Left,
        (false, _) => FocusStop::Right,
    };
    match next_focus(from, split, s.places_visible(), false) {
        FocusStop::Places => crate::places::take_keyboard(s),
        FocusStop::Left => s.focus_pane(crate::tabs::At {
            tab: at.tab,
            side: 0,
        }),
        FocusStop::Right => s.focus_pane(crate::tabs::At {
            tab: at.tab,
            side: 1,
        }),
    }
}
