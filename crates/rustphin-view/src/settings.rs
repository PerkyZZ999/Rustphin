//! Rustphin's settings, stored as TOML (D-029): how it starts and works
//! with the desktop, and the view folders open in.
//!
//! Reading never fails: a missing, damaged or partly unknown file yields the
//! defaults for whatever could not be understood, and [`Settings::read`]
//! says when the file must be kept rather than replaced.

use std::collections::BTreeMap;

use rustphin_core::{SortKey, ViewOptions};
use serde::{Deserialize, Serialize};

use crate::{
    columns::{Column, Columns},
    format::{Dates, Units},
    layout::{self, ViewMode},
    saved_file::{self, FileIssue},
};

/// The format version this build writes. Version 2 has seven zoom levels
/// where version 1 had five (W-107); version 3 adds `[general]` (W-106c).
const VERSION: u32 = 3;

/// Where each of version 1's five zoom levels (16, 20, 24, 32 and 48-pixel
/// icons) is among today's seven.
const ZOOM_FROM_VERSION_1: [usize; 5] = [0, 1, 2, 4, 6];

/// Everything Rustphin remembers between sessions.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    version: u32,
    general: General,
    appearance: Appearance,
    confirm: Confirm,
    places: Places,
    toolbar: ToolbarSaved,
    context_menu: ContextMenuSaved,
    /// The user's own keys by command id, empty for none (W-285).
    #[serde(
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "lenient"
    )]
    shortcuts: BTreeMap<String, String>,
    view: View,
}

/// What the context menu leaves out (S15).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
struct ContextMenuSaved {
    /// The service menus' actions switched off, by `file.desktop:action`.
    #[serde(skip_serializing_if = "Vec::is_empty", deserialize_with = "lenient")]
    hidden: Vec<String>,
}

/// The toolbar's items as ids, and those that show words (W-106f). Empty
/// is today's toolbar.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
struct ToolbarSaved {
    #[serde(skip_serializing_if = "Vec::is_empty", deserialize_with = "lenient")]
    items: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty", deserialize_with = "lenient")]
    words: Vec<String>,
}

/// The places panel (W-106e2). Groups live in their own file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Places {
    #[serde(deserialize_with = "lenient_true")]
    devices: bool,
    #[serde(deserialize_with = "lenient_true")]
    remote: bool,
    #[serde(deserialize_with = "lenient")]
    show_hidden: bool,
    /// The panel's width in pixels, within 200–360.
    #[serde(deserialize_with = "lenient_width")]
    width: u32,
    /// How each drive is drawn (W-159).
    #[serde(deserialize_with = "lenient")]
    drive_style: DriveStyle,
}

impl Default for Places {
    fn default() -> Self {
        Self {
            devices: true,
            remote: true,
            show_hidden: false,
            width: crate::metrics::size::SIDEBAR as u32,
            drive_style: DriveStyle::default(),
        }
    }
}

/// How the places panel draws each drive (W-159, the maintainer's three
/// mockups of 2026-11-15).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DriveStyle {
    /// Its name and what is free, a bar across the row, then the
    /// filesystem and size.
    #[default]
    Bars,
    /// One short line with a small bar and the percentage; the drive whose
    /// folder is shown opens its figures under it.
    Compact,
    /// A ring of the used space around its icon, its name and what is free.
    Rings,
}

impl DriveStyle {
    /// The name QML and the settings form use.
    pub fn id(self) -> &'static str {
        match self {
            DriveStyle::Bars => "bars",
            DriveStyle::Compact => "compact",
            DriveStyle::Rings => "rings",
        }
    }

    /// The style a name stands for; bars for any other.
    pub fn from_id(id: &str) -> Self {
        match id {
            "compact" => DriveStyle::Compact,
            "rings" => DriveStyle::Rings,
            _ => DriveStyle::Bars,
        }
    }
}

/// The Places page's choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlacesChoice {
    /// The Devices section is shown.
    pub devices: bool,
    /// The Remote section is shown.
    pub remote: bool,
    /// Hidden places are shown, faded.
    pub show_hidden: bool,
    /// The panel's width in pixels.
    pub width: u32,
    /// How each drive is drawn.
    pub drive_style: DriveStyle,
}

/// A panel width within what the window allows, on the 4-pixel grid.
fn clamp_width(width: u32) -> u32 {
    let (min, max) = (
        crate::metrics::size::SIDEBAR_MIN as u32,
        crate::metrics::size::SIDEBAR_MAX as u32,
    );
    (width.clamp(min, max) / 4) * 4
}

fn lenient_width<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    let value = toml::Value::deserialize(deserializer)?;
    Ok(value
        .as_integer()
        .and_then(|width| u32::try_from(width).ok())
        .map_or(crate::metrics::size::SIDEBAR as u32, clamp_width))
}

/// What Rustphin asks before doing (W-106e). Deleting for good always asks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Confirm {
    #[serde(deserialize_with = "lenient")]
    trash: bool,
    #[serde(deserialize_with = "lenient_true")]
    empty_trash: bool,
    #[serde(deserialize_with = "lenient")]
    programs: Programs,
    #[serde(deserialize_with = "lenient")]
    close_tabs: bool,
}

impl Default for Confirm {
    fn default() -> Self {
        Self {
            trash: false,
            empty_trash: true,
            programs: Programs::default(),
            close_tabs: false,
        }
    }
}

/// What activating a program file does, as KDE's own choice for
/// executable files. A shortcut has nothing to open: it asks unless Run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Programs {
    /// Ask each time.
    #[default]
    Ask,
    /// Hand it to the default application, as a document.
    Open,
    /// Run it.
    Run,
}

/// The Confirmations page's choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Confirmations {
    /// Ask before moving to the trash.
    pub trash: bool,
    /// Ask before emptying the trash.
    pub empty_trash: bool,
    /// What activating a program does.
    pub programs: Programs,
    /// Ask before closing a window that has several tabs.
    pub close_tabs: bool,
}

/// How the window looks (W-106d). The design stays dark.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Appearance {
    #[serde(deserialize_with = "lenient")]
    look: Look,
    #[serde(deserialize_with = "lenient")]
    title_bar: TitleBar,
    #[serde(deserialize_with = "lenient")]
    text_size: TextSize,
    /// Hidden entries' opacity, in percent.
    #[serde(deserialize_with = "lenient_hidden")]
    hidden_opacity: u32,
    /// How the window animates (W-174a).
    #[serde(deserialize_with = "lenient")]
    animations: crate::motion::Animations,
    /// The animations' speed under *Full*, in percent.
    #[serde(deserialize_with = "lenient_speed")]
    animation_speed: u32,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            look: Look::default(),
            title_bar: TitleBar::default(),
            text_size: TextSize::default(),
            hidden_opacity: HIDDEN_OPACITY_PERCENT,
            animations: crate::motion::Animations::default(),
            animation_speed: 100,
        }
    }
}

