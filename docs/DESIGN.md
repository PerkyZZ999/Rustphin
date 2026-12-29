---
version: alpha
name: Rustphin Obsidian
description: A compact obsidian workspace for Rustphin on KDE Plasma. Continuous corners, inset navigation, a quiet toolbar and solid floating surfaces keep file names in focus. See Implementation status for differences from the release.
colors:
  # Surfaces over the compositor-blurred desktop (glass mode). Stacked: window, then chrome or content.
  window-glass: "rgba(18, 18, 18, 0.80)"
  chrome-glass: "rgba(26, 26, 26, 0.50)"
  chrome-raised-glass: "rgba(34, 34, 34, 0.55)"
  content-glass: "rgba(13, 13, 13, 0.62)"
  # Solid replacements when blur is unavailable or switched off (opaque mode).
  window-solid: "#121212"
  chrome-solid: "#1A1A1A"
  chrome-raised-solid: "#222222"
  content-solid: "#0D0D0D"
  # Menus, palette, dialogs: always solid.
  surface-raised: "#1D1D1D"
  surface-panel: "#262626"
  scrim: "rgba(0, 0, 0, 0.60)"
  # Text.
  text: "#E0E0E0"
  text-muted: "#B3B3B3"
  text-disabled: "#808080"
  # Royal blue (#305CDE, D-054), the one accent: default buttons, outlines and glows.
  primary: "#305CDE"
  primary-hover: "#214DCF"
  on-primary: "#FFFFFF"
  primary-bright: "#829DEB"
  progress: "#829DEB"
  border-accent: "rgba(48, 92, 222, 0.55)"
  glow: "rgba(48, 92, 222, 0.20)"
  # Neutral states: selection, the current entry, pressed controls.
  selection: "#333333"
  selection-hover: "#3D3D3D"
  # The selection shine at its brightest (W-197, D-048).
  selection-shine: "#4D4D4D"
  on-selection: "#F5F5F5"
  current: "#2A2A2A"
  hover: "rgba(255, 255, 255, 0.06)"
  # Status signals.
  tertiary: "#10B981"
  error: "#FF9B9B"
  error-surface: "#3A1F22"
  error-border: "rgba(255, 155, 155, 0.45)"
  destructive: "#C42F2F"
  destructive-hover: "#AB2929"
  # Lines and tracks.
  border: "rgba(255, 255, 255, 0.07)"
  border-strong: "rgba(255, 255, 255, 0.14)"
  track: "#333333"
typography:
  headline-md:
    fontFamily: Space Grotesk
    fontSize: 15px
    fontWeight: 600
    lineHeight: 20px
  headline-sm:
    fontFamily: Space Grotesk
    fontSize: 15px
    fontWeight: 600
    lineHeight: 20px
  body-lg:
    fontFamily: Inter
    fontSize: 12px
    fontWeight: 400
    lineHeight: 16px
  body-md:
    fontFamily: Inter
    fontSize: 12px
    fontWeight: 400
    lineHeight: 16px
  body-sm:
    fontFamily: Inter
    fontSize: 11px
    fontWeight: 400
    lineHeight: 16px
  data-md:
    fontFamily: JetBrains Mono
    fontSize: 11px
    fontWeight: 400
    lineHeight: 16px
  data-sm:
    fontFamily: JetBrains Mono
    fontSize: 11px
    fontWeight: 400
    lineHeight: 16px
  body-md-strong:
    fontFamily: Inter
    fontSize: 12px
    fontWeight: 600
    lineHeight: 16px
  label-sm:
    fontFamily: Inter
    fontSize: 10px
    fontWeight: 400
rounded:
  sm: 4px
  md: 8px
  lg: 12px
motion:
  instant: "100ms"
  snap: "200ms"
  settle: "300ms"
  reflow: "400ms"
  confirm: "250ms bounce 0.15"
  shine: "800ms"
  stagger: "12ms, at most 8 items"
  exit: "0.75 of the entry"
spacing:
  xs: 4px
  sm: 8px
  md: 12px
  lg: 16px
components:
  window-surface:
    backgroundColor: "{colors.window-solid}"
  window-surface-glass:
    backgroundColor: "{colors.window-glass}"
  content-pane:
    backgroundColor: "{colors.content-solid}"
  content-pane-glass:
    backgroundColor: "{colors.content-glass}"
  chrome-glass-surface:
    backgroundColor: "{colors.chrome-glass}"
  window-line-glass:
    backgroundColor: "{colors.chrome-raised-glass}"
  modal-scrim:
    backgroundColor: "{colors.scrim}"
  title-bar:
    backgroundColor: "{colors.chrome-solid}"
    textColor: "{colors.text-muted}"
    typography: "{typography.body-md}"
    height: 36px
  window-button:
    textColor: "{colors.text}"
    width: 44px
    height: 36px
  tab-strip:
    backgroundColor: "{colors.chrome-raised-solid}"
    height: 36px
  tab:
    textColor: "{colors.text-muted}"
    typography: "{typography.body-md}"
    padding: "{spacing.md}"
    width: 160px
  tab-narrowest:
    width: 96px
  tab-active:
    rounded: "{rounded.md}"
    typography: "{typography.body-md-strong}"
    backgroundColor: "{colors.content-solid}"
    textColor: "{colors.text}"
  tab-close:
    textColor: "{colors.text}"
    rounded: "{rounded.md}"
    size: 24px
  tab-add:
    textColor: "{colors.text}"
    width: 36px
  toolbar:
    backgroundColor: "{colors.chrome-solid}"
    height: 44px
    padding: "{spacing.sm}"
  toolbar-button:
    textColor: "{colors.text-muted}"
    rounded: "{rounded.md}"
    size: 32px
  toolbar-menu-button:
    textColor: "{colors.text-muted}"
    rounded: "{rounded.md}"
    width: 48px
    height: 32px
  toolbar-toggle-on:
    backgroundColor: "{colors.selection}"
    textColor: "{colors.text}"
  toolbar-button-hover:
    backgroundColor: "{colors.hover}"
  toolbar-button-disabled:
    textColor: "{colors.text-disabled}"
  toolbar-location-min:
    width: 280px
  location-field:
    backgroundColor: "{colors.content-solid}"
    textColor: "{colors.text}"
    typography: "{typography.data-md}"
    rounded: "{rounded.md}"
    height: 32px
    padding: "{spacing.sm}"
  path-bar:
    backgroundColor: "{colors.chrome-solid}"
    textColor: "{colors.text-muted}"
    typography: "{typography.data-md}"
    height: 28px
    padding: "{spacing.md}"
  path-bar-active:
    backgroundColor: "{colors.chrome-raised-solid}"
    textColor: "{colors.text}"
  admin-bar:
    backgroundColor: "{colors.error-surface}"
    textColor: "{colors.error}"
    typography: "{typography.body-md}"
    height: 36px
    padding: "{spacing.md}"
  banner-error:
    backgroundColor: "{colors.error-surface}"
    textColor: "{colors.text}"
    typography: "{typography.body-md}"
    height: 36px
    padding: "{spacing.md}"
  trash-banner:
    backgroundColor: "{colors.chrome-solid}"
    textColor: "{colors.text}"
    typography: "{typography.body-md}"
    padding: "{spacing.sm}"
  places-panel:
    backgroundColor: "{colors.chrome-solid}"
    width: 240px
  places-title:
    textColor: "{colors.text-muted}"
    typography: "{typography.label-sm}"
    height: 36px
    padding: "{spacing.md}"
  place-row:
    textColor: "{colors.text}"
    typography: "{typography.body-md}"
    rounded: "{rounded.md}"
    height: 28px
    padding: "{spacing.md}"
  place-row-current:
    typography: "{typography.body-md-strong}"
    backgroundColor: "{colors.selection}"
    textColor: "{colors.on-selection}"
  section-heading:
    textColor: "{colors.text-muted}"
    typography: "{typography.label-sm}"
    height: 28px
  place-separator:
    backgroundColor: "{colors.border-strong}"
    height: 12px
  device-card:
    textColor: "{colors.text}"
    typography: "{typography.body-md-strong}"
    rounded: "{rounded.md}"
    padding: "{spacing.sm}"
    height: 56px
  device-row:
    height: 60px
  drive-compact-row:
    height: 28px
  drive-compact-bar:
    backgroundColor: "{colors.track}"
    width: 48px
    height: 4px
  drive-ring-row:
    height: 48px
  place-ring:
    backgroundColor: "{colors.track}"
    size: 32px
  drive-button:
    rounded: "{rounded.md}"
    size: 24px
  device-figures:
    textColor: "{colors.text-muted}"
    typography: "{typography.data-sm}"
  device-traits:
    textColor: "{colors.text-muted}"
    typography: "{typography.body-sm}"
  usage-bar:
    backgroundColor: "{colors.progress}"
    height: 4px
  usage-bar-full:
    backgroundColor: "{colors.error}"
    height: 4px
  usage-track:
    backgroundColor: "{colors.track}"
    height: 4px
  drive-ring:
    backgroundColor: "{colors.track}"
    size: 112px
    width: 12px
  drive-ring-used:
    backgroundColor: "{colors.progress}"
  drive-ring-full:
    backgroundColor: "{colors.error}"
  column-heading:
    textColor: "{colors.text-muted}"
    typography: "{typography.body-sm}"
    height: 28px
  column-heading-active:
    textColor: "{colors.text}"
  column-size:
    width: 96px
  column-date:
    width: 168px
  column-type:
    width: 160px
  column-permissions:
    width: 112px
  column-account:
    width: 120px
  details-name-min:
    width: 200px
  entry-row:
    textColor: "{colors.text}"
    typography: "{typography.body-lg}"
    rounded: "{rounded.md}"
    height: 32px
    padding: "{spacing.sm}"
  entry-icon:
    size: 24px
  entry-thumbnail:
    width: 24px
    height: 16px
  icon-cell:
    textColor: "{colors.text}"
    typography: "{typography.body-lg}"
    rounded: "{rounded.md}"
    width: 128px
    height: 152px
    padding: "{spacing.sm}"
  icon-cell-thumbnail:
    width: 96px
    height: 64px
  compact-column:
    width: 240px
  rename-field:
    backgroundColor: "{colors.content-solid}"
    textColor: "{colors.text}"
    rounded: "{rounded.md}"
    height: 28px
    padding: "{spacing.xs}"
  entry-row-hover:
    backgroundColor: "{colors.hover}"
  entry-row-selected:
    backgroundColor: "{colors.selection}"
    textColor: "{colors.on-selection}"
  entry-row-selected-hover:
    backgroundColor: "{colors.selection-hover}"
    textColor: "{colors.on-selection}"
  entry-row-selected-shine:
    backgroundColor: "{colors.selection-shine}"
    textColor: "{colors.on-selection}"
  entry-row-current:
    backgroundColor: "{colors.current}"
    textColor: "{colors.text}"
  entry-data-cell:
    textColor: "{colors.text-muted}"
    typography: "{typography.data-md}"
  entry-type-cell:
    textColor: "{colors.text-muted}"
    typography: "{typography.body-sm}"
  button-primary:
    backgroundColor: "{colors.primary}"
    textColor: "{colors.on-primary}"
    typography: "{typography.body-md}"
    rounded: "{rounded.md}"
    height: 32px
    padding: "{spacing.md}"
  button-primary-hover:
    backgroundColor: "{colors.primary-hover}"
    textColor: "{colors.on-primary}"
  button-outlined:
    textColor: "{colors.text}"
    typography: "{typography.body-md}"
    rounded: "{rounded.md}"
    height: 32px
    padding: "{spacing.md}"
  button-destructive:
    backgroundColor: "{colors.destructive}"
    textColor: "{colors.on-primary}"
    typography: "{typography.body-md}"
    rounded: "{rounded.md}"
    height: 32px
    padding: "{spacing.md}"
  button-destructive-hover:
    backgroundColor: "{colors.destructive-hover}"
    textColor: "{colors.on-primary}"
  input:
    backgroundColor: "{colors.content-solid}"
    textColor: "{colors.text}"
    typography: "{typography.body-md}"
    rounded: "{rounded.md}"
    height: 32px
    padding: "{spacing.sm}"
  note-neutral:
    textColor: "{colors.text-muted}"
    typography: "{typography.body-md}"
    rounded: "{rounded.md}"
    padding: "{spacing.sm}"
  checkbox-row:
    textColor: "{colors.text}"
    typography: "{typography.body-md}"
    height: 28px
  floating-surface:
    backgroundColor: "{colors.surface-raised}"
    textColor: "{colors.text}"
    rounded: "{rounded.lg}"
  context-menu:
    backgroundColor: "{colors.surface-raised}"
    textColor: "{colors.text}"
    width: 240px
    padding: "{spacing.xs}"
  menu-item:
    typography: "{typography.body-md}"
    height: 32px
    padding: "{spacing.sm}"
  menu-item-highlighted:
    backgroundColor: "{colors.hover}"
  menu-shortcut:
    textColor: "{colors.text-muted}"
    typography: "{typography.data-sm}"
  menu-item-disabled:
    textColor: "{colors.text-disabled}"
  command-palette:
    backgroundColor: "{colors.surface-raised}"
    textColor: "{colors.text}"
    rounded: "{rounded.lg}"
    width: 640px
    padding: "{spacing.sm}"
  palette-field:
    backgroundColor: "{colors.content-solid}"
    textColor: "{colors.text}"
    typography: "{typography.body-md}"
    rounded: "{rounded.md}"
    height: 40px
  palette-result:
    typography: "{typography.body-md}"
    height: 52px
    padding: "{spacing.md}"
  palette-result-selected:
    backgroundColor: "{colors.selection}"
    textColor: "{colors.on-selection}"
  palette-trail:
    textColor: "{colors.text-muted}"
    typography: "{typography.data-sm}"
  dialog:
    backgroundColor: "{colors.surface-raised}"
    textColor: "{colors.text}"
    rounded: "{rounded.lg}"
    width: 480px
    padding: "{spacing.lg}"
  dialog-title:
    textColor: "{colors.text}"
    typography: "{typography.headline-sm}"
    height: 48px
  dialog-actions:
    backgroundColor: "{colors.chrome-solid}"
    padding: "{spacing.md}"
  preview-line:
    textColor: "{colors.text}"
    typography: "{typography.data-sm}"
    height: 20px
  preview-line-number:
    textColor: "{colors.text-muted}"
    typography: "{typography.data-sm}"
    width: 48px
  preview-panel:
    backgroundColor: "{colors.content-solid}"
    width: 280px
  preview-panel-grip:
    width: 12px
  properties-thumbnail:
    width: 96px
    height: 64px
  fact-label:
    textColor: "{colors.text-muted}"
    typography: "{typography.body-md}"
    width: 128px
  fact-value:
    textColor: "{colors.text}"
    typography: "{typography.data-md}"
  permission-group-label:
    textColor: "{colors.text-muted}"
    typography: "{typography.label-sm}"
  rename-dialog:
    backgroundColor: "{colors.surface-raised}"
    textColor: "{colors.text}"
    rounded: "{rounded.lg}"
    width: 640px
    padding: "{spacing.lg}"
  compress-dialog:
    backgroundColor: "{colors.surface-raised}"
    textColor: "{colors.text}"
    rounded: "{rounded.lg}"
    width: 560px
  settings-dialog:
    backgroundColor: "{colors.surface-raised}"
    textColor: "{colors.text}"
    rounded: "{rounded.lg}"
    width: 800px
    height: 576px
  settings-window-min:
    width: 480px
    height: 360px
  settings-page-list:
    width: 216px
  settings-search:
    backgroundColor: "{colors.content-solid}"
    textColor: "{colors.text}"
    typography: "{typography.body-md}"
    rounded: "{rounded.md}"
    width: 240px
    height: 28px
  settings-page-current:
    backgroundColor: "{colors.selection}"
    textColor: "{colors.on-selection}"
  settings-section-title:
    textColor: "{colors.text}"
    typography: "{typography.body-md-strong}"
  settings-panel:
    backgroundColor: "{colors.surface-panel}"
    rounded: "{rounded.lg}"
  setting-row:
    textColor: "{colors.text}"
    typography: "{typography.body-md}"
    padding: "{spacing.lg}"
    height: 48px
  setting-hint:
    textColor: "{colors.text-muted}"
    typography: "{typography.body-sm}"
  setting-control:
    height: 28px
  setting-select:
    backgroundColor: "{colors.content-solid}"
    textColor: "{colors.text}"
    rounded: "{rounded.md}"
    width: 216px
    height: 28px
  setting-switch:
    backgroundColor: "{colors.track}"
    rounded: "{rounded.md}"
    width: 36px
    height: 20px
  setting-switch-on:
    backgroundColor: "{colors.primary}"
    textColor: "{colors.on-primary}"
  setting-segment-chosen:
    backgroundColor: "{colors.selection}"
    textColor: "{colors.on-selection}"
  setting-slider:
    backgroundColor: "{colors.track}"
    rounded: "{rounded.md}"
    width: 160px
  setting-slider-value:
    backgroundColor: "{colors.content-solid}"
    textColor: "{colors.text}"
    typography: "{typography.data-md}"
    rounded: "{rounded.md}"
    width: 64px
  setting-chip:
    textColor: "{colors.text-muted}"
    rounded: "{rounded.md}"
    height: 28px
  setting-chip-on:
    backgroundColor: "{colors.selection}"
    textColor: "{colors.on-selection}"
  look-tile:
    rounded: "{rounded.md}"
    height: 64px
  settings-list:
    backgroundColor: "{colors.surface-panel}"
    rounded: "{rounded.md}"
    height: 224px
  key-cap:
    textColor: "{colors.text}"
    typography: "{typography.data-sm}"
    rounded: "{rounded.sm}"
    height: 20px
  activity-line:
    backgroundColor: "{colors.chrome-raised-solid}"
    textColor: "{colors.text}"
    typography: "{typography.body-md}"
    height: 44px
    padding: "{spacing.md}"
  progress-bar:
    backgroundColor: "{colors.progress}"
    rounded: "{rounded.md}"
    height: 6px
  progress-track:
    backgroundColor: "{colors.track}"
    rounded: "{rounded.md}"
    height: 6px
  activity-figures:
    textColor: "{colors.text-muted}"
    typography: "{typography.data-sm}"
  transfer-dialog:
    backgroundColor: "{colors.surface-raised}"
    textColor: "{colors.text}"
    rounded: "{rounded.lg}"
    width: 480px
    padding: "{spacing.lg}"
  transfer-card:
    textColor: "{colors.text}"
    typography: "{typography.body-md}"
    rounded: "{rounded.lg}"
    padding: "{spacing.md}"
  speed-graph:
    backgroundColor: "{colors.progress}"
    height: 48px
  result-line:
    backgroundColor: "{colors.chrome-raised-solid}"
    textColor: "{colors.text}"
    typography: "{typography.body-md}"
    height: 44px
    padding: "{spacing.md}"
  result-line-success:
    textColor: "{colors.tertiary}"
  result-line-problem:
    backgroundColor: "{colors.error-surface}"
    textColor: "{colors.text}"
  blur-status:
    backgroundColor: "{colors.chrome-solid}"
    textColor: "{colors.text-muted}"
    typography: "{typography.body-md}"
    height: 32px
    padding: "{spacing.md}"
  filter-bar:
    backgroundColor: "{colors.chrome-solid}"
    height: 40px
  filter-field:
    backgroundColor: "{colors.content-solid}"
    textColor: "{colors.text}"
    typography: "{typography.body-md}"
    rounded: "{rounded.md}"
    height: 32px
    padding: "{spacing.sm}"
  status-line:
    backgroundColor: "{colors.chrome-solid}"
    textColor: "{colors.text-muted}"
    typography: "{typography.data-sm}"
    height: 28px
  status-free-space-min:
    width: 600px
  status-selection-only-max:
    width: 440px
  tooltip:
    backgroundColor: "{colors.surface-raised}"
    textColor: "{colors.text}"
    typography: "{typography.body-md}"
    rounded: "{rounded.md}"
    padding: "{spacing.sm}"
  scrollbar-thumb:
    backgroundColor: "{colors.text-muted}"
    rounded: "{rounded.md}"
    width: 4px
  drag-chip:
    backgroundColor: "{colors.selection}"
    textColor: "{colors.on-selection}"
    typography: "{typography.body-sm}"
    rounded: "{rounded.md}"
    height: 28px
    padding: "{spacing.md}"
