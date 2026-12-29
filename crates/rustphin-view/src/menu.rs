//! What a right-click offers for the current selection.
//!
//! The list is decided here, away from drawing, so a missing operation fails a
//! test rather than only disappearing on screen.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// One application that can open the selected file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppChoice {
    /// Desktop-file id.
    pub id: String,
    /// The name shown in the menu.
    pub name: String,
    /// The application's own icon file, if it has one.
    pub icon: Option<Arc<Path>>,
}

/// What a menu row shows before its words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowIcon {
    /// One of the interface's Lucide outlines.
    Symbol(crate::icons::Icon),
    /// An application's own icon, in colour.
    Image(Arc<Path>),
}

/// What the menu shown at a drop chooses (W-213).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropChoice {
    /// Move the files here.
    Move,
    /// Copy them here.
    Copy,
    /// Make links to them here.
    Link,
    /// Extract the archives here (I-08).
    Extract,
    /// Leave them where they are.
    Cancel,
}

impl Command for DropChoice {
    fn shortcut(&self) -> Option<String> {
        // The key that does it while dropping, as Dolphin's menu shows.
        let key = match self {
            Self::Move => "Shift",
            Self::Copy => "Ctrl",
            // Wayland has no key for a link.
            Self::Link | Self::Extract => return None,
            Self::Cancel => "Esc",
        };
        Some(key.to_owned())
    }

    fn row_icon(&self) -> RowIcon {
        RowIcon::Symbol(match self {
            Self::Move => crate::icons::Icon::FolderInput,
            Self::Copy => crate::icons::Icon::Copy,
            Self::Link => crate::icons::Icon::Link,
            Self::Extract => crate::icons::Icon::PackageOpen,
            Self::Cancel => crate::icons::Icon::X,
        })
    }
}

/// What the menu of a tab chooses (W-277).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabChoice {
    /// Open its folders in a second tab.
    Duplicate,
    /// Move it to a window of its own.
    ToNewWindow,
    /// Close it.
    Close,
}

impl Command for TabChoice {
    fn shortcut(&self) -> Option<String> {
        use crate::commands::{Action, WindowCommand, key_of};
        key_of(Action::Window(match self {
            Self::Duplicate => WindowCommand::DuplicateTab,
            Self::ToNewWindow => WindowCommand::MoveTabToNewWindow,
            Self::Close => WindowCommand::CloseTab,
        }))
    }

    fn row_icon(&self) -> RowIcon {
        RowIcon::Symbol(match self {
            Self::Duplicate => crate::icons::Icon::CopyPlus,
            Self::ToNewWindow => crate::icons::Icon::AppWindow,
            Self::Close => crate::icons::Icon::X,
        })
    }
}

/// The menu of a tab; `only` is the window's only one.
pub fn tab_menu(only: bool) -> Vec<MenuEntry<TabChoice>> {
    let item = |label: &str, command, enabled| MenuEntry::Item {
        label: label.to_owned(),
        command,
        enabled,
    };
    vec![
        item("Duplicate tab", TabChoice::Duplicate, true),
        item("Move to new window", TabChoice::ToNewWindow, !only),
        MenuEntry::Separator,
        item("Close tab", TabChoice::Close, true),
    ]
}

/// The menu a drop without Shift or Ctrl opens where it landed. KDE's
/// administrator helper makes no links (`links`). Archives alone can also be
/// extracted there (`archives`).
pub fn drop_menu(links: bool, archives: bool) -> Vec<MenuEntry<DropChoice>> {
    let item = |label: &str, command| MenuEntry::Item {
        label: label.to_owned(),
        enabled: links || command != DropChoice::Link,
        command,
    };
    let mut menu = vec![
        item("Move here", DropChoice::Move),
        item("Copy here", DropChoice::Copy),
        item("Link here", DropChoice::Link),
    ];
    if archives {
        menu.push(item("Extract here", DropChoice::Extract));
    }
    menu.extend([MenuEntry::Separator, item("Cancel", DropChoice::Cancel)]);
    menu
}

/// An operation the menu can run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuCommand {
    /// Open the selection: enter a folder, or activate a file.
    Open,
    /// Open the file with this application.
    OpenWith(AppChoice),
    /// Run this service menu's action on the selection (S15).
    Service(crate::service_menus::ServiceChoice),
    /// Settings at its Context menu page, at the foot of Actions (S15).
    ContextMenuSettings,
    /// Choose any installed application to open the file with (Dolphin's
    /// "Other Application…", W-169).
    ChooseApplication,
    /// Copy the selection to the clipboard.
    Copy,
    /// Cut the selection.
    Cut,
    /// Paste the clipboard into the folder being shown.
    Paste,
    /// Make links to the clipboard's files in the folder shown.
    PasteLink,
    /// Put the selection in the tray.
    AddToTray,
    /// Paste the clipboard into the one selected folder (Dolphin's "Paste
    /// Into Folder").
    PasteInto,
    /// Add the one selected folder to the places (Dolphin's "Add to
    /// Places").
    AddToPlaces,
    /// Put the path (or remote address) of the first selected entry on the
    /// clipboard as text, as Dolphin's copy-location action.
    CopyLocation,
    /// Copy the selection beside itself as "name copy.ext" (Dolphin's
    /// duplicate-here action, D-021).
    Duplicate,
    /// Rename the selection.
    Rename,
    /// Move the selection to the trash.
    MoveToTrash,
    /// Delete the selection for good, after the usual confirmation.
    Delete,
    /// Show properties for the one selected entry.
    Properties,
    /// The Properties of the folder shown (empty space), whatever is selected.
    FolderProperties,
    /// Disk Usage of the one selected folder.
    DiskUsage,
    /// The tags, the rating and the comment of the selection.
    EditTags,
    /// Send the selected files to this device with KDE Connect (I-22).
    SendTo(rustphin_platform::phones::Phone),
    /// Files with the same content in the selected folder.
    FindDuplicates,
    /// The same in the folder shown.
    FolderDuplicates,
    /// Disk Usage of the folder shown (empty space), whatever is selected.
    FolderDiskUsage,
    /// Browse the contents of one archive.
    BrowseArchive,
    /// Extract the selected archives (W-111).
    Extract(ExtractHow),
    /// Compress the selection into a new archive (W-111).
    Compress(CompressHow),
    /// Bring the selection back from the trash.
    Restore,
    /// Ask before emptying the trash being shown.
    EmptyTrash,
    /// Browse another known trash's files.
    OpenTrash(PathBuf),
    /// Create a folder.
    NewFolder,
    /// Create an empty file.
    NewFile,
    /// Create the New menu's entry at `index` (W-108).
    NewFromTemplate {
        /// Position in the browser's list of templates.
        index: usize,
        /// Which picture the row shows.
        kind: TemplateKind,
    },
}

/// How the Extract menu unpacks (W-111, D-032).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtractHow {
    /// As Ark's "Extract here".
    Here,
    /// Into a new folder named after the archive.
    NewFolder,
    /// As "Extract here", then the archive goes to the trash.
    AndTrash,
    /// Into a folder chosen in KDE's folder dialog.
    To,
}

/// What the Compress menu makes (W-111, D-032).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompressHow {
    /// "name.zip" beside the selection.
    Zip,
    /// "name.tar.gz" beside the selection.
    TarGz,
    /// Name, format and level chosen in a dialog.
    Choose,
}

/// What kind of file a New menu entry creates, for its icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemplateKind {
    /// A text file.
    Text,
    /// A Markdown document.
    Markdown,
    /// An empty file.
    Empty,
    /// An HTML page.
    Html,
    /// One of the user's templates.
    Other,
}

/// What a menu row runs: the file view's operations, or the places
/// panel's (`sidebar::PlaceCommand`).
pub trait Command: Clone {
    /// The key that does the same outside the menu, as the row shows it.
    fn shortcut(&self) -> Option<String>;
    /// What the row shows before its words.
    fn row_icon(&self) -> RowIcon;
}

impl Command for MenuCommand {
    fn shortcut(&self) -> Option<String> {
        MenuCommand::shortcut(self)
    }

    fn row_icon(&self) -> RowIcon {
        MenuCommand::row_icon(self)
    }
}

