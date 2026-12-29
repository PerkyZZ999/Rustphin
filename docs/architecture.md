# Architecture

The crates, their data flow and trust boundaries, the toolkit notes and the administrator-mode threat model.

Status: drafted 2026-10-12; brought in line with the code on 2026-11-14, after W-144, and on 2026-11-21 at the switch to RUNE (W-173i). Consistent with locked decisions D-002, D-003, D-006, D-008 to D-011, D-017 and D-042 (which superseded D-034, which had superseded D-001).

### Overview

Rustphin is a single desktop process built as a Cargo workspace of four layers. Dependencies point one way: the interface (`rustphin`, on RUNE, D-042) depends on the interface logic (`rustphin-view`), which depends on the platform layer, which depends on the core; nothing below the interface depends on RUNE. All filesystem and desktop work happens off the UI thread; the interface draws immutable snapshots and sends commands. Until W-173i (2026-11-21) the interface was Qt 6 and QML through cxx-qt (D-034; the last Qt version is commit 30215e8), and until W-114i (2026-11-14) `rustphin-ui` on GPUI-Kit (D-001; the last GPUI version is commit 72ccb06).

```mermaid
flowchart LR
    subgraph ui["rustphin (RUNE)"]
        views["Views: window, title bar, toolbar, places,<br/>tabs, location bar, panes, palette, dialogs"]
        bridge["Window state (Ui) and handlers,<br/>poll each frame"]
        hub["Hub: engine runners, clipboard, timers"]
        shell["Service: one process, later launches,<br/>FileManager1; desktop: blur, drag and drop"]
    end
    subgraph view["rustphin-view (no toolkit)"]
        vlogic["commands, PaneState, selection_actions,<br/>OperationBoard, Workspace, PlacesPanel,<br/>menus, settings, saved_file, tokens"]
    end
    subgraph platform["rustphin-platform"]
        wl["Wayland: file clipboard, blur,<br/>on RUNE's connection"]
        dbus["D-Bus: UDisks2, FileManager1, instance,<br/>kio-fuse, kio-admin (AdminFs)"]
        desk["Trash, thumbnails, places, MIME, icons,<br/>apps, config, URIs, ForeignArchives"]
    end
    subgraph core["rustphin-core (headless)"]
        model["DirectoryModel + snapshots"]
        workers["Listing threads, CPU pool (sort, match)"]
        ops["Operation engine + undo<br/>(Fs, Trash, ForeignReader)"]
        logic["Batch rename, archives, fuzzy match, recent"]
    end
    views -- "handlers (paths as PathBuf)" --> bridge
    bridge -- decisions --> vlogic
    bridge -- commands --> model
    bridge -- requests --> hub
    hub -- requests, replies --> ops
    model -- snapshots, events --> bridge
    ops -- progress, questions, results --> hub
    model --> workers
    ui --> view
    view --> platform
    platform --> core
    core --> fs[("Filesystem")]
    platform --> sys[("Compositor, D-Bus, XDG data,<br/>libarchive, 7-Zip/unrar")]
```

### Components

