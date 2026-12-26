//! The numeric design tokens of docs/DESIGN.md: spacing, sizes and the type
//! scale, in pixels. Colours stay with each toolkit's theme; these numbers
//! are shared so layout logic is computed the same way in every interface.

/// Spacing scale in pixels (4-pixel grid).
pub mod space {
    /// Hairline gaps inside a control.
    pub const XS: f32 = 4.;
    /// Gap between an icon and its label; padding inside rows.
    pub const SM: f32 = 8.;
    /// Padding inside bars and banners.
    pub const MD: f32 = 12.;
    /// Padding around the content area.
    pub const LG: f32 = 16.;
}

/// Fixed sizes in pixels.
pub mod size {
    /// Height of the column headings. Entry rows take their height from the
    /// view layout.
    pub const ROW: f32 = 28.;
    /// The gap between grid cells, split as half a gap around each cell.
    pub const CELL_GAP: f32 = 8.;
    /// Height of the rename field inside a row.
    pub const RENAME_FIELD: f32 = 28.;
    /// The drag chip.
    pub const DRAG_CHIP: f32 = 28.;
    /// Height of the toolbar across the window (`toolbar`).
    pub const TOOLBAR: f32 = 44.;
    /// Toolbar buttons, the location field and Actions: 36 pixels square or
    /// tall.
    pub const CONTROL: f32 = 36.;
    /// Height of the status line.
    pub const STATUS: f32 = 28.;
    /// Narrowest pane whose status line still shows the free space.
    pub const STATUS_FREE_SPACE_MIN: f32 = 600.;
    /// Below this pane width, a status line with a selection shows only it.
    pub const STATUS_SELECTION_ONLY_BELOW: f32 = 440.;
    /// Height of the filter bar above the status line.
    pub const FILTER_BAR: f32 = 40.;
    /// Height of the field in the filter bar, leaving room for its ring.
    pub const FILTER_FIELD: f32 = 32.;
    /// Widest the filter field grows.
    pub const FILTER_FIELD_MAX: f32 = 360.;
    /// Height of the tab strip.
    pub const TABS: f32 = 36.;
    /// Width of a tab.
    pub const TAB: f32 = 160.;
    /// The narrowest a tab gets when many share the strip.
    pub const TAB_MIN: f32 = 96.;
    /// Below this width only the active tab shows its close button.
    pub const TAB_CLOSE_SHOWN: f32 = 128.;
    /// A tab's close button.
    pub const TAB_CLOSE: f32 = 24.;
    /// Width of the new-tab button after the last tab.
    pub const TAB_ADD: f32 = 36.;
    /// Icons in toolbars and banners.
    pub const ICON: f32 = 16.;
    /// Sort arrows and other inline indicators.
    pub const ICON_SMALL: f32 = 12.;
    /// Width of the accent bar marking a selected row.
    pub const SELECTION_BAR: f32 = 2.;
    /// Width of the size column.
    pub const COLUMN_SIZE: f32 = 96.;
    /// The room names keep before a detail column leaves.
    pub const COLUMN_NAME_MIN: f32 = 200.;
    /// Width of a date column: modified, created, accessed.
    pub const COLUMN_DATE: f32 = 168.;
    /// Width of the permissions column.
    pub const COLUMN_PERMISSIONS: f32 = 112.;
    /// Width of the owner and group columns.
    pub const COLUMN_ACCOUNT: f32 = 120.;
    /// Width of the type column.
    pub const COLUMN_TYPE: f32 = 160.;
    /// Icons in empty and error states.
    pub const ICON_LARGE: f32 = 32.;
    /// Height of a drive card's row in the places panel: the card and the
    /// 4 px gap below it (W-148).
    pub const DEVICE_ROW: f32 = 60.;
    /// Height of a drive card (`device-card`): 8 px padding, the name line
    /// (16), 4, the usage bar (4), the last line (16), 8 px padding.
    pub const DEVICE_CARD: f32 = 56.;
    /// Height of a place row and of a section heading in the places panel.
    pub const PLACE_ROW: f32 = 28.;
    /// Height of a separator row in the places panel (W-152): a hairline
    /// in the middle of 12 px, tall enough to point at and drag.
    pub const PLACE_SEPARATOR: f32 = 12.;
    /// Place and device icons in the places panel.
    pub const PLACE_ICON: f32 = 16.;
    /// Small icon buttons: New group, close in a bar.
    pub const SMALL_BUTTON: f32 = 28.;
    /// Widest line of text under a state's heading.
    pub const STATE_TEXT_MAX: f32 = 440.;
    /// A checkbox and its label, as one row (`checkbox-row`).
    pub const CHECK_ROW: f32 = 28.;
    /// Height of a usage bar under a volume's name.
    pub const USAGE: f32 = 4.;
    /// A drive's row in the rings style (W-159): two lines beside a ring.
    pub const DRIVE_RING_ROW: f32 = 48.;
    /// The ring around a drive's icon in the rings style.
    pub const PLACE_RING: f32 = 32.;
    /// The width of that ring's stroke.
    pub const PLACE_RING_STROKE: f32 = 3.;
    /// The small bar of a drive in the compact style.
    pub const COMPACT_BAR: f32 = 48.;
    /// The room kept for a drive's percentage in the compact style.
    pub const COMPACT_PERCENT: f32 = 32.;
    /// Eject and Mount on a drive's row.
    pub const DRIVE_BUTTON: f32 = 24.;
    /// Diameter of the ring of used and free space in a drive's Properties
    /// (W-153).
    pub const DRIVE_RING: f32 = 112.;
    /// Width of that ring's stroke.
    pub const DRIVE_RING_STROKE: f32 = 12.;
    /// Side of a colour swatch in the ring's legend.
    pub const SWATCH: f32 = 12.;
    /// Width of the places panel, by default.
    pub const SIDEBAR: f32 = 240.;
    /// The narrowest the location field is drawn before toolbar items
    /// leave (W-106f).
    pub const TOOLBAR_LOCATION_MIN: f32 = 280.;
    /// The narrowest the places panel can be made (Settings, Places).
    pub const SIDEBAR_MIN: f32 = 200.;
    /// The widest the places panel can be made.
    pub const SIDEBAR_MAX: f32 = 360.;
    /// The strip at the places panel's right edge that drags its width.
    pub const SIDEBAR_GRIP: f32 = 4.;
    /// Width of a context menu and of its application list.
    pub const MENU: f32 = 240.;
    /// Properties' thumbnail: a 3:2 picture fitted in 96 × 64 pixels.
    pub const PROPERTIES_THUMB_WIDTH: f32 = 96.;
    /// Height of Properties' thumbnail.
    pub const PROPERTIES_THUMB_HEIGHT: f32 = 64.;
    /// The type icon in Properties' header when there is no thumbnail.
    pub const ICON_HEADER: f32 = 48.;
    /// Width of the label column of Properties' facts.
    pub const PROPERTIES_LABEL: f32 = 128.;
    /// Width of the label column beside a dialog fact.
    pub const FACT_LABEL: f32 = 72.;
    /// A hairline divider, such as a menu separator.
    pub const HAIRLINE: f32 = 1.;
    /// Height of a menu item.
    pub const MENU_ROW: f32 = 32.;
    /// Tallest a menu-like list inside a dialog grows before it scrolls:
    /// twelve rows. Context menus grow with the window (W-193).
    pub const MENU_VISIBLE: f32 = 384.;
    /// Width of a dialog.
    pub const DIALOG: f32 = 480.;
    /// The quick preview's least height, where 80% of the window is less.
    pub const PREVIEW_MIN_HEIGHT: f32 = 304.;
    /// A line of the quick preview's text.
    pub const PREVIEW_LINE: f32 = 20.;
    /// The quick preview's line numbers: six figures.
    pub const PREVIEW_NUMBER: f32 = 48.;
    /// Preferred width of the optional preview panel.
    pub const PREVIEW_PANEL: f32 = 280.;
    /// Narrowest width of the preview panel.
    pub const PREVIEW_PANEL_MIN: f32 = 224.;
    /// Widest width of the preview panel.
    pub const PREVIEW_PANEL_MAX: f32 = 384.;
    /// The divider's hit target.
    pub const PREVIEW_PANEL_GRIP: f32 = 12.;
    /// How far one key press moves the divider.
    pub const PREVIEW_PANEL_STEP: f32 = 16.;
    /// Width to keep for one file view.
    pub const PREVIEW_FILE_VIEW: f32 = 360.;
    /// A column of the Columns view beside the pane's folder (W-245).
    pub const MILLER_COLUMN: f32 = 240.;
    /// The column of the pane's own folder in the Columns view.
    pub const MILLER_ACTIVE: f32 = 280.;
    /// A group's heading in the Icons view; in Details it has a row's height.
    pub const GROUP_HEADING: f32 = 32.;
    /// A narrower window opens the places panel as a drawer (W-243).
    pub const PLACES_DOCK_MIN: f32 = 640.;
    /// Width to keep for both file views in a split.
    pub const PREVIEW_SPLIT_VIEW: f32 = 640.;
    /// One icon of the icon picker, pointer target and all (W-209).
    pub const ICON_CHOICE: f32 = 36.;
    /// The icon picker's grid, which scrolls beyond it.
    pub const ICON_PICKER_GRID: f32 = 384.;
    /// Width of the Compress to… dialog.
    pub const COMPRESS_DIALOG: f32 = 560.;
    /// Width of Disk Usage, which holds a map (W-276).
    pub const USAGE_DIALOG: f32 = 800.;
    /// Height of Disk Usage.
    pub const USAGE_DIALOG_HEIGHT: f32 = 560.;
    /// Width of the bar that shows an entry's part of the space.
    pub const USAGE_BAR: f32 = 120.;
    /// Below this dialog width the ranking leaves those bars out.
    pub const USAGE_BAR_FROM: f32 = 560.;
    /// Width of a percentage in the ranking.
    pub const USAGE_PERCENT: f32 = 48.;
    /// Width of the batch-rename dialog, which has a two-column preview.
    pub const RENAME_DIALOG: f32 = 640.;
    /// Maximum width of the command palette.
    pub const PALETTE: f32 = 640.;
    /// Height of a command result, including its second line.
    pub const PALETTE_ROW: f32 = 52.;
    /// Height of the palette's search field.
    pub const PALETTE_FIELD: f32 = 40.;
    /// Height of a progress bar.
    pub const PROGRESS: f32 = 6.;
    /// Narrowest a progress bar gets in the activity line.
    pub const PROGRESS_MIN: f32 = 80.;
    /// Height of a transfer card's speed graph.
    pub const SPEED_GRAPH: f32 = 48.;
    /// Height of an activity or result line under the panes.
    pub const LINE: f32 = 44.;
    /// Height of a text button in lines and dialogs.
    pub const BUTTON: f32 = 32.;
    /// Height of a dialog's title row.
    pub const DIALOG_TITLE: f32 = 48.;
    /// The Settings window's width when it opens (W-106, W-155, W-157).
    pub const SETTINGS_WIDTH: f32 = 800.;
    /// The Settings window's height when it opens.
    pub const SETTINGS_HEIGHT: f32 = 576.;
    /// The Settings window's least width (W-157), as the main window's.
    pub const SETTINGS_MIN_WIDTH: f32 = 480.;
    /// The Settings window's least height.
    pub const SETTINGS_MIN_HEIGHT: f32 = 360.;
    /// Its page list on the left.
    pub const SETTINGS_NAV: f32 = 216.;
    /// The Properties window's width when it opens (W-170, D-041).
    pub const PROPERTIES_WIDTH: f32 = 560.;
    /// The Properties window's height when it opens.
    pub const PROPERTIES_HEIGHT: f32 = 680.;
    /// The Properties window's least width.
    pub const PROPERTIES_MIN_WIDTH: f32 = 440.;
    /// The Properties window's least height.
    pub const PROPERTIES_MIN_HEIGHT: f32 = 480.;
    /// The label column of a Properties row.
    pub const PROPERTIES_ROW_LABEL: f32 = 120.;
    /// The search field in its title row.
    pub const SETTINGS_SEARCH: f32 = 240.;
    /// Below this window width the page list becomes a row of tabs.
    pub const SETTINGS_NARROW: f32 = 720.;
    /// A row of the page list, and of the lists on the Toolbar page.
    pub const SETTING_ROW: f32 = 32.;
    /// The least height of a setting in a section's panel.
    pub const SETTING_LINE: f32 = 48.;
    /// A control in a setting's row: segments, drop-downs, chips, small
    /// buttons.
    pub const SETTING_CONTROL: f32 = 28.;
    /// The width of a drop-down in Settings.
    pub const SETTING_SELECT: f32 = 216.;
    /// A key cap on the Shortcuts page.
    pub const KEY_CAP: f32 = 20.;
    /// The widest a text field in Settings is drawn.
    pub const SETTING_FIELD: f32 = 360.;
    /// A switch's track: its width.
    pub const SWITCH_WIDTH: f32 = 36.;
    /// A switch's track: its height.
    pub const SWITCH_HEIGHT: f32 = 20.;
    /// A slider's track in Settings.
    pub const SLIDER: f32 = 160.;
    /// The least width and height a control can be hit at (WCAG 2.5.8).
    pub const TARGET_MIN: f32 = 24.;
    /// The box beside a slider that shows its value.
    pub const SLIDER_VALUE: f32 = 64.;
    /// The drawing of a window in each look on the Appearance page.
    pub const LOOK_TILE: f32 = 64.;
    /// The height of the lists of the Toolbar page.
    pub const SETTINGS_LIST: f32 = 224.;
    /// The logo on the About page.
    pub const ABOUT_LOGO: f32 = 64.;
    /// Corner radius of controls and rows (`rounded.md`), drawn as a
    /// squircle (D-053).
    pub const RADIUS: f32 = 8.;
    /// Corner radius of floating surfaces, cards and panels (`rounded.lg`).
    pub const RADIUS_LG: f32 = 12.;
    /// Corner radius of marks of 16 px or less, such as check boxes and
    /// swatches (`rounded.sm`), so they stay square rather than round.
    pub const RADIUS_SM: f32 = 4.;
    /// Height of the window's own title bar (`title-bar`).
    pub const TITLE_BAR: f32 = 36.;
    /// Width of a Minimise, Maximise or Close button (`window-button`).
    pub const WINDOW_BUTTON: f32 = 44.;
    /// Thickness of the bands along the window's edges that resize it.
    pub const RESIZE_EDGE: f32 = 4.;
    /// The icon of a palette result (`palette-result`).
    pub const PALETTE_ICON: f32 = 20.;
    /// Height of the blur status line (`blur-status`).
    pub const BLUR_STATUS: f32 = 32.;
    /// The bar under the toolbar while acting as administrator.
    pub const ADMIN_BAR: f32 = 36.;
    /// A split pane's path bar (`path-bar`).
    pub const PATH_BAR: f32 = 28.;
    /// A plain toolbar button and the view-mode segments (`toolbar-button`).
    pub const TOOL_BUTTON: f32 = 32.;
    /// A toolbar button that opens a menu: its icon and a chevron.
    pub const TOOL_MENU_BUTTON: f32 = 48.;
    /// Thickness of a scrollbar's thumb (W-218: 8 until the maintainer
    /// asked for thinner).
    pub const SCROLLBAR: f32 = 4.;
    /// A scrollbar's thumb under the pointer or held: wider, to grab.
    pub const SCROLLBAR_HOVER: f32 = 8.;
    /// Gap between a scrollbar's thumb and the edge it runs along.
    /// Clear of the window's [`RESIZE_EDGE`](Self::RESIZE_EDGE), which
    /// would take a press on a thumb under it (W-218).
    pub const SCROLLBAR_INSET: f32 = 4.;
}