/// One row of a menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuEntry<C = MenuCommand> {
    /// An operation. Disabled rows are shown and skipped by the keyboard.
    Item {
        /// The words on the row.
        label: String,
        /// What choosing it does.
        command: C,
        /// Whether it can be chosen.
        enabled: bool,
    },
    /// A row that opens `items` beside the menu.
    Submenu {
        /// The words on the row.
        label: String,
        /// The icon before the words, as on every other row.
        icon: crate::icons::Icon,
        /// The rows of the second menu.
        items: Vec<MenuEntry<C>>,
    },
    /// A hairline between groups.
    Separator,
}

impl MenuCommand {
    /// The pane command the row runs, when it is one the palette and keys
    /// run too (W-123); rows tied to one application, trash or template
    /// have none.
    pub fn action(&self) -> Option<crate::commands::PaneCommand> {
        use crate::commands::PaneCommand as P;
        Some(match self {
            Self::Open => P::Activate,
            Self::Cut => P::Cut,
            Self::Copy => P::Copy,
            Self::Paste => P::Paste,
            Self::PasteLink => P::PasteLink,
            Self::AddToTray => P::AddToTray,
            Self::CopyLocation => P::CopyLocation,
            Self::Duplicate => P::Duplicate,
            Self::Rename => P::Rename,
            Self::MoveToTrash => P::MoveToTrash,
            Self::Delete => P::DeletePermanently,
            Self::Properties => P::Properties,
            Self::DiskUsage => P::DiskUsage,
            Self::FindDuplicates => P::FindDuplicates,
            Self::EditTags => P::EditTags,
            Self::NewFolder => P::NewFolder,
            Self::NewFile => P::NewFile,
            Self::BrowseArchive => P::BrowseArchive,
            Self::Extract(how) => P::Extract(*how),
            Self::Compress(how) => P::Compress(*how),
            Self::Restore => P::RestoreTrash,
            Self::EmptyTrash => P::EmptyTrash,
            Self::OpenWith(_)
            | Self::Service(_)
            | Self::ContextMenuSettings
            | Self::ChooseApplication
            | Self::OpenTrash(_)
            | Self::NewFromTemplate { .. }
            | Self::PasteInto
            | Self::AddToPlaces
            | Self::FolderDiskUsage
            | Self::FolderDuplicates
            | Self::SendTo(_)
            | Self::FolderProperties => return None,
        })
    }

    /// The key that does the same outside the menu, as the row shows it
    /// (`commands::COMMANDS`).
    pub fn shortcut(&self) -> Option<String> {
        self.action()
            .and_then(|action| crate::commands::key_of(crate::commands::Action::Pane(action)))
    }

    /// What the row shows before its words: an application's own icon
    /// where there is one, else the operation's outline.
    pub fn row_icon(&self) -> RowIcon {
        match self {
            Self::OpenWith(AppChoice {
                icon: Some(icon), ..
            })
            | Self::Service(crate::service_menus::ServiceChoice {
                icon: Some(icon), ..
            }) => RowIcon::Image(Arc::clone(icon)),
            _ => RowIcon::Symbol(self.icon()),
        }
    }

    /// The Lucide icon of the row.
    pub fn icon(&self) -> crate::icons::Icon {
        use crate::icons::Icon as I;
        match self {
            Self::Open => I::SquareArrowOutUpRight,
            Self::OpenWith(_) | Self::Service(_) => I::AppWindow,
            Self::ChooseApplication => I::LayoutGrid,
            Self::ContextMenuSettings => I::Settings,
            Self::Cut => I::Scissors,
            Self::Copy => I::Copy,
            Self::Paste | Self::PasteInto => I::ClipboardPaste,
            Self::AddToPlaces => I::BookmarkPlus,
            Self::CopyLocation | Self::PasteLink => I::Link,
            Self::AddToTray => I::ListPlus,
            Self::Duplicate => I::CopyPlus,
            Self::Rename => I::Pencil,
            Self::MoveToTrash | Self::EmptyTrash | Self::OpenTrash(_) => I::Trash,
            Self::Delete => I::CircleX,
            Self::Properties | Self::FolderProperties => I::Info,
            Self::DiskUsage | Self::FolderDiskUsage => I::ChartColumn,
            Self::FindDuplicates | Self::FolderDuplicates => I::Copy,
            Self::EditTags => I::Bookmark,
            Self::SendTo(_) => I::Smartphone,
            Self::BrowseArchive => I::Archive,
            Self::Extract(ExtractHow::Here) => I::PackageOpen,
            Self::Extract(ExtractHow::NewFolder) => I::FolderArchive,
            Self::Extract(ExtractHow::AndTrash) => I::ArchiveX,
            Self::Extract(ExtractHow::To) => I::FolderInput,
            Self::Compress(CompressHow::Zip | CompressHow::TarGz) => I::FileArchive,
            Self::Compress(CompressHow::Choose) => I::Archive,
            Self::Restore => I::ArchiveRestore,
            Self::NewFolder => I::FolderPlus,
            Self::NewFile => I::FilePlus,
            Self::NewFromTemplate { kind, .. } => match kind {
                TemplateKind::Text => I::FileText,
                TemplateKind::Html => I::FileCode,
                TemplateKind::Markdown => I::FileType,
                TemplateKind::Empty | TemplateKind::Other => I::File,
            },
        }
    }
}

impl<C> MenuEntry<C> {
    fn enabled_choice(&self) -> bool {
        match self {
            Self::Item { enabled, .. } => *enabled,
            Self::Submenu { items, .. } => items.iter().any(Self::enabled_choice),
            Self::Separator => false,
        }
    }

    fn command(&self) -> Option<&C> {
        match self {
            Self::Item {
                command, enabled, ..
            } if *enabled => Some(command),
            _ => None,
        }
    }
}

/// A menu row as an interface draws it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrawnRow {
    /// The words on the row; empty for a separator.
    pub label: String,
    /// The key that does the same outside the menu; empty when none.
    pub shortcut: String,
    /// What the row shows before its words; `None` for a separator.
    pub icon: Option<RowIcon>,
    /// Whether it can be chosen (a submenu: whether anything in it can).
    pub enabled: bool,
    /// Its path, for [`OpenMenu::choose`] ("4.2": the menu's number first).
    pub path: String,
    /// What kind of row it is.
    pub kind: DrawnKind,
}

/// What kind of row a [`DrawnRow`] is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DrawnKind {
    /// A command.
    Item,
    /// A row that opens these rows beside the menu.
    Submenu(Vec<DrawnRow>),
    /// A hairline between groups.
    Separator,
}

/// `entries` as an interface draws them, with every path starting
/// `prefix.` (none when empty).
pub fn drawn<C: Command>(entries: &[MenuEntry<C>], prefix: &str) -> Vec<DrawnRow> {
    entries
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let path = if prefix.is_empty() {
                index.to_string()
            } else {
                format!("{prefix}.{index}")
            };
            match entry {
                MenuEntry::Item {
                    label,
                    command,
                    enabled,
                } => DrawnRow {
                    label: label.clone(),
                    shortcut: command.shortcut().unwrap_or_default(),
                    icon: Some(command.row_icon()),
                    enabled: *enabled,
                    kind: DrawnKind::Item,
                    path,
                },
                MenuEntry::Submenu { label, icon, items } => DrawnRow {
                    label: label.clone(),
                    shortcut: String::new(),
                    icon: Some(RowIcon::Symbol(*icon)),
                    enabled: entry.enabled_choice(),
                    kind: DrawnKind::Submenu(drawn(items, &path)),
                    path,
                },
                MenuEntry::Separator => DrawnRow {
                    label: String::new(),
                    shortcut: String::new(),
                    icon: None,
                    enabled: false,
                    kind: DrawnKind::Separator,
                    path,
                },
            }
        })
        .collect()
}

/// The rows as the keyboard walks them ([`on_key`]), each command being
/// the row's path.
pub fn by_path(rows: &[DrawnRow]) -> Vec<MenuEntry<String>> {
    rows.iter()
        .map(|row| match &row.kind {
            DrawnKind::Item => MenuEntry::Item {
                label: row.label.clone(),
                command: row.path.clone(),
                enabled: row.enabled,
            },
            DrawnKind::Submenu(items) => MenuEntry::Submenu {
                label: row.label.clone(),
                icon: match &row.icon {
                    Some(RowIcon::Symbol(icon)) => *icon,
                    _ => crate::icons::Icon::ChevronRight,
                },
                items: by_path(items),
            },
            DrawnKind::Separator => MenuEntry::Separator,
        })
        .collect()
}

