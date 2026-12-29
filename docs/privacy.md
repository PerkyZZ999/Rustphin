# Privacy and local data

This document lists what Rustphin reads, writes and connects to. The interface is RUNE since W-173i (2026-11-21).

- W-114i checked this list against the source of the Qt interface on 2026-11-14.
- The RUNE interface uses the same `rustphin-view` and `rustphin-platform` code for the same files. W-173b to W-173h built and replayed it.
- W-077a to W-077h audited privacy on the earlier GPUI interface (2026-11-06 to 2026-11-08). The evidence is in [history/validation.md](history/validation.md).
- Decision D-018 accepts R-108.
- This list and the replays do not guarantee secure erasure. The replays also do not prove that no execution path makes a network connection.

Rustphin serves two names on the session bus: its single-instance name `org.rustphin.Rustphin`, and `org.freedesktop.FileManager1`. Its tests run in a throwaway home folder with no session bus (`.config/nextest.toml`, W-182).

## Connections and external applications

Rustphin has no HTTP client, remote service, updater or telemetry of its own. Its source opens no TCP or UDP socket.

`deny.toml` bans these crates: `async-net`, `http`, `reqwest`, `hyper`, `ureq`, `isahc`, `curl`, `surf`, `attohttpc`, `rustls`, `native-tls`, `openssl`, `sentry` and `opentelemetry`. If you add one, `rust-tc doctor` fails, and the crate needs a new decision. The network crates of GPUI, which D-018 accepted, left with GPUI at W-114i. `Cargo.lock` contains none of the banned crates.

One indirect path stays, reviewed but not banned: `async-io` (through zbus) can open a TCP transport if the D-Bus address of the environment names one. The source and the dependencies show these facts. The facts are not proof about every execution path.

Rustphin needs these local connections:

- Wayland, for the display and the file clipboard.
- The session D-Bus, for:
  - the single-instance service (`org.rustphin.Rustphin`) and FileManager1;
  - kio-fuse;
  - the desktop's notifications (`org.freedesktop.Notifications`, W-287);
  - KWin's global shortcuts (`org.kde.kglobalaccel`), only for the window menu, a resize from the window edge and the Minimise button;
  - accessibility.
- The system D-Bus, for UDisks2, and for KDE's kio-admin helper in administrator mode.

The desktop environment gives the bus addresses. Rustphin does not require Unix-only D-Bus addresses.

Rustphin starts other programs in these cases:

- To open a file, Rustphin gives its path to the chosen desktop application.
- "Open Terminal Here" starts the configured terminal in the folder.
- Programs and shortcuts that the user approved can run.
- A service-menu action, chosen in the context menu or the palette, starts its program on the selected files. Rustphin never uses a shell for it. Rustphin never runs an action from a file that is not executable and not owned by root.
- For the preview or the thumbnail of a PDF or a video, and for the thumbnail of a song's cover or a font (W-310), Rustphin starts the installed poppler or ffmpeg program in a bubblewrap sandbox with no network (D-050, D-051, D-056). For the marks of a Git repository, it starts Git in the same sandbox (W-288). To find the user's own ignore file, Rustphin reads `core.excludesFile` in `~/.gitconfig` and in `~/.config/git/config` (W-313).
- Rustphin gives an archive that libarchive cannot read to an installed 7-Zip or unrar, by path.

The connections and history of those programs are outside the connection contract of Rustphin. So is file access on a remote filesystem that is already mounted.

For an encrypted archive that one of these tools reads:

- 7-Zip gets the password through a pipe, never on its command line.
- unrar gets the password on its command line. While unrar runs, other local users can read it in `/proc`, unless `/proc` is mounted with `hidepid`. This problem is open (W-176).
- Cancel does not stop either tool until the tool ends. This problem is open (W-176).
- Rustphin trusts the tool to handle `..` and links while it unpacks into the private cache folder. Rustphin checks the result when it reads it back.

Browse Archive (W-233) reads one selected local archive through the built-in libarchive readers. The list of relative member names and sizes stays in memory until the browser closes. Browsing creates no extraction folder, runs no external decoder and asks for no archive password.

To browse an archive inside the archive (W-239), Rustphin reads that member into memory, at most 64 MiB, and never writes it to disk. Rustphin opens at most 4 levels of archives inside archives. Each copy is released when its read ends.

Extract Selected To… (W-234) asks the FileChooser portal of the desktop, over the session D-Bus, for an existing destination. The request includes the parent folder of the archive as the start location. The operation engine gets the selected destination, and Undo records it as for Extract.

Disk Usage (W-276) reads the names, the kinds and the block counts of everything below one local folder. The result stays in memory until the dialog closes. Disk Usage writes nothing. Show in Folder on a hidden entry turns hidden files on in the view of that folder, as Ctrl+H does. Move to trash is an operation as in the pane (W-307).

