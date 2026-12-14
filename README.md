<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/brand/lockup-dark.svg">
  <img src="assets/brand/lockup-light.svg" alt="Rustphin: a royal-blue origami crab beside the name" width="420">
</picture>

**A fast, keyboard-friendly file manager for KDE Plasma on Wayland, written in Rust.**

Dolphin's habits, a dark frosted-glass look, a command palette,<br>
quick preview, place groups and safe batch rename.

![Version 0.3.0](https://img.shields.io/badge/version-0.3.0-305cde)
![Licence: GPL-3.0-or-later](https://img.shields.io/badge/licence-GPL--3.0--or--later-305cde)
![Rust 1.100+](https://img.shields.io/badge/rust-1.100%2B-305cde)
![KDE Plasma 6 · Wayland](https://img.shields.io/badge/KDE%20Plasma%206-Wayland-305cde)

[Highlights](#highlights) · [Screenshots](#screenshots) · [Features](#features) · [Install](#install) · [Keys](#keys) · [Roadmap](#roadmap)

</div>

<br>

![Rustphin showing a Pictures folder in the Icons view with photo thumbnails and two photos selected; the places panel on the left lists the usual folders and the drives with their free space](docs/screenshots/rustphin.png)

> [!NOTE]
> **0.3.0 is released** ([release notes](docs/releases/v0.3.0.md)): a new logo, faster folders and archives, and fixes from a code review.
> The maintainer uses Rustphin as their only file manager. Read the
> [roadmap](#roadmap) for what is still open before you trust it with important work.

## Highlights

<table>
<tr>
<td width="50%" valign="top">

### ⚡ Fast with huge folders

A folder of 500,000 files shows its first entries in under 200 ms, sorts
again in under 500 ms and scrolls at 60 frames per second. Listing, sorting,
thumbnails and file operations never run on the interface thread.

</td>
<td width="50%" valign="top">

### 🛡️ Safe with your files

One operation engine makes every change. It writes each copy under a
temporary name, then renames it into place. It overwrites nothing unless you
say so. *Delete* moves to the trash, and you can undo most operations.

</td>
</tr>
<tr>
<td width="50%" valign="top">

### ⌨️ Built for the keyboard

Dolphin's shortcuts where Dolphin has them. The command palette
(<kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>P</kbd>) finds every action, place,
tab and recent folder from 2 or 3 letters.

</td>
<td width="50%" valign="top">

### 🏠 At home on Plasma

Rustphin shares KDE's places, icon theme, thumbnails and service menus with
Dolphin. It answers other applications' "Show in folder", and KWin blurs the
desktop behind its window.

</td>
</tr>
</table>

## Screenshots

<table>
<tr>
<td width="50%" align="center">
<img src="docs/screenshots/preview.png" alt="Quick preview of a landscape photo, with its type, size and dimensions in the header and the keys to move through the folder in the footer">
<br><sub><b>Quick preview.</b> Press <kbd>Space</kbd> to see a picture, a text file, a PDF or a video without opening an application.</sub>
</td>
<td width="50%" align="center">
<img src="docs/screenshots/palette.png" alt="The command palette over a folder, listing the view commands that match &quot;view&quot; with their shortcuts">
<br><sub><b>Command palette.</b> Every action, place, tab and recent folder, 2 or 3 letters away.</sub>
</td>
</tr>
<tr>
<td width="50%" align="center">
<img src="docs/screenshots/batch-rename.png" alt="The batch rename dialog replacing &quot;Landscape&quot; with &quot;Iceland&quot; in six photo names, with each current name beside its new name">
<br><sub><b>Batch rename.</b> Rustphin shows every new name before it changes one.</sub>
</td>
<td width="50%" align="center">
<img src="docs/screenshots/details.png" alt="The Details view of a Documents folder with the Preview panel on the right showing the source code of hello.rs">
<br><sub><b>Details view and Preview panel.</b> Columns you choose, and a panel that follows the selection.</sub>
</td>
</tr>
</table>

<p align="center">
<img src="docs/screenshots/settings.png" alt="The Settings window on its Appearance page: the Glass and Opaque looks, the title bar choice, the text size and how faint hidden files are drawn" width="80%">
<br><sub><b>Settings.</b> Every page is searchable, and every change applies at once.</sub>
</p>

<sub>The screenshots show the opaque theme in a test session, with sample files and made-up drives.
On a Plasma desktop, the window's background is frosted glass.</sub>

## Features

<details open>
<summary><b>Browsing</b></summary>

- Icons, Compact, Details and Columns views, with zoom and sorting by any column.
- Show in groups by date, name, size or type, in the Details and Icons views.
- Details columns that you choose: Items, Created, Accessed, Permissions, Owner and Group, and the total size of each folder.
- Tabs and a split view. <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>T</kbd> reopens a closed tab.
- Live updates, a filter bar, hidden files on demand and type-to-jump.
- Breadcrumbs that turn into a location field, which completes folder names.
- Filename search through the folders below the one shown (<kbd>Ctrl</kbd>+<kbd>F</kbd>).

</details>

<details open>
<summary><b>Seeing without opening</b></summary>

- **Quick preview** (<kbd>Space</kbd>): pictures, text and source code you can select and copy, the first page of a PDF, a still of a video, and facts about video and audio.
- An optional **Preview panel** (<kbd>F11</kbd>) that follows the selected item.
- Thumbnails from the freedesktop cache that Dolphin and other applications share.

</details>

<details open>
<summary><b>Places and drives</b></summary>

- KDE's places, shared with Dolphin, plus **place groups** of your own. Fold a group to tidy the panel.
- An icon of your choice for any place or drive.
- Drives with their free space, drawn as bars, compact lines or rings.
- Removable drives in their own group, with Mount and Eject on the row.
- Network folders (sftp, smb, ftp, webdav, nfs, fish) through KDE's kio-fuse.
- A **Folders panel** (<kbd>F7</kbd>) with the folder tree. In a narrow window, the panels open as a drawer.

</details>

<details open>
<summary><b>Working with files</b></summary>

- Copy, move, rename, duplicate and new files from templates, through the clipboard or drag and drop, also with other applications.
- Name conflicts answered one by one or for all. Failures can be retried or skipped.
- Trash with restore, and undo (<kbd>Ctrl</kbd>+<kbd>Z</kbd>) for most operations.
- **Batch rename** with find and replace (regular expressions too), patterns with counters, or a change of case. If a batch is interrupted, Rustphin can put every name back.
- **Compress and extract**: ZIP, TAR (gzip, bzip2, xz, zstd) and 7Z built in. RAR, ISO, CAB, CPIO, DEB, RPM and the other libarchive formats through libarchive, with 7-Zip or unrar as the fallback for encrypted archives.
- **Browse Archive**: look inside an archive, and an archive inside it, preview a text file and extract only the files you mark.
- Properties with Dolphin's tabs: General, Permissions, Checksums and Details.
- Administrator mode for system folders, through KDE's kio-admin helper.
- KDE's **service menus**: the actions that other applications add to Dolphin's context menu.

</details>

<details open>
<summary><b>On the desktop</b></summary>

- Set Rustphin as the default file manager. Other applications' "Show in folder" opens it with the file selected.
- Rustphin keeps running after its last window closes, so the next window opens at once (you can turn this off).
- A Settings window that you can search: start-up, appearance, views, a toolbar that you arrange, places, the context menu, confirmations and shortcuts.
- A transfer line with speed and time left, and a card with a speed graph for each copy or move.
- Motion that follows KDE's animation speed, and none when animations are off.

</details>

## Install

### Requirements

Rustphin runs on **Linux with KDE Plasma 6 on Wayland**. It does not support
X11, other desktops, macOS or Windows.

| | Packages (Arch Linux names) |
|---|---|
| **Required** | `wayland` 1.23 or later, a Vulkan driver (`vulkan-icd-loader` and your GPU's driver, such as `vulkan-intel` or `vulkan-radeon`), `libarchive` |
| **Optional** | `kio-fuse` for network folders, `kio-admin` for administrator mode, `7zip` or `unrar` for encrypted RAR and 7Z, `poppler` for PDF previews and `ffmpeg` for video previews (both with `bubblewrap` and `util-linux`) |
| **To build** | Rust 1.100 or newer ([rustup](https://rustup.rs)) and the development files of the packages above |

### Arch Linux

The repository has a `PKGBUILD` that builds the latest commit as `rustphin-git`:

```bash
git clone https://github.com/PerkyZZ999/Rustphin.git
cd Rustphin/packaging/arch
makepkg -si
```

### From source

1. Build the application:

   ```bash
   git clone https://github.com/PerkyZZ999/Rustphin.git
   cd Rustphin
   cargo build --release --locked --package rustphin
   ```

2. Try it without installing:

   ```bash
   target/release/rustphin ~/Documents
   ```

3. Install it for your user, with its menu entry and icons:

   ```bash
   install -Dm755 target/release/rustphin ~/.local/bin/rustphin
   install -Dm644 assets/rustphin.desktop ~/.local/share/applications/rustphin.desktop
   cp -r assets/icons/hicolor ~/.local/share/icons/
   install -Dm644 assets/rustphin.svg ~/.local/share/icons/hicolor/scalable/apps/rustphin.svg
   ```

   `~/.local/bin` must be on your `PATH`.

4. Optional: make Rustphin the default file manager in
   *System Settings › Default Applications › File Manager*.

> [!TIP]
> Rustphin keeps running after its last window closes. After you install a new
> build, run `rustphin --quit` once, so that the next launch uses the new build.

## Keys

| Keys | Action |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>P</kbd> | Command palette: actions, places, tabs and recent folders |
| <kbd>Space</kbd> | Quick preview of the focused file |
| <kbd>Ctrl</kbd>+<kbd>F</kbd> | Search filenames below this folder |
| <kbd>Ctrl</kbd>+<kbd>L</kbd> | Type a location |
| <kbd>Ctrl</kbd>+<kbd>1</kbd> <kbd>2</kbd> <kbd>3</kbd> <kbd>4</kbd> | Icons, Compact, Details or Columns view |
| <kbd>F2</kbd> | Rename. With several files selected: batch rename |
| <kbd>F3</kbd> | Split view |
| <kbd>F7</kbd> · <kbd>F11</kbd> | Folders panel · Preview panel |
| <kbd>Ctrl</kbd>+<kbd>H</kbd> | Show hidden files |
| <kbd>Ctrl</kbd>+<kbd>Z</kbd> | Undo |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>,</kbd> | Settings |

[`docs/keyboard.md`](docs/keyboard.md) lists every key and compares it with Dolphin.

<details>
<summary><b>Command line and environment</b></summary>

<br>

Each folder or `file://` address on the command line opens as a tab. A path
that names a file opens its folder with the file selected:

```bash
rustphin ~/Downloads ~/Pictures
```

| Option or variable | Effect |
|---|---|
| `--background` | Start without a window. |
| `--quit` | End the running Rustphin. |
| `RUSTPHIN_OPAQUE=1` | Use the opaque theme instead of glass. |
| `RUSTPHIN_LOG=debug` | Write detailed logs to standard error. |

If a batch rename was interrupted, open the folder, press
<kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>P</kbd> and run **Recover original names
after interruption**. Rustphin checks the record that it keeps and puts every
name back. If a check fails, Rustphin stops and keeps the record, because the
staged files can hold the only copy of an original.

</details>

## Privacy

Rustphin makes no network connections of its own and collects no data. It
keeps its settings, tabs, place groups and recent folders in your home
folder. [`docs/privacy.md`](docs/privacy.md) lists each file that it writes
and how to clear it.

## Roadmap

| Version | Status | Contents |
|---|---|---|
| **0.1.0** | Released 2026-11-15 | Browsing, tabs, split view, places and place groups, drives, file operations with undo, trash, drag and drop, thumbnails, the command palette, batch rename, compress and extract, Properties, Settings, administrator mode |
| **0.2.0** "Daily driver" | Released 2026-12-14 | The RUNE interface, quick preview and the Preview panel, KDE service menus, filename search, Browse Archive, groups, the Columns view, the Folders panel, network folders, squircle corners, an Arch `PKGBUILD` |
| **0.3.0** | Released 2026-12-14 | The origami crab logo, accent toolbar separators, faster listing, sorting and archives, fixes from a full code review |
| **0.2.1** | Released 2026-12-14 | A toolbar that fits the window, one look for tabs and places, a quieter palette and preview, Obsidian greys with royal blue `#305CDE` |
| **Next** | Planned | Reports of finished operations, Disk Usage, LUKS unlock, your own shortcuts |
| **Later** | Ideas | Content search through Baloo, tags and ratings, translations, a light theme |

Still open: checks on real hardware (USB drives, the frosted glass on a real
desktop, a real sftp or smb server). The full plan is in
[`docs/requirements.md`](docs/requirements.md), and the current state in
[`docs/status.md`](docs/status.md).

## How it is built

Rustphin is a Cargo workspace of four crates. Each crate depends only on the
crates below it:

```text
rustphin            the application, drawn with RUNE
   └─ rustphin-view       interface logic without a toolkit
        └─ rustphin-platform   the desktop: D-Bus, devices, trash, thumbnails, places
             └─ rustphin-core      listing, sorting, the operation engine, archives
```

| Crate | What it holds |
|---|---|
| `rustphin-core` | Folder listing and sorting, selection, history, the file operation engine with undo, batch rename and archives. No user interface. |
| `rustphin-platform` | The desktop: clipboard, devices, trash, thumbnails, places, MIME types and icons, D-Bus services, libarchive. |
| `rustphin-view` | Interface logic without a toolkit: commands and keys, menus, panes, tabs, the places panel, settings, the design tokens. |
| `rustphin` | The application, drawn with [RUNE](https://github.com/anomalyco/rune), a GPU-rendered Rust interface toolkit. |

The project has about 1,500 tests. The tests of the first three crates run
without a display. They include fault injection for every file operation,
property tests, fuzzing of the parsers and mutation testing.

- [`docs/architecture.md`](docs/architecture.md): the design.
- [`docs/decisions.md`](docs/decisions.md): the decisions behind it.
- [`docs/DESIGN.md`](docs/DESIGN.md): the visual design.

## Contributing

Issues and pull requests are welcome. Before you send a change, run:

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo nextest run --workspace     # gives each test a throwaway home folder
```

The maintainer's full gate, `rust-tc doctor`, also runs `cargo-deny`,
`cargo-shear`, the layering check and the minimum Rust version. Its recipes
are in the [`justfile`](justfile). [`AGENTS.md`](AGENTS.md) gives the rules of
the project:

- File names are bytes.
- Every change to a file goes through the operation engine.
- No work runs on the interface thread.
- Every bug fix starts with a failing test.

## Licence and credits

Rustphin is free software under the **GNU General Public License v3.0 or
later** ([`LICENSE`](LICENSE)). [`deny.toml`](deny.toml) checks the licence of
every dependency.

Rustphin follows the behaviour of [Dolphin](https://apps.kde.org/dolphin/) and
works with KDE's own services. It bundles [Lucide](https://lucide.dev) icons
(ISC, [`LICENSE-LUCIDE`](crates/rustphin/icons/LICENSE-LUCIDE)) and the
typefaces Inter, Space Grotesk and JetBrains Mono (SIL Open Font License,
[`crates/rustphin/fonts`](crates/rustphin/fonts)).