/// The command at `path` ("2", "3.1") of a menu, if it can be chosen.
pub fn command_at<'a, C>(entries: &'a [MenuEntry<C>], path: &str) -> Option<&'a C> {
    let mut entries = entries;
    let mut steps = path.split('.').peekable();
    while let Some(step) = steps.next() {
        let entry = entries.get(step.parse::<usize>().ok()?)?;
        match entry {
            MenuEntry::Submenu { items, .. } if steps.peek().is_some() => entries = items,
            _ if steps.peek().is_none() => return entry.command(),
            _ => return None,
        }
    }
    None
}

/// The menu a view has open: its entries and what it was opened for
/// (`Ctx`: the row right-clicked, or `()`), until an entry is chosen or
/// the menu closes (W-131).
///
/// Its rows' paths carry the menu's number ("4.2.1"), so a choice made
/// in a menu that has since been replaced is not taken for the entry at
/// the same place in the new one.
#[derive(Debug, Clone)]
pub struct OpenMenu<C, Ctx = ()> {
    shown: Option<(u32, Vec<MenuEntry<C>>, Ctx)>,
    opened: u32,
}

impl<C, Ctx> Default for OpenMenu<C, Ctx> {
    fn default() -> Self {
        Self {
            shown: None,
            opened: 0,
        }
    }
}

impl<C: Command + Clone, Ctx> OpenMenu<C, Ctx> {
    /// Opens `entries` for `context`, replacing any menu open; false,
    /// leaving the open menu as it is, when there are no entries.
    pub fn open(&mut self, entries: Vec<MenuEntry<C>>, context: Ctx) -> bool {
        if entries.is_empty() {
            return false;
        }
        self.opened = self.opened.wrapping_add(1);
        self.shown = Some((self.opened, entries, context));
        true
    }

    /// The open menu's rows as an interface draws them, their paths
    /// carrying the menu's number.
    pub fn rows(&self) -> Option<Vec<DrawnRow>> {
        let (opened, entries, _) = self.shown.as_ref()?;
        Some(drawn(entries, &opened.to_string()))
    }

    /// Whether a menu is open.
    pub fn is_open(&self) -> bool {
        self.shown.is_some()
    }

    /// The command at `path` of the open menu and what the menu was opened
    /// for, and the menu closes; `None` for a disabled entry, a submenu or
    /// a separator (the menu closes too). A path from a menu that is no
    /// longer open gives `None` and leaves the open one alone.
    pub fn choose(&mut self, path: &str) -> Option<(C, Ctx)> {
        let (number, rest) = path.split_once('.')?;
        let opened = self.shown.as_ref().map(|(opened, ..)| *opened)?;
        if number.parse::<u32>().ok()? != opened {
            return None;
        }
        let (_, entries, context) = self.shown.take()?;
        let command = command_at(&entries, rest)?.clone();
        Some((command, context))
    }

    /// Closes the menu without running anything; gives back what it was
    /// opened for.
    pub fn close(&mut self) -> Option<Ctx> {
        self.shown.take().map(|(.., context)| context)
    }
}

/// The facts the menu is built from.
#[derive(Debug, Clone)]
pub struct MenuFacts {
    /// The menu is for the selection. Otherwise it is for empty space.
    pub on_selection: bool,
    /// How many entries are selected.
    pub count: usize,
    /// The only selected entry can be entered, when `count` is 1.
    pub single_container: bool,
    /// The folder being shown is a trash.
    pub in_trash: bool,
    /// The window acts as administrator: KDE's helper has no trash.
    pub as_administrator: bool,
    /// The folder shown cannot be written to: nothing is extracted into it.
    pub read_only: bool,
    /// The clipboard holds files that can be pasted here.
    pub can_paste: bool,
    /// Files are on the clipboard, and links to them can be made here.
    pub can_link: bool,
    /// Applications registered for the one selected file.
    pub applications: Vec<AppChoice>,
    /// The type database has been read.
    pub types_ready: bool,
    /// Every selected entry is an archive something can open (W-111).
    pub all_archives: bool,
    /// The current folder belongs to a kio-fuse remote mount.
    pub remote: bool,
    /// The folder "Extract into" makes, when one archive is selected.
    pub extract_folder: Option<String>,
    /// The files Compress's two quick entries make, ZIP then TAR.GZ.
    pub compress_names: [String; 2],
    /// The devices KDE Connect can send to; none when a folder is selected,
    /// which it does not send.
    pub phones: Vec<rustphin_platform::phones::Phone>,
    /// What service menus offer for the selection (S15).
    pub services: crate::service_menus::ServiceRows,
}

/// The menu for these facts. Empty when nothing in it can be chosen.
pub fn context_menu(facts: &MenuFacts) -> Vec<MenuEntry> {
    let mut entries = if facts.on_selection && facts.count > 0 {
        selection_menu(facts)
    } else {
        background_menu(facts)
    };
    while matches!(entries.last(), Some(MenuEntry::Separator)) {
        entries.pop();
    }
    if entries.iter().any(MenuEntry::enabled_choice) {
        entries
    } else {
        Vec::new()
    }
}

/// Actions for the current trash and navigation to other known trashes.
pub fn trash_actions(
    has_selection: bool,
    others: impl IntoIterator<Item = (String, PathBuf)>,
) -> Vec<MenuEntry> {
    let mut entries = vec![
        item("Restore", MenuCommand::Restore, has_selection),
        item("Empty trash…", MenuCommand::EmptyTrash, true),
    ];
    let others: Vec<_> = others
        .into_iter()
        .map(|(label, files)| item(&label, MenuCommand::OpenTrash(files), true))
        .collect();
    if !others.is_empty() {
        entries.push(MenuEntry::Separator);
        entries.extend(others);
    }
    entries
}

/// The height of a menu column: `row` for each item or submenu row,
/// `separator` for each separator, plus `chrome` for padding and borders.
pub fn column_height<C>(entries: &[MenuEntry<C>], row: f32, separator: f32, chrome: f32) -> f32 {
    entries
        .iter()
        .map(|entry| match entry {
            MenuEntry::Separator => separator,
            _ => row,
        })
        .sum::<f32>()
        + chrome
}

/// Whether a menu opened at an entry goes above it: it does not fit below,
/// and there is more room above, as Qt places menus.
pub fn opens_upward(height: f32, room_below: f32, room_above: f32) -> bool {
    height > room_below && room_above > room_below
}

fn item(label: &str, command: MenuCommand, enabled: bool) -> MenuEntry {
    MenuEntry::Item {
        label: label.to_owned(),
        command,
        enabled,
    }
}

fn selection_menu(facts: &MenuFacts) -> Vec<MenuEntry> {
    let one = facts.count == 1;
    let mut entries = vec![item("Open", MenuCommand::Open, one)];
    if one && !facts.single_container {
        entries.push(open_with(facts));
    }
    // A trash's folders are no places to go back to.
    if one && facts.single_container && !facts.in_trash {
        entries.push(item("Add to Places", MenuCommand::AddToPlaces, true));
    }
    // Neither runs on trashed files, nor as the user on what may be root's.
    if !facts.in_trash && !facts.as_administrator {
        entries.extend(facts.services.top.iter().cloned());
        if !facts.services.actions.is_empty() {
            let mut items = facts.services.actions.clone();
            items.push(MenuEntry::Separator);
            items.push(item(
                "Context menu settings\u{2026}",
                MenuCommand::ContextMenuSettings,
                true,
            ));
            entries.push(MenuEntry::Submenu {
                label: "Actions".to_owned(),
                icon: crate::icons::Icon::Menu,
                items,
            });
        }
    }
    entries.push(MenuEntry::Separator);
    entries.push(item("Cut", MenuCommand::Cut, !facts.in_trash));
    entries.push(item("Copy", MenuCommand::Copy, true));
    entries.push(item("Add to tray", MenuCommand::AddToTray, !facts.in_trash));
    // On one folder, Paste goes into it, as in Dolphin: the cut entries
    // often come from the folder shown, where a move would do nothing.
    let (label, paste) = if one && facts.single_container {
        ("Paste into folder", MenuCommand::PasteInto)
    } else {
        ("Paste", MenuCommand::Paste)
    };
    entries.push(item(label, paste, facts.can_paste && !facts.in_trash));
    entries.push(item("Copy location", MenuCommand::CopyLocation, true));
    entries.push(item(
        "Duplicate here",
        MenuCommand::Duplicate,
        !facts.in_trash,
    ));
    entries.push(MenuEntry::Separator);
    entries.push(item("Rename", MenuCommand::Rename, one && !facts.in_trash));
    if facts.in_trash {
        entries.push(item("Restore", MenuCommand::Restore, true));
    } else if !facts.as_administrator {
        entries.push(item("Move to trash", MenuCommand::MoveToTrash, true));
    }
    entries.push(item("Delete…", MenuCommand::Delete, true));
    entries.push(MenuEntry::Separator);
    if !facts.in_trash && !facts.as_administrator {
        let archives = archive_menus(facts);
        if !archives.is_empty() {
            entries.extend(archives);
            entries.push(MenuEntry::Separator);
        }
    }
    if one && facts.single_container && !facts.in_trash && !facts.remote {
        entries.push(item("Disk Usage", MenuCommand::DiskUsage, true));
        entries.push(item("Find duplicates", MenuCommand::FindDuplicates, true));
    }
    let send = |phone: &rustphin_platform::phones::Phone, label: String| {
        item(&label, MenuCommand::SendTo(phone.clone()), true)
    };
    match facts.phones.as_slice() {
        [] => {}
        [phone] => entries.push(send(
            phone,
            format!("Send to \u{201c}{}\u{201d}", phone.name),
        )),
        phones => entries.push(MenuEntry::Submenu {
            label: "Send to".to_owned(),
            icon: crate::icons::Icon::Smartphone,
            items: phones
                .iter()
                .map(|phone| send(phone, phone.name.clone()))
                .collect(),
        }),
    }
    entries.push(item(
        "Tags and rating\u{2026}",
        MenuCommand::EditTags,
        !facts.in_trash && !facts.as_administrator,
    ));
    entries.push(item("Properties", MenuCommand::Properties, true));
    entries
}