/// Hidden entries' opacity by default, in percent.
pub const HIDDEN_OPACITY_PERCENT: u32 = 60;

/// Glass or solid surfaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Look {
    /// Translucent, blurred where the desktop offers blur.
    #[default]
    Glass,
    /// Solid everywhere.
    Opaque,
}

/// The theme a window is drawn in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    /// Translucent surfaces over the blurred desktop; solid ones otherwise.
    pub glass: bool,
    /// Glass was wanted but the desktop offers no blur: the user is told
    /// why the window is solid (R-109).
    pub blur_missing: bool,
}

impl Look {
    /// The theme this look gives: glass only where it is wanted, not
    /// switched off for the run (`forced_opaque`, `RUSTPHIN_OPAQUE`) and
    /// the desktop offers blur. Missing blur is reported only when nothing
    /// else turned the glass off.
    pub fn theme(self, forced_opaque: bool, blur_offered: bool) -> Theme {
        let wanted = self == Self::Glass && !forced_opaque;
        Theme {
            glass: wanted && blur_offered,
            blur_missing: wanted && !blur_offered,
        }
    }
}

/// Who draws the title bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TitleBar {
    /// Rustphin's own (W-096).
    #[default]
    Rustphin,
    /// The desktop's.
    Kde,
}

/// The interface's text, one step down or up the type scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextSize {
    /// One step down: 11 px body text.
    Smaller,
    /// The design's sizes: 12 px body text.
    #[default]
    Normal,
    /// One step up: 14 px body text.
    Larger,
}

impl TextSize {
    /// What every interface text size is multiplied by.
    pub fn scale(self) -> f32 {
        match self {
            Self::Smaller => 11. / 12.,
            Self::Normal => 1.,
            Self::Larger => 14. / 12.,
        }
    }
}

/// How Rustphin starts and works with the rest of the desktop.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
struct General {
    #[serde(deserialize_with = "lenient")]
    start: Start,
    /// The folder for `Start::Folder`, saved as a session location.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    start_folder: Option<String>,
    #[serde(deserialize_with = "lenient")]
    shown_folders: ShownIn,
    /// A terminal command chosen here instead of KDE's.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    terminal: Option<String>,
    /// How files open; KDE's setting when absent.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    click: Option<Click>,
    /// Keep running after the last window closes (W-110, D-031); on when
    /// absent.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    keep_running: Option<bool>,
    /// Start without a window when the user logs in (W-110c).
    #[serde(
        skip_serializing_if = "std::ops::Not::not",
        deserialize_with = "lenient"
    )]
    start_at_login: bool,
}

/// What Rustphin shows when it starts without folders to open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Start {
    /// The tabs open when it last closed.
    #[default]
    Restore,
    /// The home folder.
    Home,
    /// The chosen folder.
    Folder,
}

/// Where folders other applications ask for are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShownIn {
    /// A new tab of the open window.
    #[default]
    Tab,
    /// A window of their own.
    Window,
}

/// How many clicks open a file or folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Click {
    /// A double click; one click selects.
    Double,
    /// A single click; Ctrl or Shift and a click select.
    Single,
}

/// Adds to `lost` the path of each value in `written` that `kept` does not
/// hold the same.
fn differences(at: &str, written: &toml::Table, kept: &toml::Table, lost: &mut Vec<String>) {
    for (key, value) in written {
        let path = if at.is_empty() {
            key.clone()
        } else {
            format!("{at}.{key}")
        };
        match (value, kept.get(key)) {
            (toml::Value::Table(inner), Some(toml::Value::Table(kept))) => {
                differences(&path, inner, kept, lost);
            }
            (toml::Value::Table(inner), None) => {
                differences(&path, inner, &toml::Table::new(), lost)
            }
            (value, Some(kept)) if value == kept => {}
            _ => lost.push(path),
        }
    }
}

/// Like [`lenient`] for a choice that is on unless the file says otherwise.
fn lenient_true<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    let value = toml::Value::deserialize(deserializer)?;
    Ok(value.as_bool().unwrap_or(true))
}

/// Like [`lenient`] for the hidden entries' opacity, kept readable.
fn lenient_hidden<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    let value = toml::Value::deserialize(deserializer)?;
    Ok(value
        .as_integer()
        .and_then(|percent| u32::try_from(percent).ok())
        .map_or(HIDDEN_OPACITY_PERCENT, clamp_hidden))
}

/// An animation speed, read leniently: a number off the slider is clamped
/// onto it; anything else is the design's speed.
fn lenient_speed<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    let value = toml::Value::deserialize(deserializer)?;
    Ok(value
        .as_integer()
        .and_then(|percent| u32::try_from(percent).ok())
        .map_or(100, crate::motion::clamp_speed))
}

/// A hidden opacity within what the contrast tests allow.
fn clamp_hidden(percent: u32) -> u32 {
    percent.clamp(crate::metrics::HIDDEN_OPACITY_MIN_PERCENT, 100)
}

/// Like [`lenient`] for the preview limit, which is at least 1 MB.
fn lenient_limit<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    let value = toml::Value::deserialize(deserializer)?;
    Ok(value
        .as_integer()
        .and_then(|mb| u32::try_from(mb).ok())
        .filter(|mb| *mb >= 1)
        .unwrap_or(THUMBNAIL_LIMIT_MB))
}

fn preview_width(width: u32) -> u32 {
    use crate::metrics::size;
    width.clamp(
        size::PREVIEW_PANEL_MIN as u32,
        size::PREVIEW_PANEL_MAX as u32,
    )
}

fn lenient_preview_width<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<u32, D::Error> {
    use crate::metrics::size;
    let width: toml::Value = Deserialize::deserialize(deserializer)?;
    Ok(width
        .as_integer()
        .and_then(|width| u32::try_from(width).ok())
        .map_or(size::PREVIEW_PANEL as u32, preview_width))
}

