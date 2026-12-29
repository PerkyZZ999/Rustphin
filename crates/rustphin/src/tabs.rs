//! A window's tabs and split views on RUNE (W-114e, W-173e): the
//! `rustphin_view::workspace::Workspace` decides which tabs there are, which
//! is active, which are split and which pane has the keyboard, as in the Qt
//! window; this keeps the panes those tabs hold, each with its own model,
//! history and view, the hidden tabs' included.

use std::{collections::HashMap, path::PathBuf};

use rune::Waker;
use rustphin_view::{
    location::Location,
    workspace::{Closing, PaneStart, Workspace},
};

use crate::pane::Pane;

/// Which pane: the tab's key (it stays while tabs move) and its side, 0 for
/// the only or left pane, 1 for the right one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct At {
    /// The tab's key (`WorkspaceTab::key`).
    pub tab: u32,
    /// Left (0) or right (1).
    pub side: usize,
}

/// The window's tabs and the panes they hold.
pub struct Tabs {
    workspace: Workspace,
    panes: HashMap<u32, Vec<Pane>>,
    /// Drawn when asked for a pane that has gone (never in practice: views
    /// are built from the workspace's own tabs).
    gone: Pane,
    waker: Option<Waker>,
    serial: u32,
    /// What the window's panes list through: the user's own filesystem, or
    /// KDE's helper while the window acts as administrator.
    fs: std::sync::Arc<dyn rustphin_core::Fs>,
}

impl Tabs {
    /// Lists every pane, and those to come, through `fs` (W-098).
    pub fn set_filesystem(&mut self, fs: std::sync::Arc<dyn rustphin_core::Fs>) {
        self.fs = std::sync::Arc::clone(&fs);
        for pane in self.all_mut() {
            pane.switch_filesystem(std::sync::Arc::clone(&fs));
        }
    }

    /// One tab on `start`; its pane starts with [`Tabs::start`].
    pub fn new(start: PathBuf) -> Self {
        let workspace = Workspace::new(
            Vec::new(),
            0,
            PaneStart::At(Location::Folder(start)),
            Vec::new(),
        );
        let mut tabs = Self {
            workspace,
            panes: HashMap::new(),
            gone: Pane::new(0),
            waker: None,
            serial: 0,
            fs: std::sync::Arc::new(rustphin_core::RealFs),
        };
        tabs.sync();
        tabs
    }

    /// Starts every pane, now and from now on, with `waker`.
    pub fn start(&mut self, waker: Waker) {
        self.waker = Some(waker);
        let workspace = &self.workspace;
        let waker = self.waker.clone();
        for tab in workspace.tabs() {
            if let Some(panes) = self.panes.get_mut(&tab.key()) {
                for (pane, slot) in panes.iter_mut().zip(tab.panes()) {
                    if let Some(waker) = &waker
                        && !pane.started()
                        && let Some(folder) = start_folder(slot.start())
                    {
                        pane.start(folder, waker.clone(), std::sync::Arc::clone(&self.fs));
                    }
                }
            }
        }
    }

    /// Tabs restored from a saved session (`tabs`, `active`), else one on
    /// `fallback`.
    pub fn restored(
        tabs: Vec<rustphin_view::workspace::TabStart>,
        active: usize,
        fallback: PathBuf,
    ) -> Self {
        let mut restored = Self::new(fallback.clone());
        restored.workspace = Workspace::new(
            tabs,
            active,
            PaneStart::At(Location::Folder(fallback)),
            Vec::new(),
        );
        restored.panes.clear();
        restored.sync();
        restored
    }

    /// The panes still waiting for a remote folder to be mounted.
    pub fn waiting_remote(&self) -> Vec<(At, rustphin_platform::remote::RemoteAddress)> {
        let mut waiting = Vec::new();
        for tab in self.workspace.tabs() {
            for (side, slot) in tab.panes().iter().enumerate() {
                if let PaneStart::At(Location::Remote(address)) = slot.start()
                    && self
                        .panes
                        .get(&tab.key())
                        .and_then(|panes| panes.get(side))
                        .is_some_and(|pane| !pane.started())
                {
                    waiting.push((
                        At {
                            tab: tab.key(),
                            side,
                        },
                        address.clone(),
                    ));
                }
            }
        }
        waiting
    }

