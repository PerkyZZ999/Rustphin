//! Every command in one table (W-123): its stable id, its label, the keys
//! that run it and what it acts on, with its typed form. The palette, the
//! Settings shortcuts page, menu rows, toolbar tooltips and the window's
//! shortcuts all read this table, so a key is written once (docs/keyboard.md).
//! The user's own keys stand in for those of the table ([`set_custom`], W-285).
//!
//! Each key says which part of the interface catches it ([`Catcher`]):
//! window shortcuts work wherever the focus is, so they may not share a
//! sequence with any other key; keys that also edit text (arrows, Enter,
//! Backspace, Home, End, Tab, Escape) are caught by the pane's or the places
//! panel's own key handler instead (AGENTS.md, "Known gotchas").

use std::{
    borrow::Cow,
    collections::BTreeMap,
    sync::{PoisonError, RwLock, RwLockReadGuard},
};

use rustphin_core::SortKey;

use crate::{
    layout::{Step, ViewMode},
    menu::{CompressHow, ExtractHow},
};

/// What a command acts on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// The active pane.
    Pane,
    /// The places panel's focused row.
    Places,
    /// The window: tabs, panels, dialogs, operations.
    Window,
}

impl Target {
    /// What the palette says a command acts on.
    pub fn detail(self) -> &'static str {
        match self {
            Self::Pane => "Action \u{b7} active pane",
            Self::Places => "Action \u{b7} selected place or group",
            Self::Window => "Action \u{b7} window",
        }
    }
}

/// A command the active pane runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneCommand {
    /// Back in the pane's history.
    Back,
    /// Forward in the pane's history.
    Forward,
    /// The parent folder.
    Up,
    /// The home folder.
    Home,
    /// Read the folder again.
    Reload,
    /// Open a terminal in the folder.
    OpenTerminal,
    /// Open the selection.
    Activate,
    /// Show the entries this way.
    Show(ViewMode),
    /// The quick preview of the focused entry (S16).
    Preview,
    /// Show or hide hidden files.
    ToggleHidden,
    /// Folders before files, or mixed.
    ToggleFoldersFirst,
    /// Groups under headings by the sort key, or one plain list (W-240).
    ToggleGroups,
    /// One zoom level larger.
    ZoomIn,
    /// One zoom level smaller.
    ZoomOut,
    /// The default zoom level.
    ZoomReset,
    /// Sort by this key, or turn its direction round.
    SortBy(SortKey),
    /// Create a folder.
    NewFolder,
    /// Create an empty file.
    NewFile,
    /// Rename the selection (several files: batch rename).
    Rename,
    /// Show properties of the selection.
    Properties,
    /// Put back the names an interrupted batch rename left.
    RecoverRenames,
    /// Copy the selection to the clipboard.
    Copy,
    /// Cut the selection.
    Cut,
    /// Paste into the folder.
    Paste,
    /// Make links to the clipboard's files in the folder shown.
    PasteLink,
    /// Put the selection in the tray, to copy or move it later (I-20).
    AddToTray,
    /// Put the selection's location on the clipboard as text.
    CopyLocation,
    /// Copy the selection beside itself (D-021).
    Duplicate,
    /// What takes the space in the selected folder, or in the folder shown.
    DiskUsage,
    /// Edit the tags, the rating and the comment of the selection (I-05).
    EditTags,
    /// Find files with the same content below the folder (I-10).
    FindDuplicates,
    /// Browse the selected archive's members.
    BrowseArchive,
    /// Extract the selected archives.
    Extract(ExtractHow),
    /// Compress the selection.
    Compress(CompressHow),
    /// Move the selection to the trash.
    MoveToTrash,
    /// Delete the selection for good, after asking.
    DeletePermanently,
    /// Show the trash.
    OpenTrash,
    /// Bring the selection back from the trash.
    RestoreTrash,
    /// Ask before emptying the trash shown.
    EmptyTrash,
    /// Select every entry.
    SelectAll,
    /// Select exactly the entries that were not.
    InvertSelection,
    /// Select the entries whose names match a typed pattern.
    SelectPattern,
    /// Select nothing.
    ClearSelection,
    /// Move the keyboard focus; with `extend`, select the range to it.
    Move {
        /// Where to.
        step: Step,
        /// Whether the selection grows to the new focus.
        extend: bool,
    },
}

/// A command the places panel runs on its focused row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacesCommand {
    /// Focus the row above.
    FocusPrevious,
    /// Focus the row below.
    FocusNext,
    /// Open the place or mount the device.
    Open,
    /// Edit the place's or group's name.
    Rename,
    /// Remove the place or group.
    Remove,
    /// Hide the place, or show it again.
    ToggleHide,
    /// One position up.
    MoveUp,
    /// One position down.
    MoveDown,
    /// Fold the group away.
    Collapse,
    /// Unfold the group.
    Expand,
    /// Put the place in the next group.
    NextGroup,
    /// Make a new group and name it.
    NewGroup,
    /// Unmount or safely remove the device.
    Eject,
    /// List or hide the hidden places.
    ToggleHiddenPlaces,
}

/// A command the window runs (in QML: tabs, panels, dialogs, operations).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowCommand {
    /// Edit the location field, or leave it.
    EditLocation,
    /// Open or close the name filter.
    ShowFilter,
    /// Search filenames below the active folder.
    SearchNames,
    /// Copy the selection to the other view.
    CopyToOtherView,
    /// Move the selection to the other view.
    MoveToOtherView,
    /// Undo the last operation.
    Undo,
    /// Do what the last undo took back once more.
    Redo,
    /// Stop the running operations.
    StopOperations,
    /// Pause the running copies and moves, or let them go on.
    PauseOperations,
    /// Show the running and the finished operations (the transfer dialog).
    ShowOperations,
    /// Show what the last operation left out (the problems dialog).
    ShowProblems,
    /// Dismiss the operation message.
    DismissNotice,
    /// Show the trash's menu.
    TrashActions,
    /// Open a tab.
    NewTab,
    /// Open a window on the folder shown.
    NewWindow,
    /// Open the active tab's folders in a second tab.
    DuplicateTab,
    /// Move the active tab to a window of its own.
    MoveTabToNewWindow,
    /// Reopen the last closed tab.
    ReopenClosedTab,
    /// Focus the other view of a split.
    FocusOtherView,
    /// Focus the places panel.
    FocusPlaces,
    /// Shows or hides the side preview.
    TogglePreviewPanel,
    /// End Rustphin.
    Quit,
    /// Open Settings.
    OpenSettings,
    /// Close the tab, or the window with its last tab.
    CloseTab,
    /// The next tab.
    NextTab,
    /// The previous tab.
    PreviousTab,
    /// Move the tab one place left.
    MoveTabLeft,
    /// Move the tab one place right.
    MoveTabRight,
    /// The tab with this number from 1; 0 is the last tab.
    ActivateTab(u8),
    /// Split the view, or join it.
    ToggleSplit,
    /// The next view, then the places panel.
    OtherPane,
    /// Show or hide the places panel.
    ToggleSidebar,
    /// Show or hide the Folders panel.
    ToggleFolders,
    /// Add the shown folder to the places.
    AddPlace,
    /// Open the command palette.
    OpenPalette,
}

/// What running a command does, typed for the part that runs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Run by the active pane.
    Pane(PaneCommand),
    /// Run by the places panel.
    Places(PlacesCommand),
    /// Run by the window.
    Window(WindowCommand),
}

impl Action {
    /// What the action acts on.
    pub fn target(self) -> Target {
        match self {
            Self::Pane(_) => Target::Pane,
            Self::Places(_) => Target::Places,
            Self::Window(_) => Target::Window,
        }
    }
}

/// Which part of the interface catches a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Catcher {
    /// A window shortcut, wherever the focus is.
    Window,
    /// A window shortcut only while the file list has the focus and no
    /// field is being edited.
    List,
    /// The pane's own key handler: keys that also edit text.
    Pane,
    /// The places panel's key handler, while it has the focus.
    Places,
    /// The places panel's key handler, ahead of a window shortcut on the
    /// same key: the panel claims it (Qt's shortcut override).
    PlacesFirst,
}

/// One key of a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    /// As Qt reads it (`QKeySequence`'s portable text): "Alt+Left".
    pub sequence: &'static str,
    /// What catches it.
    pub catcher: Catcher,
}

const fn window(sequence: &'static str) -> Key {
    Key {
        sequence,
        catcher: Catcher::Window,
    }
}

const fn list(sequence: &'static str) -> Key {
    Key {
        sequence,
        catcher: Catcher::List,
    }
}

const fn pane(sequence: &'static str) -> Key {
    Key {
        sequence,
        catcher: Catcher::Pane,
    }
}

const fn places(sequence: &'static str) -> Key {
    Key {
        sequence,
        catcher: Catcher::Places,
    }
}

const fn places_first(sequence: &'static str) -> Key {
    Key {
        sequence,
        catcher: Catcher::PlacesFirst,
    }
}