/// Extract › for archives, and Compress › for anything but one archive,
/// as Dolphin shows Ark's menus (W-111, D-032).
fn archive_menus(facts: &MenuFacts) -> Vec<MenuEntry> {
    let mut menus = Vec::new();
    if facts.all_archives {
        let several = facts.count > 1;
        if !several && !facts.remote {
            menus.push(item("Browse Archive", MenuCommand::BrowseArchive, true));
        }
        let into = match &facts.extract_folder {
            Some(folder) if !several => format!("Extract into \u{201c}{folder}/\u{201d}"),
            _ => "Extract each into its own folder".to_owned(),
        };
        menus.push(MenuEntry::Submenu {
            label: "Extract".to_owned(),
            icon: crate::icons::Icon::ArchiveRestore,
            // In a folder that cannot be written to only "Extract to…" can
            // work; the first of the others says why they are off.
            items: vec![
                item(
                    if facts.read_only {
                        "Extract here (read-only folder)"
                    } else {
                        "Extract here"
                    },
                    MenuCommand::Extract(ExtractHow::Here),
                    !facts.read_only,
                ),
                item(
                    &into,
                    MenuCommand::Extract(ExtractHow::NewFolder),
                    !facts.read_only,
                ),
                item(
                    if several {
                        "Extract and trash archives"
                    } else {
                        "Extract and trash archive"
                    },
                    MenuCommand::Extract(ExtractHow::AndTrash),
                    !facts.read_only,
                ),
                item(
                    "Extract to\u{2026}",
                    MenuCommand::Extract(ExtractHow::To),
                    true,
                ),
            ],
        });
    }
    // One archive alone is not offered for compressing again, as in Dolphin.
    if !(facts.all_archives && facts.count == 1) {
        let [zip, tar_gz] = &facts.compress_names;
        menus.push(MenuEntry::Submenu {
            label: "Compress".to_owned(),
            icon: crate::icons::Icon::Archive,
            items: vec![
                item(
                    &format!("Compress to \u{201c}{zip}\u{201d}"),
                    MenuCommand::Compress(CompressHow::Zip),
                    true,
                ),
                item(
                    &format!("Compress to \u{201c}{tar_gz}\u{201d}"),
                    MenuCommand::Compress(CompressHow::TarGz),
                    true,
                ),
                item(
                    "Compress to\u{2026}",
                    MenuCommand::Compress(CompressHow::Choose),
                    true,
                ),
            ],
        });
    }
    menus
}

/// The applications registered for the file's type, then "Other
/// application…" to choose any installed one: always there, so a file of a
/// type no application lists (an AppImage, an unknown type) can still be
/// opened with one, as in Dolphin (W-169).
fn open_with(facts: &MenuFacts) -> MenuEntry {
    let mut items: Vec<MenuEntry> = facts
        .applications
        .iter()
        .cloned()
        .map(|app| {
            let name = app.name.clone();
            item(&name, MenuCommand::OpenWith(app), true)
        })
        .collect();
    if !facts.types_ready {
        items.push(item(
            "Looking up applications\u{2026}",
            MenuCommand::ChooseApplication,
            false,
        ));
    }
    if !items.is_empty() {
        items.push(MenuEntry::Separator);
    }
    items.push(item(
        "Other application\u{2026}",
        MenuCommand::ChooseApplication,
        facts.types_ready,
    ));
    MenuEntry::Submenu {
        label: "Open with".to_owned(),
        icon: crate::icons::Icon::AppWindow,
        items,
    }
}

fn background_menu(facts: &MenuFacts) -> Vec<MenuEntry> {
    let mut entries = vec![
        item(
            "Paste",
            MenuCommand::Paste,
            facts.can_paste && !facts.in_trash,
        ),
        item(
            "Paste as link",
            MenuCommand::PasteLink,
            facts.can_link && !facts.in_trash,
        ),
        MenuEntry::Separator,
        item("New folder", MenuCommand::NewFolder, !facts.in_trash),
        item("New file", MenuCommand::NewFile, !facts.in_trash),
    ];
    if !facts.in_trash {
        entries.push(MenuEntry::Separator);
        if !facts.remote {
            entries.push(item("Disk Usage", MenuCommand::FolderDiskUsage, true));
            entries.push(item("Find duplicates", MenuCommand::FolderDuplicates, true));
        }
        entries.push(item("Properties", MenuCommand::FolderProperties, true));
    }
    entries
}

/// The New button's menu, as Dolphin's "Create New": a folder, then each
/// template by its label (W-108).
pub fn new_menu(templates: &[(String, TemplateKind)]) -> Vec<MenuEntry> {
    let mut entries = vec![item("Folder\u{2026}", MenuCommand::NewFolder, true)];
    if !templates.is_empty() {
        entries.push(MenuEntry::Separator);
    }
    entries.extend(templates.iter().enumerate().map(|(index, (label, kind))| {
        item(
            &format!("{label}\u{2026}"),
            MenuCommand::NewFromTemplate { index, kind: *kind },
            true,
        )
    }));
    entries
}

/// Which row the keyboard is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuState {
    /// Index into the top menu.
    pub cursor: usize,
    /// The application list is open.
    pub submenu: bool,
    /// Index into that list.
    pub sub_cursor: usize,
    /// The row highlighted in a submenu's own submenu, while one is open.
    pub nested: Option<usize>,
}

/// A key pressed while the menu has focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuKey {
    /// The previous enabled row.
    Up,
    /// The next enabled row.
    Down,
    /// Close the application list, if it is open.
    Left,
    /// Open the application list, if the row has one.
    Right,
    /// Run the row, or open its application list.
    Accept,
    /// Close the menu.
    Close,
}

/// What a key did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuEffect<C = MenuCommand> {
    /// The cursor moved, or a key did nothing.
    Stay,
    /// Close the menu without running anything.
    Close,
    /// Close the menu and run this.
    Run(C),
}

/// The first row the keyboard can land on.
pub fn initial<C>(entries: &[MenuEntry<C>]) -> Option<MenuState> {
    Some(MenuState {
        cursor: first_selectable(entries)?,
        submenu: false,
        sub_cursor: 0,
        nested: None,
    })
}