    /// Starts the pane `at`, which waited, on `folder`.
    pub fn start_pane(&mut self, at: At, folder: PathBuf) {
        let waker = self.waker.clone();
        if let Some(waker) = waker
            && let Some(pane) = self
                .panes
                .get_mut(&at.tab)
                .and_then(|panes| panes.get_mut(at.side))
            && !pane.started()
        {
            pane.start(folder, waker, std::sync::Arc::clone(&self.fs));
        }
    }

    /// The tabs, their order and which is active.
    pub fn workspace(&self) -> &Workspace {
        &self.workspace
    }

    /// The pane that has the keyboard.
    pub fn active_at(&self) -> At {
        let tab = self.workspace.active();
        At {
            tab: tab.key(),
            side: tab.active_pane(),
        }
    }

    /// The pane that has the keyboard.
    pub fn active(&self) -> &Pane {
        self.at(self.active_at())
    }

    /// The pane that has the keyboard, to change.
    pub fn active_mut(&mut self) -> &mut Pane {
        self.at_mut(self.active_at())
    }

    /// The pane `at`.
    pub fn at(&self, at: At) -> &Pane {
        self.panes
            .get(&at.tab)
            .and_then(|panes| panes.get(at.side))
            .unwrap_or(&self.gone)
    }

    /// The pane `at`, to change.
    pub fn at_mut(&mut self, at: At) -> &mut Pane {
        match self
            .panes
            .get_mut(&at.tab)
            .and_then(|panes| panes.get_mut(at.side))
        {
            Some(pane) => pane,
            None => &mut self.gone,
        }
    }

    /// Every pane of every tab.
    pub fn all(&self) -> impl Iterator<Item = &Pane> {
        self.panes.values().flatten()
    }

    /// Every pane of every tab, to change, each with whether it is shown:
    /// it is in the active tab.
    pub fn all_mut_shown(&mut self) -> impl Iterator<Item = (&mut Pane, bool)> {
        let active = self.workspace.active().key();
        self.panes
            .iter_mut()
            .flat_map(move |(&tab, panes)| panes.iter_mut().map(move |pane| (pane, tab == active)))
    }

    /// Where every pane of every tab is.
    pub fn ats(&self) -> Vec<At> {
        self.panes
            .iter()
            .flat_map(|(&tab, panes)| (0..panes.len()).map(move |side| At { tab, side }))
            .collect()
    }

    /// Every pane of every tab, to change.
    pub fn all_mut(&mut self) -> impl Iterator<Item = &mut Pane> {
        self.panes.values_mut().flatten()
    }

    /// Gives the keyboard to the split's other pane (F6's other view).
    pub fn focus_other(&mut self) {
        let at = self.active_at();
        if self.workspace.active().is_split() {
            self.focus(At {
                tab: at.tab,
                side: 1 - at.side.min(1),
            });
        }
    }

    /// Gives the keyboard to the pane `at` (a press in it).
    pub fn focus(&mut self, at: At) {
        self.workspace.set_active_pane(at.tab, at.side);
    }

    /// Opens a tab on `folder` after the active one; the active tab stays
    /// unless `activate`.
    pub fn open(&mut self, folder: PathBuf, activate: bool) {
        self.workspace.open(
            PaneStart::At(Location::Folder(folder)),
            Vec::new(),
            activate,
        );
        self.sync();
    }

    /// Closes the tab at `row`, remembering it for Ctrl+Shift+T; the last
    /// tab is the window's to close.
    pub fn close(&mut self, row: usize) -> Closing {
        let closing = self.workspace.close(row);
        self.sync();
        closing
    }

    /// Opens the folders of the tab at `row` in a tab after it.
    pub fn duplicate(&mut self, row: usize) {
        self.workspace.duplicate(row);
        self.sync();
    }

    /// Takes the tab at `row` out for another window; none when it is the
    /// window's only one.
    pub fn take(&mut self, row: usize) -> Option<rustphin_view::workspace::TabStart> {
        let tab = self.workspace.take(row);
        self.sync();
        tab
    }