/// One command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Command {
    /// What the interface runs it by: `go-back`, `new-tab`… Saved in
    /// settings (toolbar buttons), so it never changes.
    pub id: &'static str,
    /// "Category: what it does".
    pub label: &'static str,
    /// What it does.
    pub action: Action,
    /// Its keys; the first is the one menus and tooltips show.
    pub keys: &'static [Key],
}

impl Command {
    /// What it acts on.
    pub fn target(&self) -> Target {
        self.action.target()
    }

    /// Its keys now: the user's own (W-285), else those of the table.
    fn keys_now(&self) -> Vec<(Cow<'static, str>, Catcher)> {
        match custom().get(self.id) {
            Some(own) => own
                .iter()
                .map(|key| (Cow::Owned(key.clone()), self.catcher_of(key)))
                .collect(),
            None => self
                .keys
                .iter()
                .map(|key| (Cow::Borrowed(key.sequence), key.catcher))
                .collect(),
        }
    }

    /// What catches `sequence` as the user's own key of this command. A key
    /// that a text field needs is caught in the file list only.
    fn catcher_of(&self, sequence: &str) -> Catcher {
        match self.target() {
            Target::Places if self.keys.iter().any(|key| key.catcher != Catcher::Window) => {
                Catcher::PlacesFirst
            }
            _ if edits_text(sequence) => Catcher::List,
            _ => self.keys.first().map_or(
                match self.target() {
                    Target::Pane => Catcher::List,
                    _ => Catcher::Window,
                },
                |key| match key.catcher {
                    Catcher::Pane => Catcher::List,
                    other => other,
                },
            ),
        }
    }

    /// Whether the user gave it a key, or took its keys away.
    pub fn is_custom(&self) -> bool {
        custom().contains_key(self.id)
    }

    /// Its keys as people read them, each once, the main one first.
    pub fn shown_keys(&self) -> Vec<String> {
        let mut seen: Vec<String> = Vec::new();
        let mut shown: Vec<String> = Vec::new();
        for (key, _) in self.keys_now() {
            let same = canonical(&key);
            let words = display(&key);
            if seen.contains(&same) || shown.contains(&words) {
                continue;
            }
            seen.push(same);
            shown.push(words);
        }
        shown
    }

    /// The key menus, tooltips and the palette show.
    pub fn shown_key(&self) -> Option<String> {
        self.keys_now().first().map(|(key, _)| display(key))
    }
}

/// The user's own keys by command id; `None` for a command left without one.
type Custom = BTreeMap<&'static str, Option<String>>;

static CUSTOM: RwLock<Custom> = RwLock::new(BTreeMap::new());

fn custom() -> RwLockReadGuard<'static, Custom> {
    CUSTOM.read().unwrap_or_else(PoisonError::into_inner)
}

/// Uses the user's own keys from now on: `saved` holds a sequence for a
/// command id, empty for no key. An id or a key that this build does not
/// know leaves the command its keys of the table.
pub fn set_custom(saved: &BTreeMap<String, String>) {
    let keys = saved
        .iter()
        .filter_map(|(id, key)| {
            let own = (!key.is_empty()).then(|| key.clone());
            let usable = own.as_deref().is_none_or(usable);
            usable.then_some((find(id)?.id, own))
        })
        .collect();
    *CUSTOM.write().unwrap_or_else(PoisonError::into_inner) = keys;
}

/// Why a key cannot be a command's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// Pressed without Ctrl, Alt or Meta it types, or moves the keyboard on.
    Types,
    /// This command has it.
    Taken(&'static Command),
}

impl Refusal {
    /// What to tell the user about `sequence`.
    pub fn words(self, sequence: &str) -> String {
        let key = display(sequence);
        match self {
            Self::Types => format!("{key} needs Ctrl, Alt or Meta with it. Press another key."),
            Self::Taken(command) => {
                let name = command
                    .label
                    .split_once(": ")
                    .map_or(command.label, |(_, name)| name);
                format!(
                    "{key} belongs to \u{201c}{name}\u{201d}. Change that shortcut first, or press another key."
                )
            }
        }
    }
}

/// Whether `sequence` can be the key of `command`, as the keys are now.
pub fn check(command: &'static Command, sequence: &str) -> Result<(), Refusal> {
    if !usable(sequence) {
        return Err(Refusal::Types);
    }
    free(command, sequence, command.catcher_of(sequence))
}

/// Whether `command` can have its keys of the table again: another command
/// can have got one of them.
pub fn check_default(command: &'static Command) -> Result<(), (Refusal, &'static str)> {
    command.keys.iter().try_for_each(|key| {
        free(command, key.sequence, key.catcher).map_err(|refusal| (refusal, key.sequence))
    })
}

fn free(command: &Command, sequence: &str, catcher: Catcher) -> Result<(), Refusal> {
    let form = canonical(sequence);
    COMMANDS
        .iter()
        .filter(|other| other.id != command.id)
        .find(|other| {
            other
                .keys_now()
                .iter()
                .any(|(key, caught)| can_meet(catcher, *caught) && canonical(key) == form)
        })
        .map_or(Ok(()), |other| Err(Refusal::Taken(other)))
}

/// Whether a key can be given to a command: not one that types a character
/// or that the window itself needs.
fn usable(sequence: &str) -> bool {
    let (modifiers, key) = split(sequence);
    let strong = modifiers.iter().any(|modifier| *modifier != "Shift");
    let types = key.chars().count() == 1;
    !key.is_empty()
        && (strong
            || !(types
                || matches!(
                    key,
                    "Space" | "Tab" | "Escape" | "Return" | "Enter" | "Menu"
                )))
}

/// Whether a text field uses `sequence` itself.
fn edits_text(sequence: &str) -> bool {
    let (modifiers, key) = split(sequence);
    let strong = modifiers.iter().any(|modifier| *modifier != "Shift");
    let function = key.len() > 1
        && key
            .strip_prefix('F')
            .is_some_and(|number| number.bytes().all(|byte| byte.is_ascii_digit()));
    let edits = matches!(
        key,
        "A" | "C"
            | "V"
            | "X"
            | "Y"
            | "Z"
            | "Left"
            | "Right"
            | "Up"
            | "Down"
            | "Home"
            | "End"
            | "Backspace"
            | "Delete"
            | "Insert"
    );
    if strong {
        edits
            && !modifiers
                .iter()
                .any(|modifier| matches!(*modifier, "Alt" | "Meta"))
    } else {
        !function
    }
}

/// The command `id` names.
pub fn find(id: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|command| command.id == id)
}

/// What the command `id` does, typed for the part that runs it.
pub fn parse(id: &str) -> Option<Action> {
    find(id).map(|command| command.action)
}

/// The command that does `action`.
pub fn of(action: Action) -> Option<&'static Command> {
    COMMANDS.iter().find(|command| command.action == action)
}

/// The key shown for `action`, if it has one.
pub fn key_of(action: Action) -> Option<String> {
    of(action).and_then(Command::shown_key)
}

/// Splits a sequence into its modifiers and its key ("Ctrl++" is Ctrl and
/// "+").
fn split(sequence: &str) -> (Vec<&str>, &str) {
    if let Some(rest) = sequence.strip_suffix("++") {
        let modifiers = rest.split('+').filter(|part| !part.is_empty()).collect();
        return (modifiers, "+");
    }
    if sequence == "+" {
        return (Vec::new(), "+");
    }
    let mut parts: Vec<&str> = sequence.split('+').collect();
    let key = parts.pop().unwrap_or_default();
    (parts, key)
}

/// A sequence as people read it: "Page Up", not Qt's "PgUp".
pub fn display(sequence: &str) -> String {
    let (modifiers, key) = split(sequence);
    let key = match key {
        "Return" => "Enter",
        "Del" => "Delete",
        "Esc" => "Escape",
        "PgUp" | "PageUp" => "Page Up",
        "PgDown" | "PageDown" => "Page Down",
        "Back" => "Back key",
        "Forward" => "Forward key",
        "Refresh" => "Refresh key",
        "Menu" => "Menu key",
        other => other,
    };
    modifiers
        .into_iter()
        .chain(std::iter::once(key))
        .collect::<Vec<_>>()
        .join("+")
}

/// The keys Shift makes on a US layout, which Qt matches either way: a
/// press of Shift+, is also "<", so "Ctrl+Shift+," and "Ctrl+<" are one
/// key to Qt.
const SHIFTED: [(char, char); 21] = [
    (',', '<'),
    ('.', '>'),
    ('/', '?'),
    (';', ':'),
    ('\'', '"'),
    ('[', '{'),
    (']', '}'),
    ('\\', '|'),
    ('=', '+'),
    ('-', '_'),
    ('`', '~'),
    ('1', '!'),
    ('2', '@'),
    ('3', '#'),
    ('4', '$'),
    ('5', '%'),
    ('6', '^'),
    ('7', '&'),
    ('8', '*'),
    ('9', '('),
    ('0', ')'),
];

