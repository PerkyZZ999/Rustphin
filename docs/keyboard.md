# Keyboard checklist (R-004, R-107)

The keyboard-only checklist R-004 asks for. Each row compares Dolphin's
default shortcut, read from its source (`dolphinmainwindow.cpp`,
`views/dolphinviewactionhandler.cpp`, KDE standard shortcuts), with
Rustphin's binding. Rustphin follows Dolphin wherever it has the same
action. "Replayed" names the scenario in docs/testing.md that exercised it
by keyboard in an isolated session; "—" means bound but not replayed yet.

Last reviewed: 2026-11-08 (W-076o to W-076r), Dolphin source at `master`.
A test checks Rustphin's column against `commands.rs` in every run of the gate.
Since W-123 (2026-11-14), `crates/rustphin-view/src/commands.rs` defines every key that Rustphin binds, once.
Menus, tooltips and the palette show the first key of a command. Settings, Shortcuts lists all keys.
The user can give a command another key there, or none (W-285). This file lists the keys that Rustphin comes with. The user's key takes the place of all keys of its command. A key needs Ctrl, Alt or Meta, or must be a function or navigation key. Rustphin refuses a key that another command has. A key that edits text, such as Ctrl+C, works only in the file list. The keys of the menus, the context menu and type-to-jump do not change.
The test `keyboard_md_lists_the_table_s_keys` fails when a row in this file and the table disagree.
The test does not check the selection-movement, type-to-jump and context-menu rows, or the prose about the places panel.

One part of the window catches each key (`Catcher` in `commands.rs`).
Window shortcuts work wherever the focus is.
The list catches the file commands: copy, cut, paste, copy location, duplicate, move to trash, delete, properties, and copy or move to the other pane.
These commands work only while the file list has the keyboard and no text field has it.

7 keys also edit text: the arrows, Enter, Backspace, Home, End, Tab and Escape.
The key handler of the pane or the places panel owns these keys.
It also owns F2, F10, Ctrl+Shift+N, Ctrl+A, Ctrl+Shift+A and /.
So these keys never act while you type a name.

## Navigation

| Action | Dolphin | Rustphin | Replayed |
|---|---|---|---|
| Back | Alt+Left, Backspace, Back key | Alt+Left, Backspace, Back key | K9 (Back key not replayed) |
| Forward | Alt+Right, Forward key | Alt+Right, Forward key | — |
| Up one folder | Alt+Up | Alt+Up | K9 |
| Home folder | Alt+Home | Alt+Home | K9 |
| Reload | F5, Refresh key | F5, Refresh key | — |
| Edit location | Ctrl+L, Alt+D, F6 (selects the location; again returns to the view) | same (also from the places panel) | K8, K9, K19 |
| Search files by name or contents | Ctrl+F | Ctrl+F | N8, CS1 |
| Open selected | Enter | Enter | N2 |
| Move selection, first/last, page | arrows, Home/End, Page Up/Down | same, with Shift to extend | S6, F12, L1 |
| Type to jump to a name | letters | letters | K10 |

While you edit the location, Rustphin suggests matching local folders for an absolute path, a relative path or a path under `~/` (W-225).
To get a suggestion for a hidden folder, start its name with a dot.

While suggestions show, Up and Down move the highlight.
Tab completes the highlighted folder, or the first folder.
Enter opens the highlighted folder, or submits the typed path.
Escape closes the suggestions before it leaves the field.
Without suggestions, Tab follows the normal focus order. See N5e in docs/testing.md.

Filename search (W-226) looks inside the active local folder and its
subfolders. Up and Down highlight a result while the query keeps focus.
Enter shows the highlighted result or the first match in its folder.
Escape returns to the saved listing and selection. Tab reaches Names or
Contents and the menus of type, size and date (W-281). Ctrl+I still filters
the current folder. Settings uses its own page search.

## Selection and view