/// Type scale in pixels (D-026).
pub mod text {
    /// Interface and file-name text (`body-md`, `body-sm`).
    pub const FAMILY_BODY: &str = "Inter";
    /// Sizes, dates, paths and counts (`data-md`, `data-sm`).
    pub const FAMILY_DATA: &str = "JetBrains Mono";
    /// Headings in empty and error states (`headline-sm`).
    pub const FAMILY_HEADING: &str = "Space Grotesk";
    /// Data cells (`data-md`).
    pub const DATA: f32 = 11.;
    /// Secondary information: status line, captions.
    pub const SMALL: f32 = 11.;
    /// Body text and list rows.
    pub const BODY: f32 = 12.;
    /// Short capital labels such as OWNER (`label-sm`).
    pub const LABEL: f32 = 10.;
    /// File and place names (`body-lg`).
    pub const NAME: f32 = 12.;
    /// Headings of empty, loading and error states (`headline-md`).
    pub const TITLE: f32 = 15.;
    /// Panel and dialog titles (`headline-sm`).
    pub const HEADING: f32 = 15.;
    /// Line height of `headline-sm`.
    pub const HEADING_LINE: f32 = 20.;
    /// Line height of `headline-md`.
    pub const TITLE_LINE: f32 = 20.;
    /// Line height for body text.
    pub const LINE: f32 = 16.;
}

/// The faintest hidden entries may be drawn when chosen in Settings,
/// Appearance (W-106d): the lowest opacity, in whole percent, at which
/// their names still reach WCAG AA in both themes (tested below).
pub const HIDDEN_OPACITY_MIN_PERCENT: u32 = 60;