Send to a device (W-312) asks KDE Connect on the session bus for the names of the paired devices that it can reach, when a window gets the keyboard and when a menu opens. When the user chooses a device, Rustphin gives KDE Connect the paths of the selected files. KDE Connect sends them. Rustphin opens no network connection and does not start KDE Connect.

The passphrase of an encrypted drive (W-311) goes to the UDisks2 service on the system bus and nowhere else. Rustphin does not save it or write it to a log. The dialog drops it when it closes.

Tags, ratings and comments (W-309) are extended attributes of the files themselves, as Dolphin writes them. Rustphin writes them only when the user saves the dialog. They go with the file when it is copied.

Find duplicates (W-308) reads the names, the sizes and, for files of the same size, the content of the files below one local folder. The result stays in memory until the dialog closes. Before chosen files go to the trash, it reads them again.

Git status marks (W-288): in a folder of a local Git repository, Rustphin runs `/usr/bin/git status` to mark new, changed, ignored and conflicted entries. Git runs in a bubblewrap sandbox with no network and no writable folder. It sees the repository and the user's `git/ignore` file, no other file of the user. A program that the repository names in its settings can thus change nothing. The marks stay in memory. Without Git or bubblewrap there are no marks.

Rustphin asks the desktop to show a notification when an operation of 10 seconds or more ends, or when one goes wrong, while no Rustphin window has the keyboard (`org.freedesktop.Notifications.Notify` on the session bus, W-287). It holds the sentence of the notice, with file names. The desktop can keep it in its notification history.

Select by pattern (W-277) keeps no pattern after its dialog closes.

Remote folders (W-080):

- Rustphin asks kio-fuse to mount an address that the user types in the location bar, or a network bookmark (`org.kde.KIOFuse.VFS.mountUrl` on the session bus).
- kio-fuse and its KIO worker connect and show any password prompt.
- If an address contains a password, Rustphin gives it to kio-fuse only. Rustphin never shows, logs or saves it.
- Rustphin keeps the local mount folder and its remote address in memory for the run.
- Saved tabs, recent folders and folder views store a remote folder by its address, without the password.

While the user edits the location, completion can read the names in the parent folder before the user submits a path. The draft text and the suggestions stay in memory only. The completion worker sends no mount request, and it skips known kio-fuse paths and administrator mode (W-225).

Filename search (W-226) reads the folder names below the active local folder. It skips hidden trees, the destinations of symbolic links and nested mounts. The query and the results stay in memory only. Reveal opens the folder that holds a result through normal navigation. A search by contents (W-281) also reads the files in those folders, up to the first match. It stores nothing that it reads.

The W-077d traces recorded five runs of the application and 60 socket calls, all AF_UNIX. These traces used the GPUI build. Nobody has repeated them on the Qt or RUNE builds, so it is not verified that their sockets are all local.

Paste of a picture (W-282) reads the picture from the clipboard only when the user pastes, and writes it to the folder shown. Before that, Rustphin asks only which formats the clipboard offers. The picture stays in memory for undo and redo until Rustphin exits or forgets the operation.

## Data inventory and clearing

An absolute XDG variable overrides the default. Rustphin ignores a relative or empty value. The defaults below are relative to the home folder (`~`).

Rustphin writes its own files through `config::write_atomic`:

1. It writes a private (0600) temporary file `<name>.tmp-<pid>-<n>` beside the target.
2. It syncs the file.
3. It renames the file over the target.

Parent folders that Rustphin creates follow the umask of the process. Rustphin encrypts none of these files.

Rustphin keeps one of its own files unchanged for the whole run when the file is unreadable, damaged or from a newer Rustphin. Rustphin does not save that file until the next start, and it tells the user which file and why. This applies to `settings.toml`, `place-groups.toml` and `views.toml` (W-140, W-143), `window.toml` (W-160) and `session.toml` (W-077g). Rustphin creates a missing file at the first save. If you damage `settings.toml` while Rustphin runs, Rustphin also keeps it. It saves settings again after you repair the file.

### Rustphin's own files