    /// Opens the tab closed last again; false when there is none.
    pub fn reopen(&mut self) -> bool {
        let reopened = self.workspace.reopen();
        self.sync();
        reopened
    }

    /// Makes the tab at `row` active.
    pub fn activate(&mut self, row: usize) {
        self.workspace.activate(row);
    }

    /// Activates the tab Alt+`number` picks.
    pub fn activate_number(&mut self, number: usize) -> bool {
        self.workspace.activate_number(number)
    }

    /// The next or previous tab, wrapping.
    pub fn cycle(&mut self, step: isize) {
        self.workspace.cycle(step);
    }

    /// Moves the tab at `from` to `to`, the same tab staying active.
    pub fn move_tab(&mut self, from: usize, to: usize) {
        self.workspace.move_tab(from, to);
    }

    /// Moves the active tab one place left or right, when it can.
    pub fn shift(&mut self, step: isize) {
        if let Some((from, to)) = self.workspace.shift_target(step) {
            self.workspace.move_tab(from, to);
        }
    }

    /// Splits the active tab, the new pane opening where the active one is
    /// and taking the keyboard; or joins it, keeping the pane that has the
    /// keyboard with its history (F3).
    pub fn toggle_split(&mut self) {
        let at = self.active_at();
        let joining = self.workspace.active().is_split();
        self.workspace.toggle_split();
        if joining && let Some(panes) = self.panes.get_mut(&at.tab) {
            let kept = panes.swap_remove(at.side.min(panes.len() - 1));
            *panes = vec![kept];
        }
        self.sync();
        // The second view shows the same folder, so also what is selected in it (F-15).
        if let Some([first, .., second]) = self.panes.get_mut(&at.tab).map(Vec::as_mut_slice) {
            let names = first.selected_names();
            second.state_mut().select_on_arrival(names);
        }
    }

    /// Tells the workspace what each pane shows, for the tab strip.
    pub fn report(&mut self) {
        let keys: Vec<u32> = self.workspace.tabs().map(|tab| tab.key()).collect();
        for key in keys {
            let shown: Vec<_> = self
                .panes
                .get(&key)
                .into_iter()
                .flatten()
                .map(|pane| (pane.location(), pane.title()))
                .collect();
            for (side, (folder, title)) in shown.into_iter().enumerate() {
                let unchanged = self
                    .workspace
                    .tab(self.workspace.row_of(key).unwrap_or(usize::MAX))
                    .and_then(|tab| tab.panes().get(side))
                    .is_some_and(|slot| {
                        slot.folder() == folder.as_deref() && Some(slot.title()) == title.as_deref()
                    });
                if !unchanged && let Some(title) = title {
                    self.workspace
                        .report(key, side, folder, title, "folder".to_owned());
                }
            }
        }
    }

    /// Makes the panes match the workspace: new tabs and sides get panes
    /// (started, once there is a waker), closed tabs' panes are dropped.
    fn sync(&mut self) {
        let live: Vec<u32> = self.workspace.tabs().map(|tab| tab.key()).collect();
        self.panes.retain(|key, _| live.contains(key));
        for tab in self.workspace.tabs() {
            let panes = self.panes.entry(tab.key()).or_default();
            for slot in tab.panes().iter().skip(panes.len()) {
                self.serial += 1;
                let mut pane = Pane::new(self.serial);
                if let Some(waker) = &self.waker
                    && let Some(folder) = start_folder(slot.start())
                {
                    pane.start(folder, waker.clone(), std::sync::Arc::clone(&self.fs));
                }
                panes.push(pane);
            }
            panes.truncate(tab.panes().len());
        }
    }
}

/// The folder a pane opens for `start`: a local folder, or home for typed
/// text; none for a remote address, which waits for its mount
/// ([`Tabs::waiting_remote`]) so a restored remote tab is never saved as home.
fn start_folder(start: &PaneStart) -> Option<PathBuf> {
    match start {
        PaneStart::At(Location::Folder(path)) => Some(path.clone()),
        PaneStart::At(Location::Remote(_)) => None,
        PaneStart::Typed(_) => {
            Some(rustphin_platform::xdg::home().unwrap_or_else(|| PathBuf::from("/")))
        }
    }
}