/// Moves the cursor or runs the current row.
pub fn on_key<C: Clone>(
    entries: &[MenuEntry<C>],
    state: &mut MenuState,
    key: MenuKey,
) -> MenuEffect<C> {
    let Some(entry) = entries.get(state.cursor) else {
        return MenuEffect::Close;
    };
    if state.submenu {
        let MenuEntry::Submenu { items, .. } = entry else {
            state.submenu = false;
            state.nested = None;
            return MenuEffect::Stay;
        };
        let inner = match items.get(state.sub_cursor) {
            Some(MenuEntry::Submenu { items, .. }) => Some(items),
            _ => None,
        };
        if let (Some(at), Some(inner)) = (state.nested, inner) {
            return match key {
                MenuKey::Up => {
                    state.nested = Some(step(inner, at, false));
                    MenuEffect::Stay
                }
                MenuKey::Down => {
                    state.nested = Some(step(inner, at, true));
                    MenuEffect::Stay
                }
                MenuKey::Left => {
                    state.nested = None;
                    MenuEffect::Stay
                }
                MenuKey::Right => MenuEffect::Stay,
                MenuKey::Close => MenuEffect::Close,
                MenuKey::Accept => inner
                    .get(at)
                    .and_then(MenuEntry::command)
                    .cloned()
                    .map_or(MenuEffect::Stay, MenuEffect::Run),
            };
        }
        if let (MenuKey::Right | MenuKey::Accept, Some(inner)) = (key, inner) {
            state.nested = first_selectable(inner);
            return MenuEffect::Stay;
        }
        return match key {
            MenuKey::Up => {
                state.sub_cursor = step(items, state.sub_cursor, false);
                MenuEffect::Stay
            }
            MenuKey::Down => {
                state.sub_cursor = step(items, state.sub_cursor, true);
                MenuEffect::Stay
            }
            MenuKey::Left | MenuKey::Close => {
                state.submenu = false;
                if key == MenuKey::Close {
                    MenuEffect::Close
                } else {
                    MenuEffect::Stay
                }
            }
            MenuKey::Right => MenuEffect::Stay,
            MenuKey::Accept => items
                .get(state.sub_cursor)
                .and_then(MenuEntry::command)
                .cloned()
                .map_or(MenuEffect::Stay, MenuEffect::Run),
        };
    }
    match key {
        MenuKey::Up => {
            state.cursor = step(entries, state.cursor, false);
            MenuEffect::Stay
        }
        MenuKey::Down => {
            state.cursor = step(entries, state.cursor, true);
            MenuEffect::Stay
        }
        MenuKey::Left => MenuEffect::Stay,
        MenuKey::Right => {
            if let MenuEntry::Submenu { items, .. } = entry {
                state.submenu = true;
                state.sub_cursor = first_selectable(items).unwrap_or(0);
            }
            MenuEffect::Stay
        }
        MenuKey::Accept => match entry {
            MenuEntry::Submenu { items, .. } => {
                state.submenu = true;
                state.sub_cursor = first_selectable(items).unwrap_or(0);
                MenuEffect::Stay
            }
            _ => entry
                .command()
                .cloned()
                .map_or(MenuEffect::Stay, MenuEffect::Run),
        },
        MenuKey::Close => MenuEffect::Close,
    }
}

fn first_selectable<C>(entries: &[MenuEntry<C>]) -> Option<usize> {
    entries.iter().position(MenuEntry::enabled_choice)
}

fn step<C>(entries: &[MenuEntry<C>], from: usize, forward: bool) -> usize {
    let selectable: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.enabled_choice())
        .map(|(index, _)| index)
        .collect();
    if selectable.is_empty() {
        return from;
    }
    let position = selectable
        .iter()
        .position(|index| *index == from)
        .unwrap_or(0);
    let next = if forward {
        (position + 1) % selectable.len()
    } else {
        (position + selectable.len() - 1) % selectable.len()
    };
    selectable[next]
}