| Location | Stored information | Clearing or retention |
| --- | --- | --- |
| `$XDG_CONFIG_HOME/rustphin/settings.toml` (default `~/.config/…`) | The settings (D-029). General: the start behaviour and start folder (as a saved location), which folders open in tabs, a terminal command, the click behaviour, keep running, start at login. Appearance: look, title bar, text size, opacity of hidden files. Confirmations. Places panel choices and width. Toolbar items. The service-menu actions that are off (`context_menu.hidden`, as file name and action key). The keys that the user changed (`shortcuts`, W-285). The default view: mode, zoom, sorting, hidden files, folders first, groups, folder views on or off, Details columns and their order (with the three switches that older builds read), date and size styles, folder sizes on or off (Rustphin never saves the sizes), thumbnails and their size limit, the Preview panel open or closed and its width. | Each Settings page with settings has "Reset to defaults". To reset all settings, quit Rustphin (`rustphin --quit`) and remove the file. Rustphin follows changes that other programs make to this file and to `kdeglobals` while it runs (W-314). |
| `$XDG_CONFIG_HOME/rustphin/place-groups.toml` | Group titles, order and folded state (also of the Devices and Remote sections). The KDE bookmark identifiers that each group holds (D-008). The separators of the places panel, each with the bookmark identifier that it follows (W-152). The chosen icons, by bookmark identifier, or by filesystem UUID for a drive (W-209). The icon of a drive stays after you unplug it, until Use default. | Remove groups in the places panel. To reset all groups, quit Rustphin and remove the file. The shared bookmarks stay. |
| `$XDG_STATE_HOME/rustphin/session.toml` (default `~/.local/state/…`) | The open tabs of the start window. Each pane's folder, as a byte-safe local `file://` URI or a remote address without password. The active tab and pane. Format 2; Rustphin upgrades the UTF-8 format 1 when it saves. | Quit Rustphin, then remove the file to forget the saved tabs. Clear recent folders does not clear it. To open other tabs, give folders on the command line. |
| `$XDG_STATE_HOME/rustphin/recent-locations.toml` | At most 10,000 different folders that the user opened, newest first. Each is a byte-safe local URI or a remote address without password. | Ctrl+Shift+P → **History: Clear recent folders**. Wait for **Recent folders cleared.** Rustphin records new visits again. The palette shows a read or save error. After an error, the folders are not cleared. |
| `$XDG_STATE_HOME/rustphin/window.toml` | The size of new windows: the last width and height that the user gave a window, and whether it was maximised (W-160). No position, folder or screen name. | Quit Rustphin and remove the file. The next window opens at 1000 × 700 px. |
| `$XDG_STATE_HOME/rustphin/views.toml` | Only while Settings › Views › Default view › "Each folder" is on (the default is off). Up to 2,000 folders, each a saved location with its mode, zoom, sorting, groups and filter options. The oldest go first. | When you turn the setting off, Rustphin adds no new folders but keeps the file. To forget the folders, quit Rustphin and remove the file. Clear recent folders does not clear it. |
| `$XDG_CONFIG_HOME/autostart/rustphin.desktop` | Only while Settings › General › "Also start it when you log in" is on. An autostart entry with the path of the Rustphin program and `--background` (W-110c). | Turn the setting off. Rustphin removes the entry. It never removes an entry that it did not write. |
| `.rustphin-rename-journal` in the folder of a batch rename | The original, staged and final names, and the file identity for recovery (W-071). | Rustphin removes it after a successful rename or recovery. After an interruption, Rustphin keeps it with the staged `.rustphin-part-rename-<n>` entries. Rustphin recovers them at the next start (D-020), or with **Files: Recover original names after interruption**. Do not delete recovery data to clean up private data. |
| `.rustphin-part-…` entries in a destination folder | A copy, an extraction or a new file that Rustphin writes under its temporary name. | Rustphin removes or renames it when the operation ends, fails or stops. After a crash or a power loss, one can stay. It holds a part of the source. After Rustphin was ended by force, the next start moves what is left in the saved tabs' and recent folders to the trash and says so (W-301). The name holds a short number made from the computer's machine id, the process number and a serial number. |
| `$XDG_CACHE_HOME/rustphin/.extract-<pid>-<n>/` (default `~/.cache/…`) | Only while 7-Zip or unrar reads an archive that libarchive cannot read: the unpacked content of the archive, in a private 0700 folder. | Rustphin removes it when the read ends, with or without success. A crash during the read can leave it. Remove it while Rustphin is closed. |
| stderr and any capture by a launcher | `tracing` diagnostics. Warnings and errors can include paths, also at the default `info` filter. RUNE writes its own warnings to stderr too. | Rustphin creates no log file. `RUSTPHIN_LOG` sets the filter. The terminal, the launcher or systemd owns captured stderr and the journal. Clear them there. The optional `RUSTPHIN_FRAME_LOG` and `RUSTPHIN_SCROLL_BENCH` lines contain only times and memory. |

### Shared files that Rustphin writes