| Crate | Responsibility | Notes |
|---|---|---|
| `rustphin-core` | Directory model and snapshots, entry storage, listing, lazy details, sorting, name filter, selection, recent folders, fuzzy matching, permission bits, the batch-rename plan, archive formats and their entry and link rules, and the operation engine with undo, redo and pause (`ops::Gate`, W-286), the permissions and group of an entry or of all in a folder included (W-170, W-289), the batch-rename journal, compress and extract | No RUNE, cxx, Wayland or D-Bus dependency (`rust-tc layers`). Synchronous, cancellable API on its own threads (D-009). The engine reaches the filesystem, the trash and the archive formats it does not read itself only through the `Fs`, `Trash` and `ForeignReader` objects it is given, so tests inject faults and the core carries no libarchive. |
| `rustphin-platform` | File clipboard (Wayland data-control), UDisks2 devices, `FileManager1` service, single-instance bus service, desktop notifications (`notify`, W-287), autostart entry, freedesktop trash, thumbnail cache, the quick preview's bounded reads (`preview`) and the sandbox of the PDF, video and Git programs (`preview_process`), the search by name and contents (`filename_search`, `content_search`), Git's status of a folder (`git`), tags and ratings in extended attributes (`marks`, W-309), duplicate files (`duplicates`, W-308), KDE Connect (`phones`, W-312), book covers (`ebook`, W-310), the space on the disk (`disk_usage`), KDE's places file, MIME detection, icon-theme lookup, applications and `mimeapps.list`, KDE service menus (`service_menus`, with `mime::by_content` for names that tell no type), `kdeglobals`, templates, terminal, properties (with the user's groups and a picture's header), checksums (`checksum`), `/proc` facts, the C allocator's arena limit (`memory`), KWin's window menu (`window_menu`), blur (`ext-background-effect-v1`) on the toolkit's Wayland connection through a window's raw surface (`wayland`, D-042), administrator helper client (`AdminFs`), kio-fuse remote folders, `file://` URI codec, XDG locations and atomic writes of Rustphin's files (`config`), libarchive binding and the 7-Zip/unrar fallback (`ForeignArchives`) | Each capability has a real implementation and a fallback or mock (D-010). No RUNE or cxx dependency. The only crate allowed `unsafe` (libarchive FFI, rustix calls, the borrowed Wayland display), each block with a `// SAFETY:` comment. |
| `rustphin-view` | Interface logic free of any toolkit, as plain data and functions tested headlessly (W-114b, D-034). See the module table below. | No RUNE or cxx dependency. Every decision the interface makes about files, keys, menus and operations is made here and returned as data or effects. |
| `rustphin` (binary, W-173, D-042) | The interface on RUNE: one process per session that opens each launch's folders and other applications' requests (`service`, serving `org.rustphin.Rustphin` and `FileManager1`), the window's state, view and keys (`app`), the own title bar with KWin's window menu and edge resize (`chrome`), the tabs and split views (`tabs`: the panes `rustphin_view::workspace::Workspace`'s tabs hold, each with its own model and history; `tabs_view`: the strip and a tab's page), Git's marks beside its entries (`git_marks`), the search in place of its listing (`search`), the pane (`pane`, the core's snapshots in `virtual_rows` keyed by entry id, its listing and selection in `rustphin_view::pane_state::PaneState`, its element keys per pane), the toolbar and location bar (`toolbar`), the keyboard (`keys` writes a press as the command table writes keys, `commands` carries out what `rustphin_view::commands::pressed` names), the command palette (`palette`, its candidates from `rustphin_view::palette`) and the recent folders (`history`, through `rustphin_view::history`, started only by real windows), the file operations (`hub`: the core's engine, the clipboard and the trash, one per process on the UI thread, fed to `OperationBoard`, its events drained by the windows' `poll`; `ops_view`: the notice bar, questions, the transfer and problems dialogs, with `graph` rasterizing the speed line and `ring` the drives' usage rings, since RUNE draws no lines or arcs; `properties`: an entry's Properties in a window of its own over `rustphin_view::properties_entry`; `drive_view`: a drive's Properties over the window; `op_dialogs`: batch rename and Compress to… over `rustphin_view::dialogs`, Extract to… through RUNE's portal folder dialog; `settings`, `settings_window`: Settings over `rustphin_view::settings_form`, changes waking every window through `prefs`' revision; `pane_ops`: the pane's commands through `selection_actions::plan`), menus drawn in the window over `rustphin_view::menu` (`menu`; RUNE's native menus exist only on macOS and Windows), the places panel (`places`; `place_icon_view`: its icon picker, every window sharing the groups as last changed), work posted back from other threads (`post`), the window's Wayland services (`desktop`: blur, its watch, drag and drop through RUNE), DESIGN.md's tokens as RUNE colours and type (`theme`) and motion (`motion`, over `rustphin_view::motion`), shared controls with the one dialog card and scrim (`widgets`), the element keys of panes and places and what a picked path names (`target`), the Lucide icons made by `build.rs` (`icons`) | Views are functions of state; no filesystem changes; RUNE stays out of the three lower crates (`rust-tc layers`). Headless `rune::Runtime` tests for each view. Logs to stderr (`RUSTPHIN_LOG`). |
| `justfile` (via `rust-tc`) | Developer commands and the quality gate: checks, layering check, minimum-version check, fuzz harness checks, benchmarks | Not shipped. The maintainer's Rust-Toolchain; replaces the `xtask` crate first planned. |
| `fuzz/` | libFuzzer harness, its own workspace | Never linked into the application. See `fuzz/README.md`. |

#### `rustphin-view` modules

| Module | Holds |
|---|---|
| `commands` | Every command in one table (W-123): id, label, typed action, keys and which part of the interface catches each key. The palette, Settings' shortcuts page, menu rows, toolbar tooltips and the window's shortcuts read it. The user's own keys stand beside the table (`set_custom`, W-285), and `check` refuses a key that another command has. |
| `pane_state`, `pane` | One pane between snapshots (W-121, W-122): its folder kept as a path, the listing shown and the newest asked for, selection carried and awaited, the name being edited, failures; `PaneState::arrive` decides what each snapshot changes. `pane` holds the wording: why a folder could not be shown, status line, columns that fit, type-ahead, typed locations, crumbs, fading of hidden and cut entries, the scroll benchmark's verdict. |
| `selection_actions` | What an action on the selection means in the folder shown (W-126): trash or delete, duplicate, new folder or file, extract, compress, batch rename; the result is an engine request, a dialog handed over by ticket (`HandOff`) or something to say. |
| `operation_board`, `operations`, `questions`, `transfer` | The operations' sequencing (W-124): progress, the question in front and what answering means, notices and their expiry, what an operation left out, what is revealed, the cut set. Free of clocks: engine events and their arrival time in, `Launch`/`Reply`/expiry out. `operations` and `questions` hold the words. `transfer` (W-149) measures each operation: a smoothed speed from one sample a second, the time remaining and its wording, the last minute's samples for the speed graph, and the transfer dialog's cards; the board asks to be ticked once a second while something runs. It holds which copies and moves are paused, and names a long or failed operation once for a desktop notification (`take_news`, W-287). |
| `reports` | The finished operations of the run (W-272): their sentence, time, what they left out, their text for the clipboard and the request that tries the left-out part again. In memory only. |
| `filename_search` | The filters of the search (type, size, date), their menus and its words (W-281). |
| `disk_usage` | The ranking and the map of Disk Usage (W-276). |
| `thumbs` | Which types get a thumbnail, and from what: a picture, a PDF page or a video still (W-280). |
| `columns`, `sections`, `folder_tree`, `spring_load` | The Details columns that fit; the groups of a listing; the Folders panel's tree; the folder that opens under a drag. |
| `workspace`, `tabs`, `session` | A window's tabs of one or two panes (W-130): split and join, close and reopen, Alt+number, the session they make; the saved session's format and its ordered background saves. |
| `place_icons` | The icons Change icon… offers, by kind, and the picker's choice (W-209); `groups` keeps what is chosen |
| `places_panel`, `groups`, `place_menu` | The places panel's state and decisions (W-127): rows, focus, hide or remove, reorder, drops, folds, rename, headings; place groups and the panel's separators (W-152) in Rustphin's own file (D-008); the panel's menus. |
| `drive_properties` | A drive's Properties (W-153): the ring's figures, its legend and the facts the device service told, from a listed volume and its filesystem's size and free space. |
| `menu`, `archives` | The context menu for the selection, and `OpenMenu`, which numbers the open menu's paths so a stale or disabled choice never runs (W-131); which Extract and Compress entries apply. |
| `service_menus` | Where service menus' actions go in the context menu and the palette, and the kinds of entries a selection holds for matching them (S15, D-045) |
| `preview` | What an entry previews as (picture, PDF page, video still, audio and video facts, text, folder, cached thumbnail, facts), the bounds and the words of the quick preview (S16, D-045) |
| `palette`, `history` | The palette's results and their selection; the recent folders, read and written on their own thread. |
| `settings`, `settings_form`, `preferences`, `folder_views`, `window_size`, `saved_file` | The settings (D-029) and Settings pages as data; one store for every window, written in the background; each folder's own view; the size new windows open at (W-160); the policy for a saved file that cannot be used (W-140, W-143). |
| `properties_window` | The Properties window's decisions (W-170): tabs, Dolphin's access choices, what waits for Apply, which checksum a pasted value is and its verdict, the Details rows. |
| `properties_entry` | One entry's Properties as the interface shows them (W-173f): the facts read, the measured size, the changes waiting for Apply and the requests that make them, the checksums' states, everything shown as one `View` (the Qt window's JSON). |
| `app_chooser` | Open with › Other application…: the type's applications then every other, the search, the choice and whether it becomes the default (W-169). |
| `toolbar_items`, `dialogs`, `properties`, `remote`, `launch`, `location`, `naming` | Toolbar items and what fits; Compress to… and batch rename dialog state; Properties wording; remote-folder names and errors; command-line parsing; a folder as saved (local path or remote address); free names. |
| `layout`, `format`, `icons`, `colors`, `metrics` | View geometry at each zoom, numbers, sizes and dates, Lucide icon names, and the design tokens of `docs/DESIGN.md` with their contrast tests (D-017). |

#### Core internals

- **Entry details.** Size, the three times, mode, owner and group are read in batches of 4,096, top of the list first; the snapshots published meanwhile share the batches read (`details`, W-188).
- **Folder totals.** Once a listing is finished its folders are counted by one thread for each visit (`model/counting`), through a `FolderWalker` (the platform's `tree_size`) given in a `FolderSizer` the process shares, which remembers up to 100,000 totals for the run. Totals reach the view in the snapshot and then as `ModelEvent::FolderSizes`; a sort by size republishes only once all are in (W-189, R-025).
- **Entry store.** One store per open directory. Names live in a single byte arena (names are bytes, not assumed UTF-8); per-entry fields (kind, size, modified time, name offset) are kept in parallel columns. Details are filled lazily (`details`).
- **Lister.** Reads the directory in batches on its own thread and publishes the first batch immediately. Details are fetched in priority order: visible rows first, then the rest in the background; all of them up front only when the active sort key needs them.
- **Sorter.** Produces an index (a vector of entry indices) on the core's CPU pool (rayon). Natural, case-insensitive comparison; folders first as an option.
- **Snapshot.** An immutable, cheaply shared view: entry store reference, sort index, filter, generation number. The interface reads row *n* in constant time. New snapshots replace old ones; selection is carried across by entry identity. Manual refresh, like a watcher refresh, keeps the current view until the complete replacement is ready. Selection matching by name runs on the core's pool. `PaneState` in `rustphin-view` takes a snapshot only when its generation is the newest asked for, and keeps the previous one for rolling back a failed navigation.
- **Watcher.** inotify events (through `notify`) are coalesced into batched changes applied to the store, followed by an incremental re-sort.
- **Operation engine.** `Operations::new(fs, trash, foreign)` runs each request on a thread of its own and reports progress, questions and results as events on a channel; the session's undo history (the last 100 reversible operations) is in memory. Plan → validate → execute → record completed changes for undo. Plans are data, so they can be previewed (conflicts, batch rename) and tested. Execution follows the D-011 rules: copies are written as `.rustphin-part-…` and renamed into place; nothing is replaced unless the controller chose Overwrite for that entry; delete means trash unless the user chose permanent deletion. Batch rename and batch undo also write a synced recovery record before moving entries (W-071). Single regular-file copies sync content and attributes through their open destination handle before the engine publishes the temporary name. Multi-entry staged copies and copied folder trees on the real filesystem stage entries and directory attributes without per-entry `fsync` (matching staged archive extraction); when the operation is a cross-filesystem move or replaces an existing entry, it issues a `syncfs` durability barrier on the destination filesystem before publication and before deleting any source; custom and fault-injecting filesystems keep per-entry and bottom-up directory syncs. Cross-filesystem moves also sync the published destination parent before deleting any source. A failed publication sync keeps the source and the copy record; retry syncs only. Complete source removal syncs its parent and reports late errors without repeating the move (W-072b). Partial source-tree removal and physical power-loss behaviour are not proven.
- **Archives.** `archive` reads ZIP, TAR (plain, gzip, bzip2, xz, Zstandard) and 7Z in Rust and writes ZIP, TAR, TAR.GZ, TAR.XZ, TAR.ZST and 7Z; any other format is `Format::Foreign` and goes to the `ForeignReader`. Extraction unpacks into a hidden temporary folder inside the destination, checks every entry's name (`entry_path`) and link (`link_stays_inside`), and only then gives the result its place with the usual conflict question, recorded as copied so Undo trashes it. Compression writes a temporary file beside the archive and renames it into place. Above the parallel threshold, `.tar.gz` compression writes standard RFC 1952 multi-member gzip streams carrying an `RP` `FEXTRA` block-size subfield so Rustphin can decompress members in parallel while external tools read them transparently.

#### Batch-rename recovery contract (W-071)

- Each affected directory has at most one `.rustphin-rename-journal`. Its presence blocks a new batch rather than overwriting the record. An exclusive nonblocking directory lock serialises Rustphin's batch apply, undo and recovery. It does not lock out unrelated applications.
- The private record is written and file-synced, then its directory is synced before any selected entry moves. Version 1 is binary: `RUSTPHIN-RENAME` plus version byte 1; little-endian directory device/inode and entry count; then each original, temporary and final name (u16 byte length plus raw bytes), kind, device, inode, size, modification nanoseconds and mode. Reads are bounded to 64 MiB and refuse links/nonregular files, malformed lengths, unknown or newer versions, unsafe/duplicate names, wrong directories and trailing data. Staged names are `.rustphin-part-rename-<n>`.
- Recovery is explicit through `Request::RecoverRenameBatch` or `recover_rename_batch`; the palette command is **Files: Recover original names after interruption**. At start, when no other Rustphin runs, the saved tabs' folders and up to 200 recent folders are checked on a background thread, and each record found is recovered at once through that same request, with its progress line and result notice (D-020). Only a regular file counts as a record: kio-fuse shows a folder for any name asked of a phone's top folder (W-319). Browsing never mutates files to recover them. Only recorded paths in that directory are considered; no path is inferred from a temporary prefix.
- Before moving anything, recovery matches every entry's recorded kind, device, inode, size, modification time and mode, and checks that every occupied destination belongs to the batch. Moves use no-replace rename and recheck entry identity. Missing/edited entries or occupied original names refuse preflight without changes. Later I/O errors can leave a partial recovery; the record remains and the same command can be retried.
- Recovery restores original names, including swaps and an interrupted recovery. With no record it syncs the directory without moving entries (also retries a prior late cleanup sync). Record identity is checked before cleanup; a record another program changed is kept. Ordinary apply errors attempt rollback; successful apply/rollback checks the record identity again before cleanup. Batch undo uses the same recorded transaction path.
- This proves recoverability after explicit recovery, not atomic multi-entry rename at the instant of SIGKILL. Older unjournaled staging files cannot be safely inferred. W-072c syncs completed/rolled-back names before record removal and the directory again afterwards. A failure before removal retains the recovery path; a sync failure after removal reports visible committed names and never rolls back without a record. Power loss, physical-device errors and externally racing namespace changes remain outside the kill/fault proof; no R-103 checkbox was relaxed.

#### Namespace limitations (W-072b)

- `Fs::rename_new` requires kernel no-replace rename support. Unsupported filesystems fail instead of using a stat/ordinary-rename fallback, which could overwrite a concurrently created entry. An explicit replace still uses `rename_over`.
- Directory sync errors are actionable operation failures. If copied-directory sync/attributes fail and the user skips, that complete source subtree is kept; the partial destination stays visible with a failure note. Regular copy publication and same-filesystem moves do not yet have a complete namespace-durability contract. Whole cross-filesystem moves sync destination first, source removal last; partial-source removals can reappear as duplicates after a crash. These barriers do not serialize unrelated applications modifying names/content between validation and mutation.

#### Atomic configuration writes (W-072a)

- Rustphin's own files (settings, place groups, folder views, session, recent folders), its edits of KDE's shared places file, the autostart entry and `mimeapps.list` use `config::write_atomic`. Each writer exclusively creates a private (0600) temporary file (`<name>.tmp-<pid>-<n>`), avoiding links and concurrent truncation, syncs file content, atomically renames it, then syncs the containing directory. Missing directories and their parent entries are synced while creating the path.
- A pre-publication error cleans only the temporary file created by that writer. A post-publication directory-sync error reports that the replacement is already visible; callers cannot assume an error leaves the old contents. Cleanup errors are also reported. This does not prove physical power-loss safety or serialize competing read/modify/write edits.

#### Saved files that cannot be used (W-077g, W-140, W-143)

- `settings.toml`, `place-groups.toml` and `views.toml` (`saved_file`), and `session.toml` (`session`), are each kept exactly as they are for the whole run when they cannot be read, are damaged, or carry a newer format version. Saving that file is turned off for the run and the user is told which file and why; the defaults (or the folders given at launch) are used meanwhile. A missing file is not an issue: it is created on the first save. A `settings.toml` that another program damages while Rustphin runs is also kept; saving goes on once it is repaired (W-317).
- Within a readable settings file, an unknown or invalid single value falls back to its default without stopping saves (`settings` reads leniently).

#### Session publication ordering (W-077e)

- The window that restored the session (the start window) saves it when its tabs change. `SessionSaves` numbers each save on the UI thread; encoding and the atomic write run on a background thread under a mutex that covers the revision check and the complete write. A save older than one already attempted is dropped.
- A completed or failed newer attempt retires older pending saves, so they cannot restore closed tabs. Errors are logged; atomic-file durability is the W-072a contract.
- This orders one window's saves. It is not a cross-process merge, a shutdown flush guarantee or protection against a separate process writing the same file.

#### Byte-safe session paths (W-077f)

- Session format 2 stores pane paths as local file URIs through the platform's byte-preserving URI codec, and remote folders by address without password. Valid version-1 UTF-8 absolute paths remain readable, with literal percent signs preserved; supported formats normalise to version 2 on the next save.
- Remote URI hosts on `file:` URIs, relative paths and embedded NUL are rejected before pane/tab clamping. Serialisation returns its error rather than an empty document; the background save reports InvalidData before replacing any file.

#### Performance diagnostics (W-073)

- `RUSTPHIN_FRAME_LOG` logs, for each opened folder, the time from asking for the listing to the frame that showed its rows, and Rustphin's own memory. `RUSTPHIN_SCROLL_BENCH` does the same and makes the active list scroll itself once a folder of more than 1,000 entries has loaded; every 1,200 frames it logs a verdict: an interval over 1.5 × the median is dropped, and at most 5 % may drop (D-019).

### Data flow

1. The user acts on an element; its handler (`on_press`, `on_drag`, the window's `on_key`) runs on the UI thread with the window's state (`app::Ui`). Paths stay `PathBuf` and names bytes; lossy Unicode text is only ever for display.
2. The handler asks `rustphin-view` what the action means (`commands`, `selection_actions`, `PlacesPanel`, `Workspace`, `menu::OpenMenu`) and carries out the result: a model command to the core ("open directory", "sort by size"), or an engine request handed to the hub.
3. Core threads do the work and publish snapshots, progress, questions or results on channels.
4. Each window's `poll` takes, every frame, what arrived since the last: work posted back from other threads (`post`), the panes' snapshots and the hub's events. There `PaneState::arrive` or the hub's `OperationBoard` decides what changes; RUNE draws the view again from the state, and `virtual_rows` builds only the rows on screen.
5. The hub, one per process on the UI thread, owns the user's engine runner (`RealFs`, `FreedesktopTrash`, `ForeignArchives::installed()`) and, while administrator mode is on, a second runner (`AdminFs`, no trash, `ForeignArchives::as_administrator()`); the clipboard; and the notice timers. It outlives the windows, so operations carry on while Rustphin runs in the background.
6. Desktop effects (clipboard, mount, places edits, remote mounts) are calls from the interface into platform code on background threads; blur goes through `rustphin_platform::wayland` on RUNE's Wayland connection (`desktop`). Drag and drop with other applications goes through RUNE (`desktop::takes_files` and `drag_of`, W-210).

Stale results are discarded by generation number, so a fast navigation never shows a previous directory's late results.

Location completion (W-225) parses the typed parent and prefix in
`rustphin-view::location_completion`. One cancellable read per window scans
the parent through `rustphin-platform::directory_completion`, retaining up to
seven names. The window coalesces edits and discards replies for an older edit
or pane. The suggestions carry exact paths and use local file URIs for names
that require escaping in the field.

Filename search (W-226) applies the existing name filter on a separate
worker per searching window. The platform walk opens each child directory
relative to its parent's descriptor, using the same mount and symlink
restrictions as folder sizing. Up to 128 directory streams are open during
the depth-first walk. The window receives batches capped at 1,000 matches
per query, rejects old generations and keeps navigation and selection in the
regular pane while search displays its own results.

Search by contents (W-281) uses the same walk. `filename_search::Query` holds
what an entry must be: its name, its type (told by its name), its size, its
age and the text in it. The walk asks the cheapest question first and opens a
file last. `content_search` reads a file in pieces of 64 KiB, finds the text
in any case and gives the first line that holds it. It skips a file with a
zero byte in its first 8 KiB. `rustphin_view::filename_search` holds the
filters, their menus and the words.

#### Disk Usage (W-276)

`rustphin-platform::disk_usage` lists one folder and measures its files, then
gives its folders to the walk of the folder sizes (`tree_size`). That walk adds
up blocks in place of sizes and keeps one set of hard links for all folders. A
folder with another mount on it is found with `openat2` and `RESOLVE_NO_XDEV`,
and nothing is mounted for it. A worker keeps the tally
(`rustphin_view::disk_usage`) and posts a new ranking at most every 200 ms: the
1,000 largest entries, and one line for the rest. A dialog measures one folder
at a time. Extents that files share (reflinks) and compressed data count as the
filesystem reports their blocks, as `du` counts them.

#### Archive catalogue (W-233)

`rustphin-platform::archive_browser` hands a seekable, read-only regular file
to libarchive on a worker. Browsing registers built-in readers only and
doesn't call the extraction fallback. One scan runs per process. Input reads,
names and generated folder rows have separate budgets (64 MiB input,
8 MiB of member paths, 100,000 headers or rows and 64 levels). The worker
checks for cancellation and the five-second deadline on input callbacks and
between headers. The catalogue uses the core's relative entry path rule,
omits unusable names, and never follows an archive member link. The window
discards replies for closed or replaced browsers and renders virtual rows of
only the current member folder.

Selective extraction (W-234) passes the marked relative paths and the
source file metadata from the catalogue's open descriptor to `Request::ExtractMembers`.
The operation engine checks the source version before staging and before
publishing. A folder selects its subtree by path components. The reader's
whole-archive byte total does not apply to a subset. The engine uses the
usual entry and link validation, private staging, conflict prompt and Undo
record. A missing or ambiguous selected member aborts before publication.
The result keeps the member paths inside a new folder named for the archive.

### Trust & boundaries

- **Authn/z:** none of its own. Rustphin runs with the user's permissions and never elevates itself.
- **Acting as administrator (W-098, D-028; design and threat model in docs/architecture.md):** the one privileged path is KDE's own `kio-admin` helper on the system bus. Rustphin never asks for, sees or stores a password: polkit (`org.kde.kio.admin.commands`, `auth_admin_keep`) authorises Rustphin's own bus connection, and KDE's agent asks. The mode is never saved. `AdminFs` (platform) is the only code that talks to the helper; the core sees it as one more `Fs`, so every change still goes through the operation engine (temporary name, verify, no silent overwrite, D-011). Data from the helper is untrusted: `UDSEntry` parsing is bounded and fuzzed (`admin_entry`); only plain absolute UTF-8 paths that round-trip exactly are sent, as percent-encoded `file://` URLs. The helper offers no trash, watching, locks or `fsync`: delete is always permanent and confirmed, panes re-read after each change, batch rename is off, a move across filesystems keeps its source, and Extract and Compress are refused with a reason (W-140). Each call is limited to 120 s.
- **Archives (W-111, W-129, W-133, D-032, D-036):** archives are untrusted. ZIP, TAR and 7Z are parsed by Rust crates in the core; every other format by libarchive, the system's C library linked by `rustphin-platform` (Rustphin's own small binding: names stay bytes, nothing from libarchive is kept past its call), reading the archive the engine opened through `Fs`. What libarchive cannot read (encrypted RAR and 7Z, ARJ…) goes to an installed 7-Zip or unrar run as a separate process into a private `0700` work folder under `~/.cache/rustphin`, removed when the read ends. Whichever reads it, the engine gets entries one by one and alone decides what is written: names are checked (`archive::entry_path`: no absolute name, `..`, NUL or empty name); a link is made only if its target climbs with leading `..` parts alone and stays inside the destination, never with a `..` after a name (`x/../y`), because a name on the way may be a link the same archive makes (W-133); every folder that holds an entry is made as a real folder, never followed through a link; only files, folders and such links are made, and everything is written through `Fs` under temporary names. A memory-safety fault in libarchive would be in-process; it is the distribution's library, kept current by it. A tool gets the engine's password on its command line, readable by the user's own processes while it runs. The administrator runner's reader has no tool fallback: it refuses what libarchive cannot read.
- **Settings from outside (W-314):** one thread for the process watches the configuration folder and Rustphin's own folder, waits 300 ms for a program to finish, and reads `settings.toml` and `kdeglobals`. The interface takes a change up at its next poll. A text that this process saved is not taken, as a later change can be on its way to the file. A damaged or newer file is not taken either; the settings in use stay.
- **Book covers (W-310):** the package document of an EPUB is untrusted. Rustphin reads at most 4 of them, 1 MiB each, and a cover of at most 32 MiB. A path that leaves the archive is refused, and nothing is written to the disk. The cover is decoded with the limits of a picture. Album covers and font samples come from FFmpeg in the preview sandbox (D-050); a font is given to it as a copy.
- **Trash records (W-137):** `.trashinfo` files are untrusted, especially on removable volumes, where anyone with the medium can write them. A record whose path contains `..` is not offered for restoring; a volume trash's record must restore inside its own volume; absolute paths are accepted only from the home trash.
- **Saved files (W-140, W-143):** Rustphin's own files are parsed defensively and never overwritten when they could not be used (see "Saved files that cannot be used").
- **Other untrusted input:** directory contents (names with control characters or invalid UTF-8), file contents handed to the thumbnailer, `.desktop` files, the shared places file, network-folder `.desktop` files under `remoteview/`, clipboard and drag payloads from other applications, and `FileManager1` requests from any local process. All are parsed defensively; none can trigger execution. Activating an executable or `.desktop` file asks first (Settings, Confirmations). A typed `scheme://` address that does not parse is refused rather than opened as a relative path (W-140).
- **Pause (W-286):** each thread of a copy waits at the operation's gate between files and between copy steps, so a pause holds within one step of 4 MiB. The copy threads belong to the operation. They are not in the shared pool, which lists folders. An answer given during a pause waits too. Stop opens the gate.
- **Permissions of a folder's contents (W-289):** `Request::SetMode` and `SetGroup` with `inside` go through the tree in the engine. A folder that the change opens is changed before its contents, one that it closes after them. A file gets the execute bits only if it had one. Links are left alone. Each changed entry is a change of its own, so undo gives back each old value.
- **Git status marks (W-288):** `rustphin::git_marks` reads the folder of a pane that shows on a thread of its own: after the folder changed, after an operation and when a window gets the keyboard, at most about once a second for one folder. `rustphin_platform::git` runs `git status` in the namespace of the preview renderers, with 10 seconds and 16 MiB as limits. A repository's settings can name programs (`filter.*.clean`, `core.fsmonitor`) that `git status` runs. In the namespace they have no network, no writable folder and see only the repository. A repository at `/` gets no marks: binding it would show the session's sockets.
- **Thumbnailing and Space previews (W-227):** `rustphin::image_work` schedules both across all windows on two to four workers. Space goes ahead of queued thumbnail and side preview reads, uses a reserved worker slot, and starts at most two foreground reads at once. The optional side preview follows the active pane’s single selection. Its jobs share the same request keys as Space and can gain priority when Space joins. Panes subscribe for visible entries. Matching path, output size, read policy and size-limit requests share pending work. Dropping the last subscription discards waiting work. Running reads check for cancellation where supported and discard late results. Workers measure the source revision before and after reading. A least-recently-used cache retains up to 32 MiB and 512 decoded images, separate from handles held by visible views. `rustphin-platform` keeps the shared freedesktop PNG cache and bounds the file size, image edge and decode memory. Decoder panics are caught. Failed thumbnails use a failure marker and the type icon. Space falls back to file facts after two seconds. A decoder or filesystem call already running can still occupy its worker slot. PDFs use Poppler and video stills use FFmpeg in Bubblewrap (D-050, D-051), with a 1.5-second wall deadline, 512 MiB address-space limit, 8 MiB output cap and 1536 px maximum image edge. The worker terminates the sandbox on cancellation and reaps it before accepting more work. FFprobe extracts a fixed set of media facts in the same sandbox and sends up to 4 KiB of output. A video probe uses what is left of the render deadline (D-052).
- **Data sensitivity:** paths and names of the user's files. They stay on the machine: no network use, no telemetry (R-108). Warnings and errors can include paths at the default log level; see docs/privacy.md for every file written, retention and clearing.
- **D-Bus on zbus 6 (W-212):** no blocking API; each call, and each connection's build, runs in `zbus::block_on` on the thread that needs it, never inside a served method (zbus panics there). Services and signal streams keep running afterwards on zruntime's own helper thread; `bus` tests that a service answers while no thread here waits on it, and gives the error replies' names (`reply_error`) as both zbus variants carry them. zbus 5 left with RUNE's own D-Bus crate (W-271).
- **External calls:** Wayland compositor, session D-Bus (FileManager1, instance, kio-fuse, KWin's global shortcuts, notifications, accessibility), system D-Bus (UDisks2, kio-admin), launched applications and the terminal, 7-Zip/unrar, and in the sandbox the PDF and video renderers and Git. `deny.toml` bans HTTP clients, TLS stacks and telemetry crates. Environment-selected D-Bus transports are not restricted to Unix sockets. See docs/privacy.md.

### Failure modes

| Failure | Detection | Response / recovery |
|---|---|---|
| Directory unreadable or vanishes while open | Error from listing or watcher | In-place message saying why, with Go back or Go up when there is somewhere to go; a removed folder leads to the nearest existing parent, and the pane says so |
| Copy or move interrupted (crash, power loss, cancel) | Operation error/cancel, or `.rustphin-part-…` files left after a crash | Error/cancel paths remove the temporary copy; copied regular files are synced before publication. Fault tests cover copy/move; a process-kill test covers cross-filesystem moves. Namespace ordering, copy restart cleanup and power-loss validation remain open (W-072) The next start moves the leftovers of this computer in the saved tabs' and recent folders to the trash (`history::interrupted`, W-301). |
| Batch rename or its undo interrupted | Per-directory recovery record with staged/original/final entries | Explicit validated recovery restores original names; interrupted recovery is retryable. Unknown or changed entries and records are retained, never guessed at or replaced (W-071) |
| Destination full or permission denied mid-operation | I/O error from the engine | The operation asks: skip / retry / cancel; completed changes stay recorded for undo |
| Extraction fails, wrong password, or Stop | Error, password question, cancel | The hidden temporary folder is removed, so nothing half extracted shows; a wrong password is asked again |
| Archive format not readable | libarchive probe refuses; no 7-Zip/unrar installed | The operation fails with the reason and what to install |
| Shared places file changed or malformed | Watch on its folder; parse error | Reload; on a parse error keep the panel as it was, say so, and refuse edits so the file is never written over |
| Place-group file refers to a vanished place ID | Reconciliation at load and on change | Drop the member; keep the group |
| Own saved file unreadable, damaged or newer | Read or parse error, version check | Kept unchanged; saving it is off for the run; the user is told (W-140, W-143, W-077g) |
| KWin offers no blur | `KWindowEffects::isEffectAvailable` | Opaque theme (D-017, D-010); also forced by `RUSTPHIN_OPAQUE` |
| Data-control protocol missing | Runtime protocol detection | In-app clipboard only; the first copy or cut says pasting works only inside Rustphin |
| UDisks2 absent or unresponsive | D-Bus error | No volumes listed and a warning logged; the rest of the app unaffected |
| Thumbnail decoder fails or exceeds limits | Error, limit or caught panic on an image worker | Type icon; failure marker in the shared cache per the specification |
| Panic on a worker thread | — | Only that thread ends; shared locks recover from poisoning, so other operations and panes continue. A thumbnail panic is caught (above); other panics are not reported to the user |
| Administrator helper missing, refuses, or times out | Bus error; polkit refusal; 120 s limit per call | "Install kio-admin" or "not granted" notice and the mode stays off; a timed-out operation fails with its reason |
| Remote folder cannot be mounted | kio-fuse error or timeout | Message saying why (`rustphin_view::remote`); nothing is mounted |

### Test strategy

- **Unit and property tests (core):** sorting, natural comparison, snapshot consistency, selection carry-over, rename planner, fuzzy ranking, operation plans, archive names and links, the recovery record's parser. Property tests (`proptest`, failures kept in `proptest-regressions/`) generate operation sequences and damaged recovery records and check invariants: any sequence of operations is undone back to the starting tree, and a damaged record never moves an entry.
- **Fault injection (core):** `ops/faults.rs` makes the real filesystem fail at chosen steps of copy, move, trash, extract, compress and batch rename; assertions check the D-011 rules. Kill tests run a child process of the test binary against a temporary directory and kill it at a chosen step. Other crates' tests use the faulty filesystem through the core's `test-support` feature.
- **Integration and contract tests (platform):** places file round trips against fixtures from a real Dolphin; trash and thumbnail cache against their specifications; UDisks2, FileManager1, the instance service, kio-fuse, KWin's window menu and the admin helper against a private peer-to-peer bus; libarchive against the fixtures in `tests/fixtures/archives`; stand-in scripts for 7-Zip and unrar; temporary homes through injectable XDG locations.
- **Interface logic (`rustphin-view`):** every decision tested headlessly: `PaneState`, `OperationBoard`, `Workspace`, `PlacesPanel`, `selection_actions`, menus, Settings pages, the saved-file policy. The command table is checked for clashing keys and against docs/keyboard.md; the colour tokens for WCAG AA contrast.
- **Interface (`rustphin`):** headless `rune::Runtime` tests of each window: pointer presses, keys and drops, what is drawn and announced, the files changed in a temporary folder; test windows never launch anything (`launch`) nor touch the user's history, session or clipboard.
- **Mutation testing:** `rust-tc mutants` (cargo-mutants), on demand. Surviving mutants are killed with a test or recorded as equivalent in docs/history/validation.md (W-134, W-139, W-142).
- **Fuzzing:** the separate `fuzz/` workspace targets URI lists and name display (`uri`), places parsing and edits (`places`), desktop classification and Exec parsing (`desktop`), thumbnail generation (`images`), kio-admin entries (`admin_entry`) and archive names, links and the Rust readers (`archive_entry`). `rust-tc fuzz <target> [seconds]` runs a bounded libFuzzer/AddressSanitizer campaign from reviewed seeds. `rust-tc doctor` includes the harness's format, lint and dependency-policy checks (`fuzz-check`); campaigns run explicitly. libFuzzer never ships in the application.
- **Formal proofs (optional, W-246):** `rust-tc verify` runs the Anneal units in `verify/` (Anneal 0.2.0-alpha.17, pinned in the `justfile`). Each unit compiles a production module of a crate with `#[path]` and checks a Lean 4 proof of its specification against the captured MIR. Today it proves that `combine_mode` takes the nine permission bits from the edit and the special bits from the disk. `verify/README.md` lists the trusted assumptions, the limits and the next candidates. The proofs add to the tests; they do not replace them, and `rust-tc doctor` does not run them.
- **Benchmarks:** headless listing, details and sort on a generated 500,000-entry directory (`rust-tc bench-listing`, R-101) and palette ranking over 10,000 recent locations (`rust-tc bench-palette`, R-015); both fail when their thresholds are missed. Frame rate is measured in the running app with `RUSTPHIN_SCROLL_BENCH`.
- **Accessibility:** RUNE exposes the views over AT-SPI through its own bridge (`rune-a11y`) once the session's accessibility bus is enabled: entries are list items by name with their selected state, buttons are named with actions, dialogs carry their title (W-173a, W-173h). There is no Orca pass (D-023).
- **UI tests:** the scenarios in docs/testing.md, replayed through kwin-mcp in an isolated KWin session with an isolated home, alongside the installed Dolphin: navigation, drag and drop, clipboard, tabs, palette, operations, archives, administrator mode against `fake_admin_helper`, background mode. Results are recorded in docs/history/validation.md.
- **Manual checklists:** keyboard-only operation (docs/keyboard.md), visual review and blur on the real desktop, a real USB drive, a non-KDE drop target.
- **Risk-specific:** no file-operation UI is usable on real data until the engine's fault-injection suite passes.

### Operability

- **Config:** TOML under `$XDG_CONFIG_HOME/rustphin/` (`settings.toml`, `place-groups.toml`) and `$XDG_STATE_HOME/rustphin/` (`session.toml`, `recent-locations.toml`, `views.toml`). Formats carry version fields; newer versions are protected from writes. There is no general migration/backup framework or configurable key-binding file. Writes use synced temporary files and atomic rename (W-072a); see docs/privacy.md.
- **Secrets:** none are stored. Archive and remote-folder passwords pass through to the engine or kio-fuse and are never logged or saved.
- **Logging/metrics:** `tracing` to stderr, filtered by `RUSTPHIN_LOG` (default `info`). RUNE's own warnings go to stderr too. No application log file, rotating store or diagnostics view. Opt-in `RUSTPHIN_FRAME_LOG` and `RUSTPHIN_SCROLL_BENCH` print timings to stderr. No telemetry collector. Logs can contain paths; see docs/privacy.md.
- **Lifetime:** one Rustphin per session owns `org.rustphin.Rustphin`; later launches hand their folders over and exit; it keeps running without windows when Settings says so (W-110, D-031), and `rustphin --quit` ends it.
- **Migrations:** only Rustphin's own config files; shared files are never migrated.
- **Rollback sketch:** Rustphin never replaces Dolphin. Reverting means changing the default file manager back; shared data (places, trash, thumbnails) stays valid for Dolphin at all times. No releases are tagged yet; a previous build is rebuilt from its commit.
- **Checks:** `rust-tc doctor` runs format, clippy, tests, doctests, the code documentation (`docs`), `cargo-deny` (advisories, licences, bans, sources), `cargo-shear`, feature checks, the layering check, a compiler check on Rust 1.100 (D-035; not a linked clean build) and `fuzz-check`. `rust-tc build` links the locked release application without launching it. `rust-tc validate` runs doctor and both headless benchmarks sequentially, propagating failures. All local; the repository is on GitHub (D-037) but there is no hosted CI.

### Alignment to locks

- D-001 → superseded by D-034 (W-114i), itself superseded by D-042 (W-173i): the interface is RUNE in the `rustphin` crate; `deny.toml` bans `gpui-kit` and `gpui-pre`.
- D-002 → four layers with one-way dependencies, enforced by `rust-tc layers` (no RUNE or cxx below the interface, no cxx anywhere, no Wayland or D-Bus in the core, no GPUI anywhere).
- D-003 → every crate declares GPL-3.0-or-later; licences checked by `cargo-deny`.
- D-006 → Wayland only; no X11 backend.
- D-017 (supersedes D-007) → the tokens in `rustphin-view` (`colors`, `metrics`) implement `docs/DESIGN.md`; `crates/rustphin/src/theme.rs` hands them to RUNE; the opaque theme is used when KWin offers no blur or `RUSTPHIN_OPAQUE` is set.
- D-008 → the `places` module in the platform layer reads and writes the shared file; place groups live in `place-groups.toml`, keyed by place ID.
- D-009 → core-owned threads and pool, snapshots over channels, no async runtime in the core.
- D-010 (amended by D-034 and D-042) → the file clipboard in `rustphin-platform` with runtime detection and an in-app fallback; blur comes from `ext-background-effect-v1` on each window's surface (`rustphin-platform::wayland`), with the opaque theme when it is unavailable.
- D-011 → single operation engine in the core; the interface has no filesystem access for changes; `Fs`, `Trash` and `ForeignReader` are given to the engine, so tests inject faults.

## RUNE: notes and references (W-173)

Notes from reading RUNE for the move away from Qt (docs/history/plans.md).
RUNE is Anomaly's GPU-rendered Rust UI framework: https://github.com/anomalyco/rune.
Read on 2026-11-21 at `dev` revision `c6df83fe` (pinned by the spike, W-173a).
Everything here was read in the source or seen running; anything inferred is
marked so.

### What it is

- A retained, keyed element tree rebuilt by a pure `view(&State, &mut Cx) -> El`
  function; handlers (`on_press`, `on_drag`, `on_key`, …) are queued and run
  between frames with `&mut State`, then the view runs again and the diff
  retargets animated property tracks. Hover and press never re-run the view.
- Its own stack below that: Taffy layout (`row()`, `col()`, `el()`, `text()`,
  flexbox and grid), and since W-271 its own crates in place of outside ones:
  text (`rune-text`), GPU backends (`rune-gpu`, Vulkan on Linux), windows
  (`rune-window`), accessibility (`rune-a11y`, AT-SPI on Linux) and D-Bus
  (`rune-dbus`). winit, wgpu, Parley and AccessKit are gone.
- Crates: `rune` (core), `rune-core` (tokens, colours, themes as data),
  `rune-motion` (springs, tweens, decay, keyframes, loops, choreography),
  `rune-kit` (components with `@opencode/ui`'s names), `rune-fx` (GPU effects),
  `rune-light` (lighting and glass), `rune-text`, `rune-image`, `rune-media`,
  and smaller ones.
- MIT licence (GPLv3-compatible). Pre-release: consumers pin a `dev` revision,
  and "Breaking:" entries appear regularly in CHANGELOG.md. Upstream takes no
  pull requests; bugs and ideas go in as issues.
- Toolchain: edition 2024, pinned to Rust 1.99.1 upstream; builds on 1.100.
  RUNE needs no `[patch.crates-io]` table since W-271. It loads libxkbcommon
  and libwayland-client at run time.

### The parts Rustphin needs, and what RUNE has

| Need | RUNE | Where |
|---|---|---|
| 500,000-row details list | `El::virtual_rows(count, est_h, key, build)` on a growth stack in a scroll viewport: only the mounted window is built; `virtual_rows_version` skips the per-row key calls | `crates/rune/src/el/virtual_rows.rs` |
| Icons view (grid) | Virtual rows are vertical only: a grid is rows of N cells (`examples` `tree_swap.rs`) | |
| Table with columns, sort, resize | `rune_kit::Table` (virtualised, 100k rows at 0.4 ms/frame p50) | `crates/rune-kit/src/containers/table.rs` |
| Places panel, split view | `rune_kit::shell::{Sidebar, SplitView, PaneState}`, rows with rename-in-place and drag to reorder | `crates/rune-kit/src/shell/` |
| Tabs | `rune_kit::shell::tab_strip` | |
| Context menus | `rune_kit::context_menu`, `Menu` (submenus, checkbox and radio items), in-app, clipped to the window; native menus are macOS/Windows only | `crates/rune-kit/src/overlays/menu.rs` |
| Dialogs, toasts, popovers, selects, comboboxes, tooltips | `rune_kit::{Dialog, Toast, Popover, Select, Combobox}`, `El::help` | `crates/rune-kit/src/overlays/` |
| Command palette | `examples/launcher` (a palette window), `Combobox`, `PopupList`, `rune::Latest` for latest-wins background queries | |
| Text fields, inline rename | `text_input`, `rune_kit::TextInput`, IME, undo, `.truncate_middle()` for names | README "Text fields" |
| Keyboard | `Chord`/`Keybind` (`"mod+shift+t"`), focus groups with type-select, `on_key` routing order documented | README "Key routing" |
| Several windows (Settings, Properties) | `App::window`, `run_windows`, `WindowSpec`, each with its own state type | README "Multiple windows" |
| Background mode (W-110) | `App::windowless()`, `keep_running()`, `release_gpu_when_closed()`, `AppHandle::{open, activate(token), update}` from any thread | README "App lifetime" |
| Thumbnails, icon theme | `Pixels` (thread-safe RGBA, latest wins), `ImageCache` (PNG, JPEG, SVG through resvg, mips), `cache.app_icon` | `crates/rune-image` |
| Lucide icons | `icon(&Icon, size)` takes SVG bodies into the glyph atlas | |
| Fonts | `AppSpec::fonts` (bundled faces), `AppSpec::families`, `Family::Named` | |
| Translucent window | `WindowOptions { transparent: true }` | `crates/rune/src/window/spec.rs` |
| Raw window handle | `App::on_window(|w| w.with_raw_handle(..))` gives the `wl_surface`; the display handle is not exposed (libwayland's `wl_proxy_get_display` recovers it) | `crates/rune/src/window/handle.rs:178` |
| Clipboard | text, HTML, PNG through arboard; file lists stay ours (`rustphin-platform::clipboard`, data-control) | |
| Portal file dialogs | `tx.open_folder(..)` with the `native-file-dialog` feature (XDG portal over zbus) | Enabled on the pinned RUNE revision for W-234. |
| Reduced motion | read from KDE's animation duration factor; `Cx::reduced_motion` | |
| Tests without a window | `Runtime::new(state, view, size, env)`, `rt.find`, `rt.pointer_down/up`, `rt.key`, `rt.presented(key)`, `rt.accessibility_tree()`, `rt.a11y_audit()`; `--snap`, `--tree`, `--script` on any debug binary | README "Agent tooling" |

### Gaps on Linux and Wayland

Confirmed in the source at `c6df83fe`:

1. **Files dropped in from other applications:** none on Wayland. Rune only
   consumes winit's `DroppedFile`, and the winit fork has no `wl_data_device`
   on Wayland (X11 only). Fixed upstream on `dev` at `1680ee54e` (2026-11-24,
   anomalyco/rune#171), after the pinned revision: W-210.
2. **Dragging files out to other applications:** macOS and Windows only
   (`drag_out::SUPPORTED`).
3. **Blur behind the window:** Rune never asks for it. The winit fork has
   `set_blur` (`org_kde_kwin_blur`, which current KWin no longer
   advertises, D-010) and Rune does not call it. `system_material` is macOS
   only; `backdrop_blur` blurs Rune's own content, not the desktop.
4. **Native popup menus:** none; rune-kit's in-app menus are clipped to the
   window (no `xdg_popup`).
5. **Window position:** cannot be set or read on Wayland (as with Qt).
6. **Interactive layer-shell overlays:** unavailable on Wayland (not needed).
7. **Media playback and recording:** none on Linux (not needed today).
8. **System fonts load on the UI thread:** the first text with a character
   the bundled faces lack has fontconfig's collection made in a
   thread-local of `fonts/system_fonts/fontconfig.rs`: 240–400 ms, once per
   process (on `c6df83fe` also → and ✓, 257–308 ms; on `dacf5d89` they are
   covered and cost 1–2 ms, while ☃ costs 304 ms and 漢 239 ms). A worker
   cannot warm a thread-local, and walking the font folders first changes
   nothing (W-184). Rustphin's own words use icons for such characters; file
   names and file contents wait on W-185, reported as anomalyco/rune#2657.
   Since `a146fdc89` the collection is one per process and
   `rune::text::prewarm_system_fonts()` builds it on a thread of RUNE's;
   Rustphin calls it at start (W-219). Since `8711d6404` (#2679) the warm-up
   also loads the common fallback families (symbols, emoji, CJK, monospace),
   and a live window loads any other on a thread of RUNE's, drawing with what
   it has and laying out again when the family arrives; headless runtimes
   stay synchronous. Closed for Rustphin with W-185 (W-220).

Rustphin closes 1–3 itself in `rustphin-platform`, on Rune's own Wayland
connection, the way D-010 did for GPUI: `ext-background-effect-v1` for blur
(the GPUI-era `blur.rs`, recoverable from commit 72ccb06) and a
`wl_data_device` of our own on the window's surface for drops in and drags
out. The spike (W-173a) checks both.

### Motion vocabulary (for docs/history/plans.md)

Learned in W-297 (the upgrade to `b07b1955`, 2026-12-29; 848 commits):

- No source change was necessary. `retained-paint` is on again: anomalyco/rune#11867 is closed, and a split view with 2 lists of 300 entries showed no stale pixels.
- New default features that Rustphin leaves out: `kde-blur` (Rustphin asks for blur itself, D-042), `retained-region` (no `El::retained`), `eager-scroll-cull` (not measured) and `dx12-backend` (Windows).

Learned in W-271 (the upgrade to `fe9b5cfd`, 2026-12-25; 3,438 commits):

- W-210 closes gaps 1 and 2 above: files dragged in and out go through RUNE's
  `on_drop_files`, `drop_feedback`, `drag_out` and `Tx::finish_drop`, and
  Rustphin has no `wl_data_device` of its own any more (2026-12-26).
- RUNE split into many features. A part whose feature is off compiles to a
  silent stub: no error, only a missing behaviour. With
  `default-features = false`, these left the build: `retained-paint`,
  `partial-damage`, `layer-effects`, `cpu-boot`, `autohint` and `tt-hinting`.
  `Cargo.toml` names each part that Rustphin uses. `retained-paint` is off on
  purpose (W-274): with 2 virtual lists in a window, it can take a changed list
  for unchanged (anomalyco/rune#11867). A debug build then panics in
  `keep_scan.rs`. The scroll benchmark shows no cost without it. Turn it on
  again when the issue is fixed. At each upgrade, compare
  that list with RUNE's `default` list.
- The command-line tools (`--rune --snap`) need `devtools`. Rustphin's
  `tools` feature turns them on: `cargo run -p rustphin --features tools --
  --rune --snap out.png`.
- `Runtime::accessibility_json` needs the `json` feature. Tests read
  `accessibility_tree()`.
- `Runtime::a11y_audit()` lists unnamed controls and small targets.
- The patch table, AccessKit and zbus 5 left the build, so `deny.toml` ignores
  no advisory.

Learned in W-255 (the upgrade to `87001aa9`, 2026-12-13; 1,704 commits):

- `on_press` takes either `Fn(&mut S)` or `Fn(&mut S, &mut Tx)`;
  `on_press_tx` is gone. A closure whose `Tx` argument has no type gets
  none inferred: write `tx: &mut rune::Tx`.
- `WindowOptions` is `#[non_exhaustive]`: start from `default()` and set
  its public fields.
- RUNE ships its AccessKit forks under their own names
  (`rune-accesskit-unix` and others), so they left the patch table. It now
  patches `sctk-adwaita` too, which only RUNE's client-side window frame
  uses; Rustphin draws its own title bar and does not patch it.
- The AT-SPI bridge still pulls zbus 5 (the `deny.toml` ignores stay).

Learned in W-202:

- Space presses a focused button, Return does not: it goes on to the
  default or the app's `on_key`. A button that must take it has an `on_key`
  of its own (`widgets::dialog_button`), which runs before its ancestors'.
- The default focus ring is 3 px of a half clear system blue and a text field
  has none: set `Cx::focus_ring` on every view run, and `focus_within_ring`
  on a field's box.
- A focused field that goes away passes the keyboard to the next control:
  `Tx::blur` when the list should have it.

Learned in W-221b (the upgrade to `bbfb54de`, 2026-12-02; 539 commits):

- A modal opens with the keyboard on its `autofocus` control, else its first
  Tab stop, and never on itself any more: `autofocus` on the modal element is
  ignored. A dialog whose card reads its own keys got its first button
  focused, which Enter then pressed (the icon picker's Enter cancelled). The
  modal is now a wrapper around the card (`widgets::modal`), and the card
  takes the focus.
- Return still does not press a focused button unless `Cx::press_on_return`
  or `El::press_on_return` says so; Rustphin keeps `dialog_button` (W-202).
- RUNE patches `accesskit_unix` too: it joins the patch table.
- RUNE's drop target (`on_drop_files`) accepts Copy only and reports neither
  the action nor the keys; Rustphin's own data device stays (W-221, W-210).

Learned in W-211 (the upgrade to `dacf5d89`, 2026-11-27):

- A key holding `/` is now one escaped path segment: `#!` then the key with
  `%` and `/` as `%25` and `%2F`. Read picked paths through
  `target::unescaped`. `rune::path_segment` writes a key as RUNE does.
- A press outside a `modal` element is outside even when it lands on a sibling
  drawn beside it: the menu's modal is its whole layer, submenus included.
- RUNE has its own `wl_data_device` per seat now (for `El::on_drop_files`),
  beside Rustphin's (W-206).

Learned in W-208:

- What leaves a scroll viewport is drawn at the viewport's current offset, and
  `Runtime::elements()` does not list it: an exit is judged on screen. Content
  replaced together with its scroll position takes an exit of `Spring::NONE`.

Learned in W-206:

- Dropping a wayland-client backend made from RUNE's display destroys its
  proxies without their requests. libwayland then discards their events, and
  one that carried a new id (`data_offer`) breaks the connection at the next:
  such an object lives as long as the display.

Learned in W-204:

- `layout_size` is `None` until the element was laid out: the first view of
  a list must not take that as boundless.

Learned in W-203:

- `open_window` silently opens nothing for a key already open, and still
  returns a handle: a window's key names its owner.

Learned in W-200:

- A wake only runs `poll`: news draws only if `poll` then says changed. A
  source read from a channel needs both, a wake and that answer.
- KWin keeps `ext_background_effect_manager_v1` while its Blur effect is off
  and tells by the capability. The effect is asked for once a surface, so ask
  whenever the manager is there.

Learned in W-198:

- `Tx::minimize` does nothing in a `borderless` window (logged only by a debug
  build). Rustphin's own title bar asks KWin ("Window Minimize") instead;
  look again at a RUNE upgrade. Fixed upstream at `d792f566` (2026-11-24,
  anomalyco/rune#1998), with `Cx::is_maximized`; since W-221c the title bar
  calls `Tx::minimize` and KWin is no longer asked.

Learned in W-195:

- A row of a growth or virtual list slides its whole content by its first
  child's jump: never animate that child's size or place (a growing edge took
  the name and cells with it). An optional child before unkeyed ones renumbers
  them too: put it last, with `paint_order` to draw it underneath.

Learned in W-192:

- An element's identity is its key path. A key made from an index makes RUNE
  animate one item into the one that takes its index (children slide to the
  other's layout). Key by what the item is.
- A picked element's path joins every key from the window down, and a key may
  itself hold slashes (`places/rows` under `places`): a parser of paths needs
  a segment of its own, tested on a path the runtime picked, not a made-up one.
- `Transition::reveal` paints only: rects and opacity do not show it, so it is
  checked on screen. Under reduced motion layout lands at once while an exit
  still fades 0.15 s over it, unless the exit spring is `Spring::NONE`.


- Springs: `Spring::new(duration, bounce)`; tokens in `rune_core::tok::motion`
  as (duration s, bounce), enter/exit: INSTANT .1/.1, SNAP .25/.2, SETTLE
  .3/.24, REFLOW .4/.32, GLIDE .32/.26, MORPH .3+.16/.27+.08, POP .25+.15/.2+.05,
  DRIFT .85/.6, CAMERA 1.2; `CSS_ENTER`, `CSS_EXIT`, `REDUCED_FADE` (.15 s).
- Every animated property retargets with its velocity kept. Layout animates
  per edge; `.lead()`, `.width_leads()`, `.ride_trailing()`.
- Presence: `.transition(Transition::…)` with `opacity`, `scale`,
  `scale_anchor`, `offset`, `move_edge`, `push`, `slide`, `blur_replace`,
  `blur`, `draw`, `reveal`, `asymmetric`, `.hold_layout()`.
- Stagger: `Stagger::new(gap).from(..)`, `.enter_delay(stagger.delay(i, n))`;
  rows remounted by a virtual list never replay their entrance.
- Shared elements: `El::matched(id)` (SwiftUI's matchedGeometryEffect).
- `.press_scale(0.97)`, `.scale`, `.rotate`, `.origin`, `.offset`, `.blur(σ)`,
  `.dissolve()` crossfades, `RollingText` (odometer digits), `Sequence`/`Beat`
  for finite choreography, `LoopSpec` for loops, `Choreography` with cues.
- `Live<T>` values move opacity, offset, scale, colours and rects without
  re-running the view (progress bars, drag ghosts).
- Sticky headers (`.sticky_top`, `.stuck_shadow`), scroll edge fades
  (`.scroll_edge_fade`), glides (`Tx::scroll_to_with`), `Tx::keep_on_screen`.
- `rune-fx`: glow, pulse, shimmer, sparkle, grain, aurora, distortion and fills;
  `rune-light`: soft shadows, bevels, highlights, refracting glass. Both through
  `App::compositor`.
- Reduced motion is honoured everywhere: spatial travel snaps and fades take
  `REDUCED_FADE`.

### Testing with RUNE

- Headless `Runtime` in unit tests (`examples/hello` has one): the view runs,
  lays out and animates on a virtual clock; tests press, type and read
  presented rects and the accessibility tree. This covers much of what
  docs/testing.md replays through kwin-mcp today.
- A build with the `tools` feature of `rustphin` takes `--snap out.png`, `--tree` (elements and
  accessibility as JSON), `--script steps.json`, `--trace`, `--video`.
- kwin-mcp still drives the real window over AT-SPI for scenarios that need
  the desktop (drag and drop, blur, activation).

### References

- Overview: https://github.com/anomalyco/rune
- Core docs: https://github.com/anomalyco/rune/blob/dev/crates/rune/README.md
- Components: https://github.com/anomalyco/rune/blob/dev/crates/rune-kit/README.md
- Examples: https://github.com/anomalyco/rune/tree/dev/examples
- Demos: https://github.com/anomalyco/rune/tree/dev/demo
- Changelog: https://github.com/anomalyco/rune/blob/dev/CHANGELOG.md

## Act as Administrator: design and threat model (W-098)

Status: **approved by the maintainer on 2026-11-10 (D-028)**, as D-027 required
before any code. Written 2026-11-10. Built in W-098a–d (2026-11-10) and
carried into the Qt interface in W-114f (2026-11-14) and the RUNE one in
W-173f (2026-11-21, AD1–AD4 replayed in W-173h); "As built" below says
how the current build differs from this design. Open: W-098e, the
maintainer's check with the real helper (the checklist at the end).

### What the maintainer asked for

A toolbar button, before Back, that lets him work on files he does not own
(for example `/etc`), "exactly like Dolphin does". Dolphin's *Act as
Administrator* switches the view to `admin:/…`; KDE's own polkit dialog asks
for the password; the view is marked; the same button switches it off.

### How Dolphin does it (read from kio-admin's source, 2026-11-10)

- A root helper, `kio-admin-helper`, is started on demand on the **system**
  D-Bus as `org.kde.kio.admin` (package `kio-admin`, installed here).
- Every method call is checked against the polkit action
  `org.kde.kio.admin.commands` ("Manage files as administrator",
  `auth_admin_keep`). The subject is **the calling process's bus
  connection**. KDE's polkit agent shows the password dialog; polkit then
  remembers the answer for that process for a few minutes.
- Each operation is a method on `/` (`listDir(s)`, `stat(s)`, `get(s)`,
  `put(sii)`, `copy(ssii)`, `del(s)`, `mkdir(si)`, `chmod(si)`,
  `chown(sss)`, `rename(ssi)`, `file(si)`) that returns the path of a
  command object. The client calls `start()` on it and receives signals:
  `entries`, `statEntry`, `data`, `dataRequest`, and finally
  `result(int error, string message)`.
- Directory entries are KIO's own `UDSEntry`, written with Qt's
  `QDataStream` into a byte array inside a struct (`a(ay)` for a list).
- The helper runs KIO's `file:` jobs as root. It checks nothing but polkit;
  it does not canonicalise paths.

### Proposed design

#### Mechanism

1. **`rustphin-platform::admin`**: a client of `org.kde.kio.admin` over the
   system bus with zbus (already a dependency, blocking API, off the UI
   thread). It decodes `UDSEntry` byte arrays with a small bounded parser of
   the `QDataStream` layout (field count, then id + 64-bit number or UTF-16
   string per field).
2. **`AdminFs`**, in the platform crate, implements the core's `Fs` trait on
   top of that client. The browser and the operation engine use it in
   place of `RealFs` while the mode is on, so every change still goes
   through the engine and its rules (D-011), and the core keeps no
   knowledge of D-Bus.
3. Rustphin **never asks for, sees or stores a password** and never runs as
   root. The only privileged code is KDE's helper.

#### The mode, as the user sees it (mockup 35c)

- **Per window.** The shield turns the whole window into administrator
  mode: every tab and both sides of a split. (Dolphin does it per view; one
  window-wide state is easier to see and harder to forget. The maintainer to
  confirm.)
- Switching on: Rustphin makes a first harmless call (`stat` of the folder
  shown); KDE's dialog asks for the password. Cancel or a wrong password
  leaves the mode off with a line saying so.
- While on: the shield is red (`error` on `error-surface`), a 36 px bar
  under the toolbar says "Acting as administrator. Changes you make here can
  affect the whole system; be careful." with **Stop acting as
  administrator**, and the title says "(administrator)". When polkit's
  memory runs out, the next operation simply asks again.
- Switching off: the shield, Stop, or closing the window. The mode is
  **never saved** in the session and never comes back on its own.

#### What works, and what changes, in the mode

| Works through the helper | Changes or is off |
|---|---|
| Browsing any folder; hidden files, sorting, filter, views | **Delete is always permanent** (the helper has no trash): Delete asks "Delete for good?" every time |
| New folder, new file, rename, copy, move, paste, duplicate, drag and drop within the window | **No live updates** (the helper cannot watch folders); a folder re-reads after Rustphin's own changes and on F5 |
| Properties, including owner, group and permissions (`chmod`, `chown`) | **No thumbnails** (they would read every picture as root) |
| Undo of renames and moves done in the mode | **Batch rename off** (its recovery journal needs a directory lock the helper does not offer) |
| | **Opening a file** starts the normal application as the maintainer, not as root: it can read what he can read and cannot save into root-owned folders, as in Dolphin with non-KDE apps |
| | Copies to or from the mode go through the helper (it reads and writes as root) |

#### Threat model

| Threat | Mitigation | What remains |
|---|---|---|
| A bug in Rustphin damages system files while the mode is on | Every change goes through the operation engine (temporary name, verify, no silent overwrite); the mode is explicit, marked, per window, and never restored at start | Durability is weaker than normal: the helper cannot `fsync` or lock directories, so a power cut during a change can lose it |
| Password captured or logged | Rustphin never handles it; KDE's polkit agent does | None in Rustphin |
| Another program borrows Rustphin's authorisation | polkit authorises Rustphin's own bus connection only; nothing is mounted or exported (unlike mounting `admin:/` through kio-fuse, which would let every program of the user use root access through the mount, rejected for that reason) | Code injected into Rustphin's own process would have the access, as with Dolphin |
| A file name that is not valid UTF-8 reaches the helper as a different name (the helper takes URLs as Qt strings) | Names are sent as percent-encoded `file://` URLs; any name that does not round-trip exactly is **refused** with a message, never sent | Such files cannot be changed in the mode |
| Symlink races in folders other users can write (classic root-in-`/tmp` attacks) | Operations name the exact paths Rustphin listed; the mode marks folders not owned by root with a warning line | KIO, as root, follows symlinks the way `cp` would; Dolphin has the same exposure |
| Malformed data from the helper | The `UDSEntry` parser is bounded (field count, string length) and rejects anything malformed; it gets unit tests from real samples and a fuzz target (a real parser, so a real target) | None expected |
| KDE changes this private interface | Rustphin checks the helper exists and answers as expected; anything unexpected ends the mode with a message instead of guessing | The feature may need updating after a KDE upgrade |
| The helper is missing (`kio-admin` not installed) | The shield explains how to install it | None |
| A root process adds an entry to a folder between Rustphin's check that it is empty (or that a path is a file) and the helper's `del`, which removes folders with their contents (found in W-176) | `AdminFs::remove_dir` lists the folder and `remove_file` stats the path; then the entry is renamed to a private name beside it, checked again there (put back if it is no longer empty, or became a folder), and only then deleted (W-176, 2026-11-22) | KIO offers no "remove only if empty": a process that holds the folder open can still add to it between the second check and the delete |

#### Testing

- Parser and URL round-trip: unit tests and a fuzz target.
- `AdminFs` and the mode: against a **fake helper** on a private D-Bus (as
  the device and kio-fuse tests already do), including denial, cancel,
  expiry and every error path. No test ever runs anything as root.
- On screen: the mode's look and flows in the isolated session with the
  fake helper.
- **the maintainer** does the real check on his desktop (the real password prompt
  and a harmless change, for example a test folder under `/opt`), since
  agents must not type passwords.

#### Slices

1. W-098a: helper client, `UDSEntry` parser, URL round-trip, fake helper,
   tests and fuzz target.
2. W-098b: read-only mode: `AdminFs` listing and stat, shield, bar, title,
   prompt and denial handling.
3. W-098c: changes: new folder or file, rename, copy, move, delete for good,
   undo, Properties with owner and permissions.
4. W-098d: replay, docs (ARCHITECTURE trust boundary, DESIGN).
5. W-098e: the maintainer's real-desktop check (open).

### Decisions for the maintainer

1. Approve the mechanism: Rustphin talks to KDE's kio-admin helper directly,
   the way Dolphin does (not kio-fuse, not a root helper of our own).
2. Per-window mode (recommended) or per-pane like Dolphin?
3. Accept the changes in the table: permanent delete with confirmation, no
   live updates, no thumbnails, no batch rename in the mode.

### As built

#### Where it lives (the RUNE interface, since W-173f)

- `rustphin-platform::admin`: `AdminHelper` (the helper on the system bus,
  or on the session bus when `RUSTPHIN_ADMIN_BUS=session`, for tests with
  `cargo run -p rustphin-platform --example fake_admin_helper -- <sandbox>`),
  `decode_entry` (the bounded `UDSEntry` parser, at most 512 fields; fuzz
  target `admin_entry`), `admin_url` (refuses any path that is not absolute,
  plain and valid UTF-8 rather than send a different name) and `AdminFs`
  (the core's `Fs` over the helper). Each call allows interactive
  authorisation, so KDE's polkit agent may ask for the password; one call
  runs at a time; an operation may take up to 120 s, password dialog
  included; a file is read or written whole, at most 256 MiB. `installed()`
  looks for `dbus-1/system-services/org.kde.kio.admin.service` in the XDG
  data folders.
- `crates/rustphin/src/admin.rs`: the on/off state. Switching on stats `/`
  through the helper (this is when KDE asks); the notice says "Asking for
  administrator access… Enter your password in KDE's dialog." Refused:
  "Administrator access was not granted: the password was not given.";
  helper missing: "KDE's administrator helper could not be reached. Install
  the kio-admin package, then try again." Switching off says "No longer
  acting as administrator."
- The hub runs administrator operations on a runner of their own with
  `AdminFs`, numbered in a range of their own (`admin_first_id`, each
  run 2^40 apart); panes switch their
  directory model to `AdminFs` and back (`FolderModel::switch_filesystem`),
  starting their history afresh.
- Toolbar: the shield (`admin` item) reads "Act as administrator", "Act as
  administrator (needs KDE's kio-admin package)" (disabled) when the helper
  is not installed, "Waiting for the password…" while asked, and "Stop
  acting as administrator" in the danger colour while on. The window shows the
  bar "Acting as administrator. Changes you make here can affect the whole
  system; be careful." with **Stop acting as administrator** on
  the `danger_surface` token.
- In the mode: Delete always deletes for good after asking
  (`selection_actions`); no thumbnails (`FolderModel::thumbnail`); no live
  updates (`AdminFs::watch` is unsupported; folders re-read after
  Rustphin's own changes and on F5); Extract and Compress are refused with
  "Archives cannot be extracted or made as administrator." (W-140), and the
  administrator runner never hands an archive to 7-Zip (W-129); Properties
  shows owner and group through the helper (`properties::described_as_administrator`).

#### Differences from the design

None since W-146d (2026-11-15), which built the four that were open:

- **Per window.** The mode belongs to a window (`admin.rs` keeps the set of
  windows acting as administrator; each window has a number from
  `Operations.newWindow`). Its panes list through the helper, and what it
  asks for (operations, drops, pastes, Undo, Properties) runs through the
  administrator's runner; every other window keeps the user's own rights.
  Closing the window ends its mode; the mode is never saved. The helper's
  connection and the runner are shared by the process, as polkit's
  authorisation is.
- **The title is marked:** "<folder> (administrator) — Rustphin".
- **A warning line** over a folder that is not root's own: "This folder
  does not belong to root: its owner can change what is in it while you
  work here as administrator." (`pane::owner_warning`; the owner is read
  off the UI thread).
- **Batch rename is refused** with "Several entries cannot be renamed at
  once as administrator: KDE's helper cannot lock the folder. Rename them
  one by one." (`selection_actions`).

Still as before: the trash is the user's own, so restoring from it and
emptying it never run as administrator. "Recover original names" needs the
same folder lock and ends with the engine's error in the mode.

#### Found while building (W-098a–c, 2026-11-10)

- **New folders take the user's umask.** KIO sets the mode it is given
  exactly, where `mkdir(2)` filters it; without this a new folder made as
  root was world-writable. Covered by a regression test.
- **Moves across filesystems keep the original.** The helper cannot `fsync`,
  so the engine cannot prove the copy is safe on disk and leaves the source
  where it was (D-011), with the usual notice. Moves within one filesystem
  are renames and work.
- **Owner and group are shown, not changed.** Properties has never offered
  changing the owner; the helper's `chown` is wired in `AdminHelper` for
  when it does.
- **Switching the mode starts each pane's history afresh**, so Back is
  unavailable right after switching.
- **Opening a file** in the mode starts its application as the maintainer, as
  planned.

### The maintainer's check on the real desktop (W-098e)

Agents must not type passwords, and the isolated session shares the real
system bus, so only this check uses the real helper. With the installed
build (after `rustphin --quit`, so the new build answers launches):

1. Open `/etc`; click the shield. KDE's own dialog should ask for the
   password ("Manage files as administrator"). Cancel it: the notice should
   say "Administrator access was not granted…", and the mode stays off.
2. Click the shield again and enter the password: red shield, red bar
   "Acting as administrator…"; `/etc` lists as before.
3. Open `/opt` (or another root-owned folder you do not mind touching).
   New folder, name it `rustphin-test`; it should appear at once, owned by
   root, `rwxr-xr-x`.
4. Rename it to `rustphin-test-2`; open Properties (owner root); tick Group
   › Write, Apply, then Undo.
5. Delete it: "Delete for good?" should ask; confirm, and it disappears.
6. Click "Stop acting as administrator": the bar goes and `/opt` lists as
   you.
7. Wait about five minutes with the mode on, then make another change:
   the password should be asked again (polkit's memory ran out), not fail.

Note anything that differs in docs/history/plans.md.