/// Reads a value, or its default when it is not one this build knows, so
/// one strange value does not cost the rest of the file.
fn lenient<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    let value = toml::Value::deserialize(deserializer)?;
    Ok(T::deserialize(value).unwrap_or_default())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct View {
    mode: Mode,
    zoom: usize,
    #[serde(deserialize_with = "lenient")]
    sort: Sort,
    descending: bool,
    show_hidden: bool,
    folders_first: bool,
    /// Show in groups (W-240).
    #[serde(deserialize_with = "lenient")]
    groups: bool,
    /// Each folder keeps the view it was last shown in (W-106c2).
    #[serde(deserialize_with = "lenient")]
    per_folder: bool,
    /// The details view's columns that are on, in their order (W-188); none
    /// saved is the default's. An empty list is the name alone.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    columns: Option<Vec<String>>,
    /// The switches of before W-188: read while no list is saved, and
    /// always written, so that a file holding them is understood whole and
    /// an older build still shows the columns chosen.
    #[serde(deserialize_with = "lenient_true")]
    column_size: bool,
    #[serde(deserialize_with = "lenient_true")]
    column_modified: bool,
    #[serde(deserialize_with = "lenient_true")]
    column_type: bool,
    #[serde(deserialize_with = "lenient")]
    dates: Dates,
    #[serde(deserialize_with = "lenient")]
    sizes: Units,
    /// Folders' sizes are counted for the Size column (D-046).
    #[serde(deserialize_with = "lenient_true")]
    folder_sizes: bool,
    /// Pictures show their thumbnails.
    #[serde(deserialize_with = "lenient_true")]
    thumbnails: bool,
    /// Pictures larger than this many megabytes keep their type icon.
    #[serde(deserialize_with = "lenient_limit")]
    thumbnail_limit_mb: u32,
    #[serde(deserialize_with = "lenient")]
    preview_panel: bool,
    #[serde(deserialize_with = "lenient_preview_width")]
    preview_panel_width: u32,
}

/// The largest picture previewed by default, in megabytes.
pub const THUMBNAIL_LIMIT_MB: u32 = 50;

/// Picture previews: whether they are shown and up to which file size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Previews {
    /// Thumbnails are shown at all.
    pub shown: bool,
    /// Largest file previewed, in megabytes.
    pub limit_mb: u32,
}