---

# Rustphin design

The front matter defines the target for Rustphin on KDE Plasma (D-017).
Read [Implementation status](#implementation-status) for the differences in version 0.2.0.
Use the [interface plan](UI_REDESIGN_PLAN.md) for the sequence and acceptance criteria.

Change this reference before you change a token.
`rustphin-view` owns colours and contrast in `colors.rs` and sizes, spacing and type in `metrics.rs`.
`rustphin/src/theme.rs` converts sRGB colours to linear light for RUNE.

| Here | `colors.rs` / `theme.rs` | Here | `colors.rs` / `theme.rs` |
|---|---|---|---|
| `window-*` | `window` | `primary` | `button_primary` |
| `chrome-*` | `chrome` | `primary-hover` | `button_primary_hover` |
| `chrome-raised-*` | `chrome_raised` | `on-primary` | `on_button` |
| `content-*` | `content` | `primary-bright` | `accent` |
| `surface-raised` | `raised` | `progress` | `activity` |
| `selection` | `selection` | `destructive` | `button_destructive` |
| `selection-hover` | `selection_hover` | `destructive-hover` | `button_destructive_hover` |
| `on-selection` | `on_selection` | `error` | `danger` |
| `current` | `current` | `error-surface` | `danger_surface` |
| `selection-shine` | `selection_shine` | | |
| `tertiary` | `success` | `error-border` | `danger_border` |
| `border-strong` | `border_strong` | `text-disabled` | `text_disabled` |
| `border-accent` | `border_accent` | `glow` | `glow` |

`Colors::obsidian(translucent)` picks the glass or the solid value of each
surface; every other colour is the same in both.
In `metrics.rs`, `space::XS…LG` set spacing. The `size` constants set component dimensions and radii.
Use `text::BODY`, `NAME`, `SMALL`, `DATA`, `LABEL`, `TITLE` and `HEADING` for type sizes.
Use `text::LINE`, `HEADING_LINE` and `TITLE_LINE` for line heights.

The [mockups](mockup/) and the [original picture](mockup.png) show earlier designs.
See the [design brief and screen plans](history/plans.md) for their history.
Use this document for density, colours, corners and interaction.

## Overview

A person comparing two folders should see the file names first, the active folder second and the available commands third.
The Apple influence comes from the spacing, the continuous corners and the way controls respond.
Rustphin keeps KDE window controls, shortcuts, file icons and drag behaviour.

### Visual hierarchy

| Priority | What draws the eye | What stays quiet |
| --- | --- | --- |
| Files | Names in `text`, native file icons and the actual pictures on `content` | Data in `text-muted`. Leave the space between entries clear. |
| Location | The current crumb, active tab and current place line up with their peers. Emphasise the active tab and current place with weight. | The centred window title, parent crumbs, inactive tabs and section headings use `text-muted`. |
| Commands | Show a fill on hover, press or a persistent choice. Give keyboard focus its own outline. | Leave idle toolbar buttons unfilled. Use space to separate groups. |
| Decisions | Name the affected entry and the consequence. Show the default action once. | Keep the surrounding window visible behind one scrim. Keep menus and non-modal windows free of scrims. |

### Composition for the next interface

Treat the title bar and toolbar as one obsidian surface.
Recess only the location field in the toolbar.
A narrow strip of raised obsidian carries the tabs.
The active tab shares its tone with the file pane.
Repeat the inset selection shape in places, Settings and the command palette.
Keep the file pane continuous across the width of each row.

Use the existing grid for the space around each control.
The insets below change the paint inside a target. Keep its hit area, drag area and keyboard order.

| Element | Geometry at normal text size | Detail |
| --- | --- | --- |
| Toolbar | 44 px high, 8 px at each end, 4 px between related controls | Draw a separator as a 1 × 16 px `primary-bright` line centred in a 12 px gap. Centre the 32 px field and buttons on the same axis. |
| Tab | 36 px strip, 4 px inset on each side of the active or hovered fill | The 28 px fill uses `rounded.md`. Inset the 2 px top marker by 8 px at both ends of the fill. Leave room for Close before hover. |
| Current place | 28 px row, 8 px horizontal inset on the fill, 8 px radius | Centre a 2 × 16 px marker 4 px inside the fill. Start the icon 16 px from the panel edge and the label at 40 px. |
| File in Details | 32 px row, 24 px icon, 8 px gap before the name | Inset the highlight 4 px at each side. Reserve the marker space on every row. Keep all data on the same baseline. |
| Settings and Properties | 16 px panel padding, 8 px from section heading to panel | Use one 12 px squircle per group. Inset internal hairlines to the text column. Keep controls on a common trailing edge. |
| Menus and dialogs | 4 px from the menu edge to a row, 16 px from the dialog edge to its content | Match the 12 px outer contour to the halo and footer. Use 8 px corners for the controls inside. |

At default zoom, preserve the 32 px row pitch and the 24 px minimum at the smallest zoom.
Keep the existing text size choices and the 4 px grid.
Use the same composition in Glass and Opaque.

### Details that keep the window calm

- When the user selects a file, leave the file name and data in place. Keep the row highlight inside its existing margin.
- In a split view, keep the inactive selection visible. Move the path underline and keyboard outline to the active side.
- When the user resizes a panel, update its edge with the pointer. Refit the content inside the remaining width.
- Retain one outer contour for each group of settings. Leave file lists, previews and individual settings free of decorative frames.
- Use the available width for names first. Keep extensions, keyboard shortcuts and operation outcomes readable.

## Colors

- **Glass surfaces** (`window-glass`, `chrome-glass`, `chrome-raised-glass`,
  `content-glass`) are neutral obsidian greys at partial opacity, stacked: window
  first, then chrome or content on top of it. Never put text directly on bare
  `window-glass`; it is the backdrop for the others. The tints carry no hue
  (D-054): `#0D0D0D` list, `#1A1A1A` chrome and places, `#222222` tab strip.
- **Solid surfaces**. Use the solid window, chrome, raised chrome and content tokens when the user selects Opaque.
  Use them also when `RUSTPHIN_OPAQUE` has a value other than `0` or KWin lacks blur.
  Recheck `settings::Look::theme` after a settings change and on window activation.
  Show Blur status only when the user requests Glass and KWin lacks blur.
- **Chrome raised** (`chrome-raised-*`) is the window lines at the bottom
  (activity and result), the tab strip and the active path bar in split view.
  Use one step above the chrome to distinguish these areas from the status lines.
- **Raised surface** (`surface-raised`) is for anything that floats inside the
  window. Menus, the palette and dialogs stay solid at rest.
- **Panel** (`surface-panel`, `colors.rs` `panel`) is one step lighter than
  the raised surface: the panels that hold a Settings page's sections, and
  the lists of its Toolbar page (W-155). Solid, like every surface inside a
  dialog.
- **Text:** `text` for names and primary content; `text-muted` for data
  columns, inactive tabs, headings, shortcuts and the status line;
  `text-disabled` only for disabled controls and the toolbar's quiet hints
  (menu chevrons). `text` and `text-muted` meet 4.5:1 on every
  surface, including glass over a white window; `text-disabled` meets 3:1.
  The tests in `colors.rs` check every pair, glass over white and opaque.
- **Royal blue** has exactly these uses and no others:
  - `primary` (`#305CDE`) fills a dialog's default button, with `on-primary`
    (white) words, 5.7:1; `primary-hover` under the pointer or pressed.
  - `primary-bright` (`#829DEB`) must reach 3:1 against the adjacent surface.
    Use 2 px focus rings on controls and 1 px outlines on focused entries and places.
    Use 2 px edges for selection, the active tab and the active path bar.
    Outline the drop target and rubber band with the same token.
    Draw each toolbar separator as a 1 × 16 px line in it (W-266).
  - `border-accent` (royal blue at 55 %) is the 1 px outline of menus, the
    palette and dialogs, and `glow` (royal blue at 20 %) the
    2 px halo just outside it.
  - `progress` (the same lightened blue) is the filled part of the activity
    line's progress bar and of a drive card's usage bar (W-148).
  Keep text, interface icons, check marks and large fills neutral. Use the status colours for warnings and results.
- **Selection**. Use `selection` (`#333333`) and `on-selection` for selected entries, places, palette results and Settings pages.
  Use the same fill for list cursors, chosen segments, checked or pressed buttons and the place drag chip.
  Pair the fill with a leading marker for rows or a bottom marker for segments.
  Use `selection-hover` under the pointer and `current` (`#2A2A2A`) for focus without selection.
- **Hover** is white at 6 %, under the pointer on rows, buttons and tabs.
- **Usage bars and rings** of drives are `progress` on `track`; a volume
  90 % full or more draws them in `error`, and its line says "Almost full",
  so the warning is never colour alone. **Tertiary** (emerald) marks a
  completed operation. Neither is decoration.
- **Error**. Pair a warning icon and words with `error-surface` and `error-border`.
  Use this treatment for re-read failures, problems, administrator mode and unreadable folders.
  Close uses the error surface on hover.
  Use `destructive` (`#C42F2F`, white words, 5.5:1) for “Delete for good” and `destructive-hover` under the pointer.
- **Borders** are hairlines: `border` between regions and as menu
  separators; `border-strong` around outlined controls, text fields and
  checkboxes, and as the window's own frame when not maximised.
- **File-type icons** come from the system icon theme through `rustphin-platform`.

## Typography

RUNE loads the bundled faces from `crates/rustphin/fonts/` through `theme::FONTS`.
Use Inter 400 and 600, JetBrains Mono 400 and Space Grotesk 600 (D-025, D-026).

| Token | Face at Normal | Use |
| --- | --- | --- |
| `body-lg` | Inter 12 px | Names in every view mode at default zoom. Keep the weight steady through selection. |
| `body-md` | Inter 12 px | Places, tabs, menu commands, buttons, banners, palette results, dialogs and Settings |
| `body-md-strong` | Inter 12 px semibold | Active tab, current place, drive name, Settings section titles and current Settings page |
| `body-sm` | Inter 11 px | Column headings, Type, trash advice, problem reasons, panel notes, palette status and drag chip |
| `label-sm` | Inter 10 px | Short capital labels, including place groups and OWNER, GROUP and OTHERS in Properties |
| `data-md` | JetBrains Mono 11 px | Sizes, dates, crumbs, split paths, dialog facts, Settings values and problem paths |
| `data-sm` | JetBrains Mono 11 px | Status, shortcuts, palette trails, activity and drive figures |
| `headline-sm` | Space Grotesk 15 px semibold | Dialog and Settings page titles |
| `headline-md` | Space Grotesk 15 px semibold | Empty and error states |

Emphasise the current crumb with `text`. Keep the parent crumbs in `text-muted`.
Use the same data face and weight throughout the path.
Pair the sorted heading with a direction arrow.

Settings › Appearance scales interface text by 11/12 for Smaller and 14/12 for Larger.
Apply that factor to list text after zoom. Apply a change in every window at once.
At Normal, reserve 10 px for short labels and the smallest zoom data.

Use `YYYY-MM-DD HH:MM` in the list by default. Settings also offers “Today 14:32”.
In Properties use `YYYY-MM-DD HH:MM:SS`.
Show sizes with one decimal and IEC units by default. Settings also offers decimal units.

Properties adds the exact byte count, as in “6.3 MiB (6,611,968 bytes)”.
For folder sizes, follow the counting states under Details view.

<a id="layout"></a>

## Window structure

Use the 4 px spacing grid. Keep hairlines, state indicators and window edges at their specified widths.

### Main window

A first window opens at 1000 × 700 px. RUNE sets a 480 × 360 px minimum.
Restore the last window size and maximised state (W-160).

| Top to bottom | Placement |
| --- | --- |
| Title bar | 36 px with Rustphin decorations. With KDE decorations, leave the title bar to KWin. |
| Toolbar | 44 px across the full width |
| Administrator bar | 36 px while the window acts as administrator |
| Body | Places on the left, a 1 px divider, then the tab strip above one or two panes. The optional Preview panel sits on the right. |
| Window lines | Activity while an operation runs and notice after it ends or while connecting. Each takes 44 px across the window. |

In each pane, show the re-read error banner or trash banner when applicable.
In split view, add a 28 px path bar. Details adds a 28 px heading row.
Put the optional 40 px filter bar below the list. Finish each pane with its own 28 px status line.

### Navigation

- **Title bar**. Put the 16 px logo on the left (`assets/rustphin.svg`, the brand kit's app icon, W-217, W-268). The brand kit is in `assets/brand/`, recoloured to the interface's royal blue: `#305CDE`, with `#6485F3` highlights and `#2C4BAA` shadows (W-268).
  Centre `<folder> — Rustphin` in `body-md` and `text-muted`.
  Put Minimise, Maximise or Restore, and Close on the right in 44 × 36 px targets.
  Use `minus`, `square` or `copy`, and `x`. Close takes `error-surface` on hover.

  Drag to move. Double click to maximise or restore.
  Hide the 1 px `border-strong` frame on maximise. Restore it with the window.
  Keep the 4 px resize bands and 16 px corner targets.
- **Tab strip**. Keep the strip visible for one tab. Use `chrome-raised` behind it.
  Give each tab a 16 px folder icon, its title and a 24 px Close target.
  Start at 160 px per tab. Shrink evenly to 96 px before scrolling.
  Keep the active tab in view and the 36 px New tab button reachable.

  Below 128 px per tab, hide Close. Keep Ctrl+W and middle click.
  For wider tabs, show Close on the active tab and on hover.
  Dragging sideways reorders tabs.
- **Toolbar**. Keep the saved order. Use the following groups for the default toolbar.
  - Act as administrator.
  - Back, Forward, Up one folder and Reload.
  - Location, with at least 280 px for the field.
  - New and Open terminal here.
  - View, Split view, Show hidden files and Filter by name.
  - Command palette and Settings.

  Use a 16 px Lucide icon in a 32 px target. Keep toolbar icons in `text-muted` at rest.
  New opens a menu. Give it a 48 px target with a 12 px down chevron.
  View cycles through the view modes. Use a plain button for that action.

  Give each active toggle a neutral fill and a visible state marker.
  Announce the toggle state and keep the icon in place.
  Name the action and its shortcut in the tooltip.
  Pane commands act on the active pane.

  If the user chooses “Show its words”, leave 8 px between the icon and label.
  Measure the label at the current text size. Count the drawer button below 640 px.
  Reserve Location and Command palette first. If the palette label cannot fit, keep its icon and tooltip.

  Hide optional controls from the right until the rest fit.
  Remove empty groups and duplicate gaps. Keep the saved order and labels for when space returns.
  Preserve access to omitted actions through the palette, menus or keys.

  If focus would disappear, move it to Command palette.
  Settings remains available through Ctrl+Shift+, and the palette.
  A saved Actions button maps to Command palette and Settings.
- **Location field**. Use a 32 px `content` field with a `border-strong` outline.
  Show a 16 px `folder` icon or `trash`, then `data-md` crumbs with 12 px `chevron-right` separators.
  Use `text` for the current folder. Parent crumbs use `text-muted` and the hover fill.

  Show at most 4 crumbs. Below 1000, 780 and 520 px, cap the count at 3, 2 and 1 respectively.
  Collapse ancestors into “…” until the trail fits. Elide the middle of a long final name.
  Keep the complete path in the editable field.

  A click on a crumb opens its folder.
  Click beside the crumbs or press Ctrl+L, Alt+D or F6 to select the full path.
  Use a 2 px `primary-bright` focus ring. Enter opens the highlighted suggestion or submits the path.

  Escape closes suggestions first. A second Escape or Ctrl+L returns to the crumbs.
  When focus moves elsewhere in the same window, discard the draft (W-207).
  Changing tab, pane or folder also discards the draft. Switching to another window preserves it.
- **Path bar (split view):** the side's location in `data-md`, elided in the
  middle; the active side on `chrome-raised` in `text` with a 2 px
  `primary-bright` line along its bottom, the other on `chrome` in
  `text-muted`.
- **Places panel**. Dock it on the left at 240 px by default.
  The 4 px grip changes the width from 200 to 360 px. F9 toggles the panel.
  Below 640 px, use the places drawer. Keep the user's docked preference.

  Start with the first place. Keep New group in the panel menu and on Ctrl+Shift+G.
  Use 28 px rows and headings, 16 px icons and an extra 12 px indent inside each place group.
  Keep the 3 drive styles and the independent scroll position.

### File views

**Details**. Put Name first in the 28 px heading row. Keep 200 px for Name and let it expand.
Show Type, Size and Modified by default. Follow the order in Settings › Views.

Drop columns from the right if Name needs space.
With the default order, Modified leaves below 624 px, Size below 456 px and Type below 360 px.

| Column | Width | Content |
| --- | --- | --- |
| Type | 160 px | Muted type description |
| Size and Items | 96 px each | Right-aligned figures. Items shows the immediate count for folders and has no sort action. |
| Modified, Created, Accessed | 168 px each | Leave an unavailable fact empty. |
| Permissions | 112 px | Use `rwxr-xr-x` form. |
| Owner and Group | 120 px each | Use names when available and numbers otherwise. Sort by number. |

Use 8 px on each side of a cell. Count folder contents only in the active tab (D-046).
Leave Size empty while the count waits. After 100 ms, show a partial total such as “1.2 GiB…”.

Replace it with the final total. Append “+” for unreadable contents.
Give the tooltip and accessible name the lower bound and the count of unreadable entries.
Show a dash when counting is off or unavailable.
Exceptions include links, network and FUSE folders, `/proc`, `/sys`, trash and administrator mode.

For a changing folder, wait for 30 seconds of rest or 100 times the counting duration, whichever is longer.
Cap the delay at 10 minutes. Count new folders, Reload and changes from Rustphin operations immediately (W-194).

**Zoom**. Keep headings at the interface size. The third column of values holds the defaults.

| Dimension in px | 1 | 2 | 3 | 4 | 5 | 6 | 7 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Details and Compact icon | 16 | 20 | 24 | 28 | 32 | 40 | 48 |
| Row height | 24 | 28 | 32 | 36 | 40 | 48 | 56 |
| Name | 11 | 12 | 12 | 13 | 14 | 15 | 16 |
| Data and type | 10 | 11 | 11 | 12 | 12 | 13 | 14 |
| Icons image | 48 | 64 | 96 | 112 | 128 | 160 | 192 |

**Icons**. Add 40 px to the icon width and 64 px to its height for the cell pitch.
At default zoom, use 128 × 152 px cells with an 8 px gap. Centre wrapped names below the icons.

**Compact**. Fill each column from top to bottom and scroll sideways.
Column pitch ranges from 232 to 296 px. At default zoom, use 240 px plus an 8 px gap.
Up and Down step through entries. Left and Right change columns.

**Git status marks** (W-288). In a Git repository, put a 12 px icon after the name, at the right end of the Name column. In Icons, put it in the top right corner of the cell. Give each a tooltip.

| State | Icon | Colour | Tooltip |
| --- | --- | --- | --- |
| Changed, or a folder with a change in it | `pencil` | `accent` | “Changed since the last commit” |
| New | `plus` | `success` | “New: not committed yet” |
| Ignored | `ban` | `text-muted` | “Ignored by Git” |
| Conflict | `triangle-alert` | `danger` | “In conflict after a merge” |

An entry without changes has no mark.

**Columns** (W-245). Ctrl+4 opens Miller columns. Give the active folder 280 px for names at Details row heights.
Show up to 2 parent columns of 240 px each on the left.
Mark the path with the `current` fill and `text`, quieter than the selection the keyboard acts on (W-261). Use the remaining width for the focused folder on the right.

In side columns, use 32 px rows and 16 px folder or file icons.
Show folders first. Keep hidden ancestors visible even when the pane hides other hidden entries.

Use “Reading…”, “This folder is empty” or “This folder cannot be read” in the affected column.
A click opens a folder or reveals a file in its folder.
Left opens the parent and selects the previous folder. Right enters the focused folder.
Paste, New Folder and the location bar act only on the active folder.

### Commands and feedback

- **View button**. Each press advances from Icons to Compact, Details, Columns and back to Icons.
  Ctrl+1 through Ctrl+4 and the command palette choose a view mode directly.
  Keep Ctrl+−, Ctrl+= and Ctrl+0 for zoom.
- **New menu** (W-108). Open the context menu below New.
  Start with Folder… (`folder-plus`) and a hairline.
  Then show Text File… (`file-text`), Markdown File… (`file-type`), Empty File… (`file`) and HTML File… (`file-code`).
  Add named templates from `XDG_TEMPLATES_DIR` or `~/Templates`, including KDE templates, with `file`.
  Omit KDE “Link to…” entries. Choose a free name such as “Text File 2.txt” and start inline rename.
  Open terminal here uses the chosen terminal or the KDE default.
- **Split view:** two equal panes with a 1 px `border` divider; each applies
  the column rules to its own width.
- **Status line**. Use `data-sm` on `chrome` below one hairline.
  Put the selection in `text` and totals, hidden counts and filter matches in `text-muted`.
  A folder notice replaces totals in `error`.
  Put free space and the volume on the right. Hide them below 600 px of pane width.
  Below 440 px, show only the selection when one exists.

  On F5 or Reload, turn the Reload icon once over 600 ms with ease-out.
  Prefix the refreshed totals with “Reloaded: ” for 2.5 seconds (W-168).
- **Dialogs**. Centre each modal card over the scrim. Leave 16 px at either side for a standard dialog.
  Keep the 48 px title and the actions visible while the body scrolls.
  Use 480 px for questions and problems, 560 px for Compress to… and 640 px for batch rename.
  Wrap the actions when the width runs out. Settings and entry Properties have their own windows.

### Settings window

Settings opens in its own window (W-106, D-029, W-155, W-157).
Use Ctrl+Shift+, or “Workspace: Settings…” in the palette.
Opening Settings again brings the existing window forward.

Keep it above its parent without a scrim. Allow interaction with the parent and close Settings with it.
Use 800 × 576 px initially and a 480 × 360 px minimum. Text size changes preserve the window size.

Follow the title bar setting for new windows.
With Rustphin decorations, use a 1 px `border-accent` edge, 4 px resize bands and 16 px corner targets.
Make the title row draggable. Include the muted `settings` icon, a Space Grotesk title, search and “Close (Esc)”.
With KDE decorations, KWin draws “Settings — Rustphin” and Close. Keep only search in the title row.

Use a 240 px search field with `search`, “Search settings” and a Ctrl+F key cap until typing starts.
Ctrl+F focuses search. Match every word against the page name and `settings_form::Page::keywords`.
Show matching pages only. If the current page disappears, select the first match.

With no match, show “No settings match ‘…’. Try another word.”
Enter focuses the page list. Escape closes a drop-down first, then the window and returns focus to the parent.

| Region | Target |
| --- | --- |
| Page list | 216 px wide with muted `body-sm` headings. Use 32 px rows with a 16 px icon. About sits below a hairline with the version in `data-md`. |
| Groups | Rustphin holds General and Appearance. Browsing holds Views, Toolbar, Places and Context menu. Behaviour holds Confirmations and Shortcuts. |
| Page icons | General `settings`, Appearance `palette`, Views `layout-grid`, Toolbar `panel-top`, Places `panel-left`, Context menu `menu`, Confirmations `circle-check`, Shortcuts `keyboard`, About `info`. |
| Current page | Use `selection`, `on-selection` semibold words and a 2 px leading marker. Use the focus outline while the list owns the keyboard. |
| Keyboard | Make the list the first Tab stop. Up and Down change pages. Below 720 px use a scrolling tab row and Left and Right. |
| Page body | Use `headline-sm` for the page and one muted sentence below. Leave 24 px between sections. Use `body-md-strong` section titles with optional `body-sm` notes. |
| Panel | One `surface-panel` with a 1 px `border` edge per section. Use hairlines between rows. |
| Setting | At least 48 px tall with 16 px sides. Put `body-md` labels above muted `body-sm` hints. Use `error` for warnings. Move wide controls below the words. |
| Footer | 48 px under a hairline. Show a `tertiary` check, “Changes apply at once.” and `Reset <page> to defaults` with `rotate-ccw`. |

After a change, restore keyboard focus to the same control.
Use the [shared interaction states](#shared-interaction-states).

| Control | Treatment |
| --- | --- |
| Switch | 36 × 20 px. On uses `primary` and an `on-primary` knob on the right. Off uses `track`, `border-strong` and a muted knob on the left. Halve opacity when unavailable. Mark a locked setting with `lock`. A press on the words of the setting turns the switch too (W-274). |
| Segments | For 2 or 3 short options, use a 28 px group with a single `rounded.md` contour. Left and Right choose. Follow the shared segment rules below. |
| Drop-down | 216 × 28 px with `chevron-down`. Put a `check` beside the chosen option on `surface-raised`. |
| Slider | 160 px `track` with a 16 px handle, in a target 24 px high. Show the value in a 64 px `data-md` box. Announce it on release and on each arrow key. |
| Field box | A press on the icon or the margins of a field puts the keyboard in the field (W-274). Every control has a target of 24 × 24 px or more. |
| Chips | 28 px. Show `selection` and a check when on. Use `border-strong` and muted words when off. |
| Look tiles | Preview each look at 64 px high. Mark the choice with a 2 px `primary-bright` outline, `current` fill and a check. |
| Other controls | Use a text field for text, an outlined button for an action or a badge with `circle-check` and `tertiary` text for success. |

### Settings pages

| Page | Controls and behaviour |
| --- | --- |
| General | Starting offers the last tabs, home or a chosen folder with “Use the folder shown”. External folders open in a new tab or window. Desktop covers the default file manager, terminal and KDE, single or double click. Background shows memory, keep running and start at login. |
| Appearance | Window offers Glass or Opaque and Rustphin or KDE decorations for new windows. Explain blur availability. Text and files offers Smaller, Normal and Larger and 60% to 100% hidden opacity. See [Motion](#motion) for animation settings. |
| Views | Default view sets mode, size and per-folder memory. Order sets key, direction, folders first and hidden entries. Details offers column switches, 28 px move controls for visible columns, folder counting, dates and binary or decimal sizes. Move rows on `reflow`. Previews sets thumbnails and the file size limit. |
| Toolbar | Preview with 28 px buttons and a location box. Choosing a button selects its row. Use 224 px lists for Available and On the toolbar. Search built-ins, separators and palette commands. Offer add, remove, move left and move right. Double click adds or removes. Keep Location and Command palette fixed. Offer “Show its words”. |
| Places | Show Devices, Remote and hidden places. Offer Bars, Compact and Rings. Give each group its name, place count, move buttons and Delete. Outline names on hover or edit. Explain that deletion keeps places. When empty, suggest New group. Offer the width slider and edge drag from 200 to 360 px. |
| Context menu | Show each service action, its source and its switch. |
| Confirmations | Trash and closing multiple tabs default to off. Empty trash defaults to on. Permanent deletion always requires confirmation. Executables offer Ask each time, Open it or Run it. |
| Shortcuts | Search the list. Group the commands by purpose, those without a key too (“No key”). Separate alternative 20 px key caps with “or”. A `pencil` button waits for the new key in a 28 px field in the row. A refused key shows a `triangle-alert` line under the row with the reason. A changed command also has a `rotate-ccw` button that puts its first keys back (W-285). Show “No shortcut matches. Try another word.” on a miss. |
| About | Show the 64 px logo (`assets/rustphin.svg`), name, version, licence with Back, privacy statement, credits, settings path and Open the settings folder. Include the licence, behaviour, toolkit, icons and fonts in credits. |

## Elevation & Depth

Depth comes from stacked planes and edge lines, not soft shadows.

- **Level 0, the desktop:** whatever is behind the window, blurred by the
  compositor in glass mode.
- **Level 1, window glass and chrome:** `window-glass` with `chrome-glass`
  (title bar, toolbar, places, headings, status, filter bar) and
  `chrome-raised-glass` (tab strip, window lines, active path bar).
- **Level 2, content pane:** `content-glass` under the file views, the
  location field, the active tab and text fields.
- **Level 3, floating surfaces:** `surface-raised`, solid, outlined with a
  1 px `border-accent` line and a 2 px `glow` halo outside it (the one place
  royal blue surrounds a surface; no soft shadow). Modal dialogs and the palette dim the window with
  `scrim`. Menus leave the window undimmed.

Keep blur between the desktop and window. Only transitions may blur incoming or outgoing content (D-043).
Opaque mode replaces each glass surface with its solid equivalent. Preserve the same separation with tone and edges.

## Shapes

Every corner is a squircle: Apple's continuous curve, which eases into the
straight edges instead of meeting them at a circular arc (RUNE's
`continuous_corners`, `widgets::Squircle`). Three radii (D-053, replacing the
2 px corners of D-017):

- `rounded.md`, 8 px (`size::RADIUS`): rows, cells, buttons, fields, chips,
  menu rows, the drag chip and the tooltip.
- `rounded.lg`, 12 px (`size::RADIUS_LG`): floating surfaces (menus, the
  palette, suggestions), dialogs, cards and panels. A footer filled `chrome`
  at the bottom of a card rounds its two lower corners only.
- `rounded.sm`, 4 px (`size::RADIUS_SM`): marks of 16 px or less, such as check
  boxes, swatches and key caps, so they stay square and never read as a radio
  button.

Bars thinner than twice the radius (progress, usage, the switch) end in
half-circles. The window's own corners stay as KWin draws them.

## Motion

Show the press on pointer down. For a button, commit on release inside the target.
If the pointer leaves before release, clear the press feedback.

Keep direct manipulation under the pointer. A divider follows the pointer without a spring.
If the user reverses a transition, continue from the visible position.
Never queue input behind an animation.

The `motion` tokens map to `rustphin_view::motion`.
`crates/rustphin/src/motion.rs` supplies RUNE springs and transitions.
Use critical damping except for `confirm` on success.
Use the exit factor for reversible transitions. Folder changes follow D-049.

| Token | Used for |
|---|---|
| `instant` (0.10 s) | hover fills (leaving at 0.15 s), press tints, focus rings, selection (its fill, edge, outline and text colour) |
| `snap` (0.20 s) | toggles, the keyboard's current row, the current place's edge; the default for every colour and layout change |
| `settle` (0.30 s) | menus, dialogs, the palette, the activity line, the filter bar, tabs, the places panel's rows, Settings and Properties pages, thumbnails |
| `reflow` (0.40 s) | a folder's list replacing another (8 pt toward the side its depth says), view switches, the second view of a split |
| `shine` (0.80 s) | the light crossing a row as it gets selected (D-048) |
| `confirm` (0.25 s, bounce 0.15) | a finished operation's check |
| `stagger` | the first 8 rows of a folder, transfer cards |

| Motion setting | Behaviour |
| --- | --- |
| Follow KDE (default) | Follow desktop speed, including disabled animations. |
| Full | Use the speed slider from 0.5× to 2×. |
| Reduced | Apply position changes immediately and fade presence over 0.15 s. Omit shine and other effects. |
| Off | Apply each change immediately. |

On a folder change, remove the old list, status words and crumbs immediately (D-049).
Slide the incoming list 8 pt in the direction of travel and fade it in.
Rows that enter during scrolling skip the entrance.

On selection, fade the fill and full-height edge together and leave all contents still (D-047).
In Details, sweep a single band under the newly focused selection from left to right (W-197, D-048).
Clip the band to the row. Use `selection-shine` at the peak.
Keep the effect on one row during multiple selection. Never replay it on scroll.

Reveal place groups, Remote and Devices downward from the heading. Fade rows in place as the following section moves on `settle`.
Fold upward at the exit rate. Keep row identities stable and prevent overlap.
Under Reduced, move following sections immediately.

## Voice & Content Strategy

Name the object and the next action. Use the same verb in the menu, tooltip and command palette.
Keep the name above the path when results can share a name.
If space runs out, elide the middle of the displayed path.
Preserve the full name for accessibility and the original bytes for the operation.

| Situation | Lead with | Follow with |
| --- | --- | --- |
| Empty folder | “This folder is empty” | Point to New folder when the folder accepts changes. |
| Filter without a match | “Nothing matches” and the query | Offer Clear filter. Leave the user in the same folder. |
| Search without a match | Name the search scope | Suggest a shorter query. Escape restores the previous selection. |
| Preview unavailable | Keep the name, type and known size | Give the reason and an available way to open the entry. |
| Operation in progress | Verb, count and destination | Put measured figures below. Keep Stop and Details in place. |
| Partial result | Say what Rustphin left out | Keep Details visible until dismissal. Offer Undo only when available. |

## Components

### Shared interaction states

| State | Treatment | Invariant |
| --- | --- | --- |
| Rest | Transparent target, label or icon visible | Reserve the space for state marks. |
| Hover | `hover` inside the same contour | Keep the selected fill readable under the pointer. |
| Press | `selection` for a neutral button | Keep the icon and label still. |
| Toggle on | `selection` with the 2 px bottom marker of a chosen segment | Report the state to assistive technology. Hover preserves the marker. |
| Selected | `selection`, `on-selection` and a leading marker or cell outline | Use `selection-hover` under the pointer. Keep the selection when focus leaves. |
| Keyboard focus | 2 px ring on controls, 1 px outline on entries and places | Draw above the fill. Keep focus separate from selection and visible on a selected entry. |
| Unavailable | `text-disabled` and an unavailable state | Suppress hover and press. Keep the reason available. |

### Segmented controls

Use one `rounded.md` squircle around the group in Settings, batch rename and Compress to….
Draw a single `border-strong` contour on `content` and a hairline between options.
Clip the first and last fills to that contour. Leave the shared seams straight.

Use `selection` with `on-selection` words and a 2 px bottom marker for the chosen option.
Inset the marker by 8 px at both ends. Keep the focus ring visible on each option.
Preserve the 28 px Settings height and 32 px operation buttons.

### Control details

- **Tabs**. Use the geometry in [Visual hierarchy](#visual-hierarchy) and [Composition](#composition-for-the-next-interface).
  Use `text-muted` for inactive tabs and `text` on `content` for the active tab.
  Leave the strip clear between tabs. Keep a single divider below it.
  Retain “Close tab (Ctrl+W)” and “New tab (Ctrl+T)”.
- **Icon buttons** (`widgets::icon_button`). Centre a 16 px Lucide icon in a 32 px target.
  Use `text` by default, `text-muted` on the toolbar and `text-disabled` when unavailable.
  Pair a tooltip with an accessible name. Follow the shared interaction states.
- **Outlined buttons** (`widgets::button`). Use 32 px height, 12 px sides, `body-md` and a 1 px `border-strong` outline.
  Leave 8 px between a 16 px icon and its label. Match the command icon elsewhere.
  Use `pencil` for Rename, `undo-2` for Undo and `arrow-left` for Back.
  Pair Up with `arrow-up`, Home folder with `house`, Show hidden with `eye` and Clear filter with `funnel-x`.
  Use `shield-off` to stop administrator mode, `rotate-ccw` to reset defaults and `file-archive` to compress.
  Use words alone for Cancel, Close and Stop.
- **Default and destructive buttons:** a dialog's safe default is
  `button-primary`; a destructive default uses `button-destructive`; the
  others are outlined. `button-primary` is `primary` with `on-primary` words
  (`primary-hover` under the pointer or pressed); `button-destructive` is
  `destructive` with `on-primary` words (`destructive-hover`). Keyboard focus
  draws a 2 px `on-primary` ring inside the fill. While a dialog's button
  shows that ring, Enter and Space press it; the default has Enter otherwise
  (W-202). Every dialog button shows its
  key ("Close (Esc)", "Apply (Enter)", "Skip (S)"). A disabled default keeps
  its fill at half opacity with `text-disabled` words.
- **Command palette and Settings** (W-154, W-156). End the default toolbar with `command`, then `settings`.
  Use “Command palette (Ctrl+Shift+P)” and “Settings (Ctrl+Shift+,)”.
  Both accept labels. Give the opened surface keyboard focus and support Escape.

### Banners

- **Administrator bar** (D-028). Keep the 36 px warning visible across the window.
  Pair `shield-alert` and `error` text on `error-surface` with an `error-border` outline.
  Show “Acting as administrator. Changes you make here can affect the whole system; be careful.”
  Keep the outlined “Stop acting as administrator” action accessible.

  Mark the window title with “(administrator)”. Closing that window ends the mode. Other windows retain their mode.
  If root does not own the folder, show the owner warning above the list with `triangle-alert`.

  The toolbar shield uses `error` and explains how to stop. If kio-admin is absent, disable it and explain why.
- **Re-read banner:** a shown folder that fails to re-read keeps its listing
  under a banner across the pane: `error-surface`, `error-border` outline, a
  `triangle-alert` icon in `error` and the sentence in `text`, wrapping.
- **Trash banner**. Put `trash`, the name and an outlined Trash actions button on `chrome`.
  Offer Restore for a selection, Empty trash… and other volumes’ trashes after a separator.
  Explain those actions in the tooltip. Show “Items stay here until the trash is emptied.” in muted `body-sm`.

### Places and drives

Use a muted 16 px icon and `body-md` label for each place.
Mark the folder of the active pane, including Trash for the home trash.
Use the current place treatment from [Composition](#composition-for-the-next-interface).
Keep the focused outline independent from the current marker.

Use muted capital `label-sm` headings for groups, Devices and Remote.
A 12 px chevron points down when open and right when folded.
Show the folded count, for example “PHOTOS (3)”. Use `server` for network folders.

Draw hidden places at 60% when visible.
Give a separator a 12 px row and a 1 px `border-strong` line aligned with the text.
Announce “Separator” and support the same hover, focus and drag as places.

Drag a place by name to reorder or regroup it. A separator lands above the target.
Dropping a folder from the pane or another application adds a place.
When empty, show “No places yet. Add the folder shown with Ctrl+Shift+D, or drag a folder here.”
If Rustphin cannot list devices, explain why below the panel.

Right-click, Menu or Shift+F10 opens the places menu (W-102).
Use the context menu treatment for each target.

| Target | Actions |
| --- | --- |
| Place | Open (`square-arrow-out-up-right`), Open in new tab (`square-plus`), Move to group (`folder-input`), Move up or down, Add separator below (`separator-horizontal`, except Remote), Rename (F2), Hide or Show (H), Remove from places (Delete, except KDE built-ins). End with Properties (`info`) for a local folder. |
| Move to group | Disable the current group. Include New group… and, for grouped places, Out of groups. |
| Trash | After Open in new tab, offer Empty trash… (`trash`) in a separate group. Use the same home trash confirmation as Trash actions. |
| Group | Collapse or Expand, Move up or down, Add separator above, Rename group (F2), Delete group (Delete). Keep the places. |
| Separator | Move up or down, Remove separator (Delete, `circle-x`). |
| Empty space | New group (Ctrl+Shift+G), Add separator after the last group, Add to places for the current folder, Show or Hide hidden places. |
| Drive | Open (Enter), Open in new tab, Mount (`hard-drive`) or Unmount (`arrow-up-from-line`), Safely remove (`power`) when available, Copy location (`link`) when mounted, Properties (`info`). Exclude Unmount and Safely remove for system and home volumes. |

In Settings › Places › Drives, offer the 3 styles below (W-148, W-159).
List fixed drives before removable drives. Use a 28 px REMOVABLE heading.
Use the place states, a semibold name and a 16 px `hard-drive` or `usb` icon.

From 90% usage, use `error` and “Almost full”. Otherwise use `progress` on `track`.
Announce the figures in one sentence. Follow the size units in Settings › Views.
Use UDisks2 `IdType` and add “Encrypted” for an unlocked encrypted container.

| Style | Dimensions and content |
| --- | --- |
| Bars (default) | 56 px cards with 8 px sides and 4 px gaps. Put free space opposite the name in muted `data-sm` or `error`. Below the 4 px bar, show filesystem, size and mount or capacity warning in muted `body-sm`. |
| Compact | 28 px row with name, icon, 48 px bar and percentage in `data-sm`. Expand the current drive with 16 px lines for Free, Used / Total and Mount, or Size when unmounted. |
| Rings | 48 px row with a 32 px ring, 3 px stroke and 12 px icon. Use a dashed empty ring when unmounted. Show free space and filesystem or the warning and free space below the name. |

Opening a drive mounts it first if the drive has no mount point.
Offer a 24 px outlined Mount button with `Mount <name> and open it` on an unmounted drive.
A mounted removable drive offers a 24 px Eject target with `arrow-up-from-line` and `Eject <name>`.
Use Safely remove when the drive supports power off. Otherwise use Unmount.
During either operation replace both actions with “Working…”.

### File content

- **Column headings**. Use muted `body-sm` text and the hover fill on sortable headings.
  Mark the sort key with `text` and a 12 px `arrow-up` or `arrow-down`.
  Click to sort and click again to reverse. Items has no sort action.
- **Entries**. Put the name after the icon or thumbnail. Use `body-lg` and muted data.
  Right-align sizes. For selected entries, use `on-selection` for names and data.
  Follow the [shared states](#shared-interaction-states) for hover and keyboard focus.

  In Details, keep the 2 px marker at full row height in the reserved margin.
  Clip the shine to the fill. In Icons, keep the outline inside the cell.
  In Compact, keep the column pitch. In Columns, keep the path through the parent folders visible.

  Use the chosen opacity for hidden entries, 60% by default. Restore full opacity on selection.
  Show cut entries at half opacity. Pair an italic link name with a 12 px `link` badge in the icon corner.
- **Thumbnails:** a picture, a PDF's first page or a video's first frame replaces its icon, fitted in the icon's
  square without cropping (a 3:2 picture is 24 × 16 px in a row and
  96 × 64 px in an icon cell and in Properties). Until ready, or if it cannot
  be made, the type icon stays. Settings, Views turns them off or limits the
  picture size.

### Menus and choosers

Use a 240 px solid context menu with 4 px padding and 32 px rows.
Align a muted 16 px Lucide icon or application icon, a `body-md` label and a right-aligned muted `data-sm` shortcut.
Give submenus a trailing 12 px `chevron-right`. Use `border` hairlines between groups.
Hover and keyboard navigation highlight a row. Skip unavailable actions and use `text-disabled`.

Open below the pointer or above the entry if space runs out.
Clamp the menu to the window. Show Properties without scrolling when the window has room.
In short windows, scroll the menu and fade the edge that hides more commands (W-193).

| Context | Grouping and actions |
| --- | --- |
| Selection | Open and Open with (`app-window`). Group Cut, Copy, Paste, Copy location and Duplicate here. Group Rename, Move to trash or Restore, and Delete…. End with Properties. Omit trash actions in administrator mode. |
| Folder | Include Paste into folder and Add to Places when applicable. |
| Empty space | Paste, New folder, New file and Properties of the displayed folder outside trash. |
| Open with | List applications for the type and keep Other application… (`layout-grid`) available below a hairline, even without a match. |
| Archives | Offer Extract (`archive-restore`) and Compress (`archive`) outside trash and administrator mode. Include Browse Archive for supported archives. |

**Icon picker** (W-209). Offer Change icon… (`palette`) for places and drives with a filesystem UUID.
Use a 480 px dialog titled `Change the icon of “<name>”`. Show a 20 px preview and its name.
Arrange 100 Lucide icons in rows of 10 on `content`, scrolling above 384 px.

Use 36 px targets with 4 px gaps, 20 px icons, tooltips and accessible names.
Group them under 6 `body-sm` headings.
Development, Computers, Files and work, and Life each have 20 icons. Internet and Media and play each have 10.

Use `selection` with a 2 px outline. Arrows move the choice and keep it visible.
Enter or double click applies the choice. Escape cancels.
Offer Use default, Cancel (Esc) and Apply (Enter). Draw the chosen icon at 16 px in the place.

**Application chooser** (W-169). Use a 640 px dialog titled “Open ‘name’ with” and `app-window`.
Focus the 32 px search field. Use a 32 px list on `content` with application icons or `app-window`.
Group matches for the type first, with the default selected. List other applications by name.

Use muted headings and a 2 px leading marker on the chosen row.
Up and Down move the choice. Enter opens it. On a miss, suggest clearing the search.

Offer “Always open ‘type’ files with it” to save the default in `mimeapps.list`.
Keep Cancel available. Disable Open without a visible choice.
From Properties, use “Open ‘type’ files with” and Use (`check`).
Omit the checkbox. Save the default without opening the file.

**Compress and extract** (W-111, D-032). Offer the following actions where they apply.

| Surface | Controls |
| --- | --- |
| Extract | Extract here (`package-open`), Extract into “name/” or each archive into its own folder (`folder-archive`), Extract and trash archive (`archive-x`), Extract to… (`folder-input`, desktop folder dialog starting in the current folder). |
| Compress | Show the exact proposed ZIP and TAR.GZ names with `file-archive`. Include Compress to… (`archive`). Exclude a single archive. |
| Compress to… | 560 px dialog with `file-archive`, a focused 32 px Name field, format segments (ZIP, TAR.GZ, TAR.XZ, TAR.ZST, 7Z) and compression segments (Fast, Normal, Smallest). Name the destination or problem. Keep Cancel (Esc) available. Disable Compress (Enter) on error. |
| Password | Focus the masked field and offer Extract (Enter). |

### Palette and preview

- **Command palette**. Centre a solid card up to 640 px wide below the toolbar over the scrim.
  Leave 8 px inside. Put `search` in a 40 px `content` field with a 2 px focus ring.
  Use “Search actions, places, tabs and recent folders…”.

  Each 52 px result has a 20 px icon, `body-md` name, `data-sm` trail and right-aligned shortcut.
  Show “View · active pane” below “Icons”. Omit the repeated word “Action” in the visible trail only.
  Keep the scope and full accessible description. For folders, keep the path.

  Mark the chosen result with `selection`, `on-selection` and a 2 px leading edge. Reserve the edge on every result, so choosing one moves no text.
  Use `selection-hover` for the chosen result and `hover` elsewhere.

  Up, Down and Tab move the choice. Enter runs it. Escape closes the palette.
  With no result, name the scope and the query in muted `body-sm`: “No command, place, tab or recent folder matches “q”. Try fewer letters, or press Ctrl+F to search file names.” (W-262).
- **Dialogs**. Use `surface-raised` with a 1 px `border-accent` outline and the 2 px halo over one scrim.
  Give batch rename and Compress to… a 48 px title row with an icon, `headline-sm` title and Close.
  Questions and problems start with the title. Keep the actions on `chrome` below the scrolling body.
  Put 32 px inputs on `content` with `border-strong` and a `primary-bright` focus ring.

**Quick preview** (S16, R-023). Open a card over the scrim at 80% of the window.
Keep at least 8 px of scrim at each side. Allow a 480 × 304 px minimum where space permits.

Use an opaque content body. Move the icon between its entry and the header on `reflow`.
Cross-fade the new body on `settle`. Follow the motion setting.

| Region | Contents |
| --- | --- |
| Header | 48 px high with a 32 px type icon, `headline-sm` name, Open with and Close. At 720 px card width and above, show muted type, size and dimensions. |
| Image | Fit without cropping. Limit enlargement to 2×. Use the first PDF page or a video still where available. Keep video facts below the image. |
| Text | Use the data face, 20 px lines and a muted 48 px line number column. Keep text selectable. Put Copy excerpt below it and show a truncation notice when applicable. |
| Other entries | Show count and first names for folders. Show duration, codec, sample rate and channel count for audio where available. |
| Reading | Use a stationary `hover` block with “Reading the picture…”. Pulse gently only in full motion. |
| Fallback | Show the 48 px type icon, name, known facts and reason. |
| Footer | 28 px with previous and next keys as 12 px arrow icons, open and close instructions, and position such as “3 of 24”. |

### Panels

**Places drawer** (W-243). Below 640 px, replace the docked column with a Places button (`panel-left`, “Places (F9)”).
Open the drawer with that button, F9 or Ctrl+P.
Keep the panel width and show the enabled panels below the toolbar over a scrim.

Focus places and fill the button with `selection`.
Close on Escape, scrim press, folder change or return to wide mode.
Preserve the wide window preference.

**Tray** (W-305). Show one 44 px line above the operations line while the tray holds entries.
Use `surface-chrome-raised`, the muted `list-plus` icon and “Tray: 3”. Name up to 40 entries as `surface-content` chips in a row that scrolls.
Each chip has “Take out of the tray” and shows the folder in its tooltip.
End with “Copy here”, “Move here” and “Empty the tray”. Outline the line with `border-accent` while files are over it.

**Properties of several entries** (W-306). Use a 640 px dialog titled “5 items — Properties”.
Show Contains, Size, Location and Modified. Say “Counting…” while folders are counted.
Below a divider, give Owner, Group and Others the 3 access choices as segments. Choose none and add a muted “Varies” when the entries differ.
Say what Apply changes. Disable Apply until something would change.

**Find duplicates** (W-308). Use the Disk Usage card with the `copy` icon and “Duplicate files — Photos”.
List each group under a `strong` heading such as “3 files of 293.0 KiB”, the oldest file first. Each file has a check box, its path from the folder and its date.
Fill chosen files with `selection`. Outline the file with the keyboard. Choose nothing in advance, and refuse the last file of a group with “One copy of each file stays.”
The status line says what the extra copies use, that hidden files are left out, and what is chosen.
The footer has Stop, or Choose all but the oldest / Choose none, then Show in Folder, Move to trash (primary) and Close.

**Send to** (W-312). Before “Tags and rating…”, show “Send to “Pixel”” with the `smartphone` icon when KDE Connect reaches one device, or a “Send to” menu for several. Show nothing otherwise.

**Unlock** (W-311). A locked encrypted drive says “Locked” and has an Unlock button in place of Mount. Unlock opens a 480 px dialog with the `lock-keyhole` icon and a hidden Passphrase field.
Say “Not unlocked: the passphrase is not right.” in `danger` below the field, empty the field and keep the keyboard in it.

**Tags and rating** (W-309). Use a 560 px dialog titled “Tags of “a.txt””. Show Tags as a field, Rating as segments None and 1 to 5, and Comment as a field.
For entries that differ, choose no rating and say “Varies”. Disable Save until something would change.
The Tags column is off at first. Show a 12 px `star` with the number of stars, then the tags. Put the comment in the tooltip.

**Folders panel** (W-242). Start with the tree off. F7 or the palette toggles it.
Show it below places or alone if places are hidden.

Use Home as root for locations under home. Otherwise start at `/`.
Reveal the active path, mark the current folder and scroll it into view.
Keep hidden ancestors visible. Follow the pane preference for other hidden folders.

Use 28 px rows with 16 px per level, a chevron, an open or closed folder icon and the name.
Clicking the name opens the folder. The chevron expands or collapses its children without navigating.
Read up to 10,000 folders off the UI thread only on expansion.

**Preview panel** (W-228). Start with the panel off. F11 or the palette toggles it.
Use a non-modal panel on the right of the active tab. Put Preview and Close on `chrome`.

Show the name above the type, size and dimensions. Share the bounded quick preview body.
Follow one selected entry in the active pane. For a search result, reveal the entry in its folder first.

Start at 280 px. Remember widths from 224 to 384 px.
Highlight the 12 px divider grip on hover. Keep a single hairline.
Support dragging and focused Left or Right steps of 16 px. Page Up and Page Down scroll focused text.

After places, reserve 360 px for a single pane or 640 px for two.
If the remainder cannot fit 224 px plus the grip, hide the panel temporarily.
Restore the saved width when space permits.

### Properties

**Drive Properties** (W-153). Pair the title with `usb` or `hard-drive` and Close.
Put the 48 px icon beside a semibold name and muted traits such as “exFAT · Removable”.

For mounted volumes with known usage, draw a 112 px ring with a 12 px stroke.
Draw used space clockwise from the top over `track`. Use `progress` below 90% and `error` from 90%.
Centre the percentage in `headline-md` above a muted “used”.

Give Used and Free a 12 px swatch each. Keep Total neutral.
Use muted labels and `data-md` figures with exact bytes.
If the volume has no mount point, show “Not mounted. Mount it to see how full it is.”

If usage is unknown, show “Its free space could not be read.”
Below a hairline, show only facts from the device service.
Include mount point or size, device, filesystem, UUID, access, encryption, maker, model, kind, connection and removability.
Close (Esc) is primary. Enter also closes the window.

**Entry Properties** (D-041, W-170). Open one window per entry above the parent.
Start at 560 × 680 px and allow 440 × 480 px.
Follow the title bar preference. Include the type icon, `<name> — Properties` and Close with Rustphin decorations.

Put an outline icon and name on each tab. Mark the active tab with semibold text and a 2 px underline.
Ctrl+Tab and Ctrl+Shift+Tab move between tabs. Folders use General and Permissions.

Use the Settings panel treatment with 120 px muted label columns.
For a single fact, keep the label and omit a heading that repeats it.
Preserve the accessible label. Use headings for related facts such as Dates.

| Tab | Contents |
| --- | --- |
| General | Place a 96 × 64 thumbnail or 48 px type icon beside the name and type. Show Opens with and Change… for files. Change… sets the default without opening the file. Show Location with `folder-open` to reveal the entry in a new tab. Include size, exact bytes, file size on disk and available dates. For a folder, progress from “Calculating size…” to the count so far and the final total. |
| Permissions | Show user, group and others with their access choices. Include folder entry options and Custom for mixed permissions. Offer “Allow running the file as a program” for files. Advanced expands the mode in words and octal and the Read, Write and Run grid. Explain that only an administrator can change ownership. Offer the owner a group choice from their groups. For a folder, the last line of Access is the box “Give everything in this folder the same permissions” with the note “Files that cannot be run stay that way. Links do not change.” (W-289). |
| Checksums | Offer “Check a download”, a `data-md` expected value and Paste. Recognise MD5, SHA1, SHA256 or SHA512 by length. Calculate and report the verdict in words with `circle-check` or `triangle-alert`. Each checksum offers Calculate, progress with Stop, then the value and Copy. |
| Details | Show dimensions, megapixels, format and colour for PNG, JPEG, GIF, WebP and BMP. Show MIME type, size, modification date and link target where available. Exclude tags, ratings and comments. |

Outline pending controls with 2 px `primary-bright`.
Keep the pending count beside Close (Esc) and Apply (Enter) in the `chrome` footer.
Enable Apply only when changes wait.

### Operations and questions

**Batch rename** (mockups 15 and 16). Use a 640 px dialog with `pencil` and Replace, Pattern and Case segments.
Replace offers Text to find, Replace with and Regular expression.
Pattern offers Start, Step and the counter explanation. Keep each extension.
Case offers lower case, upper case and capitalised words.

Align Current name and New name in `data-md` columns.
Mark unusable names with `error` and describe the problem next to the rule, above the preview.

When no name changes, show “Nothing would change. Edit the rule to give the files new names.”
Disable Rename (Enter) while a problem remains or nothing changes.

**Questions**. Use `rustphin_view::questions` wording. Start with the consequence, target or question and an icon.
Examples include “Delete for good?”, “Move to the trash?”, “Empty the trash?” and “Close the window?”.

Use muted explanation text, `body-sm` labels, `data-md` values and the names at risk.
Show keys on the buttons. Allow single-letter answers only outside text fields.

| Question | Actions and defaults |
| --- | --- |
| Name conflict | Stop (Esc), Skip (S), Replace or Merge (R), Keep both (Enter). Offer “Do the same for all other conflicts (A)”. |
| Failed entry | Stop (Esc), Skip (S), Try again (Enter). |
| Run an executable | Cancel (Enter), Open (O), Run (R). Keep all 3 outlined. |
| Wrong password | Name the archive. Keep the retry field masked. |

**Problems**. Open Details from a partial result or “Files: Show what the last operation left out” from the palette.
If nothing is missing, say “The last operation left nothing out.”
Otherwise title the dialog `<operation>: what was left out`.
Pair each `data-md` path with its muted `body-sm` reason. Scroll beyond 384 px and provide Close.

**Checkboxes**. Use `content`, a `border-strong` edge, a `text` check and a 2 px focus ring.
Make the label clickable. Use `selection` and `on-selection` for selected field text.

**Activity line**. After 300 ms (`operation_board::QUIET_PERIOD`), show the oldest running operation on `chrome-raised`.
Show the count of other operations if present.
Use a muted `copy`, `move`, `trash`, `undo-2`, `pencil`, `package-open`, `file-archive` or fallback `loader` icon.
Put the sentence above the muted `data-sm` figures.

Give the 6 px progress bar one fifth of the width and at least 80 px.
Use `progress` on `track`. For unknown totals, sweep only when motion permits.

Offer Details (“Show every running operation”) and `circle-stop` (“Stop this operation”). A copy or a move also has `pause` (“Pause this operation”) before Stop. While it is paused, the button is `play` (“Resume this operation”) and “Paused” takes the place of the speed and the time remaining (W-286).

- Show speed after the first whole second. Use `transfer::Meter` with weight 0.3 for the latest second.
  Show bytes per second for transfers and entries per second for trash or deletion.
- Estimate remaining time after 3 whole seconds if totals are known and speed exceeds zero.
  Divide the remaining amount by speed. Show exact seconds below 10 seconds, then round in 5 second steps.
  Use minutes or hours with 5 minute steps for longer estimates.

**Operations dialog** (W-149, W-272). Open Details or “Files: Show operations” from the palette.
Use a 480 px dialog titled “Operations” with Close (Esc).
After the same 300 ms delay, show one card per operation, oldest first.
Scroll the body when necessary. Tab visits Stop on each card and then Close.
Give each card a `border-strong` outline and 12 px padding.

| Card element | Treatment |
| --- | --- |
| Heading | Muted operation icon, `body-md` sentence, `pause` or `play` for a copy or a move, and `circle-stop` with “Stop this operation”. |
| Progress | Full-width 6 px bar and muted `data-sm` counts such as “4 of 12 items · 51.2 MiB of 150.4 MiB”. |
| Current entry | Show “Preparing…” before the first entry. Elide the middle of the path in muted `data-sm`. |
| Speed | Start with “Measuring the speed…”. Show the speed and estimate together. Keep the peak on the right in muted text. |
| Graph | Use `graph` to draw a 48 px history with a 1 px `progress` line over a `track` baseline. Scale to the peak over 60 seconds. Add one point per second on the right. Always include numeric speed. |

Remove the card when the operation ends. After the last card leaves, close the dialog and show the result.
Keep a question above the Operations dialog until the user answers it.
When empty, show “Nothing has run yet. Each copy, move or other operation is listed here until Rustphin ends.”

**Finished operations** (W-272). List them under the running ones, latest first, with the heading “Finished” and “Clear list”.
Keep the last 50 in memory only. Include creations and renames, which give no notice.
Give each its notice icon, its sentence, then the time and a duration of 1 second or more in muted `data-sm`: “14:32, took 3 s”.
When it left out several entries, name the first 5 with their reasons, then “and N more”.
Offer “Try again” (`rotate-cw`) once when every entry left out is one that the user picked. Never offer it for a permanent deletion.
Offer “Copy report” (`copy`): the sentence, the time and every entry left out, as text.

### Notices and folder states

**Notice line**. Use 44 px after an operation or while connecting to a network folder.
Pair the result with an emerald `circle-check`, muted `info` or `triangle-alert`.
Include Undo (Ctrl+Z) only for reversible results, and Redo (Ctrl+Shift+Z, `redo-2`) after an undo. Include Details for skipped entries.

Offer “Dismiss this message”. Dismiss ordinary results after 6 seconds (`NOTICE_TIME`).
Keep pending notices until the result arrives.
Keep problems on `error-surface` with `error-border` and an `error` icon until dismissal.

**Blur status**. If Glass lacks compositor support, place a 32 px line above activity and notices.
Use a muted `info` icon and “Background blur unavailable; using the opaque theme.”
Dismiss for the window until blur changes. Omit this line when the user forces Opaque.

**Title bar preference**. Apply decoration changes to new windows only.
With KDE decorations, KWin supplies the title bar and resize edges. Omit Rustphin’s own frame.

- **Filter bar:** a 16 px `funnel` icon, a 32 px field (at most 360 px)
  labelled "Filter by name", and a close icon button (tooltip "Close the
  filter (Esc)").
- **Empty, loading and error states**. Replace the list with a 32 px icon, `headline-md` heading and muted guidance up to 440 px wide.
  Use `loader` for loading and `folder-open` for an empty folder.
  Pair `eye-off` with Show hidden and `search-x` with Clear filter.
  For an unreadable folder, show `folder-x` in `error` and give the reason in the status line.
  Offer Back or Up with its key and Home folder.
- **Rename field:** 28 px inside the row, on `content` with a 2 px
  `primary-bright` outline, the name in its list size, the stem selected
  (`selection` with `on-selection`). Enter or leaving the field keeps the name; Escape
  cancels. A name that cannot be used stays open under Enter, saying why;
  left, it is cancelled and the reason shown as an error notice (W-214).
  A place's name field in the panel does the same.
- **Tooltips** (RUNE's `help`): after 600 ms of hover, the label then the key in
  parentheses, in `body-md` `text` on `surface-raised` with a 1 px
  `border-strong` outline and 8 px padding; a long one wraps at 440 px. It
  opens 4 px below its control, centred under it, and is kept inside the
  window (W-156). A tooltip is a note, not a menu: it has no royal-blue outline or glow.

### Drag and scroll

Start a system drag with entry URIs and a picture of the entry pressed.
For 2 or more entries, the picture is 2 cards, one behind the other, 56 by 40 px in all. A `primary` badge shows the count in `on-primary`. The cards use `surface-raised` and a 1 px `text-disabled` outline.
Outline a folder of the location bar with 1 px `border-accent` while files are over it. The "…" of the location bar takes no drop.
A folder in a pane or in the location bar, the "…" and a tab open after 0.8 s under a drag.
Pull a tab more than 1.5 strip heights up or down to give it a window. The tab shows at 40% opacity while it would leave.
Show `hover` on a target folder. Use a 2 px `primary-bright` outline on a pane target.
The rubber band uses a 1 px `primary-bright` outline over `hover`.
During place reordering, keep the name under the pointer.

If the source supports Ask, Ctrl copies and Shift moves.
For an unspecified action, open a menu at the drop point (W-213).
Offer Move here (`folder-input`, Shift), Copy here (`copy`, Ctrl), Link here (`link`), a separator and Cancel (`x`, Esc).
Escape or a click outside cancels the operation.
For sources such as Dolphin that cannot request Ask, KWin reports Copy with or without Ctrl.
Show the menu in both cases (W-221a).

Use the RUNE scrollbars in file views and places (W-215, W-218).
Use a 4 px thumb, 8 px on hover or drag, inset 4 px to clear the resize edge.
Draw `text-muted` at 50% opacity, rising to 65% on hover or drag.
Leave the track clear. Keep the thumb visible when content exceeds the viewport.

Use vertical scrolling for Details, Icons and places. Scroll Compact horizontally.
Draw over the end padding. Dragging moves the thumb directly.
A press beside it pages towards the pointer and repeats while held.
Menus, dialogs and the palette use RUNE defaults.

### Interface icons

Compile bundled Lucide SVGs from `crates/rustphin/icons` through `build.rs`.
Use 16 px by default, 12 px for chevrons and badges, 20 px for palette results and 32 px for states.
Use `command` for the palette, `settings` for Settings and `loader` for pending work.
Pair `arrow-up-from-line` with Unmount and `power` with Safely remove.
Use `circle-check` for completion, `triangle-alert` for problems and `shield-alert` for active administrator mode.

## Do's and Don'ts

- Use the front matter for colours, sizes, spacing and radii. Add missing tokens here before implementing them.
- Do check every new surface or text pair in both glass (over white) and opaque
  modes, and add it to the contrast tests in `colors.rs`.
- Do pair colour with a shape, icon or text for every state: selection,
  current place, focus, sort direction, errors, disabled items, usage.
- Do give every icon-only control a tooltip with its label and key, and every
  command a keyboard or palette path.
- Do use the same label for a command in the menu, the palette and the
  tooltip: they all read `rustphin_view::commands`.
- Do use JetBrains Mono only for data that is aligned or read exactly.
- Don't leave anything inside the window blurred at rest, or rely on blur to
  read it; blur inside the window belongs to transitions only (D-043).
- Use a single accent. Keep floating surfaces free of soft shadows.
- Limit RUNE effects to state feedback in the design colours. Only effects can contain gradients.
  Omit effects under Reduced and Off (D-043).
- Keep text off bare `window-glass`. Follow the size limits in [Typography](#typography).
- Use only the 3 squircle radii in [Shapes](#shapes).
- Limit royal blue to the roles in [Colors](#colors) and the specified Settings controls.
- Don't follow the system colour scheme; do use the system icon theme for file
  types.

## Changes from the earlier design

| Change | Effect |
| --- | --- |
| W-264, 2026-12-14 | D-054 returned the base to the neutral Obsidian greys (`#0D0D0D` to `#E0E0E0`, no tint) and the accent to Figma's royal blue `#305CDE`, with `#214DCF` under the pointer and `#829DEB` for rings, edges and progress. |
| W-256, 2026-12-14 | D-053 replaced the original 2 px corners with continuous 4, 8 and 12 px corners. |
| W-148, 2026-11-14 | Drive cards gained a semibold name, usage figures, filesystem, traits and a drive menu. D-039 changed usage bars to `progress`. |
| W-147, 2026-11-14 | D-038 replaced navy with charcoal. Neutral selections gained a 2 px marker. Default buttons changed from `#2D4CC8` to `#4169E1`. Destructive buttons gained a separate fill. Focus and progress took the lighter blue. Usage bars and activity icons went neutral. Menus and dialogs gained an accent outline and halo. The cyan and subtle primary tokens retired. |
| D-026 and W-096 | Reduced 36 px rows, 15 px names and a 52 px toolbar to the current compact scale. Kept the 3 families, 4 px grid, opaque fallback, keyboard model and solid floating surfaces. |
| W-079, 2026-11-08 | Replaced obsidian with navy. Added `primary-subtle`, `chrome-raised-*`, `text-disabled`, `error-border` and `track`. Selection changed from `#3457D5` to `#2D4CC8` and muted text from `#C3CAD9` to `#AEB8CC`. Added menu icons and keys, palette icons and trails, the Properties thumbnail, status zones, Undo in results and question titles. |

## Implementation status

### Release baseline and pending changes

The [interface plan](UI_REDESIGN_PLAN.md) described work after 0.2.0. Its 5 stages are built (W-259 to W-263).
Follow the target above where older mockups differ.
The table gives the release code of 0.4.0 and what is still open from that target.

| Area | Release | Pending work |
| --- | --- | --- |
| Corners | W-256 supplies `widgets::Squircle` and the 4, 8 and 12 px radii in D-053. RUNE owns its tooltips. | Reuse the helper for inset fills. Preserve KWin frame ownership. |
| Toolbar | W-259: `toolbar::view` draws what `Toolbar::fit` keeps at the window width, measuring labels with RUNE. It reserves Location, the palette icon, the insets, the gaps and, below 640 px, the drawer button. A separator is a 1 × 16 px `primary-bright` line centred in a 12 px gap, in the toolbar and in its Settings preview (W-266). Split view, Show hidden files and Filter by name keep `selection` and a 2 px marker while on. The location field is 32 px high. | Group spacing in the Settings preview only approximates the toolbar. |
| New and View | W-259: New has a 48 px target with a 12 px `chevron-down`. View cycles through 4 modes on a 32 px button. | None. |
| Tabs | W-260: the strip uses `chrome-raised`. Each tab keeps its whole slot as the target and draws a 28 px `rounded.md` fill 4 px in. The active tab has `content`, `body-md-strong` and a 2 px top marker 8 px in from each end. No rules stand between tabs. The active tab scrolls into view. | None. |
| Places and files | W-260: the current place and the Folders tree draw an 8 px-inset `rounded.md` fill inside the whole-row target. The place marker is 4 px inside the fill; icons start 16 px from the panel edge, and group chevrons line up with them. Details already has a 4 px inset. Selection keeps every name and figure still, and the shine plays once, never on a row scrolled back (W-195, W-197). Size and Items read from the right. W-261: the Columns path uses `current`, not `selection`. | None. |
| Segments | W-263: `widgets::segment` and `widgets::segments` draw Settings, batch rename and Compress to… options inside one 8 px contour on `content`, with hairline seams; each option keeps its own keyboard target. | None. |
| Command palette | W-262: the visible trail reads “View · active pane”; the accessible description keeps the category and the whole detail. Every result reserves its edge. The empty message names the scope and the query. | None. |
| Other surfaces | Settings and entry Properties have their own windows. The Preview panel and quick preview share a body. W-262: the quick preview names the entry first, with its facts underneath; closing it leaves the keyboard on its entry. W-263: a Properties group whose only fact has the group's name shows no heading over it. | Check larger text at the minimum window size. |

### Existing capabilities

The editable location field offers up to seven local folder suggestions
in a solid surface directly beneath the location bar (W-225). It uses the
menu row height, padding and radius, with the file selection fill and its
leading marker for the highlighted option. The list floats above the pane
and the text field keeps the keyboard while an option is highlighted.

Filename search (W-226) replaces the active pane's listing while open. The
search field uses the filter field's height and tokens. Virtual result rows
use the palette row height, with the name above its containing folder and a
leading selection marker. A status line reports progress, empty results and
limits. Show in Folder reveals the chosen result in the normal pane.
Under the field, segments choose Names or Contents and three buttons open the
menus of type, size and date (W-281). A filter in use has the selection fill
and a `primary-bright` outline. The menu checks the choice that holds. A match
in a file adds its line number and the line to the result's second line.

Rustphin uses RUNE (D-042, W-173) since 2026-11-21.
The main window has its own title bar and resize bands, location crumbs, tabs and split panes.
The places panel includes groups, separators, folded counts, Remote and Devices.
Drives have 3 display styles and a Properties window with a usage ring.

The 4 view modes share selection, zoom and keyboard commands.
The interface also includes thumbnails, inline rename, the filter, status lines, banners and menus.
The command palette and Settings buttons replace the old Actions button (W-154, W-156).

Operations use the activity and notice lines, the Operations dialog, questions and a problems list.
Batch rename and Compress to… have their own cards.
The Settings window uses the search, sections and controls from the W-155 [mockup](mockup/SettingsDialog_Refined/).
Rustphin keeps its own type scale, corners and depth.

The [motion plan](history/plans.md) led to the following behaviour (W-174, W-192).

| Implemented | Limit |
| --- | --- |
| Refused names shake beside the reason. Ctrl+wheel keeps the row under the pointer. Status digits roll and loading pulses. | Virtual rows land immediately on a sort, rename or live change. |
| Hovering over a folder row, a folder in the location bar or a tab during a drag for 0.8 s opens it. Folders and places show target outlines. | The spring-loaded folder has no fill progress. Icons and Compact accept drops on the displayed folder without a per-entry outline. |
| Places lift during reordering, unfold in place and accept drops. Drive bars fill and look tiles move their outline. | The desktop draws external drags. Rustphin has no separate in-window drag chip for those drags. |
| `RUSTPHIN_MOTION_BENCH` exercises a 500,000-entry folder. | See [status](status.md) for the open first-frame issue. |

Service menus (S15) put top-level actions after Open with and the remainder under Actions.
Nested menus open on the same side or reverse direction at an edge.
Show the action icon or an application outline. Submenus use the menu outline.
“Context menu settings…” opens Settings › Context menu. Each row gives the icon, name, source and switch.

The optional Preview panel (W-228) shares the quick preview's read and
body rendering. It keeps its width and enabled setting across restarts.

Browse Archive (W-233) uses a solid modal card with an archive heading, the
current member folder, an Up button and a Close button. Its virtual list
shows folders first with a folder icon, names, and declared file sizes when
known. The keyboard cursor uses the file selection colours and bar. Reading,
empty folders, and unavailable catalogues each have a message in the body.

W-234 adds a checkbox to each extractable member, a selection count, and
Extract Selected To… in the footer. The keyboard cursor still opens folders
with Enter. Space toggles the checkbox and the count follows the marked
members across folders.

W-236 adds Preview Text in the footer. Enter on a text member also opens its first 512 KiB in memory.
Rustphin reads the excerpt without unpacking the member. Select text and use Copy excerpt.
Contents or Backspace returns to the listing.

Disk Usage (W-276) uses a solid modal card of 800 × 560 px or less, with a
`chart-column` heading, the List and Map segments, an Up button and the path.
Below the list or the map, one line gives the selected entry in full. The next
line gives the total and says how complete it is.

| Part | Rule |
| --- | --- |
| List | Rows of 36 px, the largest first: icon, name, a bar of 120 × 4 px in `activity` on `track`, the percentage and the size. Leave the bars out in a window narrower than 560 px. The cursor uses the file selection colours and bar. |
| Map | One area for each entry, as large as its space, with 2 px between areas and corners of 4 px. Folders use `selection` and files use `panel`. The icon and the label name the kind too. The selected area has an outline of 2 px in `accent`. An area shows its name and size when they fit. A tooltip always gives them. Entries smaller than 24 × 24 px share the last area. |
| Footer | Stop while the folders are measured, then Measure Again. Move to trash (after the measuring), Show in Folder, Open (primary, for a folder) and Close. |
| Partial sizes | “…” while a folder is measured, “+” where something is missing, “—” for what is not measured. The line below gives the reason. |

The Shortcuts page of Settings (W-285) lists every command with its key caps and a `pencil` button.
The activity line and the Operations cards have Pause and Resume for copies and moves (W-286).
Git status marks (W-288) follow the table in the section on views. The Permissions tab of a folder ends with a box for its contents (W-289).

Select by pattern (W-277) uses the dialog frame of 480 px with one field. The
line below the field gives the count of matching entries as the user types.
The menu of a tab has Duplicate tab, Move to new window and Close tab.

An entry that a command shows in its folder is scrolled into view (W-276).

Show in groups (W-240) places headings above Details groups.
Group by initial letter for Name, extension for Type or one of 4 ranges for Size.
Dates use Today, Yesterday, Earlier this week, Earlier this month, Earlier this year and individual older years.
With folders first, folders form the first group. Permissions, Owner and Group have no groups.

A heading has the height of a row, the `label-sm` type in upper case and the
muted text colour on the content surface. It sticks to the top of the list
while its group scrolls. The keys and the rubber band select entries only.

The Icons view shows groups too (W-244): each group starts a new line of
icons under a 32 px heading. Up and Down keep the column and pass over the
headings; on a shorter line they go to its last icon. The Compact view
shows no groups.

Items (W-241) shows immediate folder counts, right-aligned like Size.
Show “…” during counting. Leave files empty. If folder counting is off, leave the column empty.
The heading has no sort action.

W-239 opens an archive inside the archive. An archive member shows the
archive icon. Enter or a click lists its members in the same card. The path
line shows the inner archives and the folder, joined with `/`. Up or
Backspace at the root of an inner archive returns to the member in the
archive that holds it. The list of an inner archive has no checkboxes.

Keep Preview Text in the footer. Replace the count and Extract with the following guidance.

> To extract members of an inner archive, extract the inner archive first.

The quick preview footer includes all 4 arrow icons (D-044). Mockup 42 shows only left and right.
Batch rename uses `arrow-right` before a new name (W-184).

### Differences from earlier mockups and remaining limits

- **Mockups' column order:** the mockups draw Name, Size, Modified, Type; the
  maintainer chose Name, Type, Size, Modified (W-187).
- **Since the switch to RUNE (W-173i):** tooltips are RUNE's own (`help`);
  their delay, size and colours were not checked against this document.
  The list's and the places panel's scrollbars follow it since W-215. The screens were compared with the Qt
  build while it was built (W-173b–h) but not yet with the mockups
  (docs/testing.md, "Mockup comparison"). Menus are drawn inside the window,
  so a menu near an edge stays within it.

- **Narrow Settings**. Below 720 px, replace the page list with a scrolling row of tabs.
  Keep the selected icon and name visible with an underline. Left and Right change pages.
- **Line heights:** the `lineHeight` tokens (`text::LINE`, `HEADING_LINE`,
  `TITLE_LINE`) set the lines of text that wraps (sentences in dialogs,
  states, notes and tooltips). A single line is centred in its row and
  keeps the font's own height.
- **Error banner:** the pane's re-read banner has no "Details…" or dismiss
  button; Details is on the notice line, since operation results are
  window-level, and the problems dialog has no "Copy list".
- **Title bar menu:** right-clicking Rustphin's own title bar opens KWin's
  window menu by asking KWin for its "Window Operations Menu" shortcut over
  D-Bus (the maintainer's choice, 2026-11-15). KWin places that menu at the
  window's top-left corner, not under the pointer; KWin offers no public call
  that would place it there.

The palette offers **Recover original names after interruption** for the current folder.
Browsing never starts recovery. Invalid records, changed files and occupied original names produce actionable errors.
Dialog bodies and folder states scroll at minimum size. Menus can open above their trigger.

Lint with `npx @google/design.md lint docs/DESIGN.md`.
The contrast tests in `colors.rs` cover glass over white, opaque mode and hidden entry opacity choices.
The design linter reports 4 outline tokens without component references.
The format lacks component properties for `border`, `border-accent`, `glow` and `error-border`.
See [Colors](#colors) for their use.
