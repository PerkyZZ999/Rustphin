# Requirements

What Rustphin is for, what it must do, which slices deliver it, and which acceptance criteria are still open.

Status: **MVP boundary confirmed by the user, 2026-10-12.**

Conventions:
- Priority: **must** (MVP cannot ship without it), **should** (in the MVP, first to cut if needed).
- Validation: **test** (automated, headless), **bench** (repeatable measurement), **ui-test** (scripted in an isolated KWin session), **manual** (checklist run by the author).
- "Reference machine" means the author's desktop: Plasma 6.7 on Wayland, 16 threads.
- Evidence is dated and names the interface it was seen on (GPUI until W-114i, Qt until W-173i, RUNE since 2026-11-21). A ticked criterion about the interface's own behaviour that was last seen on Qt or GPUI stands for the shared logic in the lower crates; its replay on RUNE is listed in docs/requirements.md.

### MVP — functional

#### R-001 — Browse directories
- **Priority:** must
- **Description:** Open a local directory, show its entries, navigate into folders, back, forward, up, and to a typed path.
- **Acceptance:**
  - [x] Opening a directory lists every entry Dolphin lists for it, with hidden files off by default and a toggle to show them. (W-078: K15 side-by-side with Dolphin, same 10 entries and order; S1 checks for Ctrl+H.)
  - [x] Back, forward and up work with mouse and keyboard; history is kept per tab. (W-078: K14 toolbar clicks, Alt+Left/Right, Alt+Up, Backspace; separate history per tab.)
  - [x] A breadcrumb location bar switches to an editable path field; an invalid path shows an inline error and keeps the current view. (W-078: Slice S1 checks, N5/K8.)
  - Location suggestions (W-225) complete local folder names without blocking the window. Selection preserves filename bytes. Changing panes, editing the path again or dismissing the list discards earlier results. Remote addresses submit directly through the existing mount action.
  - [x] Activating a file opens it with the system default application; executables and `.desktop` files ask before running.
  - [x] An unreadable directory shows an inline error state, not a crash or an empty view. (W-078: Slice S1 checks, N4.)
- **Validation:** test (model), ui-test (navigation), manual (open-with)

#### R-002 — Live updates
- **Priority:** must
- **Description:** The view reflects changes made by other programs.
- **Acceptance:**
  - [x] Files created, renamed, changed or deleted outside Rustphin appear in the open view within 1 second without a manual refresh. (W-078: W-025 U1/U2; K14 content change shown within 1 s.)
  - [x] Selection and scroll position survive an update unless the selected entry was removed. (W-078: W-025; K14 in an 81-entry scrolled list. A renamed entry counts as removed.)
- **Validation:** test

#### R-003 — View modes, sorting and zoom
- **Priority:** must
- **Description:** Icons, compact and details views, with sorting and zoom.
- **Acceptance:**
  - [x] Three view modes are selectable per tab: icons, compact, details. (W-078: K14 icons and details tabs side by side; W-019.)
  - [x] Details view has name, size, modified and type columns; clicking a header sorts by it and toggles direction. (W-078: W-018, W-022 O1–O3.)
  - [x] Sorting is natural and case-insensitive by default ("file2" before "file10"), with folders first as an option, on by default. (W-078: K14 incl. the new View: Folders first toggle.)
  - [x] A fourth mode, Columns (Ctrl+4), shows Miller columns: the folders above and the focused folder's entries beside the pane's folder. (W-245: headless test and MC1, 2026-12-09.)
  - [x] Zoom changes icon size in all three modes. (W-078: W-019, V3; K14 details zoom in/out/reset.)
  - [x] View mode, sort and zoom are remembered between sessions. (W-078: W-021, W-022 P1/P2.)
- **Validation:** test (sort order), ui-test (modes)

#### R-004 — Selection and keyboard operation
- **Priority:** must
- **Description:** Every MVP function is reachable without a mouse.
- **Acceptance:**
  - [x] Click, Ctrl+click, Shift+click, rubber-band, select all and invert selection work. (W-078: W-020, W-022 S2/S3, W-024, W-073e.)
  - [x] Arrow keys, Home/End, Page Up/Down move focus; typing letters jumps to the next matching name. (W-078: W-020, K10, K14 Page Down/Shift+Page Down.)
  - [ ] Every action in R-001 to R-016 has a keyboard path, and the default shortcuts match Dolphin's where an equivalent exists. (Shortcuts: one command table in `rustphin_view::commands`, tested against docs/keyboard.md and for clashes (W-123); every docs/keyboard.md key replayed on Qt in W-114h and W-123. Keyboard-only pass on Qt, Shift+Tab included, W-076t (K20, K21); W-076u gave the problems dialog a keyboard path (the palette's "Files: Show what the last operation left out"); open: the transfer dialog not seen keyboard-only.)
- **Validation:** ui-test, manual (keyboard-only checklist)

#### R-005 — Tabs
- **Priority:** must
- **Acceptance:**
  - [x] Open, close, reorder and switch tabs by mouse and keyboard; middle-click a folder opens it in a new tab.
  - [x] Open tabs and their locations are restored on next start.
- **Validation:** ui-test

#### R-006 — Split view
- **Priority:** must
- **Acceptance:**
  - [x] A tab can be split into two panes with independent locations, each with its own view settings.
  - [x] Copy and move between panes work by drag-and-drop and by keyboard. (Keyboard: done in S4 with Ctrl+C/X/V; drag-and-drop: S5.)
- **Validation:** ui-test

#### R-007 — File operations
- **Priority:** must
- **Description:** Create folder, create empty file, rename, copy, move, trash, permanently delete.
- **Acceptance:**
  - [x] Each operation works on single and multiple selections, including nested folders, symlinks (not followed on copy of the link itself) and names that are not valid UTF-8.
  - [x] Operations run in the background with progress, speed, remaining count and a cancel control; the UI stays responsive.
  - [x] A copy or a move can be paused and resumed. While it is paused, nothing is written and folders still open (W-286).
  - [x] A long or failed operation tells the user through the desktop when no Rustphin window has the keyboard (W-287).
  - [x] Links are made with Paste as link and with Link here on a drop (W-284).
  - [x] A name conflict offers skip, overwrite, rename and "apply to all"; nothing is overwritten without that choice.
  - [x] A cancelled or failed copy leaves no partial file under the final name.
  - [x] A move across filesystems removes the source only after the copy is complete and verified by size.
  - [x] Delete sends to trash by default; permanent delete requires explicit confirmation.
  - [x] Copies use reflink or `copy_file_range` where the filesystem supports it.
  - [x] Copies and moves keep the user's extended attributes (tags, comments) and access lists. When a drive does not store them, the notice says for how many entries. (W-299)
  - [x] A copy or a move that does not fit the drive says so before it writes. (W-299)
- **Validation:** test (property and fault-injection tests in temporary directories), manual

#### R-008 — Undo
- **Priority:** must
- **Acceptance:**
  - [x] Rename, move, copy, create and trash can be undone in reverse order within the session.
  - [x] Undo refuses, with an explanation, when the affected files have changed since the operation.
  - [x] Redo does what undo took back, in order, until another operation changes something. It runs as a new operation, so it never replaces a file without a question (W-273).
- **Validation:** test

#### R-009 — Trash
- **Priority:** must
- **Acceptance:**
  - [x] Trash follows the freedesktop trash specification, including per-volume trash directories, so items trashed in Rustphin appear in Dolphin's trash and the reverse.
  - [x] The trash view supports restore and empty trash (with confirmation).
- **Validation:** test, manual (interop with Dolphin)