impl Previews {
    /// The largest file previewed, in bytes.
    pub fn limit_bytes(self) -> u64 {
        u64::from(self.limit_mb) * 1_000_000
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Mode {
    Icons,
    Compact,
    #[default]
    Details,
    Columns,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Sort {
    #[default]
    Name,
    Size,
    Modified,
    Type,
    Created,
    Accessed,
    Permissions,
    Owner,
    Group,
}

impl Default for View {
    fn default() -> Self {
        let options = ViewOptions::default();
        Self {
            mode: Mode::default(),
            zoom: layout::DEFAULT_ZOOM,
            sort: Sort::default(),
            descending: options.descending,
            show_hidden: options.show_hidden,
            folders_first: options.folders_first,
            groups: options.groups,
            per_folder: false,
            columns: None,
            column_size: true,
            column_modified: true,
            column_type: true,
            dates: Dates::default(),
            sizes: Units::default(),
            folder_sizes: true,
            thumbnails: true,
            thumbnail_limit_mb: THUMBNAIL_LIMIT_MB,
            preview_panel: false,
            preview_panel_width: crate::metrics::size::PREVIEW_PANEL as u32,
        }
    }
}

impl Settings {
    /// Captures the current view state.
    pub fn new(mode: ViewMode, zoom: usize, options: ViewOptions) -> Self {
        Self {
            version: VERSION,
            general: General::default(),
            appearance: Appearance::default(),
            confirm: Confirm::default(),
            places: Places::default(),
            toolbar: ToolbarSaved::default(),
            context_menu: ContextMenuSaved::default(),
            shortcuts: BTreeMap::new(),
            view: View {
                mode: match mode {
                    ViewMode::Icons => Mode::Icons,
                    ViewMode::Compact => Mode::Compact,
                    ViewMode::Details => Mode::Details,
                    ViewMode::Columns => Mode::Columns,
                },
                zoom,
                sort: match options.sort {
                    SortKey::Name => Sort::Name,
                    SortKey::Size => Sort::Size,
                    SortKey::Modified => Sort::Modified,
                    SortKey::Type => Sort::Type,
                    SortKey::Created => Sort::Created,
                    SortKey::Accessed => Sort::Accessed,
                    SortKey::Permissions => Sort::Permissions,
                    SortKey::Owner => Sort::Owner,
                    SortKey::Group => Sort::Group,
                },
                descending: options.descending,
                show_hidden: options.show_hidden,
                folders_first: options.folders_first,
                groups: options.groups,
                ..View::default()
            },
        }
    }

    /// Replaces the default view with `mode`, `zoom` and `options`, keeping
    /// the Views page's other choices.
    pub fn set_view(&mut self, mode: ViewMode, zoom: usize, options: ViewOptions) {
        let current = Self::new(mode, zoom, options).view;
        self.view = View {
            per_folder: self.view.per_folder,
            columns: self.view.columns.clone(),
            column_size: self.view.column_size,
            column_modified: self.view.column_modified,
            column_type: self.view.column_type,
            dates: self.view.dates,
            sizes: self.view.sizes,
            folder_sizes: self.view.folder_sizes,
            thumbnails: self.view.thumbnails,
            thumbnail_limit_mb: self.view.thumbnail_limit_mb,
            preview_panel: self.view.preview_panel,
            preview_panel_width: self.view.preview_panel_width,
            ..current
        };
        self.version = VERSION;
    }

    /// Whether each folder keeps its own view.
    pub fn per_folder(&self) -> bool {
        self.view.per_folder
    }

    /// Chooses whether each folder keeps its own view.
    pub fn set_per_folder(&mut self, on: bool) {
        self.view.per_folder = on;
        self.version = VERSION;
    }

    /// The details columns that are on, in their order.
    pub fn columns(&self) -> Columns {
        if let Some(saved) = &self.view.columns {
            return Columns::from_ids(saved);
        }
        let mut columns = Columns::default();
        for (column, on) in [
            (Column::Type, self.view.column_type),
            (Column::Size, self.view.column_size),
            (Column::Modified, self.view.column_modified),
        ] {
            columns.set(column, on);
        }
        columns
    }

    /// Chooses the details columns; the default's are saved as nothing.
    pub fn set_columns(&mut self, columns: &Columns) {
        self.view.columns = (*columns != Columns::default()).then(|| columns.to_ids());
        let on = |column| columns.shown().contains(&column);
        self.view.column_size = on(Column::Size);
        self.view.column_modified = on(Column::Modified);
        self.view.column_type = on(Column::Type);
        self.version = VERSION;
    }

    /// Whether folders' sizes are counted for the Size column.
    pub fn folder_sizes(&self) -> bool {
        self.view.folder_sizes
    }

    /// Chooses whether folders' sizes are counted.
    pub fn set_folder_sizes(&mut self, on: bool) {
        self.view.folder_sizes = on;
        self.version = VERSION;
    }

    /// How dates and sizes are written.
    pub fn formats(&self) -> (Dates, Units) {
        (self.view.dates, self.view.sizes)
    }

    /// Chooses how dates and sizes are written.
    pub fn set_formats(&mut self, dates: Dates, sizes: Units) {
        self.view.dates = dates;
        self.view.sizes = sizes;
        self.version = VERSION;
    }

    /// Picture previews.
    pub fn previews(&self) -> Previews {
        Previews {
            shown: self.view.thumbnails,
            limit_mb: self.view.thumbnail_limit_mb,
        }
    }

    /// Chooses picture previews.
    pub fn set_previews(&mut self, previews: Previews) {
        self.view.thumbnails = previews.shown;
        self.view.thumbnail_limit_mb = previews.limit_mb.max(1);
        self.version = VERSION;
    }

    /// Whether to show the side preview and its preferred width in points.
    pub fn preview_panel(&self) -> (bool, u32) {
        (self.view.preview_panel, self.view.preview_panel_width)
    }

    /// Chooses whether the side preview is open when there is space.
    pub fn set_preview_panel(&mut self, shown: bool) {
        self.view.preview_panel = shown;
        self.version = VERSION;
    }

    /// Saves the preferred width of the side preview.
    pub fn set_preview_panel_width(&mut self, width: u32) {
        self.view.preview_panel_width = preview_width(width);
        self.version = VERSION;
    }

    /// Puts the Views page back as it was before anything was chosen.
    pub fn reset_views(&mut self) {
        self.view = View::default();
        self.version = VERSION;
    }

    /// What Rustphin shows when it starts without folders to open, and the
    /// chosen folder as a session location.
    pub fn start(&self) -> (Start, Option<&str>) {
        (self.general.start, self.general.start_folder.as_deref())
    }

    /// Sets what Rustphin shows at start; `folder` is kept when `None`.
    pub fn set_start(&mut self, start: Start, folder: Option<String>) {
        self.general.start = start;
        if folder.is_some() {
            self.general.start_folder = folder;
        }
        self.version = VERSION;
    }

    /// Where folders other applications ask for are shown.
    pub fn shown_folders(&self) -> ShownIn {
        self.general.shown_folders
    }

    /// Sets where folders other applications ask for are shown.
    pub fn set_shown_folders(&mut self, shown: ShownIn) {
        self.general.shown_folders = shown;
        self.version = VERSION;
    }

    /// The terminal command chosen here, if any.
    pub fn terminal(&self) -> Option<&str> {
        self.general.terminal.as_deref()
    }

    /// Chooses a terminal command; empty words go back to KDE's terminal.
    pub fn set_terminal(&mut self, command: &str) {
        let command = command.trim();
        self.general.terminal = (!command.is_empty()).then(|| command.to_owned());
        self.version = VERSION;
    }

    /// Whether Rustphin keeps running after its last window closes.
    pub fn keep_running(&self) -> bool {
        self.general.keep_running.unwrap_or(true)
    }

    /// Chooses whether Rustphin keeps running without windows.
    pub fn set_keep_running(&mut self, keep: bool) {
        self.general.keep_running = Some(keep);
        self.version = VERSION;
    }

    /// Whether Rustphin starts without a window at login. Only meaningful
    /// while it keeps running.
    pub fn start_at_login(&self) -> bool {
        self.general.start_at_login && self.keep_running()
    }

    /// Chooses whether Rustphin starts at login.
    pub fn set_start_at_login(&mut self, start: bool) {
        self.general.start_at_login = start;
        self.version = VERSION;
    }

    /// How files open, when chosen here; `None` follows KDE.
    pub fn click(&self) -> Option<Click> {
        self.general.click
    }

    /// Chooses how files open; `None` follows KDE.
    pub fn set_click(&mut self, click: Option<Click>) {
        self.general.click = click;
        self.version = VERSION;
    }

    /// Glass or opaque.
    pub fn look(&self) -> Look {
        self.appearance.look
    }

    /// Who draws the title bar.
    pub fn title_bar(&self) -> TitleBar {
        self.appearance.title_bar
    }

    /// The interface's text size.
    pub fn text_size(&self) -> TextSize {
        self.appearance.text_size
    }

    /// How the window animates.
    pub fn animations(&self) -> crate::motion::Animations {
        self.appearance.animations
    }

    /// The animations' speed under *Full*, in percent, within the slider's
    /// range.
    pub fn animation_speed(&self) -> u32 {
        crate::motion::clamp_speed(self.appearance.animation_speed)
    }

    /// Chooses how the window animates and how fast.
    pub fn set_animations(&mut self, animations: crate::motion::Animations, speed: u32) {
        self.appearance.animations = animations;
        self.appearance.animation_speed = crate::motion::clamp_speed(speed);
        self.version = VERSION;
    }

    /// Hidden entries' opacity, in percent, always readable.
    pub fn hidden_opacity(&self) -> u32 {
        clamp_hidden(self.appearance.hidden_opacity)
    }

    /// Chooses the Appearance page's values; the opacity is kept readable.
    pub fn set_appearance(
        &mut self,
        look: Look,
        title_bar: TitleBar,
        text_size: TextSize,
        hidden_opacity: u32,
    ) {
        self.appearance = Appearance {
            look,
            title_bar,
            text_size,
            hidden_opacity: clamp_hidden(hidden_opacity),
            ..self.appearance
        };
        self.version = VERSION;
    }

    /// The toolbar's items.
    pub fn toolbar(&self) -> crate::toolbar_items::Toolbar {
        crate::toolbar_items::Toolbar::from_ids(&self.toolbar.items, &self.toolbar.words)
    }

    /// Chooses the toolbar's items; today's toolbar is saved as nothing.
    pub fn set_toolbar(&mut self, toolbar: &crate::toolbar_items::Toolbar) {
        self.toolbar = if *toolbar == crate::toolbar_items::Toolbar::default() {
            ToolbarSaved::default()
        } else {
            let (items, words) = toolbar.to_ids();
            ToolbarSaved { items, words }
        };
        self.version = VERSION;
    }

    /// Puts the Toolbar page back as it was before anything was chosen.
    pub fn reset_toolbar(&mut self) {
        self.toolbar = ToolbarSaved::default();
        self.version = VERSION;
    }

    /// The service menus' actions switched off, by their ids.
    pub fn hidden_services(&self) -> &[String] {
        &self.context_menu.hidden
    }

    /// Switches the service menus' action `id` on (`shown`) or off.
    pub fn set_service_shown(&mut self, id: &str, shown: bool) {
        self.context_menu.hidden.retain(|hidden| hidden != id);
        if !shown {
            self.context_menu.hidden.push(id.to_owned());
            self.context_menu.hidden.sort();
        }
        self.version = VERSION;
    }

    /// Every service menu's action on again.
    pub fn reset_context_menu(&mut self) {
        self.context_menu = ContextMenuSaved::default();
        self.version = VERSION;
    }

    /// The user's own keys by command id, empty for no key.
    pub fn shortcuts(&self) -> &BTreeMap<String, String> {
        &self.shortcuts
    }

    /// Gives the command `id` the key `sequence`, empty for none, or with
    /// `None` its keys of the table again.
    pub fn set_shortcut(&mut self, id: &str, sequence: Option<String>) {
        match sequence {
            Some(sequence) => self.shortcuts.insert(id.to_owned(), sequence),
            None => self.shortcuts.remove(id),
        };
        self.version = VERSION;
    }

    /// Every command's keys of the table again.
    pub fn reset_shortcuts(&mut self) {
        self.shortcuts.clear();
        self.version = VERSION;
    }

    /// The places panel's choices.
    pub fn places(&self) -> PlacesChoice {
        PlacesChoice {
            devices: self.places.devices,
            remote: self.places.remote,
            show_hidden: self.places.show_hidden,
            width: clamp_width(self.places.width),
            drive_style: self.places.drive_style,
        }
    }

    /// Chooses the places panel's look; the width is kept in bounds.
    pub fn set_places(&mut self, choice: PlacesChoice) {
        self.places = Places {
            devices: choice.devices,
            remote: choice.remote,
            show_hidden: choice.show_hidden,
            width: clamp_width(choice.width),
            drive_style: choice.drive_style,
        };
        self.version = VERSION;
    }

    /// Puts the Places page back as it was before anything was chosen.
    pub fn reset_places(&mut self) {
        self.places = Places::default();
        self.version = VERSION;
    }

    /// What Rustphin asks before doing.
    pub fn confirmations(&self) -> Confirmations {
        Confirmations {
            trash: self.confirm.trash,
            empty_trash: self.confirm.empty_trash,
            programs: self.confirm.programs,
            close_tabs: self.confirm.close_tabs,
        }
    }

    /// Chooses what Rustphin asks before doing.
    pub fn set_confirmations(&mut self, confirmations: Confirmations) {
        self.confirm = Confirm {
            trash: confirmations.trash,
            empty_trash: confirmations.empty_trash,
            programs: confirmations.programs,
            close_tabs: confirmations.close_tabs,
        };
        self.version = VERSION;
    }

    /// Puts the Confirmations page back as it was before anything was chosen.
    pub fn reset_confirmations(&mut self) {
        self.confirm = Confirm::default();
        self.version = VERSION;
    }

    /// Puts the Appearance page back as it was before anything was chosen.
    pub fn reset_appearance(&mut self) {
        self.appearance = Appearance::default();
        self.version = VERSION;
    }

    /// Puts the General page back as it was before anything was chosen.
    pub fn reset_general(&mut self) {
        self.general = General::default();
        self.version = VERSION;
    }

    /// Reads settings from TOML text, falling back to the defaults for the
    /// whole file if it cannot be parsed. Tests only: the application reads
    /// through [`Self::read`], which keeps a file it cannot use.
    #[cfg(test)]
    pub fn parse(text: &str) -> Self {
        toml::from_str::<Self>(text)
            .map(Self::upgraded)
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "ignoring unreadable settings");
                Self::default()
            })
    }

