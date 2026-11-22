# Plan: KDE service menus (S15, L-003)

Roadmap slice S15 (D-040): "The actions other applications install as service
menus appear in the context menu as in Dolphin." ROADMAP.md asks for a plan and
mockup the maintainer approves before it is built.

**Status: approved by the maintainer on 2026-11-22 (D-044), as written.** The
questions at the end are answered by what this plan proposes (D-044 lists
them). The mockup is `docs/mockup/41-service-menus.html`; its colours are the older
stylesheet's, so DESIGN.md's tokens win.

## What it is

Applications install small `.desktop` files that add actions to a file
manager's context menu: Gwenview's "Rotate", Kate's "Open in Kate", Ark's
"Compress" and "Extract", KDE Connect's "Send to device", scripts users write
themselves. Dolphin reads them through KIO; Rustphin reads the same files, so a
user's actions follow them.

## Where they come from

- `kio/servicemenus/*.desktop` under each `$XDG_DATA_DIRS` folder and under
  `$XDG_DATA_HOME` (KF6's place; KF5's `kservices5/ServiceMenus` is not read,
  as KF6 Dolphin no longer reads it).
- A file under `$XDG_DATA_HOME` is offered only when it is executable, as KF6
  requires (a downloaded action cannot run until the user marks it so). Files
  in the system folders need not be.
- Read once on a worker thread when the first context menu opens, and again
  when one of those folders changes (a watch, as for the places file).

## What a file says, and what Rustphin honours

| Key | Meaning | Rustphin |
|---|---|---|
| `Type=Service`, `X-KDE-ServiceTypes=KonqPopupMenu/Plugin` | it is a service menu | required |
| `MimeType=` | the types it applies to: exact (`image/jpeg`), groups (`image/*`), `all/allfiles` (files), `inode/directory`, `all/all` | every selected entry must match, through the MIME database's parents |
| `Actions=a;b;` and `[Desktop Action a]` with `Name`, `Icon`, `Exec` | the actions | one menu item each, `Name` localized as other desktop files are |
| `X-KDE-Submenu=` | put the actions in a named submenu | a submenu inside Actions |
| `X-KDE-Priority=TopLevel` | show the actions at the top level, not under Actions | honoured |
| `X-KDE-MinNumberOfUrls`, `X-KDE-MaxNumberOfUrls`, `X-KDE-RequiredNumberOfUrls` | how many entries the selection must have | honoured |
| `X-KDE-Protocols` | which URL schemes | shown only when it includes `file` (Rustphin's entries are local files; kio-fuse remotes are local paths too) |
| `X-KDE-ShowIfRunning`, `X-KDE-ShowIfDBusCall`, `X-KDE-AuthorizeAction` | conditions KIO checks at run time | an action that sets one is **not offered** (shortcut: rare; added if the trial shows one missing) |
| `Exec` field codes `%f %F %u %U %i %c %k` | the selected files | the existing parser (`apps::command_lines`): no shell, one process per `%f`/`%u`, one with all for `%F`/`%U` |

## In the context menu

As in Dolphin: top-level actions follow the "Open with" group; every other
action goes into one **Actions** submenu, grouped by `X-KDE-Submenu`, sorted
by name, separators between files that ask for them. Empty submenus are
never shown. The trash, the palette and administrator mode offer none (an
action would run as the user on files the user may not own). The palette
lists them as commands ("Actions: Rotate Right") when the selection matches.

Settings gains a **Context menu** page listing every service menu found, with
the application that installed it and a switch; switched-off actions are
saved in `settings.toml` (`context_menu.hidden = ["file.desktop:action"]`),
listed in PRIVACY.md.

## Safety (R-104)

- The files are untrusted input: the parser is bounded (file size 64 KiB,
  1,000 lines, 100 actions per file, 500 files), takes bytes, never panics, and
  gets a fuzz target `service_menu` (a real parser, so a real target).
- Running an action is starting a program the user installed and chose from
  a menu, as Dolphin does; it goes through the same launcher as "Open with"
  (no shell, arguments as bytes).
- A file that does not parse is skipped and logged once; the menu never fails
  because of one.

## Requirement R-022

- **Priority:** should (v0.2.0, D-040).
- **Acceptance:**
  - [ ] An action from a system service menu whose `MimeType` matches every
    selected entry appears under Actions, and choosing it starts its `Exec`
    with those files (an isolated-home scenario with a fixture service menu
    that writes its arguments to a file).
  - [ ] `X-KDE-Priority=TopLevel`, `X-KDE-Submenu`, the URL-count keys and
    `MimeType` groups and parents behave as the table above says (unit tests
    over fixtures, including Dolphin's own shipped service menus).
  - [ ] A user's service menu without the executable bit is not offered.
  - [ ] Switching an action off in Settings › Context menu hides it in every
    window at once and survives a restart.
  - [ ] The parser is fuzzed for the usual bounded campaign without a finding.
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