/// One form for sequences Qt treats as the same press: modifiers in one
/// order, Qt's other key names, and Shift folded into the character it
/// makes ("Ctrl+Shift+," is "Ctrl+<"; "Ctrl+Shift+Tab" is "Ctrl+Backtab").
pub fn canonical(sequence: &str) -> String {
    let (modifiers, key) = split(sequence);
    let mut modifiers: Vec<String> = modifiers
        .into_iter()
        .map(|modifier| match modifier.to_lowercase().as_str() {
            "control" => "ctrl".to_owned(),
            "win" | "super" => "meta".to_owned(),
            other => other.to_owned(),
        })
        .collect();
    let mut key = match key.to_lowercase().as_str() {
        "del" => "delete".to_owned(),
        "esc" => "escape".to_owned(),
        "ins" => "insert".to_owned(),
        "pgup" | "page up" => "pageup".to_owned(),
        "pgdown" | "page down" => "pagedown".to_owned(),
        other => other.to_owned(),
    };
    let shift = modifiers.iter().any(|modifier| modifier == "shift");
    let mut chars = key.chars();
    if let (Some(only), None) = (chars.next(), chars.next()) {
        if let Some((_, shifted)) = SHIFTED.iter().find(|(plain, _)| *plain == only)
            && shift
        {
            key = shifted.to_string();
            modifiers.retain(|modifier| modifier != "shift");
        } else if SHIFTED.iter().any(|(_, shifted)| *shifted == only) {
            modifiers.retain(|modifier| modifier != "shift");
        }
    }
    if key == "tab" && shift {
        key = "backtab".to_owned();
        modifiers.retain(|modifier| modifier != "shift");
    }
    modifiers.sort_unstable();
    modifiers.dedup();
    modifiers.push(key);
    modifiers.join("+")
}

/// Whether one press could reach both keys: a window shortcut reaches
/// every part but the keys a panel claims first; a list shortcut, while
/// the list has the focus, also takes the pane's keys; the pane's and the
/// panel's handlers never have the focus together.
fn can_meet(one: Catcher, other: Catcher) -> bool {
    use Catcher as C;
    match (one, other) {
        (C::Window, C::PlacesFirst) | (C::PlacesFirst, C::Window) => false,
        (C::Window, _) | (_, C::Window) => true,
        (C::List | C::Pane, C::List | C::Pane) => true,
        (C::Places | C::PlacesFirst, C::Places | C::PlacesFirst) => true,
        _ => false,
    }
}

/// Pairs of commands whose keys one press could reach both of, which Qt
/// treats as ambiguous and runs neither: each as (id, key, id, key).
pub fn clashes() -> Vec<(&'static str, &'static str, &'static str, &'static str)> {
    clashes_in(COMMANDS)
}

/// Which part of a window has the keyboard, for [`pressed`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    /// The file list of the active pane.
    List,
    /// The places panel.
    Places,
    /// A text field: the location, the filter, a name being edited. The
    /// field keeps the keys it edits with; window shortcuts still reach.
    Field,
}

/// The command a press of `sequence` runs while the keyboard is at `focus`,
/// as the Qt window's shortcuts and key handlers decide it: a key the
/// places panel claims first, then window shortcuts, then the list's
/// shortcuts and the pane's keys, or the panel's. Sequences are compared
/// in [`canonical`] form, so "Ctrl+Shift+=" finds "Ctrl++".
pub fn pressed(sequence: &str, focus: Focus) -> Option<Action> {
    let catchers: &[Catcher] = match focus {
        Focus::List => &[Catcher::Window, Catcher::List, Catcher::Pane],
        Focus::Places => &[Catcher::PlacesFirst, Catcher::Window, Catcher::Places],
        Focus::Field => &[Catcher::Window],
    };
    let form = canonical(sequence);
    catchers.iter().find_map(|catcher| {
        COMMANDS.iter().find_map(|command| {
            command
                .keys_now()
                .iter()
                .any(|(key, caught)| caught == catcher && canonical(key) == form)
                .then_some(command.action)
        })
    })
}

fn clashes_in(
    commands: &[Command],
) -> Vec<(&'static str, &'static str, &'static str, &'static str)> {
    let keys: Vec<(&Command, &Key, String)> = commands
        .iter()
        .flat_map(|command| {
            command
                .keys
                .iter()
                .map(move |key| (command, key, canonical(key.sequence)))
        })
        .collect();
    let mut found = Vec::new();
    for (at, (one, one_key, one_form)) in keys.iter().enumerate() {
        for (other, other_key, other_form) in &keys[at + 1..] {
            let same_command = one.id == other.id;
            let clash = if same_command {
                // A command may list Qt's other names for one press (the
                // window's Key acts on an ambiguous match), never one key twice.
                one_key == other_key
            } else {
                one_form == other_form && can_meet(one_key.catcher, other_key.catcher)
            };
            if clash {
                found.push((one.id, one_key.sequence, other.id, other_key.sequence));
            }
        }
    }
    found
}