#### R-010 — Drag-and-drop
- **Priority:** must
- **Acceptance:**
  - [x] Dragging within and between Rustphin panes, tabs and windows copies or moves, with a modifier or menu to choose.
  - [x] Dragging files out to Dolphin and to at least one non-KDE application delivers them. (W-114g, isolated session: a file dragged into Dolphin (Copy Here) and into Nautilus, a GTK application, arrived with the original kept. Not yet tried on the maintainer's desktop.)
  - [x] Files dropped from other applications are accepted onto a view or a folder.
  - [x] Names with spaces and non-ASCII characters survive the round trip.
- **Validation:** ui-test (with Dolphin), manual (non-KDE app)

#### R-011 — File clipboard
- **Priority:** must
- **Acceptance:**
  - [x] Copy and cut in Rustphin paste correctly in Dolphin; copy and cut in Dolphin paste correctly in Rustphin, with cut resulting in a move.
  - [x] Cut items are shown dimmed until pasted or the clipboard changes.
  - [x] A copied picture pastes as a new file (W-282).
  - [x] Names with spaces and non-ASCII characters survive the round trip.
  - [x] Where the compositor lacks a data-control protocol, copy and paste still work inside Rustphin and the limitation is reported once. (W-076i on the GPUI interface: isolated KWin connection with both data-control interfaces hidden; copy/cut/paste and the one-time notice verified. The fallback is in the platform (`clipboard::for_session`, `LocalClipboard`) and the notice in `OperationBoard::picked_up`, both unchanged by the Qt switch; not replayed on Qt.)
- **Validation:** ui-test (with Dolphin), test (URI encoding)

#### R-012 — Places and place groups
- **Priority:** must
- **Description:** A places panel shared with KDE, plus user-defined collapsible groups.
- **Acceptance:**
  - [x] Places from the shared KDE places file are shown; adding, renaming, removing and hiding a place in Rustphin is visible in Dolphin, and the reverse.
  - [x] The user can create, rename, reorder, collapse and delete groups, and move places into and out of them by drag-and-drop and by keyboard.
  - [x] A group's collapsed state and order persist between sessions.
  - [x] A grouped place still appears, ungrouped, in Dolphin and KDE file dialogs; the shared file remains valid for them after any Rustphin edit.
  - [x] Deleting a group does not delete its places.
  - [x] A window under 640 px opens the places panel as a drawer and keeps the docked choice for a wider window (W-243, PD1).
  - [x] F7 shows a Folders panel, as in Dolphin: a tree that follows the active pane and reads each folder only when it opens (W-242, FT1).
  - [x] A place's or drive's icon can be chosen from about 100 bundled ones (half for development, the internet and computers) through its menu and put back; the choice persists and is never written to the shared file. (Asked for by the maintainer on 2026-11-22; W-209.)
- **Validation:** test (shared-file round trip against fixtures), ui-test, manual (Dolphin interop)

#### R-013 — Devices
- **Priority:** must
- **Acceptance:**
  - [x] Removable and internal volumes appear in the places panel with name, and with capacity usage when mounted.
  - [ ] Mount on activation, unmount and safely remove work; plugging and unplugging updates the list without restart. (Implemented and tested against a mock service; not yet tried on a real drive.)
  - [ ] A failed unmount (device busy) shows the reason. (Tested against the mock service; not yet seen on screen.)
- **Validation:** test (against a mocked UDisks2 service), manual (real USB drive)

#### R-014 — Thumbnails and icons
- **Priority:** must
- **Acceptance:**
  - [x] File-type icons come from the system icon theme by MIME type.
  - [x] Images show thumbnails, generated off the UI thread and only for visible entries. Scrolling away releases pending work once no other view needs it (W-227).
  - [x] PDFs show their first page and videos their first frame, when the optional renderers are installed (D-056, W-280).
  - [x] Thumbnails are read from and written to the shared freedesktop thumbnail cache, so they are reused by and from Dolphin.
  - [x] A corrupt or oversized image never crashes or stalls the application.
- **Validation:** test (cache format, malformed inputs), manual

#### R-015 — Command palette and fuzzy jump
- **Priority:** must
- **Acceptance:**
  - [x] One shortcut opens a palette that lists every application action with its shortcut and runs the chosen one.
  - [x] Typing fuzzy-matches actions, places, open tabs and recently visited folders; Enter navigates or runs.
  - [x] Results update within 50 ms of a keystroke with 10,000 recent locations.
  - [x] Recent-location history is stored locally and can be cleared.
- **Validation:** test (matching and ranking), bench, ui-test

#### R-016 — Advanced batch rename
- **Priority:** must
- **Acceptance:**
  - [x] With several files selected, rename opens a dialog offering find/replace (plain and regular expression), a pattern with counters (start, step, padding), and case changes.
  - [x] A live preview shows old and new names for the whole selection before anything is changed.
  - [x] Conflicts (duplicate targets, existing files, invalid names) are flagged in the preview and block applying.
  - [x] Applying is all-or-nothing and is a single undo step.
- **Validation:** test, ui-test

#### R-017 — Default file manager integration
- **Priority:** should
- **Acceptance:**
  - [x] A desktop entry lets Rustphin be set as the default handler for folders.
  - [x] "Show in folder" requests from other applications (the `org.freedesktop.FileManager1` D-Bus interface) open the folder and select the item.
  - [x] Paths and `file://` URLs given on the command line open as tabs.
- **Validation:** test (D-Bus), isolated desktop scenarios I1, I10 and I12; observed in W-068 (2026-10-19); on the Qt interface, FileManager1 ShowItems and ShowItemProperties and a handed-over launch in W-114g, W-114i and W-116b (I1, I10). Real-user default registration is not changed by tests.

#### R-018 — Context menu and properties
- **Priority:** should
- **Acceptance:**
  - [x] Right-click offers the operations of R-007 to R-011 relevant to the selection, plus "Open with" listing applications registered for the MIME type.
  - [x] A properties view shows name, type, size (computed in the background for folders), times and permissions, and can change permissions.
  - [x] A folder can give its permissions and group to everything in it, and undo gives each entry its old ones (W-289).
- **Validation:** isolated desktop scenarios I2–I9, I11 and I13; observed in W-068 (2026-10-19), with limits in docs/history/validation.md; replayed on the Qt interface in W-114h and W-116b (I2–I9, I13); Properties as a window with tabs, the group and checksums, W-170 (PR1–PR9).

#### R-019 — Settings window (after the MVP, D-029)
- **Priority:** could (requested by the maintainer on 2026-11-12, beyond the MVP)
- **Acceptance:**
  - [ ] "Settings…" in the Actions menu, the palette command and Ctrl+Shift+, open one Settings dialog over the window with General, Appearance, Views, Toolbar, Places, Confirmations, Shortcuts and About pages, reachable by mouse and keyboard. (W-106b–g on GPUI: all eight pages, opened from the palette and Ctrl+Shift+,; pages by Up/Down, a page by Page Up/Down, drop-downs by arrows. Qt: opened by Ctrl+Shift+, and the palette, General, Views, Toolbar, Shortcuts, Places and About pages seen (W-114f, W-114h, W-116a). Open: Tab through the controls was not seen moving.)
  - [ ] Every change applies at once in every window and survives a restart; each page can be reset to its defaults; a damaged or newer settings file never stops Rustphin starting and is never overwritten. (Applies at once and survives restarts on screen, Reset seen on every page with settings (GPUI); a damaged, unreadable or newer settings file is kept, saving is turned off and the user told, unit-tested and seen on screen on Qt (W-140, `saved_file`). Open: a second window following a change was not seen.)
  - [x] The Toolbar page adds, removes and reorders toolbar actions and separators, chooses icon only or icon and words per action, and restores the default toolbar; the responsive rules still apply. (W-106f: TB10–TB15 on screen; the narrowing rule unit-tested.)
  - [ ] Each page's settings do what docs/history/plans.md describes, with today's behaviour as the default. (Built W-106c–g on GPUI with today's defaults. Three differences from the plan accepted by the maintainer, D-030: no "system format" for dates; hidden files fade from 60 %, not 30 % (AA); toolbar items move by buttons, not by dragging. Unticked 2026-11-14: the Qt interface stores but ignores two Appearance choices: Look (glass or opaque; only `RUSTPHIN_OPAQUE` turns the glass off) and Title bar (Rustphin's or KDE's; the window is always frameless with Rustphin's title bar).)
  - [x] The Shortcuts page changes the key of any command, refuses one that another command has, and puts the first keys back (W-285).
  - [x] About shows the version, the licence text, credits and where Rustphin keeps its files; nothing is fetched from the network. (W-106b, ST2–ST4.)
- **Validation:** unit tests of the settings model (defaults, parsing, migration from version 2); isolated desktop scenarios per page; mockups approved by the maintainer first (W-106a).

