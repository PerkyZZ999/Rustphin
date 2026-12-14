<div align="center">

<img src="assets/rustphin.svg" alt="Rustphin logo: a charcoal folder held by two red crab claws" width="112">

# Rustphin

**A fast, keyboard-friendly file manager for KDE Plasma on Wayland, written in Rust.**

A re-architecture of KDE's Dolphin with a dark frosted-glass look, place groups,
a command palette and safe batch rename.

![Version 0.2.0](https://img.shields.io/badge/version-0.2.0-2d4cc8)
![Licence: GPL-3.0-or-later](https://img.shields.io/badge/licence-GPL--3.0--or--later-2d4cc8)
![Rust 1.100+](https://img.shields.io/badge/rust-1.100%2B-2d4cc8)
![KDE Plasma 6 · Wayland](https://img.shields.io/badge/KDE%20Plasma%206-Wayland-2d4cc8)

</div>

![Rustphin showing a Pictures folder in the icons view, with photo thumbnails and two photos selected; on the left the places panel lists the usual folders and the drives with their free space](docs/screenshots/rustphin.png)

> **Status: 0.2.0, "Daily driver", is released.** The features
> in this file are implemented and tested. The maintainer uses Rustphin as
> their everyday file manager. Read [what is still open](#status-and-roadmap)
> before you use it for important work.

## Why Rustphin

- **Fast with huge folders.** A folder of 500,000 files shows its first entries
  in well under 200 ms, re-sorts in under half a second and scrolls at 60 frames
  per second. Listing, sorting, thumbnails and file operations never run on the
  interface thread.
- **Safe with your files.** Every change goes through one operation engine.
  The engine writes each copy under a temporary name, then renames it into
  place. It overwrites nothing unless you say so. *Delete* moves to the trash,
  and you can undo most operations.
- **Built for the keyboard.** Dolphin's shortcuts where Dolphin has them, plus a
  command palette (<kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>P</kbd>) that finds
  every action, place, tab and recent folder from 2 or 3 typed letters.
- **At home on Plasma.** It reads and writes KDE's own places, uses your icon
  theme and the shared thumbnail cache, answers "Show in folder" from other
  applications, and blurs the desktop behind its window through KWin.

## Features

**Browsing**
- Details, icons and compact views, with zoom, sorting by any column and
  folders first
- Tabs (reopen a closed one with <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>T</kbd>)
  and a split view to work in two folders side by side
- Live updates as files change on disk, a filter bar
  (<kbd>Ctrl</kbd>+<kbd>I</kbd>), hidden files on demand and type-to-jump
- Breadcrumbs that turn into an editable location field
  (<kbd>Ctrl</kbd>+<kbd>L</kbd>)

**Places**
- KDE's places, shared with Dolphin, plus **place groups** of your own to
  organise them; fold a group to tidy the panel
- Drives and removable media with their free space, drawn as bars, compact
  lines or rings (your choice)
- Removable drives in their own group with Mount and Eject on the row, and a
  drive's Properties with a ring of used space
- Separators between places, wherever you want them
- Remote folders (`sftp://`, `smb://`…) through KDE's kio-fuse

**Files**
- Copy, move, rename, duplicate, new folder and new file from templates, drag
  and drop and the clipboard, with Dolphin and other applications
- Conflicts asked one by one or for all at once; failures can be retried or
  skipped
- Trash with restore, and undo for most operations
  (<kbd>Ctrl</kbd>+<kbd>Z</kbd>)
- **Batch rename** with find and replace (regular expressions too), patterns
  with counters, or a change of case, and a preview of every new name before
  anything changes. An interrupted batch can be put back exactly.
- **Compress and extract**: ZIP, TAR (gzip, bzip2, xz, zstd) and 7Z built in;
  RAR, ISO, CAB, CPIO, DEB, RPM and the other libarchive formats read through
  libarchive, with 7-Zip as the fallback for encrypted archives
- **Browse Archive**: list the members of an archive, preview a text member and
  extract only the members you mark, without unpacking the rest
- Properties with permissions you can change, *Open with*, and an
  administrator mode for system folders through KDE's own kio-admin helper
- **Quick preview** with <kbd>Space</kbd>, and an optional **Preview panel**:
  pictures, text you can select and copy, the first page of a PDF, a video
  still and media facts
- **Search**: recursive filename search in the current folder
  (<kbd>Ctrl</kbd>+<kbd>F</kbd>), and folder completion in the location field
- KDE's **service menus**: the actions other applications add to Dolphin's
  context menu

**Desktop**
- Set as your default file manager; other applications' "Show in folder" opens
  Rustphin with the file selected
- Keeps running in the background after its last window closes, so the next
  window opens instantly (optional)
- A Settings window you can move, resize and search: start-up, appearance,
  views, a toolbar you arrange yourself, places, confirmations and shortcuts
- New windows open at the size you last gave one
- A transfer line with speed and time left, and a Details window with a card
  and speed graph for each running copy or move

<p align="center">
  <img src="docs/screenshots/palette.png" alt="The command palette open over a folder, listing the view commands that match &quot;view&quot; with their shortcuts" width="720">
  <br>
  <em>The command palette: every action, place, tab and recent folder, 2 or 3 letters away.</em>
</p>

<p align="center">
  <img src="docs/screenshots/batch-rename.png" alt="The batch rename dialog renaming five photos with the pattern &quot;Dusk ##.jpg&quot;; the preview lists each current name beside its new name, Dusk 01.jpg to Dusk 05.jpg" width="720">
  <br>
  <em>Batch rename: every new name is previewed before anything changes.</em>
</p>

<p align="center">
  <img src="docs/screenshots/settings.png" alt="The Settings window on its Places page: switches for the Devices and Remote sections, the hidden places choice, the drive style (Bars, Compact or Rings) and the panel width" width="720">
  <br>
  <em>Settings: every page searchable, every change applied at once.</em>
</p>

<p align="center">
  <img src="docs/screenshots/drives.png" alt="The places panel's drives in the three styles side by side: bars with free space and filesystem, compact lines with a small bar and the percentage used, and rings of used space around each drive's icon" width="600">
  <br>
  <em>Drives three ways: bars (the default), compact or rings.</em>
</p>

The screenshots show the opaque theme, with made-up drives from a test
service. On the desktop, the window's background is frosted glass over
whatever is behind it.

## Requirements

Rustphin runs on **Linux with KDE Plasma 6 on Wayland**. Rustphin does not
support X11, other desktops' compositors, macOS or Windows.

| | Packages (Arch Linux names) |
|---|---|
| Required | `wayland` (1.23 or later), a Vulkan driver (`vulkan-icd-loader` and your GPU's, such as `vulkan-intel` or `vulkan-radeon`), `libarchive` |
| Optional | `7zip` or `unrar` for encrypted RAR and 7Z, `kio-fuse` for remote folders, `kio-admin` for administrator mode, `poppler` for first-page PDF previews and `ffmpeg` for video stills, with `bubblewrap` and `util-linux` for both |

To build it you also need Rust 1.100 or newer (through [rustup](https://rustup.rs))
and the development files of the packages above.

## Building and installing

```bash
git clone https://github.com/PerkyZZ999/Rustphin.git
cd Rustphin
cargo build --release --locked --package rustphin
```

The binary is `target/release/rustphin`. Try it straight away:

```bash
target/release/rustphin ~/Documents
```

To install it for your user, with its menu entry and icons:

```bash
install -Dm755 target/release/rustphin ~/.local/bin/rustphin
install -Dm644 assets/rustphin.desktop ~/.local/share/applications/rustphin.desktop
cp -r assets/icons/hicolor ~/.local/share/icons/
install -Dm644 assets/rustphin.svg ~/.local/share/icons/hicolor/scalable/apps/rustphin.svg
```

`~/.local/bin` must be on your `PATH`. To make Rustphin the default file
manager, choose it in *System Settings › Default Applications › File Manager*.

Rustphin keeps running after its last window closes. After installing a new
build, run `rustphin --quit` once so the next launch uses it.

## Using Rustphin

Each folder or `file://` address on the command line opens as a tab. A path
that names a file opens its folder with the file selected:

```bash
rustphin ~/Downloads ~/Pictures
```

Useful keys:

| Keys | Action |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>P</kbd> | Command palette: actions, places, tabs and recent folders |
| <kbd>Ctrl</kbd>+<kbd>L</kbd> | Type a location |
| <kbd>F3</kbd> | Split view; <kbd>Shift</kbd>+<kbd>F5</kbd> / <kbd>Shift</kbd>+<kbd>F6</kbd> copy or move to the other side |
| <kbd>F2</kbd> | Rename; with several files selected, batch rename |
| <kbd>Ctrl</kbd>+<kbd>1</kbd> <kbd>2</kbd> <kbd>3</kbd> | Icons, compact or details view |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>D</kbd> | Add the current folder to the places |
| <kbd>Ctrl</kbd>+<kbd>Z</kbd> | Undo |

Every shortcut, compared with Dolphin's, is listed in
[`docs/keyboard.md`](docs/keyboard.md).

If a batch rename was ever interrupted, open the folder, press
<kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>P</kbd> and run **Recover original names
after interruption**. Rustphin checks the record it keeps and puts every name
back. If a check fails, Rustphin stops and keeps the record: the staged files
can hold the only copy of an original.

Set `RUSTPHIN_OPAQUE=1` to turn off translucency, and `RUSTPHIN_LOG=debug` for
detailed logs on standard error.

## Privacy

Rustphin makes no network connections of its own and collects nothing. It
saves its settings, tabs, place groups and recent folders under your home
folder; [`docs/privacy.md`](docs/privacy.md) lists every file
it writes and how to clear them.

## Status and roadmap

Version 0.1.0 had browsing, tabs, split view, places, place groups and
devices. It also had file operations with undo, trash, drag and drop,
thumbnails and the command palette. Batch rename, compress and extract,
properties, settings, administrator mode and desktop integration completed it.

Version 0.2.0, "Daily driver", moved the interface to RUNE and added KDE's
service menus, quick preview and the Preview panel, filename search, folder
completion, Browse Archive, groups, the Columns view, the Folders panel,
network folders, squircle corners and an Arch Linux `PKGBUILD`
([release notes](docs/releases/v0.2.0.md)).

- Next: reports of finished operations, Disk Usage, LUKS unlock, shortcut
  overrides.
- Open: the checks that need real hardware (USB drives, the frosted glass on a
  real desktop, a real sftp or smb server).

**Later:** content search through Baloo, tags and ratings, translations, a
light theme.

The full plan is in [`docs/requirements.md`](docs/requirements.md); the
current state and open items in [`docs/status.md`](docs/status.md).

## How it is built

Rustphin is a Cargo workspace of four layers, each depending only on the ones
below it:

| Crate | What it holds |
|---|---|
| `rustphin-core` | Folder listing and sorting, selection, history, the file operation engine with undo, batch rename and archives. No user interface. |
| `rustphin-platform` | The desktop: clipboard, devices, trash, thumbnails, places, MIME types and icons, D-Bus services, libarchive. |
| `rustphin-view` | Interface logic without any toolkit: commands and keys, menus, panes, tabs, places panel, settings, design tokens. |
| `rustphin` | The application, drawn with [RUNE](https://github.com/anomalyco/rune), a GPU-rendered Rust interface toolkit. |

Almost all behaviour is in the first three crates. Their more than 1,400 tests
run without a display. They include fault injection for every file operation,
property tests, fuzzing of the parsers and mutation testing. The design is in
[`docs/architecture.md`](docs/architecture.md), the decisions
behind it in [`docs/decisions.md`](docs/decisions.md), and the
visual design in [`docs/DESIGN.md`](docs/DESIGN.md).

## Contributing

Issues and pull requests are welcome. Before sending a change:

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo nextest run --workspace     # gives each test a throwaway home folder
```

The maintainer's full gate, `rust-tc doctor`, also runs `cargo-deny`,
`cargo-shear`, the layering check, and the minimum Rust version;
its recipes are in the [`justfile`](justfile). [`AGENTS.md`](AGENTS.md)
describes the project's rules. File names are bytes. Every file change goes
through the operation engine. No work runs on the interface thread. Every bug
fix starts with a failing test.

## Licence and credits

Rustphin is free software under the **GNU General Public License v3.0 or
later** ([`LICENSE`](LICENSE)). Every dependency's licence is checked against
[`deny.toml`](deny.toml).

It follows the behaviour of [Dolphin](https://apps.kde.org/dolphin/) and works
alongside KDE's own services. It bundles [Lucide](https://lucide.dev) icons (ISC,
[`LICENSE-LUCIDE`](crates/rustphin/icons/LICENSE-LUCIDE)) and the typefaces
Inter, Space Grotesk and JetBrains Mono (SIL Open Font License,
[`crates/rustphin/fonts`](crates/rustphin/fonts)).