    /// Brings values saved by an older format to today's meaning once, as
    /// the file is read, so a later change of anything else cannot strand
    /// them: a version 1 zoom (five levels) becomes the seven-level one with
    /// the same icon size.
    fn upgraded(mut self) -> Self {
        if self.version < 2 {
            self.view.zoom = ZOOM_FROM_VERSION_1[self.view.zoom.min(ZOOM_FROM_VERSION_1.len() - 1)];
            self.version = 2;
        }
        self
    }

    /// Reads the saved file, `None` when there is none, as far as it can
    /// be: the defaults stand in for a file that cannot be used, and the
    /// issue says why the file must be kept as it is (W-140).
    pub fn read(saved: std::io::Result<Option<String>>) -> (Self, Option<FileIssue>) {
        let decoded = saved_file::decode(saved, VERSION);
        (
            decoded.value.map(Self::upgraded).unwrap_or_default(),
            decoded.issue,
        )
    }

    /// The settings in `text` (the saved file, in this build's format)
    /// that were not taken as written: a value this build does not know,
    /// which stands at its default, or one clamped into range. Named by
    /// their path, as `appearance.animations`; they are replaced by what
    /// is used the next time the settings are saved.
    pub fn not_understood(text: &str) -> Vec<String> {
        let Ok(written) = toml::from_str::<toml::Table>(text) else {
            return Vec::new();
        };
        let (settings, issue) = Self::read(Ok(Some(text.to_owned())));
        if issue.is_some()
            || written.get("version").and_then(toml::Value::as_integer) != Some(i64::from(VERSION))
        {
            return Vec::new();
        }
        let Ok(kept) = toml::from_str::<toml::Table>(&settings.to_toml()) else {
            return Vec::new();
        };
        let mut lost = Vec::new();
        differences("", &written, &kept, &mut lost);
        lost
    }

    /// The settings as TOML text.
    pub fn to_toml(&self) -> String {
        // Serialising plain booleans, integers and unit enums cannot fail; an
        // empty file would simply read back as the defaults.
        toml::to_string_pretty(self).unwrap_or_default()
    }

    /// Whether the file was written by a later version of Rustphin. Such a
    /// file is read as far as it is understood but must not be overwritten.
    pub fn is_from_newer_version(&self) -> bool {
        self.version > VERSION
    }

    /// The remembered view mode.
    pub fn mode(&self) -> ViewMode {
        match self.view.mode {
            Mode::Icons => ViewMode::Icons,
            Mode::Compact => ViewMode::Compact,
            Mode::Details => ViewMode::Details,
            Mode::Columns => ViewMode::Columns,
        }
    }

    /// The remembered zoom level, kept within the valid levels. A file
    /// from before the seven levels keeps its icon size.
    pub fn zoom(&self) -> usize {
        self.view.zoom.min(layout::ZOOM_LEVELS - 1)
    }