#### R-020 — Background mode (after the MVP, D-031)
- **Priority:** could (requested by the maintainer on 2026-11-13, beyond the MVP)
- **Acceptance:**
  - [x] With "keep running" on, closing the last window leaves Rustphin running, and the next window (launcher, a folder sent by another application, the command line) shows its folder within 200 ms of the request on a warm machine, whatever the font cache holds. (W-110b on GPUI: 41 ms after a close, 94 ms after a background start; BG3, BG4, BG7. Qt (W-114c3): later launches handed over in 16–18 ms and opened a fresh window; the time to the window's first frame was not measured on Qt.)
  - [x] One Rustphin process runs per session; a second launch hands its request to it and exits without starting the UI toolkit; if the running one does not answer within 2 s, the launch starts its own. (W-110a: 12 ms hand-over on screen; the time limit unit-tested. Qt: W-114c3, W-114i.)
  - [x] With no window open, Rustphin's own memory (RssAnon) is at most 60 MB and it uses no CPU while nothing happens. (Qt, W-114c3: 53.7–54.9 MB after closing the last window over three cycles (the engine is deleted and `malloc_trim` returns freed memory), 9.8 MB after `--background`; no CPU time over 5 s. GPUI: 41 MB and 11.6 MB, W-110e.)
  - [x] Ctrl+Q, the palette's Quit and `rustphin --quit` end the process; closing windows does not. (BG3, BG5, BG8.)
  - [x] The login switch adds or removes exactly one autostart entry and changes nothing else. (Unit-tested; BG6.)
  - [ ] New windows get the focus when the request carries an activation token. (Qt: a launch's token, and a FileManager1 caller's `startup_id` (W-120), are handed to Qt as `XDG_ACTIVATION_TOKEN` before the window asks for activation; the private-bus test sees the token delivered. KWin's focus needs a real token, so it is not yet seen: the maintainer's desktop.)
  - [x] With "keep running" off, Rustphin behaves as before W-110. (BG9.)
- **Validation:** private-bus tests of the hand-over and `--quit`; unit tests of the autostart entry; isolated-session scenarios for closing, reopening, a second launch and quitting; memory and wake-up measurements with no window.

#### R-021 — Compress and extract (after the MVP, D-032)
- **Priority:** could (requested by the maintainer on 2026-11-13, beyond the MVP)
- **Acceptance:**
  - [x] Extract › offers Extract here (one top-level item lands as it is, otherwise a folder named after the archive), Extract into "name/", Extract and trash archive (trash only after everything extracted) and Extract to… for ZIP, TAR (plain, .gz, .bz2, .xz, .zst) and 7Z; other formats (RAR, ISO, CAB, LHA, CPIO, RPM, DEB, lone compressed files…) are read through libarchive inside the engine, and what libarchive cannot read (encrypted RAR or 7Z, ARJ…) through 7-Zip or unrar, still inside the engine, with a readable message when neither is installed (D-036). (W-111: every entry on screen with ZIP and 7Z, every TAR variant in engine tests; W-119: ISO, CPIO and a lone .gz on screen through libarchive; 7-Zip with a password in unit tests against the real 7-Zip; RAR not tried: no RAR fixture.)
  - [x] Compress › makes "name.zip" and "name.tar.gz" named as Dolphin does; Compress to… offers ZIP, TAR.GZ, TAR.XZ, TAR.ZST and 7Z at three levels. (W-111: ZIP and 7Z on screen, all five in round-trip tests.)
  - [x] Name clashes go through the conflict question; nothing is overwritten without a choice; a stopped or failed operation leaves no partial result. (W-111: clashes on screen; Stop and a fault at every step in engine tests.)
  - [x] Progress and Stop in the operation bar; Undo moves what was made to the trash, and restores a trashed archive. (W-111: progress, Stop button and Undo on screen; stopping part-way in engine tests, not on screen.)
  - [x] A hostile archive cannot write outside its destination, create devices or set-ID files, or fill the disk unnoticed; a damaged archive or wrong password ends with a readable reason. (W-111a: hostile-TAR, free-space and damaged-archive tests; `archive_entry` fuzzing.)
  - [x] Encrypted ZIP and 7Z ask for a password, which is never logged or kept. (W-111e: AES ZIP on screen, wrong then right, no trace in the log; 7Z through the same engine path in tests.)
- **Validation:** core tests with fake `Fs` and fault injection; hostile-archive fixtures; the `archive_entry` fuzz target; isolated-session scenarios for each entry, a clash, Stop, Undo and a password.

#### R-022 — KDE service menus (v0.2.0, D-044)
- **Priority:** should (v0.2.0, D-040).
- **Acceptance:**
  - [x] An action from a system service menu whose `MimeType` matches every
    selected entry appears under Actions, and choosing it starts its `Exec`
    with those files (an isolated-home scenario with a fixture service menu
    that writes its arguments to a file).
  - [x] `X-KDE-Priority=TopLevel`, `X-KDE-Submenu`, the URL-count keys and
    `MimeType` groups and parents behave as docs/history/plans.md's table says (unit tests
    over fixtures shaped as the six service menus installed on the maintainer's
    machine, D-045).
  - [x] A service menu neither executable nor owned by root is not offered.
  - [x] Switching an action off in Settings › Context menu hides it in every
    window at once and survives a restart.
  - [x] The parser is fuzzed for the usual bounded campaign without a finding.
- **Validation:** unit tests in `rustphin-platform` (parsing, matching) and
  `rustphin-view` (menu placement), headless window tests of the menu, an
  isolated-session scenario (docs/testing.md, new SM1–SM4), fuzzing.

#### R-023 — Quick preview (v0.2.0, D-044)
- **Priority:** should (v0.2.0, D-040).
- **Acceptance:**
  - [x] Space on a picture shows it within 200 ms for a 12-megapixel JPEG on
    the maintainer's machine; Space or Escape closes it and the focus is where
    it was.
  - [x] ←/→ move through the folder in the view's order, the preview following;
    Enter opens the file with its default application.
  - [x] Text shows up to 512 KiB or 8,192 lines (W-232). A 1 GiB text file previews as fast as a
    small one.
  - [ ] A file that cannot be previewed shows its facts and says so; a
    damaged picture says it could not be read; no read blocks the UI thread
    over 16 ms (R-101's rule). (Facts, damage and every read seen without a
    commit over 16 ms, W-181c; open on W-185: laying out a text that holds an
    arrow or another symbol took 266 ms, once per process. Since W-220 a file
    name with ☃ or 漢 lays out in 13–24 ms; a previewed text has not been
    re-measured.)
  - [x] Space is prioritized over queued pane thumbnails and falls back to file facts after two seconds (W-227).
  - [x] The card is announced as a dialog named for the entry; every control
    has a name and the keys work without a pointer (R-107).
- **Validation:** headless window tests (opening, moving, closing, the
  states), bounded-read unit tests, the frame log while moving through a
  folder of pictures, an isolated-session scenario (docs/testing.md, new
  QP1–QP5).

#### R-024 — Details columns (v0.2.0, the maintainer's request of 2026-11-22)
- **Priority:** should.
- **Acceptance:**
  - [x] By default the details view reads Name, Type, Size, Modified, all
    four in a window of the default size.
  - [x] Settings, Views adds, removes and reorders columns; every open window
    follows at once and the choice survives a restart.
  - [x] Created, Accessed, Permissions, Owner and Group can be added; each
    sorts from its heading and from the palette.
  - [x] R-101's re-sort and memory targets hold with the added details.
  - [x] Items can be added (W-241): the entries directly inside each folder,
    from the folder count. Its heading does not sort.
- **Validation:** unit tests of order, fit and saving; headless window tests
  of both windows; an isolated-session scenario (docs/testing.md, DC1–DC3);
  `rust-tc bench-listing`.

#### R-025 — Folder sizes (v0.2.0, D-046)
- **Priority:** should.
- **Acceptance:**
  - [x] With a warm cache every child's size of a 500,000-file tree shows
    within 250 ms on the maintainer's machine, a folder under 10,000 files
    within 50 ms.
  - [x] Totals equal `du -s --apparent-size` less the folders' own sizes, on
    fixtures with hard links, links, unreadable folders and deep trees.
  - [x] Leaving a folder stops its counting within 50 ms.
  - [x] While counting, scrolling keeps R-101 (at most 5% dropped frames) and
    R-102's memory limits hold.
- **Validation:** walk tests on fixture trees, model tests over a fake walker,
  headless window tests, isolated-session scenarios (docs/testing.md,
  FS1–FS4), the scroll benchmark while counting.

#### R-026 — Disk Usage (W-276)
- **Priority:** should (queue item 6, approved 2026-12-08).
- **Acceptance:**
  - [x] The entries of a local folder rank by the space that they have on the
    disk. Totals equal `du`, less the blocks of the folder itself.
  - [x] A file with several links counts once. No other mount and no link is
    entered. Remote filesystems are refused with a reason.
  - [x] A result that is stopped or cannot read everything says so.
  - [x] The list and the map work with the keyboard alone.
  - [x] Disk Usage changes no file, but can move the selected entry to the trash through the operation engine (I-06, W-307).
- **Validation:** scan tests on fixture trees, ranking and map tests, headless
  window tests, isolated-session scenarios (docs/testing.md, DU1–DU5).

### MVP — non-functional

