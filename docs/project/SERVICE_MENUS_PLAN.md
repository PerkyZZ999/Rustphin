# Plan: KDE service menus (S15, L-003)

Roadmap slice S15 (D-040): "The actions other applications install as service
menus appear in the context menu as in Dolphin." ROADMAP.md asks for a plan and
mockup the maintainer approves before it is built.

**Status: approved by the maintainer on 2026-11-22 (D-044), corrected the same
day against KIO 6.32.0's source (D-045).** The questions at the end are
answered in those two decisions. The mockup is
`docs/mockup/41-service-menus.html`; its colours are the older stylesheet's, so
DESIGN.md's tokens win.

## What it is

Applications and users install small `.desktop` files that add actions to a
file manager's context menu: Filelight's "View Disk Usage Statistics",
KRename's "Rename with KRename", Konsole's "Run In Konsole", scripts users
write themselves. Dolphin reads them through KIO; Rustphin reads the same files
by the same rules. The entries Dolphin gets from C++ plugins (Ark's, KDE
Connect's) are not service menus and cannot be loaded.

## Where they come from

- `kio/servicemenus/*.desktop` under `$XDG_DATA_HOME`, then each
  `$XDG_DATA_DIRS` folder; then `kservices5/*.desktop` there, for files whose
  `ServiceTypes` name `KonqPopupMenu/Plugin`. The first file of a name wins.
- A file is offered only when it is executable or owned by root (KDE's rule
  for running one: a downloaded action cannot run until the user marks it so).
- Read again on a worker thread whenever a window starts, a context menu or
  the palette opens, or Settings › Context menu shows, so a new file needs no
  restart and no watch.

## What a file says, and what Rustphin honours

| Key | Meaning | Rustphin, as KIO 6.32 unless said |
|---|---|---|
| `MimeType` | the types it applies to | every selected entry must match one |
| `ServiceTypes`, `X-KDE-ServiceTypes` | the older place for types | used when `MimeType` is empty, less `KonqPopupMenu/Plugin`; neither: not offered. `X-KDE-ServiceTypes` is the one addition to KIO, which reads only `ServiceTypes`: Plasma's own Install Font uses it, and the maintainer chose for all six installed menus to work (D-045) |
| a type | exact, a parent in the MIME database, `group/*`, `all/all` (anything), `all/allfiles`, `allfiles`, `application/octet-stream` (any file) | honoured |
| `ExcludeServiceTypes` | types it never applies to | no selected entry may match one |
| `Actions=a;b;` and `[Desktop Action a]` with `Name`, `Icon`, `Exec` | the actions; `_SEPARATOR_` between groups | one item each; names in English, as the rest of Rustphin |
| `X-KDE-Submenu` | a named submenu | honoured, inside Actions or at the top level |
| `X-KDE-Priority` | `TopLevel`, `Important` | top level; first in Actions |
| `X-KDE-RequiredNumberOfUrls`, `X-KDE-MinNumberOfUrls`, `X-KDE-MaxNumberOfUrls` | how many entries | honoured |
| `X-KDE-Protocol` (`!` excludes), `X-KDE-Protocols` | URL schemes | offered when `file` passes |
| `X-KDE-AuthorizeAction` | a Kiosk check, allowed unless an administrator locked it | offered (Kiosk itself is not read) |
| `Exec` with `%f %F %u %U %c %k` (`%i` is dropped, as in Open with; a local file is its path for `%u` and `%U` too, as KIO passes it, W-216) | the command | `apps::command_lines`: never a shell (KIO may use one); started in the first file's folder, so a program named by a relative path is refused; at most 500 programs for one choice |
| a selected file whose name tells no type | KIO reads its content | `mime::by_content`: a program, a script or plain text from the first 4 KiB |

A folder's `.directory` actions are not read: browsing to a folder would then
decide what programs the menu offers.

## In the context menu

Top-level actions follow the "Open with" group; every other action goes into
one **Actions** submenu however few there are (D-045; Dolphin does that only
past four): Important ones first, then the rest, submenus before single
actions, each group sorted by name. Empty submenus are never shown.
A selection of more than 256 entries, or one with a file whose name tells no
type, is matched on a worker before the menu opens, waiting at most 150 ms
for the files' content (at most 64 are looked into): rows put in afterwards
would move the others under the pointer.

The trash and administrator mode offer none (an
action would run as the user on files the user may not own). The palette
lists them as commands ("Actions: Rotate Right") when the selection matches.

Settings gains a **Context menu** page listing every action found, with a
switch and where it comes from (the program it starts, or the user's own
folder: which package installed a file is not knowable without a package
manager); Actions ends with a row that opens that page. Switched-off actions are
saved in `settings.toml` (`context_menu.hidden = ["file.desktop:action"]`),
listed in PRIVACY.md.

## Safety (R-104)

- The files are untrusted input: the parser is bounded (file size 64 KiB,
  100 actions per file, 500 files), takes bytes, never panics, and
  gets a fuzz target `service_menu` (a real parser, so a real target).
- Running an action is starting a program the user installed and chose from
  a menu, as Dolphin does; it goes through the same launcher as "Open with"
  (no shell, arguments as bytes).
- A file that does not parse is skipped and logged once; the menu never fails
  because of one.

## Requirement R-022

- **Priority:** should (v0.2.0, D-040).
- **Acceptance:**
  - [x] An action from a system service menu whose `MimeType` matches every
    selected entry appears under Actions, and choosing it starts its `Exec`
    with those files (an isolated-home scenario with a fixture service menu
    that writes its arguments to a file).
  - [x] `X-KDE-Priority=TopLevel`, `X-KDE-Submenu`, the URL-count keys and
    `MimeType` groups and parents behave as the table above says (unit tests
    over fixtures shaped as the six service menus installed on the maintainer's
    machine, D-045).
  - [x] A service menu neither executable nor owned by root is not offered.
  - [x] Switching an action off in Settings › Context menu hides it in every
    window at once and survives a restart.
  - [x] The parser is fuzzed for the usual bounded campaign without a finding.
- **Validation:** unit tests in `rustphin-platform` (parsing, matching) and
  `rustphin-view` (menu placement), headless window tests of the menu, an
  isolated-session scenario (UI_SCENARIOS.md, new SM1–SM4), fuzzing.

## Where the code goes

- `rustphin-platform::service_menus`: finding, reading and parsing the files,
  matching a selection (types, counts), the executable rule.
- `rustphin-view::menu`: placing the actions (top level, Actions, submenus)
  in the menu model; Settings' page in `settings_form`.
- `rustphin`: the menu draws them as other items; launching through
  `launch`.

## Order of work

1. Parser, matching and fixtures, with the fuzz target.
2. The menu's placement and the launcher.
3. Settings › Context menu and the saved switches.
4. Scenarios, documents (KEYBOARD.md unchanged; PRIVACY.md, ARCHITECTURE.md,
   DESIGN.md's status), VALIDATION.

## Questions for the maintainer

1. Actions in one **Actions** submenu as Dolphin does, or all at the top
   level?
2. The **Settings › Context menu** page with a switch per action: wanted now,
   or later?
3. Should the palette list matching actions too?