| Action | Dolphin | Rustphin | Replayed |
|---|---|---|---|
| Select all | Ctrl+A | Ctrl+A | S7 |
| Invert selection | Ctrl+Shift+A | Ctrl+Shift+A | S3 |
| Select by pattern | (none) | Ctrl+S: `*` stands for any characters and `?` for one; without them, names that hold the text match | SA1 |
| Clear selection | Escape | Escape (closes the filter first) | — |
| Icons / Compact / Details | Ctrl+1 / Ctrl+2 / Ctrl+3 | same | V1 |
| Columns view | Ctrl+4 | Ctrl+4 (Miller columns: Left goes up, Right enters the focused folder) | MC1 |
| Zoom in / out / reset | Ctrl++ / Ctrl+- / Ctrl+0 | same (Ctrl+= too) | V3 |
| Zoom with the wheel | Ctrl+wheel | Ctrl+wheel, the line under the pointer staying put | — |
| Preview panel | F11 | F11 | PP1 |
| Resize the Preview panel | — | Left / Right on its focused divider | PP2 |
| Page through text in the Preview panel | — | Page Up / Page Down with the preview text focused | PP3 |
| Select or copy preview text | — | Ctrl+A / Ctrl+C with preview text focused | TXT1 |
| Browse Archive | (external archive opener) | Choose Browse Archive from the file menu or command palette. In the browser, use Up / Down, Home / End, Enter to open a folder, Backspace to go up, and Esc to close | AB1 |
| Extract selected archive members | (external archive opener) | Space checks or unchecks the current member. Use Tab to reach Extract Selected To… and Enter to choose the destination | AB4 |
| Disk Usage | (Filelight) | Choose Disk Usage from the menu of a folder, a place or a drive, or from the command palette. In the dialog, use Up / Down (all 4 arrows on the map), Home / End, Enter to open a folder, Backspace to go up, Delete to move the entry to the trash, F5 to measure again and Esc to close | DU2 |
| Edit tags, rating and comment | (Information panel) | Tags and rating… in the menu of the selection, or the command palette (W-309) | TG1 |
| Find duplicates | (none) | Choose Find duplicates from the menu of a folder or of empty space, or from the command palette. In the dialog, use Up / Down, Home / End, Space to choose a file, Delete to move the chosen files to the trash and Esc to close (W-308) | FD1 |
| Quick preview | not offered | Space (while a name is being typed it goes to the name) | QP1 |
| Show hidden files | Ctrl+H, Alt+. | Ctrl+H, Alt+. | — |
| Filter by name | Ctrl+I, / | Ctrl+I (toggles), / | K17 |
| Context menu | Menu key, Shift+F10 | Menu key, Shift+F10 | J16, K12 |

## Files

| Action | Dolphin | Rustphin | Replayed |
|---|---|---|---|
| New folder | F10 | F10, Ctrl+Shift+N | F1 |
| Open terminal here | Shift+F4 | Shift+F4 | NT6 |
| New file | (menu) | Ctrl+Alt+N | — |
| Rename | F2 | F2 (several files: batch rename) | B1 |
| Rename the next / previous entry | Tab, Down / Shift+Tab, Up in the name field | same: the name typed is kept first | SA2 |
| Move to trash | Delete | Delete | F3 |
| Delete permanently | Shift+Delete | Shift+Delete (confirmed) | Q8 |
| Cut / Copy / Paste | Ctrl+X / Ctrl+C / Ctrl+V | same | C1 |
| Paste as link | (none) | Menu of empty space, command palette: a symbolic link to each file copied (W-284) | LK1 |
| Add to tray | (none) | Menu of an entry, command palette: collects entries from any folder, to copy or move together (W-305) | TR1 |
| Undo | Ctrl+Z | Ctrl+Z | — |
| Redo | Ctrl+Shift+Z | Ctrl+Shift+Z: what the last undo took back, until another operation changes something | — |
| Properties | Alt+Enter | Alt+Enter (nothing selected: the folder shown, as in Dolphin) | I5 |
| Duplicate here | Ctrl+D | Ctrl+D, context menu, palette: "name copy.ext", then "name copy (1).ext"; the copies are selected (D-021) | K18 |
| Copy location | Ctrl+Alt+C | Ctrl+Alt+C, context menu (remote folders give their address) | K12 |

Ctrl+V with a copied picture, such as a screenshot, writes it as "Pasted image" with its format's extension (W-282).
If the clipboard also holds files, Ctrl+V pastes the files.