/// The words on the top-level rows, separators included as an empty string.
pub fn labels<C>(entries: &[MenuEntry<C>]) -> Vec<&str> {
    entries
        .iter()
        .map(|entry| match entry {
            MenuEntry::Item { label, .. } | MenuEntry::Submenu { label, .. } => label.as_str(),
            MenuEntry::Separator => "",
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
pub(crate) mod tests {
    use super::*;

    // That each row shows the command table's key is checked over every
    // menu in `commands::tests::every_surface_shows_the_table_s_key`.
    #[test]
    fn rows_without_a_key_of_their_own_show_none() {
        assert_eq!(MenuCommand::Restore.shortcut(), None);
        assert_eq!(MenuCommand::EmptyTrash.shortcut(), None);
        assert_eq!(MenuCommand::OpenTrash("/t".into()).shortcut(), None);
    }

    fn facts(mut change: impl FnMut(&mut MenuFacts)) -> MenuFacts {
        let mut facts = MenuFacts {
            on_selection: true,
            count: 1,
            single_container: false,
            in_trash: false,
            as_administrator: false,
            read_only: false,
            can_paste: true,
            can_link: true,
            applications: vec![AppChoice {
                id: "org.kde.kate.desktop".into(),
                name: "Kate".into(),
                icon: None,
            }],
            types_ready: true,
            all_archives: false,
            remote: false,
            extract_folder: None,
            compress_names: ["notes.zip".into(), "notes.tar.gz".into()],
            phones: Vec::new(),
            services: Default::default(),
        };
        change(&mut facts);
        facts
    }

    fn service(name: &str) -> MenuEntry {
        MenuEntry::Item {
            label: name.to_owned(),
            command: MenuCommand::Service(crate::service_menus::ServiceChoice {
                id: format!("{name}.desktop:go"),
                name: name.to_owned(),
                icon: None,
            }),
            enabled: true,
        }
    }

    /// S15 (mockup 41): top-level service actions follow Open with, then
    /// Actions, both before Cut.
    #[test]
    fn service_actions_follow_open_with() {
        let menu = context_menu(&facts(|f| {
            f.services.top = vec![service("Rotate")];
            f.services.actions = vec![service("Count")];
        }));
        assert_eq!(
            labels(&menu)[..6],
            ["Open", "Open with", "Rotate", "Actions", "", "Cut"]
        );
    }

    #[test]
    fn the_trash_and_administrator_mode_offer_no_service_actions() {
        for (in_trash, as_administrator) in [(true, false), (false, true)] {
            let menu = context_menu(&facts(|f| {
                f.in_trash = in_trash;
                f.as_administrator = as_administrator;
                f.services.top = vec![service("Rotate")];
                f.services.actions = vec![service("Count")];
            }));
            let shown = labels(&menu);
            assert!(
                !shown.contains(&"Rotate") && !shown.contains(&"Actions"),
                "{shown:?}"
            );
        }
    }

    #[test]
    fn actions_ends_with_the_way_to_switch_them_off() {
        let menu = context_menu(&facts(|f| f.services.actions = vec![service("Count")]));
        let items = menu
            .iter()
            .find_map(|entry| match entry {
                MenuEntry::Submenu { label, items, .. } if label == "Actions" => Some(items),
                _ => None,
            })
            .unwrap();
        assert!(matches!(
            items.last(),
            Some(MenuEntry::Item {
                command: MenuCommand::ContextMenuSettings,
                ..
            })
        ));
    }

    #[test]
    fn the_keys_reach_a_submenu_inside_actions_and_back() {
        let menu = vec![MenuEntry::Submenu {
            label: "Actions".to_owned(),
            icon: crate::icons::Icon::Menu,
            items: vec![MenuEntry::Submenu {
                label: "Send to".to_owned(),
                icon: crate::icons::Icon::Menu,
                items: vec![service("Email"), service("Phone")],
            }],
        }];
        let mut state = initial(&menu).unwrap();
        for key in [MenuKey::Right, MenuKey::Right] {
            assert_eq!(on_key(&menu, &mut state, key), MenuEffect::Stay);
        }
        assert_eq!(state.nested, Some(0));
        on_key(&menu, &mut state, MenuKey::Down);
        assert!(matches!(
            on_key(&menu, &mut state, MenuKey::Accept),
            MenuEffect::Run(MenuCommand::Service(choice)) if choice.name == "Phone"
        ));
        on_key(&menu, &mut state, MenuKey::Left);
        assert!(state.submenu && state.nested.is_none(), "back in Actions");
    }

    /// The labels inside the submenu called `name`.
    fn submenu<'a>(entries: &'a [MenuEntry], name: &str) -> Option<Vec<&'a str>> {
        entries.iter().find_map(|entry| match entry {
            MenuEntry::Submenu { label, items, .. } if label == name => Some(
                items
                    .iter()
                    .map(|item| match item {
                        MenuEntry::Item { label, .. } => label.as_str(),
                        _ => "",
                    })
                    .collect(),
            ),
            _ => None,
        })
    }

    /// The icon each submenu row is drawn with, by its label.
    fn submenu_icons(entries: &[MenuEntry]) -> Vec<(String, String)> {
        drawn(entries, "")
            .into_iter()
            .filter(|row| matches!(row.kind, DrawnKind::Submenu(_)))
            .map(|row| {
                let icon = match row.icon {
                    Some(RowIcon::Symbol(icon)) => icon.lucide_name(),
                    _ => String::new(),
                };
                (row.label, icon)
            })
            .collect()
    }

    #[test]
    fn submenu_rows_carry_an_icon_like_every_other_row() {
        let archives = context_menu(&facts(|f| f.all_archives = true));
        let files = context_menu(&facts(|f| {
            f.applications.push(AppChoice {
                id: "org.kde.okular.desktop".into(),
                name: "Okular".into(),
                icon: None,
            });
        }));
        assert_eq!(
            submenu_icons(&archives),
            [
                ("Open with".to_owned(), "app-window".to_owned()),
                ("Extract".to_owned(), "archive-restore".to_owned())
            ]
        );
        assert_eq!(
            submenu_icons(&files),
            [
                ("Open with".to_owned(), "app-window".to_owned()),
                ("Compress".to_owned(), "archive".to_owned())
            ]
        );
    }

    #[test]
    fn a_read_only_folder_offers_only_extract_to_and_says_why() {
        let entries = context_menu(&facts(|f| {
            f.all_archives = true;
            f.extract_folder = Some("Holiday".into());
            f.read_only = true;
        }));
        let offered: Vec<(&str, bool)> = entries
            .iter()
            .find_map(|entry| match entry {
                MenuEntry::Submenu { label, items, .. } if label == "Extract" => Some(
                    items
                        .iter()
                        .filter_map(|item| match item {
                            MenuEntry::Item { label, enabled, .. } => {
                                Some((label.as_str(), *enabled))
                            }
                            _ => None,
                        })
                        .collect(),
                ),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            offered,
            [
                ("Extract here (read-only folder)", false),
                ("Extract into “Holiday/”", false),
                ("Extract and trash archive", false),
                ("Extract to…", true),
            ]
        );
    }

    #[test]
    fn one_archive_offers_extract_and_not_compress_as_in_dolphin() {
        let entries = context_menu(&facts(|f| {
            f.all_archives = true;
            f.extract_folder = Some("Holiday".into());
        }));
        assert_eq!(
            submenu(&entries, "Extract").unwrap(),
            [
                "Extract here",
                "Extract into \u{201c}Holiday/\u{201d}",
                "Extract and trash archive",
                "Extract to\u{2026}"
            ]
        );
        assert!(submenu(&entries, "Compress").is_none());
        // Before Properties, in a group of its own.
        let at = labels(&entries)
            .iter()
            .position(|label| *label == "Extract")
            .unwrap();
        assert_eq!(labels(&entries)[at + 1], "");
        assert_eq!(labels(&entries)[at + 3], "Properties");
    }

    #[test]
    fn other_selections_offer_compress_named_after_them_and_never_in_the_trash() {
        let entries = context_menu(&facts(|f| {
            f.count = 3;
            f.compress_names = ["invoice-2026 (1).zip".into(), "invoice-2026.tar.gz".into()];
        }));
        assert!(submenu(&entries, "Extract").is_none());
        assert_eq!(
            submenu(&entries, "Compress").unwrap(),
            [
                "Compress to \u{201c}invoice-2026 (1).zip\u{201d}",
                "Compress to \u{201c}invoice-2026.tar.gz\u{201d}",
                "Compress to\u{2026}"
            ]
        );
        let several_archives = context_menu(&facts(|f| {
            f.count = 2;
            f.all_archives = true;
        }));
        assert_eq!(
            submenu(&several_archives, "Extract").unwrap()[1],
            "Extract each into its own folder"
        );
        assert!(submenu(&several_archives, "Compress").is_some());
        for hidden in [
            facts(|f| f.in_trash = true),
            facts(|f| f.as_administrator = true),
        ] {
            let entries = context_menu(&hidden);
            assert!(
                submenu(&entries, "Compress").is_none() && submenu(&entries, "Extract").is_none()
            );
        }
    }

    #[test]
    fn a_menu_height_counts_rows_separators_and_chrome() {
        let entries = trash_actions(true, [("Other".into(), PathBuf::from("/t"))]);
        assert_eq!(labels(&entries), ["Restore", "Empty trash…", "", "Other"]);
        assert_eq!(column_height(&entries, 28., 9., 10.), 3. * 28. + 9. + 10.);
    }

    #[test]
    fn a_menu_opens_upward_only_when_below_is_too_small_and_above_is_larger() {
        assert!(!opens_upward(300., 400., 100.));
        assert!(opens_upward(300., 120., 500.));
        assert!(!opens_upward(300., 120., 100.));
    }

    #[test]
    fn trash_without_a_selection_skips_restore_but_keeps_empty_reachable() {
        let entries = trash_actions(false, []);
        assert_eq!(labels(&entries), ["Restore", "Empty trash…"]);
        let mut state = initial(&entries).unwrap();
        assert_eq!(
            on_key(&entries, &mut state, MenuKey::Accept),
            MenuEffect::Run(MenuCommand::EmptyTrash)
        );
    }

    #[test]
    fn trash_selection_can_be_restored_without_offering_permanent_delete() {
        let entries = trash_actions(true, []);
        let mut state = initial(&entries).unwrap();
        assert_eq!(
            on_key(&entries, &mut state, MenuKey::Accept),
            MenuEffect::Run(MenuCommand::Restore)
        );
        assert_eq!(labels(&entries), ["Restore", "Empty trash…"]);
    }

    #[test]
    fn other_trash_choices_keep_their_exact_paths_and_skip_the_separator() {
        use std::os::unix::ffi::OsStringExt as _;
        let first = PathBuf::from("/generated/volume A/.Trash-1000/files");
        let second = PathBuf::from(std::ffi::OsString::from_vec(
            b"/generated/volume-\xff/.Trash/1000/files".to_vec(),
        ));
        let entries = trash_actions(
            false,
            [
                ("Volume A".into(), first.clone()),
                ("Byte name".into(), second.clone()),
            ],
        );
        let mut state = initial(&entries).unwrap();
        on_key(&entries, &mut state, MenuKey::Down);
        assert_eq!(
            on_key(&entries, &mut state, MenuKey::Accept),
            MenuEffect::Run(MenuCommand::OpenTrash(first))
        );
        on_key(&entries, &mut state, MenuKey::Down);
        assert_eq!(
            on_key(&entries, &mut state, MenuKey::Accept),
            MenuEffect::Run(MenuCommand::OpenTrash(second))
        );
        assert_eq!(
            labels(&entries),
            ["Restore", "Empty trash…", "", "Volume A", "Byte name"]
        );
    }

    #[test]
    fn an_application_shows_its_own_icon_and_falls_back_to_the_outline() {
        let kate = |icon: Option<Arc<Path>>| {
            MenuCommand::OpenWith(AppChoice {
                id: "org.kde.kate.desktop".into(),
                name: "Kate".into(),
                icon,
            })
        };
        let file: Arc<Path> = Arc::from(Path::new("/icons/kate.svg"));
        assert_eq!(
            kate(Some(Arc::clone(&file))).row_icon(),
            RowIcon::Image(file)
        );
        assert_eq!(
            kate(None).row_icon(),
            RowIcon::Symbol(crate::icons::Icon::AppWindow)
        );
        assert_eq!(
            MenuCommand::Copy.row_icon(),
            RowIcon::Symbol(crate::icons::Icon::Copy)
        );
    }

    #[test]
    fn files_can_be_sent_to_each_device_that_kde_connect_reaches() {
        let phone = |name: &str| rustphin_platform::phones::Phone {
            id: name.to_lowercase(),
            name: name.to_owned(),
        };
        let menu = |phones: Vec<_>| context_menu(&facts(|facts| facts.phones.clone_from(&phones)));
        assert!(
            !labels(&menu(Vec::new()))
                .iter()
                .any(|label| label.starts_with("Send"))
        );
        assert!(labels(&menu(vec![phone("Pixel")])).contains(&"Send to \u{201c}Pixel\u{201d}"));
        let two = menu(vec![phone("Pixel"), phone("Tablet")]);
        let items = two.iter().find_map(|entry| match entry {
            MenuEntry::Submenu { label, items, .. } if label == "Send to" => Some(items),
            _ => None,
        });
        assert_eq!(labels(items.unwrap()), ["Pixel", "Tablet"]);
    }

    #[test]
    fn a_file_offers_open_with_and_the_file_operations() {
        let entries = context_menu(&facts(|_| {}));
        assert_eq!(
            labels(&entries),
            [
                "Open",
                "Open with",
                "",
                "Cut",
                "Copy",
                "Add to tray",
                "Paste",
                "Copy location",
                "Duplicate here",
                "",
                "Rename",
                "Move to trash",
                "Delete…",
                "",
                "Compress",
                "",
                "Tags and rating\u{2026}",
                "Properties"
            ]
        );
        match &entries[1] {
            MenuEntry::Submenu { items, .. } => match &items[0] {
                MenuEntry::Item {
                    command: MenuCommand::OpenWith(app),
                    ..
                } => assert_eq!(app.name, "Kate"),
                other => panic!("expected Kate, got {other:?}"),
            },
            other => panic!("expected the application list, got {other:?}"),
        }
    }

    fn open_with_rows(facts: &MenuFacts) -> Vec<(String, bool)> {
        let entries = context_menu(facts);
        let Some(MenuEntry::Submenu { items, .. }) = entries.iter().find(
            |entry| matches!(entry, MenuEntry::Submenu { label, .. } if label == "Open with"),
        ) else {
            panic!("no Open with in {:?}", labels(&entries));
        };
        items
            .iter()
            .map(|entry| match entry {
                MenuEntry::Item { label, enabled, .. } => (label.clone(), *enabled),
                MenuEntry::Separator => (String::new(), false),
                MenuEntry::Submenu { label, .. } => (label.clone(), true),
            })
            .collect()
    }

    /// W-169: a type no application lists (an AppImage, an unknown file)
    /// still offers Open with, ending in "Other application…".
    #[test]
    fn open_with_always_ends_with_another_application() {
        let other = ("Other application\u{2026}".to_owned(), true);
        let none = facts(|facts| facts.applications.clear());
        assert_eq!(open_with_rows(&none), std::slice::from_ref(&other));
        let listed = open_with_rows(&facts(|_| {}));
        assert_eq!(listed.first().map(|row| row.0.as_str()), Some("Kate"));
        assert_eq!(listed[listed.len() - 2], (String::new(), false));
        assert_eq!(listed.last(), Some(&other));
        let entries = context_menu(&none);
        let choose = entries.iter().find_map(|entry| match entry {
            MenuEntry::Submenu { items, .. } => items.last(),
            _ => None,
        });
        assert!(matches!(
            choose,
            Some(MenuEntry::Item {
                command: MenuCommand::ChooseApplication,
                ..
            })
        ));
    }

    #[test]
    fn while_applications_are_looked_up_the_choice_waits() {
        let waiting = facts(|facts| {
            facts.types_ready = false;
            facts.applications.clear();
        });
        assert_eq!(
            open_with_rows(&waiting),
            [
                ("Looking up applications\u{2026}".to_owned(), false),
                (String::new(), false),
                ("Other application\u{2026}".to_owned(), false),
            ]
        );
    }

    #[test]
    fn several_files_cannot_be_opened_or_renamed_as_one() {
        let entries = context_menu(&facts(|facts| facts.count = 3));
        let open = entries.first().expect("open");
        assert!(matches!(
            open,
            MenuEntry::Item {
                command: MenuCommand::Open,
                enabled: false,
                ..
            }
        ));
        assert!(entries.iter().all(|entry| !matches!(
            entry,
            MenuEntry::Submenu { label, .. } if label == "Open with"
        ) && !matches!(
            entry,
            MenuEntry::Item {
                command: MenuCommand::Rename,
                enabled: true,
                ..
            }
        )));
        assert!(entries.iter().any(|entry| matches!(
            entry,
            MenuEntry::Item {
                command: MenuCommand::MoveToTrash,
                enabled: true,
                ..
            }
        )));
    }

    #[test]
    fn a_folder_is_opened_and_has_no_application_list() {
        let entries = context_menu(&facts(|facts| facts.single_container = true));
        assert!(matches!(
            &entries[0],
            MenuEntry::Item {
                command: MenuCommand::Open,
                enabled: true,
                ..
            }
        ));
        // No application list for a folder (Compress is its own submenu).
        assert!(entries.iter().all(
            |entry| !matches!(entry, MenuEntry::Submenu { label, .. } if label == "Open with")
        ));
    }

    #[test]
    fn one_folder_pastes_into_itself_and_other_selections_into_the_folder_shown() {
        let command = |facts: &MenuFacts| {
            context_menu(facts)
                .into_iter()
                .find_map(|entry| match entry {
                    MenuEntry::Item { label, command, .. } if label.starts_with("Paste") => {
                        Some((label, command))
                    }
                    _ => None,
                })
        };
        assert_eq!(
            command(&facts(|facts| facts.single_container = true)),
            Some(("Paste into folder".to_owned(), MenuCommand::PasteInto))
        );
        assert_eq!(
            command(&facts(|_| {})),
            Some(("Paste".to_owned(), MenuCommand::Paste))
        );
        assert_eq!(
            command(&facts(|facts| {
                facts.single_container = true;
                facts.count = 2;
            })),
            Some(("Paste".to_owned(), MenuCommand::Paste))
        );
    }

    #[test]
    fn trash_offers_restore_and_not_a_second_trash() {
        let entries = context_menu(&facts(|facts| facts.in_trash = true));
        assert!(entries.iter().any(|entry| matches!(
            entry,
            MenuEntry::Item {
                command: MenuCommand::Restore,
                enabled: true,
                ..
            }
        )));
        assert!(entries.iter().all(|entry| !matches!(
            entry,
            MenuEntry::Item {
                command: MenuCommand::MoveToTrash
                    | MenuCommand::Cut
                    | MenuCommand::Rename
                    | MenuCommand::Duplicate,
                enabled: true,
                ..
            }
        )));
    }

    #[test]
    fn empty_space_offers_paste_and_new_entries() {
        let entries = context_menu(&facts(|facts| facts.on_selection = false));
        assert_eq!(
            labels(&entries),
            [
                "Paste",
                "Paste as link",
                "",
                "New folder",
                "New file",
                "",
                "Disk Usage",
                "Find duplicates",
                "Properties"
            ]
        );
        // A trash is no folder to show the Properties of.
        let trash = context_menu(&facts(|facts| {
            facts.on_selection = false;
            facts.in_trash = true;
        }));
        assert!(!labels(&trash).contains(&"Properties"));
    }

    #[test]
    fn a_window_s_only_tab_has_no_other_window_to_go_to() {
        let enabled = |only| {
            tab_menu(only)
                .iter()
                .filter_map(MenuEntry::command)
                .copied()
                .collect::<Vec<_>>()
        };
        assert_eq!(enabled(true), [TabChoice::Duplicate, TabChoice::Close]);
        assert_eq!(
            enabled(false),
            [
                TabChoice::Duplicate,
                TabChoice::ToNewWindow,
                TabChoice::Close
            ]
        );
    }

    #[test]
    fn disk_usage_is_offered_for_one_local_folder() {
        let offered = |set: fn(&mut MenuFacts)| {
            let entries = context_menu(&facts(|facts| {
                facts.single_container = true;
                set(facts);
            }));
            labels(&entries).contains(&"Disk Usage")
        };
        assert!(offered(|_| {}));
        assert!(!offered(|facts| facts.single_container = false));
        assert!(!offered(|facts| facts.count = 2));
        assert!(!offered(|facts| facts.in_trash = true));
        assert!(!offered(|facts| facts.remote = true));
    }

    #[test]
    fn empty_trash_space_offers_nothing() {
        let entries = context_menu(&facts(|facts| {
            facts.on_selection = false;
            facts.in_trash = true;
        }));
        assert!(entries.is_empty());
    }

    #[test]
    fn the_new_menu_offers_a_folder_then_each_template_with_its_picture() {
        let entries = new_menu(&[
            ("Text File".into(), TemplateKind::Text),
            ("HTML File".into(), TemplateKind::Html),
            ("Letter".into(), TemplateKind::Other),
            ("Markdown File".into(), TemplateKind::Markdown),
        ]);
        assert_eq!(
            labels(&entries),
            [
                "Folder\u{2026}",
                "",
                "Text File\u{2026}",
                "HTML File\u{2026}",
                "Letter\u{2026}",
                "Markdown File\u{2026}"
            ]
        );
        let MenuEntry::Item { command, .. } = &entries[5] else {
            panic!("an item");
        };
        assert_eq!(command.icon(), crate::icons::Icon::FileType);
        let MenuEntry::Item { command, .. } = &entries[3] else {
            panic!("an item");
        };
        assert_eq!(
            *command,
            MenuCommand::NewFromTemplate {
                index: 1,
                kind: TemplateKind::Html
            }
        );
        assert_eq!(command.icon(), crate::icons::Icon::FileCode);
        assert_eq!(labels(&new_menu(&[])), ["Folder\u{2026}"]);
    }

    #[test]
    fn acting_as_administrator_offers_no_trash() {
        let entries = context_menu(&facts(|facts| facts.as_administrator = true));
        let labels = labels(&entries);
        assert!(!labels.contains(&"Move to trash"), "{labels:?}");
        assert!(labels.contains(&"Delete…"), "{labels:?}");
    }

    #[test]
    fn the_keyboard_skips_disabled_rows_and_opens_the_application_list() {
        let entries = context_menu(&facts(|facts| facts.count = 2));
        let mut state = initial(&entries).expect("an enabled row");
        // Open is disabled, so the cursor starts on Cut.
        assert!(matches!(
            &entries[state.cursor],
            MenuEntry::Item {
                command: MenuCommand::Cut,
                ..
            }
        ));
        // Up wraps to the last row that can be chosen.
        assert_eq!(on_key(&entries, &mut state, MenuKey::Up), MenuEffect::Stay);
        assert!(matches!(
            &entries[state.cursor],
            MenuEntry::Item { label, .. } if label == "Properties"
        ));
        let single = context_menu(&facts(|_| {}));
        let mut state = initial(&single).unwrap();
        assert_eq!(on_key(&single, &mut state, MenuKey::Down), MenuEffect::Stay);
        assert_eq!(
            on_key(&single, &mut state, MenuKey::Right),
            MenuEffect::Stay
        );
        assert!(state.submenu);
        assert_eq!(
            on_key(&single, &mut state, MenuKey::Accept),
            MenuEffect::Run(MenuCommand::OpenWith(AppChoice {
                id: "org.kde.kate.desktop".into(),
                name: "Kate".into(),
                icon: None,
            }))
        );
    }

    #[test]
    fn a_menu_reaches_qml_with_paths_that_find_its_commands() {
        let entries = vec![
            MenuEntry::Item {
                label: "Open".into(),
                command: MenuCommand::Open,
                enabled: true,
            },
            MenuEntry::Separator,
            MenuEntry::Submenu {
                label: "More".into(),
                icon: crate::icons::Icon::Menu,
                items: vec![
                    MenuEntry::Item {
                        label: "Copy".into(),
                        command: MenuCommand::Copy,
                        enabled: true,
                    },
                    MenuEntry::Item {
                        label: "Paste".into(),
                        command: MenuCommand::Paste,
                        enabled: false,
                    },
                ],
            },
        ];
        let rows = drawn(&entries, "");
        assert_eq!(rows[0].shortcut, "Enter");
        assert_eq!(path_of(&rows, "Paste"), "2.1");
        assert_eq!(command_at(&entries, "0"), Some(&MenuCommand::Open));
        assert_eq!(command_at(&entries, "2.0"), Some(&MenuCommand::Copy));
        // Disabled entries, separators and submenus themselves run nothing.
        assert_eq!(command_at(&entries, "2.1"), None);
        assert_eq!(command_at(&entries, "1"), None);
        assert_eq!(command_at(&entries, "2"), None);
        assert_eq!(command_at(&entries, "9"), None);
    }

    #[test]
    fn the_drawn_rows_carry_keys_and_paths_and_the_keyboard_runs_them() {
        let entries = vec![
            item("Open", MenuCommand::Open, true),
            MenuEntry::Separator,
            MenuEntry::Submenu {
                label: "Edit".into(),
                icon: crate::icons::Icon::Menu,
                items: vec![
                    item("Copy", MenuCommand::Copy, true),
                    item("Paste", MenuCommand::Paste, false),
                ],
            },
        ];
        let mut menu: OpenMenu<MenuCommand> = OpenMenu::default();
        assert!(menu.open(entries, ()));
        let rows = menu.rows().unwrap();
        assert_eq!(rows[0].label, "Open");
        assert_eq!(rows[0].shortcut, "Enter");
        assert_eq!(rows[0].path, "1.0", "the menu's number first");
        assert_eq!(rows[1].kind, DrawnKind::Separator);
        let DrawnKind::Submenu(items) = &rows[2].kind else {
            panic!("a submenu");
        };
        assert_eq!(items[1].path, "1.2.1");
        assert!(rows[2].enabled && !items[1].enabled);
        // Down, then Enter opens the submenu; Enter runs Copy by its path.
        let keys = by_path(&rows);
        let mut state = initial(&keys).unwrap();
        assert_eq!(on_key(&keys, &mut state, MenuKey::Down), MenuEffect::Stay);
        assert_eq!(on_key(&keys, &mut state, MenuKey::Accept), MenuEffect::Stay);
        let MenuEffect::Run(path) = on_key(&keys, &mut state, MenuKey::Accept) else {
            panic!("Copy runs");
        };
        assert_eq!(menu.choose(&path), Some((MenuCommand::Copy, ())));
    }

    fn item(label: &str, command: MenuCommand, enabled: bool) -> MenuEntry {
        MenuEntry::Item {
            label: label.into(),
            command,
            enabled,
        }
    }

    /// The path of the row labelled `label`, submenus included.
    pub(crate) fn path_of(rows: &[DrawnRow], label: &str) -> String {
        fn find(rows: &[DrawnRow], label: &str) -> Option<String> {
            rows.iter().find_map(|row| match &row.kind {
                _ if row.label == label => Some(row.path.clone()),
                DrawnKind::Submenu(items) => find(items, label),
                _ => None,
            })
        }
        find(rows, label).unwrap()
    }

    #[test]
    fn an_open_menu_gives_its_choice_and_context_once() {
        let mut menu = OpenMenu::default();
        assert!(menu.open(
            vec![
                item("Open", MenuCommand::Open, true),
                MenuEntry::Submenu {
                    label: "Edit".into(),
                    icon: crate::icons::Icon::Pencil,
                    items: vec![item("Copy", MenuCommand::Copy, true)],
                },
            ],
            "row 3",
        ));
        let json = menu.rows().unwrap();
        let copy = path_of(&json, "Copy");
        assert_eq!(menu.choose(&copy), Some((MenuCommand::Copy, "row 3")));
        assert!(!menu.is_open());
        assert_eq!(menu.choose(&copy), None);
    }

    #[test]
    fn a_choice_from_a_replaced_menu_is_not_taken_from_the_new_one() {
        let mut menu = OpenMenu::default();
        assert!(menu.open(vec![item("Open", MenuCommand::Open, true)], 1));
        let first = menu.rows().unwrap();
        assert!(menu.open(vec![item("Cut", MenuCommand::Cut, true)], 2));
        let second = menu.rows().unwrap();
        assert_eq!(menu.choose(&path_of(&first, "Open")), None);
        assert!(menu.is_open());
        assert_eq!(
            menu.choose(&path_of(&second, "Cut")),
            Some((MenuCommand::Cut, 2))
        );
    }

    #[test]
    fn closing_without_choosing_forgets_the_menu() {
        let mut menu = OpenMenu::default();
        assert!(menu.open(vec![item("Open", MenuCommand::Open, true)], ()));
        let json = menu.rows().unwrap();
        menu.close();
        assert!(!menu.is_open());
        assert_eq!(menu.choose(&path_of(&json, "Open")), None);
        // Nothing to offer opens nothing.
        assert!(!menu.open(Vec::new(), ()));
        assert!(!menu.is_open());
    }

    #[test]
    fn disabled_entries_and_submenus_are_never_chosen() {
        let mut menu = OpenMenu::default();
        let entries = vec![
            item("Paste", MenuCommand::Paste, false),
            MenuEntry::Submenu {
                label: "Edit".into(),
                icon: crate::icons::Icon::Pencil,
                items: vec![item("Copy", MenuCommand::Copy, true)],
            },
        ];
        assert!(menu.open(entries.clone(), ()));
        let json = menu.rows().unwrap();
        assert_eq!(menu.choose(&path_of(&json, "Paste")), None);
        assert!(menu.open(entries, ()));
        let json = menu.rows().unwrap();
        assert_eq!(menu.choose(&path_of(&json, "Edit")), None);
    }
}