/// Every command, in the palette's order.
pub const COMMANDS: &[Command] = &[
    Command {
        id: "go-back",
        label: "Navigation: Back",
        action: Action::Pane(PaneCommand::Back),
        keys: &[window("Alt+Left"), pane("Backspace"), window("Back")],
    },
    Command {
        id: "go-forward",
        label: "Navigation: Forward",
        action: Action::Pane(PaneCommand::Forward),
        keys: &[window("Alt+Right"), window("Forward")],
    },
    Command {
        id: "go-up",
        label: "Navigation: Up one folder",
        action: Action::Pane(PaneCommand::Up),
        keys: &[window("Alt+Up")],
    },
    Command {
        id: "go-home",
        label: "Navigation: Home folder",
        action: Action::Pane(PaneCommand::Home),
        keys: &[window("Alt+Home")],
    },
    Command {
        id: "edit-location",
        label: "Navigation: Enter a location",
        action: Action::Window(WindowCommand::EditLocation),
        keys: &[window("Ctrl+L"), window("Alt+D"), window("F6")],
    },
    Command {
        id: "reload",
        label: "Navigation: Reload folder",
        action: Action::Pane(PaneCommand::Reload),
        keys: &[window("F5"), window("Refresh")],
    },
    Command {
        id: "open-terminal",
        label: "Navigation: Open terminal here",
        action: Action::Pane(PaneCommand::OpenTerminal),
        keys: &[window("Shift+F4")],
    },
    Command {
        id: "activate",
        label: "Navigation: Open selected folder",
        action: Action::Pane(PaneCommand::Activate),
        keys: &[pane("Return"), pane("Enter")],
    },
    Command {
        id: "show-icons",
        label: "View: Icons",
        action: Action::Pane(PaneCommand::Show(ViewMode::Icons)),
        keys: &[window("Ctrl+1")],
    },
    Command {
        id: "show-compact",
        label: "View: Compact",
        action: Action::Pane(PaneCommand::Show(ViewMode::Compact)),
        keys: &[window("Ctrl+2")],
    },
    Command {
        id: "show-details",
        label: "View: Details",
        action: Action::Pane(PaneCommand::Show(ViewMode::Details)),
        keys: &[window("Ctrl+3")],
    },
    Command {
        id: "show-columns",
        label: "View: Columns",
        action: Action::Pane(PaneCommand::Show(ViewMode::Columns)),
        keys: &[window("Ctrl+4")],
    },
    Command {
        id: "quick-preview",
        label: "View: Quick preview",
        action: Action::Pane(PaneCommand::Preview),
        keys: &[pane("Space")],
    },
    Command {
        id: "toggle-hidden",
        label: "View: Show or hide hidden files",
        action: Action::Pane(PaneCommand::ToggleHidden),
        keys: &[window("Ctrl+H"), window("Alt+.")],
    },
    Command {
        id: "show-filter",
        label: "View: Filter by name",
        action: Action::Window(WindowCommand::ShowFilter),
        keys: &[window("Ctrl+I"), pane("/")],
    },
    Command {
        id: "search-names",
        label: "Navigation: Search files",
        action: Action::Window(WindowCommand::SearchNames),
        keys: &[window("Ctrl+F")],
    },
    Command {
        id: "toggle-folders-first",
        label: "View: Folders first",
        action: Action::Pane(PaneCommand::ToggleFoldersFirst),
        keys: &[],
    },
    Command {
        id: "toggle-groups",
        label: "View: Show in groups",
        action: Action::Pane(PaneCommand::ToggleGroups),
        keys: &[],
    },
    Command {
        id: "zoom-in",
        label: "View: Zoom in",
        action: Action::Pane(PaneCommand::ZoomIn),
        keys: &[window("Ctrl++"), window("Ctrl+=")],
    },
    Command {
        id: "zoom-out",
        label: "View: Zoom out",
        action: Action::Pane(PaneCommand::ZoomOut),
        keys: &[window("Ctrl+-")],
    },
    Command {
        id: "zoom-reset",
        label: "View: Reset zoom",
        action: Action::Pane(PaneCommand::ZoomReset),
        keys: &[window("Ctrl+0")],
    },
    Command {
        id: "sort-name",
        label: "View: Sort by name (toggle direction)",
        action: Action::Pane(PaneCommand::SortBy(SortKey::Name)),
        keys: &[],
    },
    Command {
        id: "sort-size",
        label: "View: Sort by size (toggle direction)",
        action: Action::Pane(PaneCommand::SortBy(SortKey::Size)),
        keys: &[],
    },
    Command {
        id: "sort-modified",
        label: "View: Sort by modified date (toggle direction)",
        action: Action::Pane(PaneCommand::SortBy(SortKey::Modified)),
        keys: &[],
    },
    Command {
        id: "sort-type",
        label: "View: Sort by type (toggle direction)",
        action: Action::Pane(PaneCommand::SortBy(SortKey::Type)),
        keys: &[],
    },
    Command {
        id: "sort-created",
        label: "View: Sort by creation date (toggle direction)",
        action: Action::Pane(PaneCommand::SortBy(SortKey::Created)),
        keys: &[],
    },
    Command {
        id: "sort-accessed",
        label: "View: Sort by access date (toggle direction)",
        action: Action::Pane(PaneCommand::SortBy(SortKey::Accessed)),
        keys: &[],
    },
    Command {
        id: "sort-permissions",
        label: "View: Sort by permissions (toggle direction)",
        action: Action::Pane(PaneCommand::SortBy(SortKey::Permissions)),
        keys: &[],
    },
    Command {
        id: "sort-owner",
        label: "View: Sort by owner (toggle direction)",
        action: Action::Pane(PaneCommand::SortBy(SortKey::Owner)),
        keys: &[],
    },
    Command {
        id: "sort-group",
        label: "View: Sort by group (toggle direction)",
        action: Action::Pane(PaneCommand::SortBy(SortKey::Group)),
        keys: &[],
    },
    Command {
        id: "new-folder",
        label: "Files: New folder",
        action: Action::Pane(PaneCommand::NewFolder),
        keys: &[pane("F10"), pane("Ctrl+Shift+N")],
    },
    Command {
        id: "new-file",
        label: "Files: New file",
        action: Action::Pane(PaneCommand::NewFile),
        keys: &[window("Ctrl+Alt+N")],
    },
    Command {
        id: "rename",
        label: "Files: Rename selection",
        action: Action::Pane(PaneCommand::Rename),
        keys: &[pane("F2")],
    },
    Command {
        id: "show-properties",
        label: "Files: Properties",
        action: Action::Pane(PaneCommand::Properties),
        keys: &[list("Alt+Return"), list("Alt+Enter")],
    },
    Command {
        id: "recover-renames",
        label: "Files: Recover original names after interruption",
        action: Action::Pane(PaneCommand::RecoverRenames),
        keys: &[],
    },
    Command {
        id: "copy",
        label: "Files: Copy selection",
        action: Action::Pane(PaneCommand::Copy),
        keys: &[list("Ctrl+C")],
    },
    Command {
        id: "cut",
        label: "Files: Cut selection",
        action: Action::Pane(PaneCommand::Cut),
        keys: &[list("Ctrl+X")],
    },
    Command {
        id: "paste",
        label: "Files: Paste into this folder",
        action: Action::Pane(PaneCommand::Paste),
        keys: &[list("Ctrl+V")],
    },
    Command {
        id: "paste-link",
        label: "Files: Paste as link",
        action: Action::Pane(PaneCommand::PasteLink),
        keys: &[],
    },
    Command {
        id: "add-to-tray",
        label: "Files: Add selection to the tray",
        action: Action::Pane(PaneCommand::AddToTray),
        keys: &[],
    },
    Command {
        id: "copy-location",
        label: "Files: Copy location",
        action: Action::Pane(PaneCommand::CopyLocation),
        keys: &[list("Ctrl+Alt+C")],
    },
    Command {
        id: "duplicate",
        label: "Files: Duplicate here",
        action: Action::Pane(PaneCommand::Duplicate),
        keys: &[list("Ctrl+D")],
    },
    Command {
        id: "disk-usage",
        label: "Files: Disk Usage",
        action: Action::Pane(PaneCommand::DiskUsage),
        keys: &[],
    },
    Command {
        id: "edit-tags",
        label: "Files: Edit tags, rating and comment",
        action: Action::Pane(PaneCommand::EditTags),
        keys: &[],
    },
    Command {
        id: "find-duplicates",
        label: "Files: Find duplicates",
        action: Action::Pane(PaneCommand::FindDuplicates),
        keys: &[],
    },
    Command {
        id: "browse-archive",
        label: "Files: Browse Archive",
        action: Action::Pane(PaneCommand::BrowseArchive),
        keys: &[],
    },
    Command {
        id: "extract-here",
        label: "Files: Extract here",
        action: Action::Pane(PaneCommand::Extract(ExtractHow::Here)),
        keys: &[],
    },
    Command {
        id: "extract-into-folder",
        label: "Files: Extract into a new folder",
        action: Action::Pane(PaneCommand::Extract(ExtractHow::NewFolder)),
        keys: &[],
    },
    Command {
        id: "extract-and-trash",
        label: "Files: Extract and trash archive",
        action: Action::Pane(PaneCommand::Extract(ExtractHow::AndTrash)),
        keys: &[],
    },
    Command {
        id: "extract-to",
        label: "Files: Extract to\u{2026}",
        action: Action::Pane(PaneCommand::Extract(ExtractHow::To)),
        keys: &[],
    },
    Command {
        id: "compress-zip",
        label: "Files: Compress to ZIP",
        action: Action::Pane(PaneCommand::Compress(CompressHow::Zip)),
        keys: &[],
    },
    Command {
        id: "compress-tar-gz",
        label: "Files: Compress to TAR.GZ",
        action: Action::Pane(PaneCommand::Compress(CompressHow::TarGz)),
        keys: &[],
    },
    Command {
        id: "compress-choose",
        label: "Files: Compress to\u{2026}",
        action: Action::Pane(PaneCommand::Compress(CompressHow::Choose)),
        keys: &[],
    },
    Command {
        id: "copy-to-other-view",
        label: "Files: Copy selection to the other view",
        action: Action::Window(WindowCommand::CopyToOtherView),
        keys: &[list("Shift+F5")],
    },
    Command {
        id: "move-to-other-view",
        label: "Files: Move selection to the other view",
        action: Action::Window(WindowCommand::MoveToOtherView),
        keys: &[list("Shift+F6")],
    },
    Command {
        id: "move-to-trash",
        label: "Files: Move selection to trash",
        action: Action::Pane(PaneCommand::MoveToTrash),
        keys: &[list("Delete")],
    },
    Command {
        id: "delete-permanently",
        label: "Files: Delete selection permanently…",
        action: Action::Pane(PaneCommand::DeletePermanently),
        keys: &[list("Shift+Delete")],
    },
    Command {
        id: "undo",
        label: "Files: Undo last operation",
        action: Action::Window(WindowCommand::Undo),
        keys: &[window("Ctrl+Z")],
    },
    Command {
        id: "redo",
        label: "Files: Redo",
        action: Action::Window(WindowCommand::Redo),
        keys: &[window("Ctrl+Shift+Z")],
    },
    Command {
        id: "stop-operations",
        label: "Files: Stop running operations",
        action: Action::Window(WindowCommand::StopOperations),
        keys: &[],
    },
    Command {
        id: "pause-operations",
        label: "Files: Pause or resume copies and moves",
        action: Action::Window(WindowCommand::PauseOperations),
        keys: &[],
    },
    Command {
        id: "show-operations",
        label: "Files: Show operations",
        action: Action::Window(WindowCommand::ShowOperations),
        keys: &[],
    },
    Command {
        id: "show-problems",
        label: "Files: Show what the last operation left out",
        action: Action::Window(WindowCommand::ShowProblems),
        keys: &[],
    },
    Command {
        id: "dismiss-notice",
        label: "Files: Dismiss operation message",
        action: Action::Window(WindowCommand::DismissNotice),
        keys: &[],
    },
    Command {
        id: "trash-actions",
        label: "Trash: Show trash actions",
        action: Action::Window(WindowCommand::TrashActions),
        keys: &[],
    },
    Command {
        id: "open-trash",
        label: "Trash: Open trash",
        action: Action::Pane(PaneCommand::OpenTrash),
        keys: &[],
    },
    Command {
        id: "restore-trash",
        label: "Trash: Restore selection",
        action: Action::Pane(PaneCommand::RestoreTrash),
        keys: &[],
    },
    Command {
        id: "empty-trash",
        label: "Trash: Empty this trash…",
        action: Action::Pane(PaneCommand::EmptyTrash),
        keys: &[],
    },
    Command {
        id: "select-all",
        label: "Selection: Select all",
        action: Action::Pane(PaneCommand::SelectAll),
        keys: &[pane("Ctrl+A")],
    },
    Command {
        id: "select-pattern",
        label: "Selection: Select by pattern\u{2026}",
        action: Action::Pane(PaneCommand::SelectPattern),
        keys: &[window("Ctrl+S")],
    },
    Command {
        id: "invert-selection",
        label: "Selection: Invert",
        action: Action::Pane(PaneCommand::InvertSelection),
        keys: &[pane("Ctrl+Shift+A")],
    },
    Command {
        id: "cancel-edit",
        label: "Selection: Clear",
        action: Action::Pane(PaneCommand::ClearSelection),
        keys: &[pane("Escape")],
    },
    Command {
        id: "select-previous",
        label: "Selection: Previous row",
        action: Action::Pane(PaneCommand::Move {
            step: Step::Up,
            extend: false,
        }),
        keys: &[pane("Up")],
    },
    Command {
        id: "select-next",
        label: "Selection: Next row",
        action: Action::Pane(PaneCommand::Move {
            step: Step::Down,
            extend: false,
        }),
        keys: &[pane("Down")],
    },
    Command {
        id: "select-first",
        label: "Selection: First entry",
        action: Action::Pane(PaneCommand::Move {
            step: Step::First,
            extend: false,
        }),
        keys: &[pane("Home")],
    },
    Command {
        id: "select-last",
        label: "Selection: Last entry",
        action: Action::Pane(PaneCommand::Move {
            step: Step::Last,
            extend: false,
        }),
        keys: &[pane("End")],
    },
    Command {
        id: "page-up",
        label: "Selection: Previous page",
        action: Action::Pane(PaneCommand::Move {
            step: Step::PageUp,
            extend: false,
        }),
        keys: &[pane("PgUp")],
    },
    Command {
        id: "page-down",
        label: "Selection: Next page",
        action: Action::Pane(PaneCommand::Move {
            step: Step::PageDown,
            extend: false,
        }),
        keys: &[pane("PgDown")],
    },
    Command {
        id: "extend-previous",
        label: "Selection: Extend to previous row",
        action: Action::Pane(PaneCommand::Move {
            step: Step::Up,
            extend: true,
        }),
        keys: &[pane("Shift+Up")],
    },
    Command {
        id: "extend-next",
        label: "Selection: Extend to next row",
        action: Action::Pane(PaneCommand::Move {
            step: Step::Down,
            extend: true,
        }),
        keys: &[pane("Shift+Down")],
    },
    Command {
        id: "extend-first",
        label: "Selection: Extend to first entry",
        action: Action::Pane(PaneCommand::Move {
            step: Step::First,
            extend: true,
        }),
        keys: &[pane("Shift+Home")],
    },
    Command {
        id: "extend-last",
        label: "Selection: Extend to last entry",
        action: Action::Pane(PaneCommand::Move {
            step: Step::Last,
            extend: true,
        }),
        keys: &[pane("Shift+End")],
    },
    Command {
        id: "extend-page-up",
        label: "Selection: Extend to previous page",
        action: Action::Pane(PaneCommand::Move {
            step: Step::PageUp,
            extend: true,
        }),
        keys: &[pane("Shift+PgUp")],
    },
    Command {
        id: "extend-page-down",
        label: "Selection: Extend to next page",
        action: Action::Pane(PaneCommand::Move {
            step: Step::PageDown,
            extend: true,
        }),
        keys: &[pane("Shift+PgDown")],
    },
    Command {
        id: "select-left",
        label: "Selection: Move left",
        action: Action::Pane(PaneCommand::Move {
            step: Step::Left,
            extend: false,
        }),
        keys: &[pane("Left")],
    },
    Command {
        id: "select-right",
        label: "Selection: Move right",
        action: Action::Pane(PaneCommand::Move {
            step: Step::Right,
            extend: false,
        }),
        keys: &[pane("Right")],
    },
    Command {
        id: "extend-left",
        label: "Selection: Extend left",
        action: Action::Pane(PaneCommand::Move {
            step: Step::Left,
            extend: true,
        }),
        keys: &[pane("Shift+Left")],
    },
    Command {
        id: "extend-right",
        label: "Selection: Extend right",
        action: Action::Pane(PaneCommand::Move {
            step: Step::Right,
            extend: true,
        }),
        keys: &[pane("Shift+Right")],
    },
    Command {
        id: "new-tab",
        label: "Workspace: New tab",
        action: Action::Window(WindowCommand::NewTab),
        keys: &[window("Ctrl+T")],
    },
    Command {
        id: "new-window",
        label: "Workspace: New window",
        action: Action::Window(WindowCommand::NewWindow),
        keys: &[window("Ctrl+N")],
    },
    Command {
        id: "duplicate-tab",
        label: "Workspace: Duplicate tab",
        action: Action::Window(WindowCommand::DuplicateTab),
        keys: &[],
    },
    Command {
        id: "move-tab-to-new-window",
        label: "Workspace: Move tab to new window",
        action: Action::Window(WindowCommand::MoveTabToNewWindow),
        keys: &[],
    },
    Command {
        id: "reopen-closed-tab",
        label: "Workspace: Reopen closed tab",
        action: Action::Window(WindowCommand::ReopenClosedTab),
        keys: &[window("Ctrl+Shift+T")],
    },
    Command {
        id: "focus-other-view",
        label: "Workspace: Focus the other view",
        action: Action::Window(WindowCommand::FocusOtherView),
        keys: &[window("Ctrl+F3")],
    },
    Command {
        id: "focus-places",
        label: "Workspace: Focus the places panel",
        action: Action::Window(WindowCommand::FocusPlaces),
        keys: &[window("Ctrl+P")],
    },
    Command {
        id: "toggle-preview-panel",
        label: "View: Toggle preview panel",
        action: Action::Window(WindowCommand::TogglePreviewPanel),
        keys: &[window("F11")],
    },
    Command {
        id: "quit",
        label: "Workspace: Quit",
        action: Action::Window(WindowCommand::Quit),
        keys: &[window("Ctrl+Q")],
    },
    Command {
        id: "open-settings",
        label: "Workspace: Settings…",
        action: Action::Window(WindowCommand::OpenSettings),
        keys: &[
            window("Ctrl+Shift+,"),
            window("Ctrl+Shift+<"),
            window("Ctrl+<"),
        ],
    },
    Command {
        id: "close-tab",
        label: "Workspace: Close tab or window",
        action: Action::Window(WindowCommand::CloseTab),
        keys: &[window("Ctrl+W")],
    },
    Command {
        id: "next-tab",
        label: "Workspace: Next tab",
        action: Action::Window(WindowCommand::NextTab),
        keys: &[window("Ctrl+Tab"), window("Ctrl+PgDown")],
    },
    Command {
        id: "previous-tab",
        label: "Workspace: Previous tab",
        action: Action::Window(WindowCommand::PreviousTab),
        keys: &[window("Ctrl+Shift+Tab"), window("Ctrl+PgUp")],
    },
    Command {
        id: "move-tab-left",
        label: "Workspace: Move tab left",
        action: Action::Window(WindowCommand::MoveTabLeft),
        keys: &[window("Ctrl+Shift+PgUp")],
    },
    Command {
        id: "move-tab-right",
        label: "Workspace: Move tab right",
        action: Action::Window(WindowCommand::MoveTabRight),
        keys: &[window("Ctrl+Shift+PgDown")],
    },
    Command {
        id: "activate-tab-1",
        label: "Workspace: Go to tab 1",
        action: Action::Window(WindowCommand::ActivateTab(1)),
        keys: &[window("Alt+1")],
    },
    Command {
        id: "activate-tab-2",
        label: "Workspace: Go to tab 2",
        action: Action::Window(WindowCommand::ActivateTab(2)),
        keys: &[window("Alt+2")],
    },
    Command {
        id: "activate-tab-3",
        label: "Workspace: Go to tab 3",
        action: Action::Window(WindowCommand::ActivateTab(3)),
        keys: &[window("Alt+3")],
    },
    Command {
        id: "activate-tab-4",
        label: "Workspace: Go to tab 4",
        action: Action::Window(WindowCommand::ActivateTab(4)),
        keys: &[window("Alt+4")],
    },
    Command {
        id: "activate-tab-5",
        label: "Workspace: Go to tab 5",
        action: Action::Window(WindowCommand::ActivateTab(5)),
        keys: &[window("Alt+5")],
    },
    Command {
        id: "activate-tab-6",
        label: "Workspace: Go to tab 6",
        action: Action::Window(WindowCommand::ActivateTab(6)),
        keys: &[window("Alt+6")],
    },
    Command {
        id: "activate-tab-7",
        label: "Workspace: Go to tab 7",
        action: Action::Window(WindowCommand::ActivateTab(7)),
        keys: &[window("Alt+7")],
    },
    Command {
        id: "activate-tab-8",
        label: "Workspace: Go to tab 8",
        action: Action::Window(WindowCommand::ActivateTab(8)),
        keys: &[window("Alt+8")],
    },
    Command {
        id: "activate-tab-9",
        label: "Workspace: Go to tab 9",
        action: Action::Window(WindowCommand::ActivateTab(9)),
        keys: &[window("Alt+9")],
    },
    Command {
        id: "activate-last-tab",
        label: "Workspace: Go to last tab",
        action: Action::Window(WindowCommand::ActivateTab(0)),
        keys: &[window("Alt+0")],
    },
    Command {
        id: "toggle-split",
        label: "Workspace: Toggle split view",
        action: Action::Window(WindowCommand::ToggleSplit),
        keys: &[window("F3")],
    },
    Command {
        id: "other-pane",
        label: "Workspace: Focus next pane or places",
        action: Action::Window(WindowCommand::OtherPane),
        keys: &[pane("Tab")],
    },
    Command {
        id: "toggle-sidebar",
        label: "Workspace: Show or hide places",
        action: Action::Window(WindowCommand::ToggleSidebar),
        keys: &[window("F9")],
    },
    Command {
        id: "toggle-folders",
        label: "Workspace: Show or hide folders",
        action: Action::Window(WindowCommand::ToggleFolders),
        keys: &[window("F7")],
    },
    Command {
        id: "add-place",
        label: "Places: Add current folder",
        action: Action::Window(WindowCommand::AddPlace),
        keys: &[window("Ctrl+Shift+D")],
    },
    Command {
        id: "new-group",
        label: "Places: New group",
        action: Action::Places(PlacesCommand::NewGroup),
        keys: &[window("Ctrl+Shift+G")],
    },
    Command {
        id: "rename-row",
        label: "Places: Rename selected place or group",
        action: Action::Places(PlacesCommand::Rename),
        keys: &[places("F2")],
    },
    Command {
        id: "remove-row",
        label: "Places: Remove selected place or group",
        action: Action::Places(PlacesCommand::Remove),
        keys: &[places("Delete")],
    },
    Command {
        id: "hide-row",
        label: "Places: Hide or show selected place",
        action: Action::Places(PlacesCommand::ToggleHide),
        keys: &[places("H")],
    },
    Command {
        id: "toggle-hidden-places",
        label: "Places: List or hide hidden places",
        action: Action::Places(PlacesCommand::ToggleHiddenPlaces),
        keys: &[],
    },
    Command {
        id: "move-row-up",
        label: "Places: Move selected row up",
        action: Action::Places(PlacesCommand::MoveUp),
        keys: &[places_first("Alt+Up")],
    },
    Command {
        id: "move-row-down",
        label: "Places: Move selected row down",
        action: Action::Places(PlacesCommand::MoveDown),
        keys: &[places_first("Alt+Down")],
    },
    Command {
        id: "collapse",
        label: "Places: Collapse selected group",
        action: Action::Places(PlacesCommand::Collapse),
        keys: &[places("Left")],
    },
    Command {
        id: "expand",
        label: "Places: Expand selected group",
        action: Action::Places(PlacesCommand::Expand),
        keys: &[places("Right")],
    },
    Command {
        id: "next-group",
        label: "Places: Move selected place to next group",
        action: Action::Places(PlacesCommand::NextGroup),
        keys: &[places("G")],
    },
    Command {
        id: "focus-previous",
        label: "Places: Focus previous row",
        action: Action::Places(PlacesCommand::FocusPrevious),
        keys: &[places("Up")],
    },
    Command {
        id: "focus-next",
        label: "Places: Focus next row",
        action: Action::Places(PlacesCommand::FocusNext),
        keys: &[places("Down")],
    },
    Command {
        id: "open",
        label: "Places: Open selected place or mount selected device",
        action: Action::Places(PlacesCommand::Open),
        keys: &[places("Return"), places("Enter")],
    },
    Command {
        id: "eject",
        label: "Places: Unmount or safely remove selected device",
        action: Action::Places(PlacesCommand::Eject),
        // No key: a drive's actions are in its menu (the maintainer, W-148).
        keys: &[],
    },
    Command {
        id: "open-palette",
        label: "Workspace: Command palette",
        action: Action::Window(WindowCommand::OpenPalette),
        keys: &[window("Ctrl+Shift+P")],
    },
];

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::menu::{self, MenuEntry, MenuFacts};

    #[test]
    fn a_press_runs_what_the_keyboard_s_place_catches() {
        use Focus::{Field, List, Places};
        let new_tab = Some(Action::Window(WindowCommand::NewTab));
        // Window shortcuts reach every place, a field included.
        assert_eq!(pressed("Ctrl+T", List), new_tab);
        assert_eq!(pressed("Ctrl+T", Field), new_tab);
        // Other spellings of one press find the command.
        assert_eq!(
            pressed("Ctrl+Shift+=", List),
            Some(Action::Pane(PaneCommand::ZoomIn))
        );
        assert_eq!(
            pressed("Ctrl+Shift+Tab", List),
            Some(Action::Window(WindowCommand::PreviousTab))
        );
        // Keys that edit text are the list's or the panel's, never a field's.
        let up = Action::Pane(PaneCommand::Move {
            step: Step::Up,
            extend: false,
        });
        assert_eq!(pressed("Up", List), Some(up));
        assert_eq!(pressed("Up", Field), None);
        assert_eq!(
            pressed("Up", Places),
            Some(Action::Places(PlacesCommand::FocusPrevious))
        );
        assert_eq!(
            pressed("Delete", List),
            Some(Action::Pane(PaneCommand::MoveToTrash))
        );
        assert_eq!(pressed("Delete", Field), None);
        // The panel claims Alt+Up before the window's Up.
        assert_eq!(pressed("Alt+Up", List), Some(Action::Pane(PaneCommand::Up)));
        assert_eq!(
            pressed("Alt+Up", Places),
            Some(Action::Places(PlacesCommand::MoveUp))
        );
        assert_eq!(pressed("Ctrl+Alt+Shift+F12", List), None);
    }

    #[test]
    fn every_command_has_its_own_id_and_a_category() {
        let mut ids: Vec<&str> = COMMANDS.iter().map(|command| command.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), COMMANDS.len());
        assert!(COMMANDS.iter().all(|command| command.label.contains(": ")));
    }

    #[test]
    fn every_id_parses_to_its_own_typed_command_and_target() {
        for command in COMMANDS {
            let action = parse(command.id).unwrap();
            assert_eq!(action, command.action);
            // One command per action, so a menu row or toolbar button finds
            // its key from what it does.
            assert_eq!(of(action).map(|found| found.id), Some(command.id));
        }
        assert_eq!(parse("go-back"), Some(Action::Pane(PaneCommand::Back)));
        assert_eq!(
            parse("select-next"),
            Some(Action::Pane(PaneCommand::Move {
                step: Step::Down,
                extend: false
            }))
        );
        assert_eq!(
            parse("rename-row"),
            Some(Action::Places(PlacesCommand::Rename))
        );
        assert_eq!(
            parse("activate-last-tab"),
            Some(Action::Window(WindowCommand::ActivateTab(0)))
        );
        assert_eq!(find("new-group").map(Command::target), Some(Target::Places));
        assert_eq!(find("new-tab").map(Command::target), Some(Target::Window));
        assert_eq!(parse("no-such-command"), None);
    }

    #[test]
    fn the_palette_says_what_each_kind_of_command_acts_on() {
        assert_eq!(Target::Pane.detail(), "Action \u{b7} active pane");
        assert_eq!(
            Target::Places.detail(),
            "Action \u{b7} selected place or group"
        );
        assert_eq!(Target::Window.detail(), "Action \u{b7} window");
    }

    fn own(keys: &[(&str, &str)]) {
        set_custom(
            &keys
                .iter()
                .map(|(id, key)| ((*id).to_owned(), (*key).to_owned()))
                .collect(),
        );
    }

    #[test]
    fn the_user_s_own_key_replaces_a_command_s_keys_wherever_they_are_read() {
        let back = Some(Action::Pane(PaneCommand::Back));
        own(&[("go-back", "Ctrl+J"), ("no-such", "Ctrl+K"), ("quit", "")]);
        assert_eq!(pressed("Ctrl+J", Focus::List), back);
        assert_eq!(pressed("Ctrl+J", Focus::Field), back, "as Alt+Left was");
        assert_eq!(pressed("Alt+Left", Focus::List), None);
        let shown = |id: &str| find(id).unwrap().shown_keys();
        assert_eq!(shown("go-back"), ["Ctrl+J"]);
        assert_eq!(key_of(Action::Pane(PaneCommand::Back)).unwrap(), "Ctrl+J");
        assert!(shown("quit").is_empty(), "it was taken away");
        assert_eq!(pressed("Ctrl+Q", Focus::List), None);
        assert!(!find("new-tab").unwrap().is_custom());
        // A key edited into the file by hand that cannot work is not used.
        own(&[("go-back", "J")]);
        assert_eq!(pressed("Alt+Left", Focus::List), back);
        own(&[]);
        assert_eq!(pressed("Alt+Left", Focus::List), back);
    }

    #[test]
    fn a_key_that_types_or_that_another_command_has_is_refused() {
        let command = |id: &str| find(id).unwrap();
        let split_view = command("toggle-split");
        for typing in ["J", "Shift+J", "Space", "Tab", "Return", "Escape"] {
            assert_eq!(check(split_view, typing), Err(Refusal::Types), "{typing}");
        }
        assert_eq!(
            check(split_view, "Ctrl+T"),
            Err(Refusal::Taken(command("new-tab")))
        );
        for free in ["Ctrl+J", "Meta+J", "F4", "F3"] {
            assert_eq!(check(split_view, free), Ok(()), "{free}");
        }
        // Its old key is free for another command, which then keeps it.
        own(&[("toggle-split", "Ctrl+J")]);
        assert_eq!(check(command("new-tab"), "F3"), Ok(()));
        own(&[("toggle-split", "Ctrl+J"), ("new-tab", "F3")]);
        assert_eq!(
            check_default(split_view),
            Err((Refusal::Taken(command("new-tab")), "F3"))
        );
        assert_eq!(check_default(command("new-tab")), Ok(()));
        assert!(
            Refusal::Taken(command("new-tab"))
                .words("F3")
                .starts_with("F3 belongs to \u{201c}New tab\u{201d}")
        );
        // The panel and the list never have the keyboard together.
        assert_eq!(check(command("rename-row"), "Ctrl+C"), Ok(()));
    }

    #[test]
    fn a_text_field_keeps_the_keys_it_edits_with() {
        own(&[("new-tab", ""), ("copy", ""), ("toggle-split", "Ctrl+C")]);
        let split_view = Some(Action::Window(WindowCommand::ToggleSplit));
        assert_eq!(pressed("Ctrl+C", Focus::List), split_view);
        assert_eq!(pressed("Ctrl+C", Focus::Field), None);
        own(&[("toggle-split", "F4")]);
        assert_eq!(pressed("F4", Focus::Field), split_view);
    }

    #[test]
    fn no_two_commands_share_a_key() {
        assert_eq!(clashes(), []);
    }

    fn command(id: &'static str, keys: Vec<Key>) -> Command {
        Command {
            id,
            label: "Test: command",
            action: Action::Window(WindowCommand::Quit),
            keys: Vec::leak(keys),
        }
    }

    #[test]
    fn keys_clash_where_one_press_reaches_both() {
        let pairs = |table: &[Command]| clashes_in(table).len();
        // Qt's other names for one press (AGENTS.md: Shift+, is also "<").
        assert_eq!(
            pairs(&[
                command("a", vec![window("Ctrl+Shift+,")]),
                command("b", vec![window("Ctrl+<")]),
            ]),
            1
        );
        // A window shortcut takes the key from the places panel…
        assert_eq!(
            pairs(&[
                command("a", vec![window("Alt+Up")]),
                command("b", vec![places("Alt+Up")]),
            ]),
            1
        );
        // …unless the panel claims it first.
        assert_eq!(
            pairs(&[
                command("a", vec![window("Alt+Up")]),
                command("b", vec![places_first("Alt+Up")]),
            ]),
            0
        );
        // The panel's own keys meet each other, claimed first or not.
        assert_eq!(
            pairs(&[
                command("a", vec![places("Ctrl+Up")]),
                command("b", vec![places_first("Ctrl+Up")]),
            ]),
            1
        );
        // The pane and the panel never have the focus together.
        assert_eq!(
            pairs(&[
                command("a", vec![pane("F2")]),
                command("b", vec![places("F2")]),
            ]),
            0
        );
        // A list shortcut takes the pane's key.
        assert_eq!(
            pairs(&[
                command("a", vec![list("Ctrl+A")]),
                command("b", vec![pane("Ctrl+A")]),
            ]),
            1
        );
        // One command lists Qt's other names, never one key twice.
        assert_eq!(
            pairs(&[command("a", vec![window("Ctrl+Shift+,"), window("Ctrl+<")])]),
            0
        );
        assert_eq!(pairs(&[command("a", vec![window("F5"), window("F5")])]), 1);
    }

    #[test]
    fn sequences_qt_treats_as_one_press_have_one_form() {
        assert_eq!(canonical("Ctrl+Shift+,"), canonical("Ctrl+<"));
        assert_eq!(canonical("Ctrl+Shift+<"), canonical("Ctrl+<"));
        assert_eq!(canonical("Ctrl+Shift+="), canonical("Ctrl++"));
        assert_eq!(canonical("Shift+Ctrl+a"), canonical("Ctrl+Shift+A"));
        assert_eq!(canonical("Del"), canonical("Delete"));
        assert_eq!(canonical("Ctrl+PgUp"), canonical("Ctrl+PageUp"));
        assert_eq!(canonical("Ctrl+Shift+Tab"), canonical("Ctrl+Backtab"));
        assert_ne!(canonical("Ctrl+="), canonical("Ctrl++"));
        assert_ne!(canonical("Return"), canonical("Enter"));
        assert_ne!(canonical("Alt+Left"), canonical("Back"));
        assert_ne!(canonical("Shift+F10"), canonical("F10"));
    }

    #[test]
    fn keys_are_shown_as_people_read_them_once_each() {
        assert_eq!(display("Ctrl+Shift+PgDown"), "Ctrl+Shift+Page Down");
        assert_eq!(display("Ctrl++"), "Ctrl++");
        let shown = |id: &str| find(id).unwrap().shown_keys();
        assert_eq!(shown("go-back"), ["Alt+Left", "Backspace", "Back key"]);
        assert_eq!(shown("show-properties"), ["Alt+Enter"]);
        assert_eq!(shown("open-settings"), ["Ctrl+Shift+,"]);
        assert_eq!(shown("zoom-in"), ["Ctrl++", "Ctrl+="]);
        assert_eq!(
            find("move-to-trash").unwrap().shown_key().unwrap(),
            "Delete"
        );
    }

    #[test]
    fn the_window_listens_to_its_shortcuts_and_leaves_text_keys_to_the_handlers() {
        let keys = |id: &str, catcher: Catcher| -> Vec<&str> {
            find(id)
                .unwrap()
                .keys
                .iter()
                .filter(|key| key.catcher == catcher)
                .map(|key| key.sequence)
                .collect()
        };
        assert_eq!(keys("go-back", Catcher::Window), ["Alt+Left", "Back"]);
        assert_eq!(keys("move-to-trash", Catcher::List), ["Delete"]);
        assert!(keys("move-to-trash", Catcher::Window).is_empty());
        // Keys that also edit text never belong to the window or the list.
        for text_key in [
            "Backspace",
            "Return",
            "Enter",
            "Up",
            "Home",
            "End",
            "Tab",
            "Escape",
        ] {
            for command in COMMANDS {
                assert!(
                    command.keys.iter().all(|key| key.sequence != text_key
                        || !matches!(key.catcher, Catcher::Window | Catcher::List)),
                    "{text_key} is a window shortcut of {}",
                    command.id
                );
            }
        }
    }

    /// The key a menu row, the palette, the toolbar and the Settings page
    /// show for one command are the table's: W-123 found Back shown as
    /// Backspace in the palette and Alt+Left on the toolbar.
    #[test]
    fn every_surface_shows_the_table_s_key() {
        use crate::{
            menu::Command as _,
            place_menu::{Target, place_menu},
            toolbar_items::{BUILT_IN, Item},
        };
        let palette = |id: &str| {
            crate::palette::command_candidates()
                .into_iter()
                .find(|candidate| find(id).is_some_and(|command| command.label == candidate.label))
                .map(|candidate| candidate.shortcut)
                .filter(|shortcut| !shortcut.is_empty())
        };
        let settings = |id: &str| {
            let command = find(id).unwrap();
            let name = command.label.split_once(": ").unwrap().1;
            crate::settings_form::shortcut_groups("")
                .into_iter()
                .flat_map(|(_, list)| list)
                .find(|shortcut| shortcut.name == name)
                .and_then(|shortcut| shortcut.keys.first().cloned())
        };
        for item in BUILT_IN.iter().chain([&Item::Palette]) {
            if let Some(id) = item.command_id() {
                assert_eq!(item.keys(), palette(id), "toolbar {item:?}");
                assert_eq!(item.keys(), settings(id), "toolbar {item:?}");
            }
        }
        assert_eq!(Item::Back.keys().as_deref(), Some("Alt+Left"));
        // Every row the menus actually show, in each situation they are
        // built for, shows the palette's key for the same command.
        let mut menu_rows = Vec::new();
        for facts in menu_situations() {
            menu_rows.extend(commands_in(&menu::context_menu(&facts)));
        }
        menu_rows.extend(commands_in(&menu::trash_actions(
            true,
            [(
                "Other trash".to_owned(),
                "/media/x/.Trash-1000/files".into(),
            )],
        )));
        assert!(!menu_rows.is_empty());
        for row in menu_rows {
            let palette_key = row
                .action()
                .and_then(|action| of(Action::Pane(action)))
                .and_then(|command| palette(command.id));
            assert_eq!(row.shortcut(), palette_key, "menu {row:?}");
        }
        let groups = [(0, "Work".to_owned())];
        let mut place_rows = Vec::new();
        for target in [
            Target::Place {
                system: false,
                hidden: false,
                group: Some(0),
                groups: &groups,
                separable: true,
                folder: true,
                trash: false,
            },
            Target::Place {
                system: true,
                hidden: true,
                group: None,
                groups: &groups,
                separable: false,
                folder: true,
                trash: false,
            },
            Target::Group { collapsed: false },
            Target::Group { collapsed: true },
            Target::Separator,
            Target::Panel {
                can_add_shown: true,
                showing_hidden: false,
            },
        ] {
            place_rows.extend(commands_in(&place_menu(target)));
        }
        assert!(!place_rows.is_empty());
        for row in place_rows {
            let palette_key = row
                .action()
                .and_then(of)
                .and_then(|command| palette(command.id));
            assert_eq!(row.shortcut(), palette_key, "places menu {row:?}");
        }
    }

    /// Every command in `entries`, submenus included.
    fn commands_in<C: Clone>(entries: &[MenuEntry<C>]) -> Vec<C> {
        entries
            .iter()
            .flat_map(|entry| match entry {
                MenuEntry::Item { command, .. } => vec![command.clone()],
                MenuEntry::Submenu { items, .. } => commands_in(items),
                MenuEntry::Separator => Vec::new(),
            })
            .collect()
    }

    /// The context menu's situations: one file, one archive, several
    /// files, a folder, empty space, and the selection in the trash.
    fn menu_situations() -> Vec<MenuFacts> {
        let base = MenuFacts {
            on_selection: true,
            count: 1,
            single_container: false,
            in_trash: false,
            as_administrator: false,
            read_only: false,
            can_paste: true,
            can_link: true,
            applications: Vec::new(),
            types_ready: true,
            all_archives: false,
            remote: false,
            extract_folder: None,
            compress_names: ["a.zip".to_owned(), "a.tar.gz".to_owned()],
            phones: Vec::new(),
            services: Default::default(),
        };
        vec![
            base.clone(),
            MenuFacts {
                all_archives: true,
                extract_folder: Some("a".to_owned()),
                ..base.clone()
            },
            MenuFacts {
                count: 3,
                ..base.clone()
            },
            MenuFacts {
                single_container: true,
                ..base.clone()
            },
            MenuFacts {
                on_selection: false,
                count: 0,
                ..base.clone()
            },
            MenuFacts {
                in_trash: true,
                ..base
            },
        ]
    }

    /// docs/keyboard.md's rows (action, then the commands it covers). Rows left
    /// out name no command (columns view, redo, new window, type-ahead,
    /// context menu) or describe keys in words (moving the selection, the
    /// places panel's own keys).
    const KEYBOARD_ROWS: &[(&str, &[&str])] = &[
        ("Search files by name or contents", &["search-names"]),
        ("Back", &["go-back"]),
        ("Forward", &["go-forward"]),
        ("Up one folder", &["go-up"]),
        ("Home folder", &["go-home"]),
        ("Reload", &["reload"]),
        ("Edit location", &["edit-location"]),
        ("Open selected", &["activate"]),
        ("Select all", &["select-all"]),
        ("Invert selection", &["invert-selection"]),
        ("Select by pattern", &["select-pattern"]),
        ("Clear selection", &["cancel-edit"]),
        (
            "Icons / Compact / Details",
            &["show-icons", "show-compact", "show-details"],
        ),
        ("Columns view", &["show-columns"]),
        (
            "Zoom in / out / reset",
            &["zoom-in", "zoom-out", "zoom-reset"],
        ),
        ("Show hidden files", &["toggle-hidden"]),
        ("Filter by name", &["show-filter"]),
        ("New folder", &["new-folder"]),
        ("Open terminal here", &["open-terminal"]),
        ("New file", &["new-file"]),
        ("Rename", &["rename"]),
        ("Move to trash", &["move-to-trash"]),
        ("Delete permanently", &["delete-permanently"]),
        ("Cut / Copy / Paste", &["cut", "copy", "paste"]),
        ("Undo", &["undo"]),
        ("Redo", &["redo"]),
        ("Properties", &["show-properties"]),
        ("Duplicate here", &["duplicate"]),
        ("Copy location", &["copy-location"]),
        ("New tab", &["new-tab"]),
        ("New window", &["new-window"]),
        ("Paste as link", &["paste-link"]),
        ("Add to tray", &["add-to-tray"]),
        ("Close tab", &["close-tab"]),
        ("Next / previous tab", &["next-tab", "previous-tab"]),
        (
            "Activate tab 1–9 / last",
            &[
                "activate-tab-1",
                "activate-tab-2",
                "activate-tab-3",
                "activate-tab-4",
                "activate-tab-5",
                "activate-tab-6",
                "activate-tab-7",
                "activate-tab-8",
                "activate-tab-9",
                "activate-last-tab",
            ],
        ),
        (
            "Move tab left / right",
            &["move-tab-left", "move-tab-right"],
        ),
        ("Reopen closed tab", &["reopen-closed-tab"]),
        ("Split view", &["toggle-split"]),
        ("Focus other view", &["focus-other-view", "other-pane"]),
        (
            "Copy / move to other view",
            &["copy-to-other-view", "move-to-other-view"],
        ),
        ("Places panel shown", &["toggle-sidebar"]),
        ("Folders panel shown", &["toggle-folders"]),
        ("Add folder to Places", &["add-place"]),
        ("Focus places panel", &["focus-places"]),
        ("Quit", &["quit"]),
        ("Quick preview", &["quick-preview"]),
        ("Preview panel", &["toggle-preview-panel"]),
        ("Command palette", &["open-palette"]),
        ("Settings", &["open-settings"]),
    ];

    /// Whether a piece of a docs/keyboard.md cell names a key.
    fn names_a_key(piece: &str) -> bool {
        const NAMED: [&str; 18] = [
            "Space",
            "Enter",
            "Delete",
            "Backspace",
            "Escape",
            "Tab",
            "Home",
            "End",
            "Up",
            "Down",
            "Left",
            "Right",
            "Page Up",
            "Page Down",
            "Back key",
            "Forward key",
            "Refresh key",
            "Menu key",
        ];
        ["Ctrl+", "Alt+", "Shift+", "Meta+"]
            .iter()
            .any(|modifier| piece.starts_with(modifier))
            || NAMED.contains(&piece)
            || piece.chars().count() == 1
            || (piece.starts_with('F') && piece[1..].parse::<u8>().is_ok())
    }

    /// A cell's text without its asides in brackets.
    fn without_asides(cell: &str) -> String {
        let mut depth = 0;
        cell.chars()
            .filter(|c| {
                match c {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        return false;
                    }
                    _ => {}
                }
                depth == 0
            })
            .collect()
    }

    #[test]
    fn keyboard_md_lists_the_table_s_keys() {
        let doc = include_str!("../../../docs/keyboard.md");
        let mut covered: Vec<&str> = Vec::new();
        for (action, ids) in KEYBOARD_ROWS {
            let row = doc
                .lines()
                .find(|line| line.starts_with(&format!("| {action} |")))
                .unwrap_or_else(|| panic!("docs/keyboard.md has no row {action}"));
            let cells: Vec<&str> = row.split('|').map(str::trim).collect();
            let (dolphin, rustphin) = (cells[2], cells[3]);
            // "same" stands for Dolphin's keys.
            let text = match rustphin.strip_prefix("same") {
                Some(rest) => format!("{dolphin}{rest}"),
                None => rustphin.to_owned(),
            };
            let keys: Vec<String> = ids
                .iter()
                .flat_map(|id| find(id).unwrap().shown_keys())
                .collect();
            for key in &keys {
                assert!(
                    text.contains(key.as_str()),
                    "{action}: {key} missing from \"{text}\""
                );
            }
            for piece in without_asides(&text)
                .split(", ")
                .flat_map(|piece| piece.split(" / "))
                .map(|piece| piece.split(':').next().unwrap_or_default().trim())
                .filter(|piece| names_a_key(piece))
            {
                assert!(
                    keys.iter().any(|key| key == piece),
                    "{action}: docs/keyboard.md has {piece}, the table does not"
                );
            }
            covered.extend(ids.iter());
        }
        for command in COMMANDS {
            let moves = matches!(command.action, Action::Pane(PaneCommand::Move { .. }));
            if !command.keys.is_empty() && command.target() != Target::Places && !moves {
                assert!(
                    covered.contains(&command.id),
                    "{} is not in docs/keyboard.md",
                    command.id
                );
            }
        }
    }
}