    /// The remembered ordering and filtering, with `details` set for the mode.
    pub fn options(&self) -> ViewOptions {
        ViewOptions {
            show_hidden: self.view.show_hidden,
            folders_first: self.view.folders_first,
            sort: match self.view.sort {
                Sort::Name => SortKey::Name,
                Sort::Size => SortKey::Size,
                Sort::Modified => SortKey::Modified,
                Sort::Type => SortKey::Type,
                Sort::Created => SortKey::Created,
                Sort::Accessed => SortKey::Accessed,
                Sort::Permissions => SortKey::Permissions,
                Sort::Owner => SortKey::Owner,
                Sort::Group => SortKey::Group,
            },
            descending: self.view.descending,
            details: self.mode() == ViewMode::Details,
            groups: self.view.groups,
        }
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn switched_off_service_actions_survive_a_restart() {
        let mut settings = Settings::default();
        settings.set_service_shown("b.desktop:go", false);
        settings.set_service_shown("a.desktop:go", false);
        settings.set_service_shown("b.desktop:go", false);
        let again = Settings::parse(&settings.to_toml());
        assert_eq!(again.hidden_services(), ["a.desktop:go", "b.desktop:go"]);
        settings.set_service_shown("a.desktop:go", true);
        assert_eq!(settings.hidden_services(), ["b.desktop:go"]);
        assert!(Settings::not_understood(&settings.to_toml()).is_empty());
    }

    #[test]
    fn glass_needs_the_look_the_run_and_the_desktop_to_agree() {
        let glass = Theme {
            glass: true,
            blur_missing: false,
        };
        let solid = Theme {
            glass: false,
            blur_missing: false,
        };
        let told = Theme {
            glass: false,
            blur_missing: true,
        };
        assert_eq!(Look::Glass.theme(false, true), glass);
        assert_eq!(Look::Glass.theme(false, false), told);
        // Switched off, by the setting or for the run: nothing to explain.
        assert_eq!(Look::Glass.theme(true, true), solid);
        assert_eq!(Look::Glass.theme(true, false), solid);
        assert_eq!(Look::Opaque.theme(false, true), solid);
        assert_eq!(Look::Opaque.theme(false, false), solid);
    }

    #[test]
    fn rustphin_keeps_running_by_default_and_starts_at_login_only_when_asked() {
        let fresh = Settings::default();
        assert!(fresh.keep_running());
        assert!(!fresh.start_at_login());
        let mut chosen = Settings::default();
        chosen.set_start_at_login(true);
        let read = Settings::parse(&chosen.to_toml());
        assert!(read.keep_running() && read.start_at_login());
        // Login start means nothing once Rustphin no longer keeps running.
        chosen.set_keep_running(false);
        let read = Settings::parse(&chosen.to_toml());
        assert!(!read.keep_running() && !read.start_at_login());
        // A damaged value keeps the default.
        let damaged = Settings::parse("version = 3\n[general]\nkeep_running = \"yes\"\n");
        assert!(damaged.keep_running());
    }
    use super::*;

    fn sample() -> Settings {
        Settings::new(
            ViewMode::Icons,
            3,
            ViewOptions {
                show_hidden: true,
                folders_first: false,
                sort: SortKey::Modified,
                descending: true,
                details: false,
                groups: true,
            },
        )
    }

    #[test]
    fn settings_survive_being_written_and_read_back() {
        let saved = sample();
        let loaded = Settings::parse(&saved.to_toml());
        assert_eq!(loaded, saved);
        assert_eq!(loaded.mode(), ViewMode::Icons);
        assert_eq!(loaded.zoom(), 3);
        assert_eq!(loaded.options().sort, SortKey::Modified);
        assert!(loaded.options().descending && loaded.options().show_hidden);
        assert!(!loaded.options().folders_first);
        assert!(loaded.options().groups);
    }

    #[test]
    fn the_file_uses_plain_readable_names() {
        let text = sample().to_toml();
        for line in [
            "version = 3",
            "[view]",
            "mode = \"icons\"",
            "sort = \"modified\"",
            "zoom = 3",
        ] {
            assert!(text.contains(line), "missing {line:?} in:\n{text}");
        }
    }

    #[test]
    fn an_empty_file_gives_the_defaults() {
        let settings = Settings::parse("");
        assert_eq!(settings.mode(), ViewMode::Details);
        assert_eq!(settings.zoom(), layout::DEFAULT_ZOOM);
        assert_eq!(
            settings.options(),
            ViewOptions {
                details: true,
                ..ViewOptions::default()
            }
        );
    }

    #[test]
    fn missing_keys_keep_their_defaults() {
        let settings = Settings::parse("[view]\nmode = \"compact\"\n");
        assert_eq!(settings.mode(), ViewMode::Compact);
        assert_eq!(settings.zoom(), layout::DEFAULT_ZOOM);
        assert!(settings.options().folders_first);
        assert!(!settings.options().details);
    }

    #[test]
    fn unknown_keys_are_ignored() {
        let settings = Settings::parse("future = true\n[view]\nzoom = 2\ncolour = \"teal\"\n");
        assert_eq!(settings.zoom(), 2);
    }

    #[test]
    fn damaged_files_and_wrong_values_fall_back_to_the_defaults() {
        for text in [
            "this is not toml [",
            "[view]\nmode = \"sideways\"\n",
            "[view]\nzoom = \"big\"\n",
            "[view]\nzoom = -1\n",
        ] {
            assert_eq!(Settings::parse(text), Settings::default(), "for {text:?}");
        }
    }

    #[test]
    fn setting_the_view_changes_only_the_view_and_writes_todays_version() {
        let mut settings = Settings::parse("version = 1\n[view]\nzoom = 3\n");
        settings.set_view(
            ViewMode::Compact,
            5,
            ViewOptions {
                show_hidden: true,
                ..ViewOptions::default()
            },
        );
        assert_eq!(settings.mode(), ViewMode::Compact);
        assert_eq!(settings.zoom(), 5);
        assert!(settings.options().show_hidden);
        assert!(settings.to_toml().contains("version = 3"));
    }

    #[test]
    fn a_zoom_saved_with_five_levels_keeps_its_icon_size() {
        let icon = |text: &str| ViewMode::Details.layout(Settings::parse(text).zoom()).icon;
        // Version 1 had 16, 20, 24, 32 and 48-pixel levels.
        let old: Vec<f32> = (0..5)
            .map(|zoom| icon(&format!("version = 1\n[view]\nzoom = {zoom}\n")))
            .collect();
        assert_eq!(old, [16., 20., 24., 32., 48.]);
        // Today's files are taken as they are.
        assert_eq!(icon("version = 2\n[view]\nzoom = 3\n"), 28.);
    }

    /// A version 1 file whose user then changes something else: the zoom
    /// keeps its icon size after the file is written as today's version.
    #[test]
    fn an_old_zoom_survives_a_change_of_anything_else() {
        let (mut settings, _) = Settings::read(Ok(Some("version = 1\n[view]\nzoom = 3\n".into())));
        settings.set_animations(crate::motion::Animations::Full, 100);
        let (again, _) = Settings::read(Ok(Some(settings.to_toml())));
        assert_eq!(ViewMode::Details.layout(again.zoom()).icon, 32.);
    }

    #[test]
    fn preview_panel_settings_survive_other_view_changes_and_a_restart() {
        let mut settings = Settings::parse("version = 3\n[view]\nzoom = 3\n");
        assert_eq!(settings.preview_panel(), (false, 280));
        settings.set_preview_panel(true);
        settings.set_preview_panel_width(300);
        settings.set_view(ViewMode::Icons, 1, ViewOptions::default());
        assert_eq!(
            Settings::parse(&settings.to_toml()).preview_panel(),
            (true, 300)
        );

        let invalid = Settings::parse(
            "version = 3\n[view]\npreview_panel = true\npreview_panel_width = 900\n",
        );
        assert_eq!(invalid.preview_panel(), (true, 384));
    }

    #[test]
    fn an_out_of_range_zoom_is_clamped() {
        assert_eq!(
            Settings::parse("[view]\nzoom = 99\n").zoom(),
            layout::ZOOM_LEVELS - 1
        );
    }

    #[test]
    fn a_file_from_a_newer_version_is_recognised() {
        assert!(Settings::parse("version = 4\n").is_from_newer_version());
        assert!(!sample().is_from_newer_version());
        assert!(!Settings::parse("").is_from_newer_version());
    }

    #[test]
    fn the_general_settings_survive_being_written_and_read_back() {
        let mut settings = sample();
        settings.set_start(Start::Folder, Some("/home/u/Work".to_owned()));
        settings.set_shown_folders(ShownIn::Window);
        settings.set_terminal("  kitty --single-instance ");
        settings.set_click(Some(Click::Single));
        let text = settings.to_toml();
        assert!(text.contains("[general]") && text.contains("start = \"folder\""));
        let loaded = Settings::parse(&text);
        assert_eq!(loaded, settings);
        assert_eq!(loaded.start(), (Start::Folder, Some("/home/u/Work")));
        assert_eq!(loaded.shown_folders(), ShownIn::Window);
        assert_eq!(loaded.terminal(), Some("kitty --single-instance"));
        assert_eq!(loaded.click(), Some(Click::Single));
    }

    #[test]
    fn a_value_this_build_does_not_know_falls_back_alone() {
        let settings = Settings::parse(
            "version = 3\n[general]\nstart = \"sideways\"\nshown_folders = \"window\"\nclick = 2\n[view]\nzoom = 4\n",
        );
        assert_eq!(settings.start().0, Start::Restore);
        assert_eq!(settings.shown_folders(), ShownIn::Window);
        assert_eq!(settings.click(), None);
        assert_eq!(settings.zoom(), 4);
    }

    #[test]
    fn choosing_no_terminal_or_resetting_the_page_goes_back_to_kdes() {
        let mut settings = sample();
        settings.set_terminal("foot");
        settings.set_terminal("   ");
        assert_eq!(settings.terminal(), None);
        settings.set_start(Start::Home, None);
        settings.set_click(Some(Click::Double));
        settings.reset_general();
        assert_eq!(settings.start(), (Start::Restore, None));
        assert_eq!(settings.click(), None);
        // The view is another page's.
        assert_eq!(settings.mode(), ViewMode::Icons);
        assert!(!settings.to_toml().contains("terminal"));
    }

    #[test]
    fn the_views_page_choices_survive_and_a_pane_does_not_undo_them() {
        let mut settings = sample();
        settings.set_per_folder(true);
        let chosen = Columns::from_ids(&["owner".to_owned(), "size".to_owned()]);
        settings.set_columns(&chosen);
        settings.set_formats(Dates::Relative, Units::Decimal);
        settings.set_folder_sizes(false);
        settings.set_previews(Previews {
            shown: false,
            limit_mb: 10,
        });
        // A pane telling its view keeps the page's other choices.
        settings.set_view(ViewMode::Compact, 1, ViewOptions::default());
        let loaded = Settings::parse(&settings.to_toml());
        assert_eq!(loaded, settings);
        assert!(loaded.per_folder());
        assert_eq!(loaded.columns(), chosen);
        assert_eq!(loaded.formats(), (Dates::Relative, Units::Decimal));
        assert!(!loaded.folder_sizes());
        assert_eq!(loaded.previews().limit_mb, 10);
        assert_eq!(loaded.mode(), ViewMode::Compact);
    }

    #[test]
    fn missing_or_strange_view_choices_take_their_defaults() {
        let old = Settings::parse("version = 2\n[view]\nmode = \"icons\"\n");
        assert!(!old.per_folder());
        assert_eq!(old.columns(), Columns::default());
        assert!(old.previews().shown);
        assert_eq!(old.previews().limit_mb, THUMBNAIL_LIMIT_MB);
        let odd = Settings::parse(
            "version = 3\n[view]\nmode = \"icons\"\ncolumn_size = \"no\"\nthumbnail_limit_mb = -4\ndates = \"lunar\"\n",
        );
        assert_eq!(odd.columns(), Columns::default());
        assert!(odd.folder_sizes(), "calculated unless switched off");
        assert_eq!(odd.previews().limit_mb, THUMBNAIL_LIMIT_MB);
        assert_eq!(odd.formats().0, Dates::Iso);
        assert_eq!(odd.mode(), ViewMode::Icons);
    }

    #[test]
    fn the_switches_saved_before_the_list_keep_their_choice() {
        let mut old = Settings::parse("version = 3\n[view]\ncolumn_modified = false\n");
        assert_eq!(old.columns().to_ids(), ["type", "size"]);
        // Saving anything else does not lose it.
        old.set_per_folder(true);
        let mut saved = Settings::parse(&old.to_toml());
        assert_eq!(saved.columns().to_ids(), ["type", "size"]);
        // A choice replaces them, the default and the name alone included.
        saved.set_columns(&Columns::default());
        assert!(
            !saved.to_toml().contains("columns ="),
            "{}",
            saved.to_toml()
        );
        assert_eq!(
            Settings::parse(&saved.to_toml()).columns(),
            Columns::default()
        );
        saved.set_columns(&Columns::from_ids(&[]));
        assert!(
            Settings::parse(&saved.to_toml())
                .columns()
                .shown()
                .is_empty()
        );
    }

    #[test]
    fn a_file_saved_before_the_list_raises_no_notice() {
        // As every build before W-188 wrote it.
        let old = "version = 3\n[view]\nmode = \"details\"\nzoom = 0\nsort = \"modified\"\n\
            column_size = true\ncolumn_modified = true\ncolumn_type = true\n";
        assert_eq!(Settings::not_understood(old), Vec::<String>::new());
        let off = old.replace("column_type = true", "column_type = false");
        assert_eq!(Settings::not_understood(&off), Vec::<String>::new());
        // As a build that knows the list writes it, read here and by one before.
        let mut settings = Settings::parse(old);
        settings.set_columns(&Columns::from_ids(&["owner".to_owned(), "size".to_owned()]));
        let saved = settings.to_toml();
        assert_eq!(Settings::not_understood(&saved), Vec::<String>::new());
        for switch in [
            "column_size = true",
            "column_modified = false",
            "column_type = false",
        ] {
            assert!(
                saved.contains(switch),
                "an older build reads {switch}: {saved}"
            );
        }
    }

    #[test]
    fn a_sort_by_an_added_column_is_saved_and_a_strange_one_costs_nothing_else() {
        for column in Column::ALL {
            let Some(sort) = column.sort() else {
                continue;
            };
            let options = ViewOptions {
                sort,
                ..ViewOptions::default()
            };
            let settings = Settings::new(ViewMode::Details, 3, options);
            assert_eq!(Settings::parse(&settings.to_toml()).options().sort, sort);
        }
        let odd = Settings::parse("version = 3\n[view]\nmode = \"icons\"\nsort = \"colour\"\n");
        assert_eq!(odd.mode(), ViewMode::Icons);
        assert_eq!(odd.options().sort, SortKey::Name);
    }

    #[test]
    fn previews_stop_at_their_limit_and_resetting_the_page_restores_them() {
        let previews = Previews {
            shown: true,
            limit_mb: 50,
        };
        assert_eq!(previews.limit_bytes(), 50_000_000);
        let mut settings = sample();
        settings.set_previews(Previews {
            shown: false,
            limit_mb: 0,
        });
        assert_eq!(settings.previews().limit_mb, 1);
        settings.set_start(Start::Home, None);
        settings.reset_views();
        assert!(settings.previews().shown);
        assert_eq!(settings.mode(), ViewMode::Details);
        // The General page is another page's.
        assert_eq!(settings.start().0, Start::Home);
    }

    #[test]
    fn appearance_survives_and_hidden_fading_stays_readable() {
        let mut settings = sample();
        settings.set_appearance(Look::Opaque, TitleBar::Kde, TextSize::Larger, 80);
        let loaded = Settings::parse(&settings.to_toml());
        assert_eq!(loaded, settings);
        assert_eq!(loaded.look(), Look::Opaque);
        assert_eq!(loaded.title_bar(), TitleBar::Kde);
        assert_eq!(loaded.text_size(), TextSize::Larger);
        assert_eq!(loaded.hidden_opacity(), 80);
        // Too faint to read is raised to the readable floor, in the file too.
        settings.set_appearance(Look::Glass, TitleBar::Rustphin, TextSize::Normal, 10);
        assert_eq!(
            settings.hidden_opacity(),
            crate::metrics::HIDDEN_OPACITY_MIN_PERCENT
        );
        let faint =
            Settings::parse("version = 3\n[appearance]\nhidden_opacity = 5\nlook = \"neon\"\n");
        assert_eq!(
            faint.hidden_opacity(),
            crate::metrics::HIDDEN_OPACITY_MIN_PERCENT
        );
        assert_eq!(faint.look(), Look::Glass);
        assert_eq!(Settings::default().hidden_opacity(), HIDDEN_OPACITY_PERCENT);
        settings.reset_appearance();
        assert_eq!(settings.text_size(), TextSize::Normal);
        assert_eq!(TextSize::Larger.scale() * 12., 14.);
    }

    #[test]
    fn animations_survive_and_a_wild_speed_lands_on_the_slider() {
        use crate::motion::Animations;
        let mut settings = sample();
        assert_eq!(settings.animations(), Animations::FollowKde);
        assert_eq!(settings.animation_speed(), 100);
        settings.set_animations(Animations::Full, 150);
        let loaded = Settings::parse(&settings.to_toml());
        assert_eq!(loaded.animations(), Animations::Full);
        assert_eq!(loaded.animation_speed(), 150);
        settings.set_appearance(Look::Opaque, TitleBar::Kde, TextSize::Larger, 80);
        assert_eq!(
            settings.animations(),
            Animations::Full,
            "kept by the other choices"
        );
        let wild = Settings::parse(
            "version = 3\n[appearance]\nanimations = \"wobbly\"\nanimation_speed = 900\n",
        );
        assert_eq!(wild.animations(), Animations::FollowKde);
        assert_eq!(wild.animation_speed(), crate::motion::SPEED_MAX);
    }

    #[test]
    fn confirmations_default_to_todays_behaviour_and_survive() {
        let defaults = Settings::default().confirmations();
        assert_eq!(
            defaults,
            Confirmations {
                trash: false,
                empty_trash: true,
                programs: Programs::Ask,
                close_tabs: false,
            }
        );
        let mut settings = sample();
        let chosen = Confirmations {
            trash: true,
            empty_trash: false,
            programs: Programs::Open,
            close_tabs: true,
        };
        settings.set_confirmations(chosen);
        assert_eq!(Settings::parse(&settings.to_toml()).confirmations(), chosen);
        let odd = Settings::parse(
            "version = 3\n[confirm]\nempty_trash = 3\nprograms = \"always\"\ntrash = true\n",
        );
        assert!(
            odd.confirmations().empty_trash,
            "a strange value keeps asking"
        );
        assert_eq!(odd.confirmations().programs, Programs::Ask);
        assert!(odd.confirmations().trash);
        settings.reset_confirmations();
        assert_eq!(settings.confirmations(), defaults);
    }

    #[test]
    fn the_places_panel_choices_survive_and_its_width_stays_in_bounds() {
        let defaults = Settings::default().places();
        assert!(defaults.devices && defaults.remote && !defaults.show_hidden);
        assert_eq!(defaults.width, 240);
        // The drives are drawn as bars until another style is chosen (W-159).
        assert_eq!(defaults.drive_style, DriveStyle::Bars);
        let mut settings = sample();
        settings.set_places(PlacesChoice {
            devices: false,
            remote: true,
            show_hidden: true,
            width: 301,
            drive_style: DriveStyle::Rings,
        });
        let loaded = Settings::parse(&settings.to_toml()).places();
        assert!(!loaded.devices && loaded.show_hidden);
        assert_eq!(loaded.drive_style, DriveStyle::Rings);
        assert_eq!(loaded.width, 300, "on the 4-pixel grid");
        settings.set_places(PlacesChoice {
            width: 1000,
            ..loaded
        });
        assert_eq!(settings.places().width, 360);
        let narrow = Settings::parse("version = 3\n[places]\nwidth = 12\nremote = \"x\"\n");
        assert_eq!(narrow.places().width, 200);
        assert!(narrow.places().remote);
        // A style this build does not know is read as bars, the rest kept.
        let unknown =
            Settings::parse("version = 3\n[places]\ndrive_style = \"tiles\"\nwidth = 280\n");
        assert_eq!(unknown.places().drive_style, DriveStyle::Bars);
        assert_eq!(unknown.places().width, 280);
        settings.reset_places();
        assert_eq!(settings.places(), defaults);
    }

    #[test]
    fn a_chosen_toolbar_survives_and_todays_is_not_written_out() {
        use crate::toolbar_items::{Item, Toolbar};
        let mut settings = sample();
        assert_eq!(settings.toolbar(), Toolbar::default());
        let mut toolbar = Toolbar::default();
        toolbar.add(Item::Command("Edit: Copy location".to_owned()), None);
        toolbar.set_words(2, true);
        settings.set_toolbar(&toolbar);
        let loaded = Settings::parse(&settings.to_toml());
        assert_eq!(loaded.toolbar(), toolbar);
        settings.set_toolbar(&Toolbar::default());
        assert!(!settings.to_toml().contains("[toolbar]\nitems"));
        settings.set_toolbar(&toolbar);
        settings.reset_toolbar();
        assert_eq!(settings.toolbar(), Toolbar::default());
    }
}