| Location | Stored information | Clearing or retention |
| --- | --- | --- |
| `$XDG_DATA_HOME/user-places.xbel` (default `~/.local/share/…`) | KDE's shared bookmarks, with paths, network addresses and metadata. Rustphin adds, renames, hides, removes and moves them. A network folder that you add keeps its address without any password (W-254). | Manage places in the panel. Dolphin and KDE's file dialogs share the file. If you delete it, their bookmarks go too. Rustphin never writes over a file that it could not parse. |
| `$XDG_CACHE_HOME/thumbnails/` | Shared PNG previews of pictures, PDFs, videos (D-056), album covers, book covers and fonts (W-310) with the URI of the original file, its modification time and sometimes the picture size. To find changed files, Rustphin adds the file size, the device and inode numbers, and the modification and change times to the subsecond (W-227). Rustphin keeps its failure markers in `fail/rustphin-<version>/`. | Rustphin has no command to clear them. Close the applications that make thumbnails, then remove entries or use the cache controls of the desktop. Other applications can make them again. Files that Rustphin writes are 0600, and folders that it creates are 0700. |
| `$XDG_DATA_HOME/Trash/` and the per-volume `.Trash-<uid>` or `.Trash/<uid>` | The trashed content, and `.trashinfo` records with the original path and the deletion date. | Restore entries, or confirm Empty Trash to remove them permanently. Clear recent folders never touches the trash. |
| `$XDG_CONFIG_HOME/mimeapps.list` | After Settings › General › Default file manager › "Make Rustphin the default": Rustphin as the default for folders (`inode/directory`). After Open with › Other application… with "Always open “type” files with it" on, and after Change… in Properties: the chosen application as the default for that type (W-169, W-170). | Change the default back in System Settings › Default Applications (File manager, or the file type under File Associations). |

### Read but never written

Rustphin reads these files and never writes them:

- KDE's `kdeglobals` (terminal, click behaviour, icon theme).
- `mimeapps.list` and the `.desktop` files of applications.
- KDE service menus (`kio/servicemenus` and `kservices5` in the data folders, W-180).
- The first 4 KiB of a selected file whose name shows no type, to match service menus when the menu opens. At most 64 files.
- Icon themes, the shared MIME database, `user-dirs.dirs` and the templates folders.
- Network-folder entries in `$XDG_DATA_HOME/remoteview/`.
- The mount table, and `/proc` (other running Rustphin processes, its own memory).

The quick preview (Space) and the optional Preview panel read one of these (W-181):

- a picture;
- up to 512 KiB or 8,192 lines of a text file;
- the names in a folder;
- an existing thumbnail.

Decoded pictures can stay in the shared 32 MiB image cache until Rustphin removes them or exits (W-227).

For PDFs and video stills, a sandbox gives an open file descriptor to Poppler or FFmpeg. FFprobe reads a fixed set of audio and video facts in the same sandbox. FFprobe does not report other tags. The helper sees read-only system runtime files and fonts. The helper has a private network namespace, and the sandbox mounts no home folder or session sockets. These previews make no record in a disk cache (D-050, D-051).

When the user selects text and copies it, or clicks Copy excerpt, Rustphin puts the shown text on the Wayland clipboard (W-232).

### Outside the files

To remove the saved folder visits of Rustphin outside the application:

1. Quit Rustphin with `rustphin --quit`. Rustphin can keep running without a window, and a running Rustphin can save paths again.
2. Remove `recent-locations.toml`, `session.toml` and `views.toml` from the state folder.
3. If `settings.toml` has a start folder, remove it.

These steps do not remove bookmarks, previews, the trash, recovery records, the history of other applications or captured logs. Removal and atomic replacement delete the data logically. These actions do not erase backups, snapshots or data that stays on the storage.

These live in memory only, and Rustphin releases them when it quits:

- Back and Forward navigation.
- Undo of operations (the last 100 reversible operations).
- The tabs that the user closed.
- The query text of the palette.
- Archive passwords.
- The clipboard inside the application.

The shared Wayland clipboard and clipboard-history tools can keep copied paths on their own. Rustphin does not write KDE's database of recent documents or a database of operation history. Rustphin never saves administrator mode.

## Remaining verification

- W-077d replayed these checks on the GPUI build in a private home folder:
  - clear and restart;
  - a permission failure and retry;
  - the protection of damaged and newer history files;
  - the removal of the history and session files while Rustphin was closed.
- W-077e to W-077g verified ordered session saves, byte-safe session paths and the protection of damaged session files.
- The Qt and RUNE interfaces use the same `rustphin-view` code for history and sessions. Nobody has repeated these replays on them.
- No test proves the merge of saved files between processes, or the flush at an immediate shutdown.
- Nobody has made a connection trace on the Qt or RUNE builds.
- W-140 showed on screen the protection of damaged settings and place-groups files. Only unit tests cover the protection of `views.toml` (W-143) and `window.toml` (W-160).