#### R-101 — Responsiveness at scale
- **Priority:** must
- **Acceptance:** on the reference machine, in a directory of 500,000 entries on a local filesystem:
  - [x] First entries are visible within 200 ms of opening (warm cache) and the UI accepts input throughout loading. (D-022: opening a folder in a running window; application startup is outside this. W-073g: 59–78 ms in every view mode; input during loading W-073e. Qt interface: 91.9 ms (W-114d) and 136.2 ms (W-114h).)
  - [x] Re-sorting by any column completes within 500 ms once the sizes and dates it needs have been read. The first read has no fixed limit, but the list is shown in name order with a loading indicator while it runs, and details appear from the top of the list first. (Reworded 2026-10-12 with the user's agreement: on a cold disk cache the read is bounded by the disk, 5.3 s for 500,000 files.) (W-078: rust-tc bench-listing, slowest re-sort 92.7 ms in W-077b; name order with loading indicator and details from the top in W-023/W-073c. Qt interface: re-sort by size 129.9 ms (W-114d) and 88.0 ms (W-114h) to the frame showing all 500,000 rows.)
  - [x] Scrolling holds 60 frames per second: no more than 5% of frame intervals during sustained scrolling exceed 1.5 × the refresh period, in each view mode. (Reworded 2026-11-08 by D-019 with the maintainer's agreement; previously "at the 95th percentile".) (W-085 on GPUI: details 3 dropped (0.25%), icons 1 (0.08%), compact 0 of 1,199 intervals. Qt interface, details: 0 of 1,200 dropped (W-114d, W-114h), 2 of 1,200 (0.17%) while details loaded during a mode switch (W-114d); icons 2 (0.17%, the interval with the switch) then 0, compact 1 (0.08%) then 0 of 1,200 (W-150, 2026-11-15). Isolated KWin at 60 Hz; not measured on a physical display.)
  - [ ] No UI-thread task exceeds 16 ms in listing, sorting, metadata or thumbnail code paths. (Reopened on RUNE 2026-11-22, W-185: the first file name with a symbol such as → in a process took a 308 ms commit, and its folder's first entries 380.7 ms; since W-220 (2026-11-27) such a folder shows in 13–24 ms with no commit over 16 ms, and W-205 is what keeps this open. Before that: D-022: application startup is outside this. Measured on GPUI: model callback 0.8 ms (W-073e), thumbnail updates 0.56 ms and draws 9.3 ms while 2,000 were made (W-073f). Qt interface: listing, sorting and metadata still run on the core's workers; task times on the Qt thread are not measured separately (W-114d), only through the dropped-frame counts above; the theme icon provider draws icons on the Qt thread (W-116a, not re-measured).)
- **Validation:** bench (headless core), ui-test with frame timing

#### R-102 — Memory
- **Priority:** should
- **Acceptance:**
  - [x] Resident memory with one 500,000-entry directory open stays under 400 MB; closing the tab returns to within 50 MB of the starting figure.
- **Validation:** bench; W-073b (2026-10-22, GPUI interface), final default release in isolated KWin: 130332 KiB small baseline, 162124 KiB large/details tab, 150112 KiB after closing that tab (19.3 MiB above baseline). Qt interface (W-114d): own memory 124–156 MB with 500,000 entries and their details; closing the tab (W-150, 2026-11-15, release build): 247,976 KiB with a small folder, 302,640 KiB with the 500,000-entry tab in details, 290,948 KiB after closing it (42.9 MiB above the start; RssAnon 79,548 → 134,084 → 122,392 KiB). RUNE with W-188 (2026-11-22, release build, details with nine facts an entry): 113,348 KiB with a small folder, 251,156 KiB with the 500,000-entry tab (peak 274,432), 162,852 KiB after closing it (48.3 MiB above the start). With folders' sizes (W-189d, the same day), a closed tab's free memory handed back: 110,228 → 250,376 KiB (peak 257,228) → 119,688 (9.2 MiB above the start). Reloading such a folder grew memory by about 25 MB each time until W-115 capped the allocator's arenas (2026-11-15).

#### R-103 — Data safety
- **Priority:** must
- **Acceptance:**
  - [x] No code path overwrites or permanently deletes user data without an explicit user choice in that operation.
  - [x] Killing the process at any point during copy, move or batch rename leaves every source file either intact or fully present at its destination. (W-083 under D-020: a killed batch rename keeps every file's bytes intact under journal-recorded temporary names, and the next start restores the original names automatically; copy/move per W-036/W-072.)
  - [x] Configuration and place-group files are written atomically (write, sync, rename).
- **Validation:** test (fault injection, kill tests). W-071 (2026-10-22) demonstrates batch rename/undo recovery after SIGKILL, including recovery killed in turn; W-083 recovers interrupted renames at the next start (D-020), and W-134/W-135 harden the recovery record's parser. W-072 adds file/directory ordering and late-error fault tests. Settings, place groups and folder views that cannot be read, are damaged or come from a newer Rustphin are kept and never overwritten (W-140, W-143). Physical power loss remains unverified.

#### R-104 — Robustness with untrusted input
- **Priority:** must
- **Acceptance:**
  - [x] Names with control characters, invalid UTF-8, or 255-byte length are displayed safely and are operable. (W-078: W-075b H2/H3.)
  - [x] Malformed images, places files and `.desktop` files produce an error state, never a crash. (W-078: H1, W-075b, W-075c H4; bounded fuzzing, not exhaustive.)
  - [x] Browsing, previewing and thumbnailing execute no file content or file-defined command. Optional PDF, video and audio previews use fixed sandboxed helpers (D-050–D-052).
- **Validation:** test (fixtures and fuzzing of parsers)

#### R-105 — Visual design
- **Priority:** must
- **Acceptance:**
  - [ ] A single dark theme as specified in `docs/DESIGN.md`: obsidian translucent surfaces (D-038, D-054) with compositor blur behind the window, royal-blue accent, squircle corners (D-053, which replaced the 2-pixel corners), Inter / JetBrains Mono / Space Grotesk. (Tokens and bundled fonts in place; blur through `KWindowEffects` was confirmed on the maintainer's desktop with the Qt spike (W-114b2), not yet with the current build.)
  - [x] Floating surfaces inside the window (menus, palette, dialogs) are tinted opaque, since in-window blur is unavailable. (`rustphin_view::colors` test `floating_surfaces_stay_solid_in_the_translucent_theme` pins the `raised` surface opaque in the glass theme (W-078d, moved with the tokens in W-114c1); the QML menus, palette and dialogs paint with it. The look on the real desktop stays under the first R-105 criterion.)
  - [x] Where the compositor offers no blur protocol, or the user turns transparency off, the window is opaque and every text element still meets WCAG AA contrast (4.5:1). (Accepted by the maintainer on 2026-11-08 on token-level evidence: `opaque_theme_meets_contrast_minimums` checks every text/surface token pair used by the views, menus, palette and dialogs at 4.5:1, and W-078c found all colours come from those tokens; the opaque fallback was observed in isolated sessions (W-076h/j). No per-screen pixel audit was made.)
  - [ ] Text meets WCAG AA contrast over the blurred background in the worst case tested (a white window behind).
  - [x] Colours, spacing, radii and type sizes come from one set of design tokens. (`rustphin_view::colors` and `metrics` implement DESIGN.md and reach RUNE through `crates/rustphin/src/theme.rs`. No colour or font-size literal outside `theme.rs` (grep of `crates/rustphin/src`, 2026-11-21, W-173i). The Qt audit was 2026-11-14, the GPUI one W-078c.)
- **Validation:** test (token contrast), manual (visual review on the real desktop)

#### R-106 — Progressive disclosure
- **Priority:** must
- **Acceptance:**
  - [x] The default window shows only: places panel, tab strip, location bar, the view, and a minimal status line.
  - [x] Secondary controls (view options, filters, split, operation details, properties) appear on hover, selection, shortcut or through the palette, and each is reachable in at most two steps. (W-082: filter bar on Ctrl+I, / and the palette, replay K17; J4 for the others; operation progress shows by itself while one runs.)
  - [x] Nothing available only through hover lacks a keyboard or palette path.
- **Validation:** manual (design checklist), ui-test (reachability)

#### R-107 — Accessibility baseline
- **Priority:** should
- **Acceptance:**
  - [ ] Keyboard-complete operation (R-004) with a visible focus indicator everywhere. (Keyboard-only pass on Qt, W-076t, 2026-11-15: the window and the Settings, Properties, question, batch rename, Compress dialogs and the palette, K20, K21, Q1; found and fixed a pane without a visible focus, Shift+Tab going forward, the Settings page list out of Tab's reach, checkboxes in the desktop's colours. K22 (W-076u) added a keyboard path to the problems dialog and replayed it and the context menu; the View menu's entries all have keys. Open: the transfer dialog not seen keyboard-only, since copies on the test volume finish at once.)
  - [x] The entry list, places panel, tabs and dialogs expose names and roles to assistive technology (AT-SPI), with gaps listed. (Qt interface, W-114h: entries are list items by name and report "selected", toolbar buttons are named with a Press action, the places panel is a named panel with a "Places" list and a named width separator, a question is a dialog by its title with pressable buttons. Gaps: some buttons are unnamed (W-116b, W-117); tabs and the palette were not re-checked on Qt. The GPUI interface was checked through AccessKit in W-074a–i. The Orca pass was dropped by D-023.)
- **Validation:** manual

#### R-108 — Privacy
- **Priority:** must
- **Acceptance:**
  - [x] The application makes no network connections of its own and collects no telemetry.
  - [x] All stored history is local, documented, and clearable.
- **Validation:** test (`deny.toml` bans HTTP clients, TLS, telemetry crates and, since the Qt switch (W-114i), the async-net/http crates GPUI brought; `cargo tree -i http` finds none), source review and traced runs showing only local sockets (W-077, on the GPUI interface), manual. Amended 2026-11-08 by D-018: previously "no network crates or sockets in the dependency audit", which GPUI could not meet; with GPUI gone the exception is no longer used.

#### R-109 — Platform and build
- **Priority:** must
- **Acceptance:**
  - [x] Builds with the minimum Rust (1.100 since D-035) and current stable, with libwayland, Vulkan and libarchive (Qt and KF6 WindowSystem until W-173i), from a clean checkout with one documented command (`rust-tc run`; checks with `rust-tc doctor`, which also checks the minimum version).
  - [ ] Runs on Plasma 6 Wayland; missing optional services (UDisks2, data-control, blur) degrade the related feature with a visible notice rather than failing to start. (UDisks2: the places panel says the devices could not be listed (`PlacesPanel::devices_failed`); data-control: the one-time clipboard notice (R-011). Blur: since W-146c the Qt interface uses the opaque theme when KWin offers no blur and says "Background blur unavailable; using the opaque theme." on a status line, and chooses the theme again whenever the settings change or a window becomes active (`settings::Look::theme`, unit-tested). Not ticked: the line and the switch were not seen on a compositor without blur (UI_SCENARIOS AP6).)
  - [x] One local command runs formatting, lints, the test suite and the headless benchmarks (`rust-tc doctor`, which ran QML format and lint from W-116a to W-173i; `rust-tc bench-listing` for R-101). There is no hosted CI; the repository is on GitHub without one (D-037).
- **Validation:** test (local check command)

### Later (not in the MVP)

- L-001 — Search. W-226 implements cancellable recursive filename search in visible local folders, with a 1,000-result limit and a reveal action. W-281 adds search inside files and filters for type, size and date. Baloo integration remains open.
- L-002 — Embedded terminal panel
- L-003 — KDE service menus in the context menu. Done as slice S15 (W-180).
- L-004 — Version-control status overlays. W-288 marks new, changed, ignored and conflicted entries of a Git repository. See docs/testing.md, GM1.
- L-005 — Preview panel. W-228 adds the optional, resizable, selection-driven panel using the same reads as Space. The panel saves its width and folds away on narrow windows. See docs/testing.md, PP1–PP3.
- L-006 — Miller columns view. Done as the Columns view (W-245).
- L-007 — Quick preview (Space). Done as slice S16 (W-181, R-023).
- L-008 — Native network protocols (beyond kio-fuse paths)
- L-009 — Light theme and following the system colour scheme
- L-010 — Tags, ratings and comments. Done as I-05 (W-309): the attributes that KDE uses (`user.xdg.tags`, `user.baloo.rating`, `user.xdg.comment`), a Tags column, and `tag:` and `rating:` in the search.
- L-011 — Archive browsing and compress/extract actions. Compress and extract done as R-021 (W-111, W-119). W-233 adds Browse Archive for one selected local archive, including folders implied by member names. The browser reads headers in the background. W-234 extracts marked members and folder subtrees into a new archive-named folder in the chosen destination. It stages and records the operation through the usual engine and checks whether the source archive changed. To extract members of an archive reached through a symbolic link, open the original archive. W-239 browses archives inside the archive, in memory. Opening members with an application remains in the approved follow-on queue.
- L-012 — Packaging (Arch package, Flatpak)
- L-013 — Translations
- L-014 — Running operations with elevated privileges. Done as Act as Administrator through KDE's kio-admin helper (D-027, D-028, W-098; docs/architecture.md); the real-desktop check W-098e is open.

### Non-goals

- A line-by-line port of Dolphin or of KDE Frameworks.
- X11, macOS and Windows.
- Imitating Breeze widgets.
- Any network service, account or telemetry.

### Traceability to the brief

| Brief item | Requirements |
|---|---|
| Core local workflow | R-001 to R-011, R-013, R-014, R-017, R-018 |
| Place groups | R-012 |
| Command palette and fuzzy jump | R-015 |
| Advanced batch rename | R-016 |
| Obsidian frosted glass, progressive disclosure | R-105, R-106 |
| Success signal: daily driver for two weeks | R-001 to R-018, R-103, R-104 |
| Success signal: 500,000 entries without stalls | R-101, R-102 |

## Brief

Status: **agreed 2026-10-12**. Items marked (A) remain assumptions.

> **Status (2026-11-14): kept as the agreed brief; not rewritten.** Problem,
> outcome, defining features and design direction still hold. What has
> changed since, and where it is recorded:
>
> - **UI toolkit:** the brief's fallback became the toolkit. The interface is
>   Qt 6 Quick and QML through cxx-qt 0.10 (D-034, W-114i); GPUI and GPUI-Kit
>   are gone, and the open question about GPUI's drag, clipboard and blur was
>   answered for Qt in the W-114a spike (docs/history/plans.md).
> - **Minimum Rust version:** 1.100 (D-035), not 1.95.
> - **Repository:** also on GitHub (D-037), still with no hosted CI.
> - **Scope beyond the MVP, added by the maintainer later:** acting as
>   administrator through KDE's kio-admin helper (D-027, D-028), a Settings
>   window (R-019), background mode (R-020), compress and extract (R-021,
>   through libarchive and 7-Zip, D-036), remote folders through kio-fuse
>   (D-004, W-080).
> - **Place groups vs `user-places.xbel`:** decided in D-008 (Rustphin's own
>   `place-groups.toml` beside the shared file).
> - Current requirements are in docs/requirements.md, the architecture in
>   docs/architecture.md, the look in docs/DESIGN.md, and the phase and success
>   signal's progress in docs/status.md.

### Problem
Dolphin is a capable file manager, but its UI/UX has accumulated friction and its architecture keeps much work (sorting, role updates) bound to the main thread and to KDE Frameworks. The user wants a file manager with Dolphin's strengths, a modern UI/UX, some new features, and an architecture designed around Rust's strengths (parallelism, memory safety, cheap concurrency).

### Users
- Primary: the project author and KDE Plasma (Wayland) users who use Dolphin today.
- Secondary: Linux users on other desktops; supported where it costs little, never at the expense of Plasma integration. (A)

### Outcome
A Rust file manager, re-architected rather than ported line-by-line from Dolphin, that replaces Dolphin as the daily driver on Plasma for local file management, without losing interoperability with the rest of the desktop (drag-and-drop, clipboard, places, thumbnails, default-file-manager integration).

### Positioning
Plasma daily driver. Plasma integration (places, devices, service menus, icon theme) takes priority over cross-desktop generality.

### Defining features (beyond Dolphin)
1. **Place groups** — user-defined collapsible categories in the Places panel, each holding several folders ("sub-places").
2. **Command palette and fuzzy jump** — keyboard-driven palette for actions and fuzzy navigation to folders and recent locations.
3. **Advanced batch rename** — patterns, regex, counters, live preview.

### Design direction
Modern (2026), classy, professional. "Obsidian frosted glass": dark, translucent, blurred surfaces with royal-blue accents. Progressive disclosure: a calm default surface, with advanced controls revealed on demand (hover, selection, palette, expandable panels) rather than always visible.

Consequence: Rustphin carries its own theme rather than following the system colour scheme. It still uses the system icon theme for file-type icons. Dark only for now.

### MVP scope (core local workflow)
Browse; icons, compact and details views; tabs; split view; places (with groups); devices; file operations with undo; trash; thumbnails; drag-and-drop; clipboard. Command palette and batch rename are defining features and are in the MVP. Dark theme only. Wayland only.

Later: search, embedded terminal panel, service menus, version-control overlays, information panel, Miller columns, quick preview.

### Success signal
The author uses Rustphin instead of Dolphin as the default file manager for two consecutive weeks for local file management, and a directory of 500,000 entries opens, sorts and scrolls without visible UI stalls.

### Non-goals
- A line-by-line port of Dolphin's C++ or of KDE Frameworks (KIO, Solid, Baloo, KParts).
- Native reimplementation of network protocols in the MVP (kio-fuse mounts instead). (A)
- Non-Linux platforms and X11.
- Imitating Breeze widgets or following the system colour scheme.
- Being "faster because Rust": performance claims must come from measured design wins.

### Constraints (known)
- Language: Rust, minimum supported version 1.95 (installed toolchain: 1.98.1).
- Licence: GPL-3.0-or-later, because the work derives from Dolphin (GPL-2.0-or-later) and must be compatible with Apache-2.0 dependencies.
- UI: GPUI + GPUI-Kit (`gpui-kit` crate), conditional on a toolkit spike; Qt6/QML via cxx-qt is the fallback.
- Structure: UI-agnostic core so the frontend stays replaceable.

### Open questions
- Place groups vs Dolphin's `user-places.xbel`: the shared file has no notion of user-defined groups, so group membership needs Rustphin-owned storage layered over the shared places. (Discovery)
- Can GPUI on Wayland/X11 drag files out to other apps, exchange file-URI clipboard data, and get compositor blur behind a translucent window on KWin? (Discovery spike)

## Roadmap (vertical slices)

Each slice ends with something the author can run and use, and with its acceptance demonstrated. Order reflects dependencies and risk: scale and data safety are proven early.

**Toolkit note.** Slices S1–S10 were built with a GPUI interface. On 2026-11-14 the interface moved to Qt 6 and QML through cxx-qt (W-114, D-033/D-034): `crates/rustphin` is now the Qt binary, the toolkit-free interface logic lives in `crates/rustphin-view`, and the core and platform crates were kept. Each slice's behaviour was replayed on the Qt interface (W-114h, W-116b); what was not repeated on Qt is said per criterion in docs/requirements.md and in docs/requirements.md.

### Slice S1 — Open and browse a folder
- **Outcome:** Launch Rustphin, see a folder's entries in the frosted-glass window, and move around with mouse and keyboard, including in a 500,000-entry folder.
- **Acceptance:**
  - Workspace builds with one command on the minimum Rust (1.95 then; 1.100 since D-035) and stable; format, lint and test checks pass.
  - Window uses the dark theme tokens with blur, and the opaque mode when blur is unavailable.
  - A directory's entries are listed by name, natural order, folders first; hidden files toggle.
  - Enter a folder, go up, back, forward; type a path; unreadable or invalid paths show an inline error.
  - Headless benchmark on 500,000 entries: first batch within 200 ms, full sorted snapshot within 500 ms (warm cache); the UI accepts input throughout loading.
  - Names with invalid UTF-8 and control characters display safely.
- **Requirements:** R-001 (navigation part), R-101 (first entries, input responsiveness), R-104 (names), R-105 (window and fallback), R-109
- **Validation:** test, bench, ui-test, manual visual review
- **Status:** done (2026-10-12; evidence in docs/history/validation.md)

### Slice S2 — Views, sorting, selection
- **Outcome:** Icons, compact and details views with sortable columns, zoom, file-type icons, and full selection and keyboard navigation.
- **Acceptance:** R-003 and R-004 criteria; lazy metadata keeps R-101 sort and scroll targets; memory target of R-102; icons from the system theme by MIME type; view settings persist.
- **Requirements:** R-003, R-004, R-014 (icons part), R-101 (sort, scroll), R-102
- **Validation:** test, bench, ui-test with frame timing
- **Status:** done (2026-10-12; evidence in docs/history/validation.md)

### Slice S3 — Live updates, tabs, split view
- **Outcome:** The view follows outside changes; work in several tabs and two panes; session restored on start.
- **Acceptance:** R-002, R-005, R-006 criteria (pane-to-pane copy arrives with S4/S5).
- **Requirements:** R-002, R-005, R-006
- **Validation:** test, ui-test
- **Status:** done 2026-10-12 (see docs/history/validation.md). Copy and move between panes is left to S4/S5.

### Slice S4 — File operations, undo, trash
- **Outcome:** Create, rename, copy, move, trash and delete with progress, conflict handling and undo.
- **Acceptance:** The operation engine passes its fault-injection and kill-test suite **before** any operation UI is enabled; then R-007, R-008, R-009 criteria; trash interoperates with Dolphin.
- **Requirements:** R-007, R-008, R-009, R-103
- **Validation:** test (property, fault injection, kill tests), manual (Dolphin interop)
- **Status:** done 2026-10-12 (see docs/history/validation.md). Copy and paste are internal to Rustphin until S5.

### Slice S5 — Clipboard and drag-and-drop
- **Outcome:** Copy, cut, paste and drag files between Rustphin and other applications.
- **Acceptance:** R-010 and R-011 criteria, including names with spaces and non-ASCII characters and the no-data-control fallback.
- **Requirements:** R-010, R-011
- **Validation:** ui-test (with Dolphin), test (URI encoding), manual (non-KDE app)
- **Status:** done 2026-10-12 (see docs/history/validation.md). Open: a drop target that is not a KDE application, and a compositor without data-control, could not be tried.

### Slice S6 — Places, place groups, devices
- **Outcome:** Places panel shared with KDE, user-defined collapsible groups, and mountable devices.
- **Acceptance:** R-012 and R-013 criteria; the shared places file stays valid for Dolphin after every edit.
- **Requirements:** R-012, R-013
- **Validation:** test (fixtures, mocked UDisks2), ui-test, manual (Dolphin, USB drive)
- **Status:** done 2026-10-12 (see docs/history/validation.md). Open: mounting, unmounting and safe removal on a real USB drive.

### Slice S7 — Thumbnails
- **Outcome:** Image thumbnails that load as you scroll and are shared with Dolphin's cache.
- **Acceptance:** R-014 thumbnail criteria; malformed and oversized images are harmless.
- **Requirements:** R-014 (thumbnails), R-104 (images)
- **Validation:** test, manual
- **Status:** done 2026-10-12 (see docs/history/validation.md)

### Slice S8 — Command palette and progressive disclosure
- **Outcome:** One shortcut reaches every action and any recent folder; the default window is pared back to the essentials.
- **Acceptance:** R-015 and R-106 criteria.
- **Requirements:** R-015, R-106
- **Validation:** test, bench, ui-test, manual design checklist
- **Status:** done 2026-10-18 (see docs/history/validation.md). Narrow split-pane filename clipping was fixed in S11 W-076a (2026-11-05), with a design breakpoint, regression/mutation and isolated keyboard/layout evidence.

### Slice S9 — Advanced batch rename
- **Outcome:** Rename many files with patterns, regular expressions and counters, with a live preview and one-step undo.
- **Acceptance:** R-016 criteria.
- **Requirements:** R-016
- **Validation:** test, ui-test
- **Status:** done 2026-10-18 (see docs/history/validation.md). Open: killing the process during a rename can leave a file under a `.rustphin-part-` name.

### Slice S10 — Desktop integration
- **Outcome:** Rustphin can be the default file manager: opens from other apps, offers a context menu, "Open with" and properties.
- **Acceptance:** R-017 and R-018 criteria; activating files opens the default application, with confirmation for executables.
- **Requirements:** R-001 (open-with part), R-017, R-018
- **Validation:** test (D-Bus), ui-test, manual
- **Status:** done, 2026-10-19 (W-068; isolated desktop acceptance, with limits in docs/history/validation.md)

### Slice S11 — Hardening for daily use
- **Outcome:** Ready for the two-week daily-driver trial.
- **Acceptance:** Contrast checks pass in both surface modes; keyboard-only checklist passes; parser fuzzing has run without findings; dependency audit shows no application network use and compatible licences (D-018's toolkit exception is no longer used: `deny.toml` bans every network crate since W-114i).
- **Requirements:** R-104 (parsers), R-105 (contrast), R-107, R-108 (no Orca pass: D-023)
- **Validation:** test, manual
- **Status:** in progress since 2026-10-20 (W-069 assessment, W-070–W-078 queue). Done: contrast tests in both modes, parser fuzzing (W-075; later targets `admin_entry` and `archive_entry`), licences and privacy (W-077, R-108). The keyboard-only pass on the Qt interface was done in W-076t and W-076u (2026-11-15). Open (docs/requirements.md): the transfer dialog keyboard only, the blur notice on a desktop without blur (R-109), and the maintainer's real-desktop and hardware checks (R-013, R-105); these move into v0.2.0's Slice S13 (D-040).

### After S11 — Mockup-aligned UI/UX and design (W-079)

- **Requested:** The maintainer, 2026-11-06; start after Slice 11 is complete.
- **Visual target:** [`../mockup.png`](mockup.png), the user-provided 1672 × 941 reference. Match its appearance as closely as feasible while adapting to Rustphin's implemented features and supported platform behavior.
- **Scope:** tabs/navigation/location toolbar, places and device presentation, file rows/selection, actions palette, context menus, properties and operation status/progress; carry the same design through icons/compact views, split panes, dialogs and states absent from the picture.
- **Workflow:** after the S11 gate, break W-079 into focused steps. Update DESIGN.md first, implement its tokens (then `theme.rs`; now `rustphin-view`'s `colors.rs` and `metrics.rs`, handed to QML as `Tokens`), then update views. Preserve current features, operation safety, keyboard/accessibility behavior and locked platform/toolkit decisions; the image's Network row does not add network features to scope.
- **Validation:** compare real application screenshots with the reference, including normal/minimum sizes, split panes, empty/loading/error/disabled/operation states. Re-run affected contrast, native/keyboard, responsiveness and fallback checks; rust-tc doctor, project evidence and one focused commit after every task.
- **Inputs:** [`docs/history/plans.md`](history/plans.md), [`docs/history/plans.md`](history/plans.md), the maintainer's HTML mockups in [`../mockup/`](mockup) (34 screens, 2026-11-08) and [`../DESIGN.md`](DESIGN.md), which W-079 adopted from the target on 2026-11-08 with the mockup's changes.
- **Status:** done 2026-11-08 (D-024: started before the remaining S11 criteria closed), steps W-079a–g, followed by W-086–W-105; carried into the Qt interface in W-114 and compared with the mockups again (W-114h). The glass look on the real desktop is still to be reviewed. The maintainer's next task is a colour scheme and UI refactor.

### Done — Settings window with toolbar customization (W-106)

- **Requested:** The maintainer, 2026-11-11.
- **What:** a Settings window (Dolphin's "Configure Rustphin…") whose first page is **Toolbar**: the user rebuilds the toolbar as they want it, as Dolphin's "Configure Toolbars…" allows. A list of available actions beside the toolbar's current actions; add, remove and reorder them (drag or buttons); separators; per action icon only or icon and text; restore the defaults. The result is saved in Rustphin's own config and applied at once.
- **Before building:** a requirement with acceptance criteria and a design for the maintainer to approve (pages, mockup, how the responsive toolbar rules of W-096 apply to a customized toolbar, where the settings are stored). It adds scope beyond the MVP, so it waits until the maintainer schedules it.
- **2026-11-12:** The maintainer asked for the whole Settings window (General, Appearance, Customizations, About, …) to be planned first. The proposal is [`docs/history/plans.md`](history/plans.md): eight pages, storage, order of work W-106a–g and five decisions for the maintainer.
- **Status:** plan and mockups approved 2026-11-12 (D-029, R-019); built the same day as W-106b–g (all eight pages), then in Qt (W-114f). Three differences from the plan accepted (D-030). R-019 is open on Tab through the controls, a second window following changes, and two Appearance choices (Look, Title bar) the Qt interface ignores.

### Done — Background mode and archives (W-110, W-111)

- **Requested:** The maintainer, 2026-11-13, as the next tasks.
- **W-110, background mode:** after its last window closes Rustphin keeps running without a window and can start hidden at login, as Dolphin's daemon mode, so new windows and folders sent by other applications open at once. Follows W-109: reading fonts in parallel brought a cold start to about 3 s, and only a resident process removes it. Costs memory while idle; needs a Settings switch and a way to quit for good.
- **W-111, compress and extract:** "Extract" and "Compress" in the context menu as Dolphin offers them through Ark: extract here, into a new folder, into a chosen folder, or into a new folder then trash the archive; compress here as ZIP or TAR.GZ, or to a chosen name and format.
- **Before building:** each gets a requirement with acceptance criteria and a plan for the maintainer to approve; both add scope beyond the MVP.
- **2026-11-13:** W-110's plan is [`docs/history/plans.md`](history/plans.md): one Rustphin per session that keeps running without windows (as Nautilus does; Dolphin's `--daemon` only relays D-Bus requests to new processes), launches handed to it, start at login as a Settings switch; work W-110a–f and five decisions for the maintainer. Approved with all five recommendations (D-031, R-020).
- **2026-11-13:** W-111's plan is [`docs/history/plans.md`](history/plans.md): Ark's Extract and Compress submenus with the maintainer's extra "into a new folder", done by Rustphin's own engine for ZIP, TAR and 7Z with Ark for other formats (recommended); work W-111a–g and five decisions. The maintainer reviews it, then both plans are built.
- **Status:** both built 2026-11-13, then in Qt (W-114c3, W-114f). W-110a–f done (R-020; KWin focus from a real launcher token and a login start need the maintainer's desktop). W-111a–g done (R-021 ticked). W-113 (Extract to… starts in the folder shown) done in W-114g. W-119 (D-036) replaced Ark: other formats are read by libarchive inside the engine, then 7-Zip or unrar; RAR not tried (no fixture).

### Done — Qt 6 and QML interface (W-114)

- **Requested:** The maintainer, 2026-11-13: move the interface from GPUI to Qt 6 and QML, with QtBridge for Rust.
- **Plan:** [`docs/history/plans.md`](history/plans.md). Gains are maturity and KDE integration (cold start, blur, file exchange with other applications, focus, text input, accessibility); speed targets are already met on GPUI. Recommended: a measured spike first (W-114a) with go/no-go criteria, cxx-qt as the bridge with QtBridge tried alongside, the Qt interface built beside the GPUI one until parity, then the switch (D-033, superseding D-001). Five decisions for the maintainer.
- **Status:** A–D approved (D-033). Spike W-114a done 2026-11-13: cxx-qt passes 1–4 and 6–9 (startup 0.3–0.4 s against about 10 s); blur confirmed on the maintainer's desktop with the spike. Switch decided (D-034, cxx-qt) and made 2026-11-14 (W-114i): GPUI, GPUI-Kit and `rustphin-ui` removed. W-116 (Qt quality pass: `qmllint` with the BestPractices plugin and `qmlformat` in `rust-tc doctor`, the qt-qml-review findings, 36 scenarios replayed) done 2026-11-14. Then W-118–W-144: libarchive (D-036), interface logic moved into `rustphin-view` (commands, pane state, operation board, selection actions, places panel, workspace, menus), byte-safe paths to QML, test audits and the bugs they found, the GitHub repository (D-037).

### Done — Slice S12: Charcoal colour scheme and UI completion (W-147, W-148, W-149, W-146, W-117)

Done 2026-11-15. KWin's window menu on a right-click of the title bar came
last (W-146f), by KWin's shortcut over D-Bus, the maintainer's choice.

**Goal:** Rustphin's look moves from navy to dark charcoal, and everything the
documents describe but the interface does not yet do is built. Asked for by the
maintainer on 2026-11-14.

**Colour scheme (W-147, done 2026-11-14, D-038):**
- Base colours are dark charcoal, with black and grey tints for every surface:
  window, chrome, content, panels, menus, dialogs, rows, borders.
- Royal blue is kept only as a small brand accent: primary buttons and glows
  (the focus glow, and the accent glow on menus and dialogs). Selection, the
  current place, the current tab, hover and other states use neutral tints,
  never blue fills.
- Order of work: `docs/DESIGN.md` and a decision record first, then the tokens
  in `crates/rustphin-view/src/colors.rs` with their WCAG contrast tests (glass
  and opaque), then any QML that hard-codes a colour.
- Done when every text and state pair meets WCAG AA, including the default and
  destructive buttons (now about 2:1). State is never shown by colour alone.
  The screens are compared with the mockups in an isolated session, and the
  glass look on the maintainer's desktop.

**Drive cards (W-148, asked for by the maintainer on 2026-11-14):**
- Each volume in the places panel is a card: drive icon and name, "used /
  total", a full-width usage bar (royal blue, red from 90 % full), the
  filesystem and its traits ("Btrfs · Encrypted") and "NN% used".
- The eject button goes; a drive menu (right-click, Menu key, Shift+F10)
  offers Open, Open in new tab, Mount or Unmount, Safely remove and Copy
  location. E still ejects.
- Checked on screen only against a stand-in UDisks2 service on a private
  bus, never the machine's drives.

**Transfer details (W-149, done 2026-11-14):**
- The activity line stays above the status line. Its figures gain the time
  remaining, from a smoothed speed, and it gains a Details button.
- Details opens a transfer dialog with one card per running operation:
  progress, items and bytes, speed, time remaining, the entry being worked
  on, a small speed graph of the last minute and its own Stop.
- The dialog closes itself when the last operation ends, as KDE's copy
  window does; the notice line reports the result.
- The speed, the wording and the graph samples live in `rustphin-view`
  (`transfer`), tested with injected time.

**UI completion (W-146):** each is a defect against the documents.
- Styling not yet built: the accent outline and glow on menus and dialogs;
  tooltips and scrollbars drawn from the tokens rather than Qt's Basic style;
  the Medium (500) weights; the fixed sizes in QML moved into `metrics.rs`;
  unused tokens removed or used.
- Settings that do nothing today:
  - Appearance › Look (glass or opaque) and Title bar (Rustphin's or KDE's);
  - Toolbar › Show its words;
  - the Settings pages become tabs in a narrow window;
  - a text-size change shows at once.
- Blur: a "Background blur unavailable" status line, and following blur when it
  appears or goes while Rustphin runs (R-109).
- Administrator mode as D-028 and docs/architecture.md say: per window, ended when its
  window closes, "(administrator)" in the title, a warning line in folders not
  owned by root, and batch rename refused.
- A notice when the device service (UDisks2) is missing, instead of only a log
  line. A panic in an operation thread is reported to the user.
- Smaller items:
  - the status line names the volume ("(System)");
  - right-clicking the title bar offers KWin's window menu;
  - Extract's "here" entries are disabled in read-only folders.

**Qt leftovers (W-117):**
- The one-tab strip: settle hidden or shown.
- Ctrl+0's default zoom.
- The Trash place highlighted while the trash is shown.
- Notice icons by kind (information, success, error).
- The rename-recovery wording.
- The Run prompt's default button.
- Unnamed buttons over AT-SPI.
- A link's Properties icon.
- Replay J7.

**Done when:** the items above are built and tested, `docs/DESIGN.md` and the
other documents describe exactly what is built, and the UI scenarios they touch
are replayed on screen.

### Now — The RUNE interface (W-173, D-042)

Asked for by the maintainer on 2026-11-21, ahead of the rest of S13: the
interface moves from Qt 6 and QML to RUNE, built beside the Qt one and then
switched, as docs/history/plans.md lays out (spike W-173a passed). Then full
motion (W-174, docs/history/plans.md, after the maintainer's review), an architecture
pass (W-175) and a quality pass (W-176) over the whole codebase. S14–S16 follow
on the RUNE interface.

### Release v0.1.0 (D-040)

Planned with the maintainer on 2026-11-15. v0.1.0 is the work up to here, released
on GitHub once three things are done, in this order:

1. **Rename works again (W-161).** The maintainer reported on 2026-11-15 that
   renaming a file or folder no longer works. It is fixed first, with a regression
   test, because a release must rename.
2. **The documents describe the release (W-162).** Every document in `docs/` is
   checked against the build: what is built, what was verified and what is open.
3. **A public README (W-163).** What Rustphin is, its features, screenshots of the
   current interface taken in an isolated session with test files, how to build,
   install and run it, and its licence.

Then the commit is tagged `v0.1.0` and a GitHub release is published with notes
the maintainer approves (W-164). Nothing is pushed or published without the
maintainer's go-ahead (D-037).

### v0.2.0 — Daily driver (D-040)

**Goal:** Rustphin is easy to install, to keep updated and to live in every day:
what was left open in v0.1.0 is closed, and the three things a daily file manager
is missed for most are added.

**Slice S13 — Fixes, hardening and improvements.** First, because the rest builds
on a sound base:
- the maintainer's real-desktop and hardware checks: the blur look and contrast,
  a real USB drive, focus from other applications, start at login, KDE's folder
  portal, administrator mode with the real helper (docs/requirements.md);
- the two-week daily-driver trial (the MVP success signal), with each problem it
  finds as a work item here;
- remote folders against a real sftp or smb server;
- fuzzing run again once a nightly at or above the minimum Rust version is
  installed;
- ~~undo of the reversible parts of an operation that also replaced or deleted
  something~~ (done 2026-11-22: undo reverts the rest and names what stays);
- a click on empty space takes the focus off the focused item, in the places
  panel and in every view (W-167);
- the first problems from the daily-driver trial (the maintainer, 2026-11-19):
  F5 and the Reload button give no sign that the folder was read again (W-168);
  some files, an AppImage among them, have no Open With in their context menu
  (W-169); Properties gains Dolphin's tabs, General, Permissions, Checksums and
  Details, laid out with the same care as the Settings window (W-170); an
  inactive tab's close button vanishes under the pointer (W-171); New offers a
  Markdown document (W-172);
- the open loops in docs/status.md, and the maintainer's further requests.

**Slice S14 — Packaging (L-012).** A `PKGBUILD` in the repository, built with
`makepkg`, installs Rustphin to `/usr` with its desktop file, icon, D-Bus service
file, licence and the run-time dependencies named (libarchive; Wayland,
xkbcommon and Vulkan, which the RUNE build opens at run time; kio-fuse,
kio-admin, 7-Zip and unrar optional). Publishing it to the AUR stays the
maintainer's step. Flatpak is not in v0.2.0. Written 2026-11-22
(`packaging/arch/PKGBUILD`, `rustphin-git`).

**Slice S15 — KDE service menus (L-003).** The actions other applications
install as service menus (`kio/servicemenus/*.desktop`) appear in the context
menu as in Dolphin: matched by MIME type and the number of entries selected,
grouped in submenus as they ask, and run with the selected files. Untrusted
`.desktop` files are parsed under the R-104 rules (bounded, fuzzed); a service
menu that is not executable is not offered, as KDE requires.

**Slice S16 — Quick preview (L-007).** Space shows a large preview of the focused
entry without opening an application. It shows pictures, text and source.
PDFs show their first page when the optional sandbox renderer can open them
(D-050). Videos show a still through the same sandbox (D-051). Other
types can show a thumbnail already in the shared cache. The
arrows move through the folder, Space or Escape closes it, and Enter opens
the file. Previews come from worker
threads, bounded in size and time, like thumbnails (R-014, R-104).

**Order:** S13 first, then S14, S15 and S16. Each slice gets its requirements with
acceptance criteria and, for S15 and S16, a plan and mockup for the maintainer to
approve before it is built: docs/history/plans.md with mockup 41 and
docs/history/plans.md with mockup 42, approved as written on 2026-11-22
(D-044): S15 is built first, then S16. Both were built on 2026-11-22 (W-180,
W-181; R-023 has one criterion open on W-185).

**Asked during the trial (2026-11-22):** details columns chosen in Settings
(R-024, built as W-188), and folder sizes in the Size column, researched in
docs/history/plans.md (W-189, R-025), approved as D-046 and built the same day.

**Later (v0.3.0 and after, as suggested on 2026-11-15, not yet planned):** search
by name then by content through Baloo and the information panel (v0.3.0; tags,
ratings and comments are not wanted, D-041); translations, the light theme, browsing inside archives, native
network protocols (v0.4.0); the embedded terminal, Miller columns and
version-control overlays after that.

### v0.3.0 and v0.4.0

v0.3.0 (2026-12-14) held the new logo, the toolbar separators and the pass of
speed and fixes from a code review (W-266 to W-268).

v0.4.0 (2026-12-26) holds the maintainer's choice of 2026-12-26 (D-055) and the
work since v0.3.0:

- Redo and the reports of finished operations (W-272, W-273), Disk Usage
  (W-276), select by pattern and the tab actions (W-277).
- Thumbnails of PDFs and videos (W-280), contents search with filters (W-281),
  pasted pictures, new windows and links (W-282 to W-284), own keys (W-285).
- Pause and resume (W-286), notifications (W-287), Git status marks (W-288) and
  permissions for the contents of a folder (W-289).
- Drag and drop on RUNE (W-210), updated dependencies and a gate without
  warnings (W-270, W-271, W-278).

Open from its scope: the last commit of a 500,000-entry folder, which needs a
change in RUNE (W-205).

### v0.5.0

Built on 2026-12-29 and not released. It holds the scope of D-057 (W-296 to
W-316); [v0.5.0-ideas.md](v0.5.0-ideas.md) lists each item with its work item:

- 25 fixes from deep testing. Copies keep tags and ACLs, the trash is fast, and
  the free space is checked before a copy.
- 13 features, such as tags that Dolphin reads, duplicate files, the tray,
  encrypted drives, KDE Connect and drops on the path bar and on tabs.
- 3 polish items: settings that change on the disk, Git's own ignore file, and
  thumbnails of large videos (D-058).

### Traceability

| Requirement | Slice(s) | Validation |
|---|---|---|
| R-001 Browse directories | S1, S10 | test, ui-test, manual |
| R-002 Live updates | S3 | test |
| R-003 View modes, sorting, zoom | S2 | test, ui-test |
| R-004 Selection and keyboard | S2 | ui-test, manual |
| R-005 Tabs | S3 | ui-test |
| R-006 Split view | S3 | ui-test |
| R-007 File operations | S4 | test, manual |
| R-008 Undo | S4 | test |
| R-009 Trash | S4 | test, manual |
| R-010 Drag-and-drop | S5 | ui-test, manual |
| R-011 File clipboard | S5 | ui-test, test |
| R-012 Places and place groups | S6 | test, ui-test, manual |
| R-013 Devices | S6 | test, manual |
| R-014 Thumbnails and icons | S2, S7 | test, manual |
| R-015 Command palette | S8 | test, bench, ui-test |
| R-016 Batch rename | S9 | test, ui-test |
| R-017 Default file manager | S10 | test, manual |
| R-018 Context menu and properties | S10 | ui-test, manual |
| R-019 Settings window | W-106 | test, ui-test |
| R-020 Background mode | W-110 | test, ui-test, manual |
| R-021 Compress and extract | W-111 | test, fuzz, ui-test |
| R-101 Responsiveness at scale | S1, S2 | bench, ui-test |
| R-102 Memory | S2 | bench |
| R-103 Data safety | S4 | test |
| R-104 Untrusted input | S1, S7, S11 | test |
| R-105 Visual design | S1, S11 | test, manual |
| R-106 Progressive disclosure | S8 | manual, ui-test |
| R-107 Accessibility baseline | S11 | manual |
| R-108 Privacy | S11 | test, manual |
| R-109 Platform and build | S1 | test |

## Acceptance reconciliation (W-078)

Every open acceptance criterion in docs/requirements.md, with the evidence in
docs/history/validation.md, what is missing, and who can close it. First mapped on
2026-11-08 from the evidence log; brought up to date on 2026-11-14 after the
switch to the Qt interface (W-114i) and the work that followed (W-115–W-144).
Nothing here is ticked without a recorded check.

Since W-173i (2026-11-21) the shipped interface is RUNE. The rows below
name the Qt evidence they were mapped from; for the interface's own
behaviour that evidence now needs a replay on RUNE, which W-173h began
(docs/testing.md, "Replay status") and the quality pass (W-176) continues.

**Closable by the agent** means an isolated KWin session with generated data
can show it. **Needs the maintainer** means a decision, the real desktop or real
hardware.

### Closed by the agent

On 2026-11-08: W-085 closed R-101's 60 fps criterion under D-019 (details
0.25%, icons 0.08%, compact 0% dropped), and D-022 (startup outside R-101) let
W-073f/g close its first-entries and 16 ms criteria. Replays K14–K17 and J4,
the token audit and the floating-surface test closed the rest: the Dolphin
listing comparison, back/forward/up with per-tab history, content changes with
selection and scroll kept, per-tab view modes, case-insensitive sort with the
folders-first toggle, zoom in all modes, the Page keys, design tokens, opaque
floating surfaces and secondary controls (with the filter bar, W-082). R-105's
opaque-mode contrast was accepted by the maintainer on token-level tests,
without a per-screen audit. The maintainer dropped the Orca pass (D-023), and
R-107's names-and-roles criterion was ticked on W-074a–i. K15 found two
symlink display differences from Dolphin, fixed in W-081.

On 2026-11-14: R-010's drag out to a non-KDE application is ticked on W-114g
(a file dragged from Rustphin into Nautilus arrived, original kept, in an
isolated session). R-101, R-107 names and roles and R-020's memory criterion
were re-measured or re-checked on the Qt interface (W-114c3, W-114d, W-114h);
docs/requirements.md says per criterion what was and was not repeated on Qt.

### Closable by the agent: the Qt interface

| Requirement · criterion | State | What is needed |
|---|---|---|
| R-004 · every action has a keyboard path; Dolphin defaults | One command table, tested against docs/keyboard.md (W-123); keys replayed on Qt (W-114h, W-123); on RUNE the transfer dialog, Enter and the rings (W-202, W-204) | The rest of K9 to K23 replayed on RUNE |
| R-107 · keyboard-complete with visible focus everywhere | Keyboard-only pass of the window and six surfaces, Shift+Tab included (W-076t, K20, K21); on RUNE the transfer dialog, Enter and the rings (W-202, W-204) | The rest of K9 to K23 replayed on RUNE |
| R-019 · Settings reachable by keyboard | On RUNE: opening key, page list and General's controls by Tab, each ringed (W-202, W-203) | Tab through the other pages' controls |
| R-019 · every change applies in every window | Applies at once, survives restarts, damaged files kept (W-140); a second window seen following Look on RUNE (W-203) | Look is the one change seen across windows |

### Code and acceptance disagree

| Requirement · criterion | What the code does | Needed |
|---|---|---|
| R-023 · no read blocks the UI thread | The first symbol's font load is off the UI thread since W-219/W-220 (file names: 13–24 ms, W-185 closed); a previewed text holding ☃ or 漢 has not been re-measured | Replay QP1–QP2 with such a text under `RUNE_COMMIT_BUDGET_MS=16` |
| R-019 · each page's settings do what docs/history/plans.md describes | Look and Title bar, which the Qt interface ignored, work on RUNE (W-203) | A pass over the other settings on RUNE |
| R-101 · no UI-thread task over 16 ms | The first commit of 500,000 entries: 20–37 ms in details and icons, once per opening; none over while scrolling (W-204) | W-205 |
| R-109 · a missing optional service degrades with a visible notice | Blur seen on RUNE, both ways and without an input (W-200, AP6); UDisks2 and data-control were seen on the Qt interface | Those two replayed on RUNE |

### Needs the maintainer: real desktop or hardware

| Requirement · criterion | State | What is needed |
|---|---|---|
| R-013 · mount, unmount, safely remove; hot-plug updates | Mock service and generated private service only | A real USB drive on the real desktop |
| R-013 · busy unmount shows the reason | Mock service only | A real drive kept busy, then unmount |
| R-105 · the DESIGN.md theme with compositor blur | Blur confirmed with the Qt spike (W-114b2); tokens applied | A look at the current build on the real desktop |
| R-105 · AA over blur with a white window behind | Token tests against white | A look on the real desktop over a white window |
| R-020 · a new window takes the focus with an activation token | Token handed to Qt as `XDG_ACTIVATION_TOKEN` (W-114c3, W-120); delivery tested on a private bus | A launch from the panel and Chrome's "Show in folder" on the real desktop |

Also for the maintainer, outside any criterion: administrator mode with the
real helper (W-098e, the checklist at the end of docs/architecture.md).

### Not part of any criterion yet

Remote folders (W-080–W-080c) have no requirement of their own; their
evidence is in docs/history/validation.md and UI_SCENARIOS W1–W11. They have not been
tried against a real sftp or smb server, nor replayed on the Qt interface
(no kio-fuse mount in the test session).