## Tabs, split view and panels

| Action | Dolphin | Rustphin | Replayed |
|---|---|---|---|
| New tab | Ctrl+T | Ctrl+T | K9 |
| Close tab | Ctrl+W | Ctrl+W | T4 |
| Next / previous tab | Ctrl+Tab, Ctrl+Page Down / Ctrl+Shift+Tab, Ctrl+Page Up | same | T2, J8 |
| Activate tab 1–9 / last | Alt+1…Alt+9 / Alt+0 | Alt+1, Alt+2, Alt+3, Alt+4, Alt+5, Alt+6, Alt+7, Alt+8, Alt+9 / Alt+0 | K9 |
| Move tab left / right | (none) | Ctrl+Shift+Page Up / Ctrl+Shift+Page Down | — |
| Duplicate tab | (none) | Tab menu, command palette | SA3 |
| Move tab to new window | (tab menu: Detach Tab) | Tab menu, command palette | SA4 |
| Reopen closed tab | Ctrl+Shift+T (last 6) | Ctrl+Shift+T (last 6, split panes included) | K11 |
| Split view | F3 | F3 | D1, K9, K10 |
| Focus other view | Ctrl+F3 | Ctrl+F3 (toggles the two views), Tab (also visits the places panel) | Tab: K10. Ctrl+F3 is taken by KWin's default desktop switch, so it never reaches Dolphin or Rustphin on a default Plasma desktop |
| Copy / move to other view | Shift+F5 / Shift+F6 | Shift+F5 / Shift+F6 | K10 |
| Places panel shown | F9 | F9 (in a window under 640 px: opens or closes the places drawer) | PD1 |
| Folders panel shown | F7 | F7 | FT1 |
| Add folder to Places | (none) | Ctrl+Shift+D (Ctrl+D until D-021), button, drag | K2, K18 |
| Focus places panel | Ctrl+P | Ctrl+P | K9 |
| Quit | Ctrl+Q | Ctrl+Q: ends Rustphin and closes all its windows, also when it keeps running in the background (D-031) | K9, BG5 |
| New window | Ctrl+N | Ctrl+N: on the folder shown, as Dolphin | NW1 |
| Command palette | KDE command bar (from KXmlGui, not Dolphin source) | Ctrl+Shift+P | Q1 |
| Settings | Ctrl+Shift+, (Configure Dolphin) | Ctrl+Shift+, | ST1 |

## Places panel (focused)

These keys act only while the places panel has the focus and no text field is in edit (K7, K8).

| Key | Action |
|---|---|
| Up, Down | Move the cursor. |
| Enter | Open the place, or mount the device. |
| F2 | Rename. |
| Delete | Remove. Also acts on a separator (W-152). |
| H | Hide or show. Only without a modifier. |
| Alt+Up, Alt+Down | Move the place up or down. Also acts on a separator (W-152). While the panel has the focus, it takes these keys before the window's Alt+Up (up one folder) (W-123). |
| Left, Right | Fold or unfold a group. |
| G | Move the place to the next group. Only without a modifier. |
| Menu, Shift+F10 | Open the places menu. On a drive card, open the drive menu: Open, Open in new tab, Mount or Unmount, Safely remove, Copy location (W-148). |
| Tab | Move the focus to the pane. |
| Escape | Return to the pane. |

A drive's actions (Mount, Unmount, Safely remove) have no key. The drive menu has them.

Ctrl+Shift+G (new group) is a window shortcut. It works from anywhere and moves the keyboard to the panel to name the group.

"List or hide hidden places" has no key. The panel's menu and the palette have it.
Change icon… is in the places menu. In its dialog, the arrow keys choose, Enter applies and Escape cancels (W-209).

Tab goes to the active tab of the tab strip. Left and Right go from tab to tab, and Space shows the tab (W-303).

## Not offered yet

- These commands have no key. Use the menus, the toolbar or the palette:
  - Folders first, Show in groups, and sort by each of the 9 columns.
  - Extract, Compress, and Recover original names.
  - The trash actions: open, restore, empty.
  - The running operations (the transfer dialog, W-149), pause or resume copies and moves, stop an operation,
    and close the notice.