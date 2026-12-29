# Decisions

Owner of every record: the maintainer. Evidence references point to docs/history/validation.md and docs/history/plans.md.

Status on 2026-10-12: D-001 to D-003, D-006, D-008 to D-011 and D-017 are **locked** (confirmed by the maintainer); D-007 is superseded by D-017. On 2026-11-14 (W-114i) D-001 was superseded by D-034: the interface is Qt 6 and QML through cxx-qt; on the same day D-038 (locked) replaced D-017's navy colour values with charcoal, and D-039 (locked, W-148) gave drive usage bars the progress colour. Changing one requires the change-impact loop. D-004, D-005 and D-012 to D-016 are **assumptions**: cheap to reverse, changeable without a change-impact loop.

---

## D-001 — UI toolkit: GPUI through GPUI-Kit, pinned
- **Status:** superseded by D-034 on 2026-11-14 (W-114i)
- **Date:** 2026-10-12
- **Context:** The frontend framework dictates project structure. Candidates were GPUI and Qt6/QML via cxx-qt. Requirements R-003, R-010, R-101, R-105 depend on it.
- **Decision:** Build the UI on `gpui-kit`, pinned exactly (`=0.7.3`, which pins `gpui-pre` `=0.3.9`). Upgrades are planned work items, never incidental.
- **Rationale:** Whole stack in Rust including the item view; virtualised lists suited to very large directories; design freedom for a custom theme; GPUI-Kit supplies components (sidebar, tabs, menus, command list, resizable panels) and a crates.io release compatible with the 1.95 minimum.
- **Evidence:** Spikes of 2026-10-12: 500k-row list renders; Breeze SVG icons load; drag-out to and drop-in from Dolphin work; same sources build and pass drag-out on GPUI-Kit 0.7.3. GPUI integrates AccessKit (source read).
- **Consequences:** Pre-1.0 API churn; no in-window backdrop blur; file clipboard and compositor blur are not provided and are ours to build (D-010); GPUI-Kit components themselves are untried; KDE look-and-feel integration is manual.
- **Alternatives:** Qt6/QML via cxx-qt (rejected: item view and UI logic would sit outside Rust; retained as fallback). Tracking Zed HEAD GPUI directly (rejected: pins Rust 1.98.1, no component library).
- **Reopen criteria:** A GPUI-Kit release removes drag-out or raw window handles; a blocking rendering or input defect with no fix or workaround within a slice; GPUI-Kit is abandoned.
- **Confirmed by / date:** The maintainer, 2026-10-12
- **Supersedes / superseded by:** superseded by D-034 (Qt 6 and QML through cxx-qt) when W-114i shipped on 2026-11-14; the last GPUI version is commit 72ccb06

## D-002 — Workspace with a headless, UI-agnostic core
- **Status:** locked
- **Date:** 2026-10-12
- **Context:** Toolkit risk (D-001) and data-safety requirements (R-007, R-103) both call for logic that runs and is tested without a display.
- **Decision:** A Cargo workspace of three layers with one-way dependencies: `rustphin-core` (directory model, sorting, selection, operation engine, undo, batch rename, fuzzy matching; no UI or desktop dependencies) ← `rustphin-platform` (Wayland, D-Bus, UDisks2, trash, thumbnails, places, MIME, icons; behind traits) ← `rustphin-ui` (GPUI views only). Core and platform never depend on GPUI. Since W-114b/W-114i (D-034): `rustphin-view` (interface logic free of any toolkit) sits between the platform and the interface, and the interface is the `rustphin` crate (Qt 6 and QML through cxx-qt); nothing below it depends on Qt.
- **Rationale:** Keeps the toolkit replaceable; lets file operations be tested exhaustively without a display; makes performance measurable headlessly.
- **Evidence:** Listing benchmark ran headless (docs/history/validation.md).
- **Consequences:** Some state is mirrored between core snapshots and views; trait boundaries add indirection; discipline is needed to keep GPUI types out of the lower layers (enforced by `rust-tc layers` and `deny.toml`).
- **Alternatives:** Single crate (rejected: couples logic to a pre-1.0 toolkit).
- **Reopen criteria:** The boundary causes measurable overhead in the view (R-101 misses) or persistent duplicated state that tests cannot keep consistent.
- **Confirmed by / date:** The maintainer, 2026-10-12
- **Supersedes / superseded by:** —

## D-003 — Licence: GPL-3.0-or-later
- **Status:** locked
- **Date:** 2026-10-12
- **Context:** Rustphin is written with reference to Dolphin's source (GPL-2.0-or-later) and depends on Apache-2.0 crates.
- **Decision:** GPL-3.0-or-later for all Rustphin code.
- **Rationale:** Compatible with deriving from Dolphin and with Apache-2.0 dependencies (Apache-2.0 is not compatible with GPL-2.0-only).
- **Evidence:** Licences read from crate manifests: gpui-pre Apache-2.0, gpui-kit Apache-2.0. Not legal advice.
- **Consequences:** Every dependency must be GPLv3-compatible; a licence audit is a Release gate item; the project cannot later be relicensed permissively without removing Dolphin-derived parts.
- **Alternatives:** GPL-2.0-or-later (rejected: Apache-2.0 conflict); permissive licence with clean-room discipline (rejected: forfeits Dolphin's source as a reference).
- **Reopen criteria:** A required dependency has a GPLv3-incompatible licence.
- **Confirmed by / date:** The maintainer, 2026-10-12
- **Supersedes / superseded by:** —

## D-004 — Network locations via kio-fuse
- **Status:** assumption
- **Date:** 2026-10-12
- **Decision:** Remote locations are reached through kio-fuse mount paths; no native protocol code in the MVP.
- **Reopen criteria:** kio-fuse is unavailable or too slow for daily use.

## D-005 — Minimum Rust version 1.95
- **Status:** assumption
- **Date:** 2026-10-12
- **Decision:** MSRV 1.95, edition 2024; development on current stable (1.98.1 installed). The local check command builds both.
- **Reopen criteria:** A needed dependency or language feature requires a newer compiler.

## D-006 — Platform scope: Linux, Wayland only, Plasma first
- **Status:** locked
- **Date:** 2026-10-12
- **Context:** The author uses Plasma on Wayland. Blur, clipboard and drag-and-drop all rely on Wayland protocols.
- **Decision:** Support Linux on Wayland only, tested on KDE Plasma 6. No X11, macOS or Windows code paths. Other Wayland compositors are expected to run with features degrading by protocol availability, but are not tested for the MVP.
- **Rationale:** Removes whole classes of work (X11 drag-and-drop, per-platform clipboard) and matches the user.
- **Evidence:** User decision 2026-10-12; protocol list observed on the reference machine (docs/history/plans.md).
- **Consequences:** The X11 backend of GPUI is not compiled in; users on X11 cannot run Rustphin; platform code may assume Wayland types.
- **Alternatives:** Wayland plus degraded X11 (rejected by the user).
- **Reopen criteria:** The project gains users or contributors who need another platform.
- **Confirmed by / date:** The maintainer, 2026-10-12
- **Supersedes / superseded by:** superseded by D-035 (minimum 1.100), 2026-11-14

## D-007 — Visual direction: one dark frosted-glass theme
- **Status:** superseded
- **Date:** 2026-10-12
- **Context:** User's direction: modern, classy, professional "obsidian frosted glass" with royal-blue accents and progressive disclosure. GPUI cannot blur in-window content.
- **Decision:** A single dark theme defined by design tokens. The window background is translucent with compositor blur; surfaces floating inside the window (menus, palette, dialogs) are tinted opaque. An opaque mode applies automatically when blur is unavailable and on user request. File-type icons come from the system icon theme; the system colour scheme is not followed. Progressive disclosure governs layout (R-106).
- **Rationale:** Delivers the requested look within what the toolkit and compositor can do, and keeps text readable everywhere.
- **Evidence:** Blur observed on the real desktop via `ext-background-effect-v1` (docs/history/validation.md).
- **Consequences:** Rustphin does not match the user's Plasma colour scheme; two surface treatments must be designed and contrast-checked; a light theme is later work (L-009).
- **Alternatives:** Follow system colours (declined by the user); Breeze imitation (declined).
- **Reopen criteria:** Blur proves unreliable in daily use; the user wants a light variant or system-colour following.
- **Confirmed by / date:** The maintainer, 2026-10-12
- **Supersedes / superseded by:** superseded by D-017 (2026-10-12)

## D-008 — Place groups stored beside, not inside, the shared places file
- **Status:** locked
- **Date:** 2026-10-12
- **Context:** R-012. KDE's `user-places.xbel` is a flat list shared by Dolphin and file dialogs, and Dolphin rewrites it routinely.
- **Decision:** Ordinary places are read from and written to the shared file. Groups (name, order, collapsed state, member place IDs) live in Rustphin's own file under its XDG config directory, keyed by each bookmark's KDE `<ID>`. Rustphin never adds elements to the shared file that KDE does not define.
- **Rationale:** Dolphin and file dialogs keep working unchanged; no risk of other apps dropping or corrupting unknown structure.
- **Evidence:** Structure of the shared file inspected on the reference machine (docs/history/plans.md). Whether KDE preserves unknown elements was not tested.
- **Consequences:** Groups are invisible to other KDE apps; membership must be reconciled when IDs disappear or the shared file changes underneath; two files to keep consistent.
- **Alternatives:** Custom metadata or `<folder>` elements inside the shared file (rejected: untested interop risk to a file other apps depend on).
- **Reopen criteria:** KDE adds native groups, or testing shows a namespaced metadata element round-trips safely through Dolphin.
- **Confirmed by / date:** The maintainer, 2026-10-12
- **Supersedes / superseded by:** —

## D-009 — Concurrency model: runtime-agnostic core with its own workers
- **Status:** locked
- **Date:** 2026-10-12
- **Context:** R-101 forbids listing, metadata, sorting or thumbnail work on the UI thread. GPUI has its own executors; the core must not depend on GPUI (D-002).
- **Decision:** `rustphin-core` exposes synchronous, cancellable operations and runs them on worker pools it owns (a CPU pool for sort and metadata, bounded I/O workers for file operations and thumbnails). Results reach consumers as immutable snapshots and events over channels. No general async runtime (such as Tokio) in the core. The UI layer bridges channels onto GPUI's executor.
- **Rationale:** Filesystem calls are blocking; the measured wins come from thread parallelism (about tenfold on stat and sort). Keeping the core free of an async runtime keeps it usable from any frontend and simple to test.
- **Evidence:** Listing benchmark: stat 579 ms → 53–60 ms, sort 181 ms → 26–29 ms with a thread pool (docs/history/validation.md).
- **Consequences:** Cancellation and back-pressure are designed by hand; snapshot hand-off needs care to avoid copying large lists; D-Bus code in the platform layer may run its own small executor.
- **Alternatives:** Tokio throughout (rejected: second runtime beside GPUI's, little benefit for blocking filesystem work); io_uring (deferred: optimisation, not architecture).
- **Reopen criteria:** Benchmarks show the model cannot meet R-101, or network/FUSE latency demands true async I/O.
- **Confirmed by / date:** The maintainer, 2026-10-12
- **Supersedes / superseded by:** —

## D-010 — Own the Wayland integrations in the platform layer
- **Status:** locked
- **Date:** 2026-10-12
- **Context:** GPUI provides neither a file clipboard nor blur on current KWin (R-011, R-105).
- **Decision:** `rustphin-platform` implements file clipboard (data-control protocol) and background blur (`ext-background-effect-v1`, using GPUI's Wayland connection and surface through raw window handles), each behind a trait with runtime protocol detection and a defined fallback: in-app clipboard only, and the opaque theme. No fork of GPUI. Improvements are offered upstream where practical.
- **Rationale:** Proven to work without forking; isolates compositor-specific code; fallbacks keep the app usable elsewhere.
- **Evidence:** Clipboard copy and cut both ways with Dolphin; blur confirmed by the user (docs/history/validation.md).
- **Consequences:** We maintain unsafe FFI-adjacent code that borrows GPUI's connection; a toolkit upgrade can break it, so the spike scenarios become regression tests; behaviour on non-KDE compositors is unverified.
- **Alternatives:** Fork GPUI (rejected: maintenance burden against a fast-moving upstream); wait for upstream (rejected: blocks the MVP).
- **Reopen criteria:** GPUI gains equivalent features; the borrowed-connection technique stops working.
- **Confirmed by / date:** The maintainer, 2026-10-12
- **Supersedes / superseded by:** amended by D-034 at W-114i (2026-11-14): blur now comes from KDE's `KWindowEffects` on the Qt windows, and the GPUI-surface code (`blur`, `blur_watch`, `activation`) left the platform layer; the data-control file clipboard stays in `rustphin-platform`

## D-011 — File operation safety model
- **Status:** locked
- **Date:** 2026-10-12
- **Context:** R-007, R-008, R-103. Losing user data is the project's most severe risk.
- **Decision:** All mutations go through one operation engine in the core. Rules: copies are written under a temporary name in the destination directory and renamed into place on success; a cross-filesystem move deletes the source only after the copy completes and is verified; nothing is overwritten or permanently deleted without an explicit choice made in that operation; delete means trash by default; every operation records what is needed to undo it; batch operations are validated in full before the first change. The UI never touches the filesystem directly.
- **Rationale:** One audited path for destructive actions, testable with fault injection, with crash behaviour defined in advance.
- **Evidence:** None beyond design reasoning; to be proven by the engine's test gate before any use on real data.
- **Consequences:** Temporary files are visible briefly in destination folders; verification costs time on large moves; undo history is session-scoped; the engine must be finished and gated before file-operation UI ships.
- **Alternatives:** Direct calls from UI handlers (rejected: unauditable); delegating to KIO (rejected: C++ dependency, contradicts the project's aim).
- **Reopen criteria:** The rules prove incompatible with a required filesystem (for example FUSE mounts without atomic rename).
- **Confirmed by / date:** The maintainer, 2026-10-12
- **Supersedes / superseded by:** —

## D-012 — Configuration format
- **Status:** assumption
- **Date:** 2026-10-12
- **Decision:** TOML files under `$XDG_CONFIG_HOME/rustphin/`, state under `$XDG_STATE_HOME/rustphin/`, written atomically.

## D-013 — D-Bus library
- **Status:** assumption
- **Date:** 2026-10-12
- **Decision:** `zbus` for UDisks2 and `org.freedesktop.FileManager1`.

## D-014 — Filesystem watching
- **Status:** assumption
- **Date:** 2026-10-12
- **Decision:** inotify through the `notify` crate, with coalescing in the core.

## D-015 — Clipboard implementation
- **Status:** assumption
- **Date:** 2026-10-12
- **Decision:** Start with `wl-clipboard-rs` as proven in the spike; replace with a direct data-control implementation if it limits us.

## D-016 — Repository and hosting
- **Status:** assumption
- **Date:** 2026-10-12
- **Decision:** Local git repository on `main` only (user, 2026-10-12): no remote and no hosted CI. The checks a CI would run are `rust-tc doctor` (the user's Rust-Toolchain), run locally after every task and before each commit.
- **Supersedes / superseded by:** superseded by D-037 (the repository is also on GitHub, 2026-11-14)

## D-017 — Visual design follows docs/DESIGN.md
- **Status:** locked
- **Date:** 2026-10-12
- **Context:** The user added `docs/DESIGN.md`, generated by another agent, as the intended main design document, and asked for it to be reviewed and refined. The draft disagreed with D-007 and with the toolkit in places: an indigo accent, square corners, monospace for all text, backdrop blur on in-window surfaces, and features Rustphin does not have.
- **Decision:** `docs/DESIGN.md`, as refined on 2026-10-12, is the reference for Rustphin's visual design; its front-matter tokens are authoritative and `crates/rustphin-ui/src/theme.rs` implements them. Chosen by the user during the review: royal-blue accent (not indigo); 2-pixel corners (not square, not 6 px); JetBrains Mono for data only, Inter for file names and interface text, Space Grotesk for headings. Carried over from D-007: one dark theme; window glass blurred by the compositor; surfaces floating inside the window are solid; an opaque mode when blur is unavailable or switched off; file-type icons from the system icon theme; the system colour scheme is not followed; progressive disclosure.
- **Rationale:** One written source for design decisions that agents and people can follow, kept honest about what the toolkit can do.
- **Evidence:** The refined document passes the official linter with no errors (seven "token not referenced by a component" warnings for colours used only in prose). The theme's contrast tests pass with the document's values. The applied radius and fonts were seen in an isolated session (docs/history/validation.md).
- **Consequences:** Design changes are made in `docs/DESIGN.md` first, then in the theme. The three font families are assumed installed and fall back to the system font otherwise; bundling them is undecided. Components the document describes but the app lacks (floating surfaces, places rail, information panel) follow it when built.
- **Alternatives:** Adopt the draft unchanged (rejected by the user's choices above); keep D-007 without a design document (rejected: the user wants the document to lead).
- **Reopen criteria:** The user wants a different accent, radius or type system; a light theme is added; a toolkit upgrade makes in-window blur possible.
- **Confirmed by / date:** The maintainer, 2026-10-12
- **Supersedes / superseded by:** supersedes D-007. Its navy colour values (from W-079) are superseded by D-038 (charcoal, 2026-11-14); the royal-blue accent, 2-pixel corners, fonts, one dark theme and glass stay locked here

## D-018 — Network crates retained by the locked toolkit
- **Status:** locked
- **Date:** 2026-11-08
- **Context:** R-108's validation text asked for "no network crates or sockets in the dependency audit". The locked toolkit (D-001, `gpui-kit` =0.7.3 / `gpui-pre` =0.3.9) pulls in `async-net` through `smol` and the `http`/`http-body` types through `gpui-pre-http-client`. Removing them means forking or patching the toolkit, which D-001 and D-010 rule out. Local sockets (Wayland, D-Bus) are required by design. W-077a found no HTTP client, remote service, updater or telemetry in Rustphin's source, and the Linux build leaves GPUI's `NullHttpClient` installed. W-077d traced five complete application lifetimes on all threads: 60 socket calls, all AF_UNIX.
- **Decision:** Accept those toolkit crates as a documented exception. R-108 means no application-owned network connections and no telemetry, checked by (1) source review, (2) traced runs showing only local sockets and (3) `deny.toml` bans that fail the gate if an HTTP client, TLS stack or telemetry crate is added, or if `async-net`, `http`, `http-body` or `gpui-pre-http-client` become reachable other than through the toolkit crates that bring them in now. Cargo.lock also lists the toolkit's `gpui-pre-reqwest` with hyper, h2 and rustls, for non-Linux targets of `gpui-kit-assets` only; they are not built for Linux and are banned so an upgrade cannot add them to the Linux build unnoticed (2026-11-08).
- **Rationale:** The criterion's intent is privacy, not the absence of unused types; the bans keep the exception from growing silently.
- **Evidence:** docs/history/validation.md entries W-077a, W-077d and W-077h; `docs/privacy.md`.
- **Consequences:** R-108's first criterion is accepted on that evidence. A toolkit upgrade must re-check the dependency graph and the wrapper lists in `deny.toml`. The traced runs do not cover external applications Rustphin launches, alternate bus transports or already mounted remote filesystems; those stay outside the application-owned contract described in docs/privacy.md. Remote folders are unaffected: under D-004 they are reached as mounted paths (kio-fuse, sshfs, SMB/NFS mounts), where a separate process or the kernel makes the connection and Rustphin reads ordinary files. Asking kio-fuse to mount an `sftp://` or `smb://` address is a local D-Bus call and is also compatible. Native protocol code inside Rustphin (L-008) would reopen this decision.
- **Alternatives:** Keep the literal criterion open into the daily-driver trial (rejected by the user); patch the toolkit to drop the crates (rejected: D-001/D-010).
- **Reopen criteria:** A toolkit upgrade adds a network client, TLS or telemetry crate; a Rustphin feature needs network access; the traces observe a non-local socket.
- **Confirmed by / date:** The maintainer, 2026-11-08 ("Accept documented exception")
- **Supersedes / superseded by:** amends R-108 validation; supersedes nothing. Since W-114i (2026-11-14) the exception is empty: the GPUI toolkit and the crates it brought are gone, and `deny.toml` bans `async-net`, `http` and every HTTP, TLS and telemetry crate outright

## D-019 — "60 frames per second" means no dropped frames
- **Status:** locked
- **Date:** 2026-11-08
- **Context:** R-101 asked for 60 fps "at the 95th percentile". Measured scrolling of 500,000 entries draws each frame in under 7 ms and the median frame interval equals the 16.67 ms refresh period, but the 95th-percentile interval is 16.72–16.98 ms (W-073e): presentation jitter around the refresh period in a virtual compositor, not missed frames.
- **Decision:** scrolling passes when no more than 5% of frame intervals during sustained scrolling exceed 1.5 × the display's refresh period (a dropped frame), in each view mode. Frame intervals, draw times and the longest gap are still reported.
- **Rationale:** a strict p95 ≤ 16.667 ms fails on timing jitter of a few tenths of a millisecond that no user sees; dropped frames are what makes scrolling look uneven.
- **Consequences:** R-101's wording changes accordingly; the frame log counts dropped frames.
- **Confirmed by / date:** The maintainer, 2026-11-08 ("No dropped frames")
- **Supersedes / superseded by:** amends R-101

## D-020 — Interrupted batch renames are recovered at the next start
- **Status:** locked
- **Date:** 2026-11-08
- **Context:** R-103 asks that killing the process during a batch rename leaves every file intact or complete. A killed batch keeps staged temporary names until the user chooses "Recover original names after interruption" (W-071).
- **Decision:** at startup Rustphin looks for unfinished batch-rename journals in the places it can find them (folders it shows) and restores the original names automatically through the existing journal-validated recovery, then reports what it did in a notice. Recovery failures are reported and keep the journal, as today.
- **Confirmed by / date:** The maintainer, 2026-11-08 ("Recover at next start")
- **Supersedes / superseded by:** amends R-103's validation

## D-021 — Ctrl+D duplicates, as in Dolphin
- **Status:** locked
- **Date:** 2026-11-08
- **Decision:** Ctrl+D duplicates the selection in place as "name copy.ext" (Dolphin's naming, a free name when taken) through the operation engine, undoable. Add to Places moves to Ctrl+Shift+D and stays in the palette.
- **Confirmed by / date:** The maintainer, 2026-11-08 ("Duplicate, like Dolphin")

## D-022 — R-101 measures a running window; application startup is outside it
- **Status:** locked
- **Date:** 2026-11-08
- **Context:** everything after the window exists meets R-101: first entries of a 500,000-entry folder on screen within 59–78 ms in every view (W-073g), thumbnail work under 1 ms (W-073f), scrolling within D-019 (W-085). Application startup is not: the toolkit's window/GPU bootstrap blocks the UI thread for 93–104 ms, after about 0.4 s of off-thread font loading.
- **Decision:** R-101's "opening" means opening a folder in a running window, and its 16 ms criterion covers the listing, sorting, metadata and thumbnail code paths it names, not application startup. Startup timing stays recorded in docs/history/validation.md and is not an acceptance target.
- **Confirmed by / date:** The maintainer, 2026-11-08 ("Exclude startup")
- **Supersedes / superseded by:** clarifies R-101

## D-023 — No Orca screen-reader pass in the MVP
- **Status:** locked
- **Date:** 2026-11-08
- **Context:** R-107 asked for a recorded Orca pass. Orca is not installed, and the accessibility tree itself was verified through AT-SPI in W-074a–i (names, roles, selection, focus, text), with gaps listed there.
- **Decision:** the Orca pass is dropped from R-107 and from S11's acceptance. R-107 keeps the AccessKit names-and-roles criterion, judged on the AT-SPI evidence.
- **Confirmed by / date:** The maintainer, 2026-11-08 ("the Orca screen-reader can be forgotten and removed from the list of things todo")
- **Supersedes / superseded by:** amends R-107 and the S11 acceptance

## D-024 — Start the design pass before S11 acceptance closes
- **Status:** locked
- **Date:** 2026-11-08
- **Context:** W-079 was queued "after S11 acceptance". Seven S11 criteria remain open: five need the maintainer's real desktop or hardware (non-KDE drop target, USB mount, busy unmount, blur look, contrast over a white window) and two need the toolkit focus patch W-076e, which is not approved. The maintainer delivered the HTML mockups (docs/mockup/, 34 screens).
- **Decision:** W-079 starts now from the mockups. The open S11 criteria stay open on the list and are not ticked by the design pass. docs/DESIGN.md is replaced by the adopted target design (D-017 still makes it the reference), and its "Implementation status" says which parts the build follows. Two open points in the mockup notes are settled by following Dolphin and the brief: "Run this file?" makes Keep the Enter default (Dolphin focuses Cancel); the four-button name-conflict dialog stays 480 px and wraps its primary button.
- **Confirmed by / date:** The maintainer, 2026-11-08 ("You should be good to skip remaining S11 tasks and start W-079 now using the mockups I just created")
- **Supersedes / superseded by:** amends the W-079 start condition in docs/requirements.md

W-076e (patching the locked toolkit's focus registration) was not approved on 2026-11-08 ("Not yet"); it stays open until a planned toolkit upgrade.

## D-025 — Bundle static faces of the design's fonts
- **Status:** decided
- **Date:** 2026-11-09
- **Context:** the pinned GPUI ignores a variable font's `wght` axis, and the Inter, Space Grotesk and JetBrains Mono installed on Linux systems are usually variable, so the design's semibold headings rendered at the fonts' defaults (Regular, or Light for Space Grotesk). Forking GPUI is ruled out.
- **Decision:** the UI crate bundles static instances of the three fonts at the weights docs/DESIGN.md uses (`crates/rustphin-ui/assets/fonts/`) and registers them at start. They are under the SIL OFL 1.1, which permits bundling with software of any licence; the licence texts ship beside them. They are font data, not linked code, so the GPL-compatibility rule for dependencies is not engaged.
- **Confirmed by / date:** The maintainer, 2026-11-09 ("Yes, bundle them", for Inter and Space Grotesk); JetBrains Mono added by the agent for the same defect.
- **Supersedes / superseded by:** none

## D-026 — A smaller type scale
- **Status:** decided
- **Date:** 2026-11-10
- **Context:** after a day of use the maintainer found the text too large (docs/history/plans.md). The W-079 scale was 14 px body, 15 px names, 14 px data, 12 px small, 11 px labels, 17/20 px headings.
- **Decision:** 12 px for interface text and file names, 11 px for sizes, dates and other data, 10 px for small labels, 15 px for headings. Line heights follow (16 px for text and data, 14 px for labels, 20 px for headings). Row and control heights are reviewed with the W-096 top-bar mockup, which shows the whole window's density. Contrast is unchanged and stays covered by the token tests.
- **Confirmed by / date:** The maintainer, 2026-11-10 ("12 px for text and file names; 11 px for sizes and dates; 10 px for small labels; 15 px for headings")
- **Supersedes / superseded by:** amends the typography tokens adopted in W-079 (D-024)

## D-027 — Act as Administrator, as Dolphin does
- **Status:** decided
- **Date:** 2026-11-10
- **Context:** The maintainer asked for a toolbar button to act as administrator. L-014 (elevated operations) was later work, and docs/architecture.md said Rustphin never elevates. Running a graphical application as root, or collecting the root password in Rustphin's own window, would put the whole application and the password inside the trust boundary.
- **Decision:** L-014 moves into scope. Rustphin never asks for or handles a password and never runs as root. Switching the mode on asks KDE's polkit agent to authenticate; file operations in the mode go through kio-admin's privileged helper, as Dolphin's "Act as Administrator". The mode is always visibly marked and switched off the same way. A design and threat model (W-098) come before any code, for the maintainer's approval.
- **Confirmed by / date:** The maintainer, 2026-11-10 ("yes let's do exactly like Dolphin does, that is what I first meant")
- **Supersedes / superseded by:** moves L-014 into scope; amends docs/architecture.md's "never elevates" once W-098 is designed

## D-028 — Act as Administrator through KDE's kio-admin helper, per window
- **Status:** decided
- **Date:** 2026-11-10
- **Context:** D-027 asked for a design and threat model before building administrator mode; docs/architecture.md is that design.
- **Decision:** as docs/architecture.md proposes. Rustphin talks to KDE's `org.kde.kio.admin` helper directly over the system bus, as Dolphin's admin worker does, behind an `AdminFs` implementation of the core's `Fs` trait (not kio-fuse, not a helper of its own). The mode covers the whole window and is never saved. In the mode delete is always permanent with confirmation, there are no live updates, no thumbnails and no batch rename; names that do not round-trip as UTF-8 are refused.
- **Confirmed by / date:** The maintainer, 2026-11-10 ("Approve as written")
- **Supersedes / superseded by:** completes D-027

## D-029 — A Settings window, as planned in docs/history/plans.md
- **Status:** decided
- **Date:** 2026-11-12
- **Context:** The maintainer asked for a Settings window with several pages (General, Appearance, Customizations, About, …) and for a plan before building; docs/history/plans.md is that plan, with five open decisions.
- **Decision:** as docs/history/plans.md proposes. A dialog over the window (as Properties, D-017), opened by "Settings…" in the Actions menu, the palette and Ctrl+Shift+,; a page list on the left; changes apply at once, with "Reset to defaults" on each page and no OK/Apply. Eight pages: General, Appearance, Views, Toolbar (customisation, W-106), Places, Confirmations, Shortcuts (read-only first), About. "Remember the view for each folder" is offered as an option, off by default. Settings stay in `settings.toml` (version 3). Mockups are approved before building (W-106a), then W-106b–g.
- **Confirmed by / date:** The maintainer, 2026-11-12 ("Approve as written")
- **Supersedes / superseded by:** widens W-106 (toolbar customisation) into the whole Settings window; adds scope beyond the MVP at the maintainer's request

## D-030 — Settings: three differences from the plan accepted
- **Date:** 2026-11-12
- **Context:** building the Settings window (W-106b–g) to D-029 left three points where the build differs from docs/history/plans.md (docs/history/validation.md, W-106c2, W-106d, W-106f).
- **Decision:** accepted as built. Hidden files fade from 60 % to 100 %, not 30 %: fainter, a hidden name under the pointer falls below WCAG AA (tested). Dates are ISO or "Today 14:32"; no "system format", which would need locale date data the build does not have. Toolbar items move between and along the Toolbar page's lists by buttons and double-click, not by dragging.
- **Confirmed by / date:** The maintainer, 2026-11-12 ("Accept them")
- **Supersedes / superseded by:** amends D-029 on these three points only

## D-031 — Background mode, as planned in docs/history/plans.md
- **Status:** decided
- **Date:** 2026-11-13
- **Context:** cold starts spend seconds in the toolkit's font scan (W-109); the maintainer asked for Rustphin to stay running so windows open at once (W-110). docs/history/plans.md is the plan, with five open decisions.
- **Decision:** as docs/history/plans.md proposes, with its five recommendations. One Rustphin per session owns the session-bus name `org.rustphin.Rustphin`; later launches hand their request to it and exit. With "Keep Rustphin running after its last window closes" on (the default), closing the last window leaves the process running with no window and no tray icon. "Also start it when you log in" is off by default and, when on, writes one autostart entry. Ctrl+Q quits Rustphin entirely (every window and the process), after the usual question when several tabs are open; a window's close button closes that window only. Work W-110a–f, requirement R-020.
- **Confirmed by / date:** The maintainer, 2026-11-13 ("Let's go with your recommendations for the decisions I agree with all of them")
- **Supersedes / superseded by:** adds scope beyond the MVP at the maintainer's request; follows Nautilus rather than Dolphin, whose `--daemon` keeps no window process running

## D-032 — Compress and extract, as planned in docs/history/plans.md
- **Status:** decided
- **Date:** 2026-11-13
- **Context:** The maintainer asked for compressing and extracting from the context menu (W-111). docs/history/plans.md is the plan, with five open decisions.
- **Decision:** as docs/history/plans.md proposes, with its five recommendations. Rustphin's own operation engine reads and writes ZIP, TAR (plain, .gz, .bz2, .xz, .zst) and 7Z; other formats are handed to Ark, else 7-Zip or unrar, when installed. Extract › Extract here, Extract into "name/", Extract and trash archive, Extract to…; Compress › Compress to "name.zip" (first), Compress to "name.tar.gz", Compress to…. Creating encrypted archives is later work; opening them is in. After extracting, the result is selected in the current view; no folder is opened. Work W-111a–g, requirement R-021.
- **Confirmed by / date:** The maintainer, 2026-11-13 ("Approve, build both")
- **Supersedes / superseded by:** adds scope beyond the MVP at the maintainer's request; its hand-over to Ark superseded by D-036

## D-033 — Qt 6 interface: spike first, cxx-qt, own look, own engine
- **Status:** decided
- **Date:** 2026-11-13
- **Context:** The maintainer asked to move the interface from GPUI to Qt 6 and QML (W-114). docs/history/plans.md weighs it and asks five decisions (A–E).
- **Decision:** A: run the measured spike W-114a with the plan's go/no-go criteria. B: cxx-qt is the bridge; QtBridge for Rust is tried alongside in the spike. C: the Qt interface keeps DESIGN.md's own look (D-017), drawn with plain Qt Quick, not Kirigami or Breeze controls. D: file operations stay in the core's engine (D-011), not KIO. E (the switch, superseding D-001) is decided on the spike's numbers; the maintainer asked to proceed with the plan once the spike is done.
- **Confirmed by / date:** The maintainer, 2026-11-13 ("I agree with your recommendations for the decisions ! You can run the spike … then proceed with the docs/history/plans.md")
- **Supersedes / superseded by:** D-001 stays locked until E is recorded

## D-034 — Move the interface to Qt 6 and QML through cxx-qt
- **Status:** decided
- **Date:** 2026-11-13
- **Context:** D-033 approved the W-114a spike and asked to proceed with docs/history/plans.md once it was done; decision E was left to the spike's numbers. The spike (docs/history/plans.md "Spike results", docs/history/validation.md 2026-11-13) passed criteria 1–4 and 6–9; blur (5) needs the maintainer's desktop.
- **Decision:** Rustphin's interface moves from GPUI-Kit to Qt 6 Quick and QML, bridged with cxx-qt (0.10, crates.io); QtBridge for Rust is not used (rows must be stored as Rust values, no access to C++ APIs, silent failures). The move follows the plan: W-114b (`rustphin-view`), the Qt interface built beside the GPUI one (W-114c–h), then the switch (W-114i). The GPUI app stays the shipped one until W-114i; `gpui-kit` stays pinned and maintained for fixes until then. When the last window closes, the Qt app releases its window and QML engine to meet R-020.
- **Confirmed by / date:** The maintainer, 2026-11-13 ("run the spike … then proceed with the docs/history/plans.md"), on the spike's results
- **Supersedes / superseded by:** superseded by D-042 at W-173i (2026-11-21). Supersedes D-001 at W-114i; until then D-001 governed the shipped interface. D-010's GPUI-specific integrations (blur through GPUI's surface, data-control clipboard) are replaced by Qt and KDE APIs at W-114i
- **Switched:** 2026-11-14 (W-114i), at the maintainer's request to finish the migration ("Do all the remaining tasks to complete the QT Migration"). `rustphin-qt` became `rustphin`; `rustphin-ui`, `gpui-kit` and the platform's GPUI-only modules were removed. Blur comes from `KWindowEffects`; the data-control clipboard in `rustphin-platform` is kept, since Qt's clipboard cannot exchange file lists with other applications either. The last GPUI version is commit 72ccb06.

## D-035 — Minimum Rust version 1.100
- **Status:** decided
- **Date:** 2026-11-14
- **Context:** Rust 1.100.0 was released on 2026-11-09; the maintainer asked for the project to move to it.
- **Decision:** `rust-version = "1.100"` for every crate (and the spikes); the minimum-version check (`rust-tc msrv`, part of doctor) runs on the `1.100.0` toolchain; development uses rustup's `stable`, now 1.100.0. Edition stays 2024.
- **Confirmed by / date:** The maintainer, 2026-11-14 ("I would also like for our project to get update to Rust 1.100 (Stable)")
- **Supersedes / superseded by:** supersedes D-005 (minimum 1.95)

## D-036 — Other archive formats through libarchive, then 7-Zip; no Ark
- **Status:** decided
- **Date:** 2026-11-14
- **Context:** D-032 handed formats Rustphin does not read itself (RAR, ISO, CAB, LHA, CPIO, RPM, DEB, lone compressed files…) to Ark, with its own window, progress and questions. The maintainer asked for something more modern and faster. libarchive (BSD-2-Clause, already part of every KDE system, the library behind `bsdtar`) reads those formats in-process; 7-Zip reads the rest, encrypted RAR and 7Z included.
- **Decision:** Rustphin reads the other formats through libarchive inside its own operation engine: the same progress, Stop, conflict questions, password question and undo as ZIP and TAR, and the same checks on entry names and links. The binding is Rustphin's own small FFI in `rustphin-platform` (names stay bytes; no new crate), passed to the operation engine as its reader of `Format::Foreign` (alongside `Fs` and `Trash`, W-129), so the core keeps no C dependency. Archives libarchive cannot open, or whose encryption it cannot read, go to 7-Zip, else unrar, as before. Ark is no longer used. Writing stays ZIP, TAR and 7Z.
- **Confirmed by / date:** The maintainer, 2026-11-14 ("Yes, use libarchive")
- **Supersedes / superseded by:** supersedes D-032's hand-over to Ark

## D-037 — The repository is also on GitHub
- **Status:** decided
- **Date:** 2026-11-14
- **Context:** D-016 kept the repository local, with no remote and no hosted CI. The maintainer created a GitHub repository for it.
- **Decision:** `main` is pushed to `https://github.com/PerkyZZ999/Rustphin.git` (remote `origin`), with the maintainer's go-ahead for each push. There is still no hosted CI: `rust-tc doctor`, run locally before every commit, remains the gate, and nothing is pushed that has not passed it. Build output, fuzz corpora and local tool state stay out of the repository, as `.gitignore` says.
- **Confirmed by / date:** The maintainer, 2026-11-14 ("push our work on this github repo -> https://github.com/PerkyZZ999/Rustphin.git"; "you can also update the docs that says there is not remote or hosted CI")
- **Supersedes / superseded by:** supersedes D-016

## D-038 — Charcoal colour scheme
- **Status:** locked
- **Date:** 2026-11-14
- **Context:** Since W-079 the theme was navy obsidian: every surface tinted blue, and royal blue filled the selection, the current place, the selected palette result and the current Settings page, with cyan for progress. The maintainer asked for a quieter base with the brand colour used sparingly. W-146 had also found the default and destructive dialog buttons below WCAG AA (about 2.1:1 and 1.9:1).
- **Decision:** Every surface is neutral charcoal (content `#111213`, window `#141516`, chrome `#18191B`, tab strip `#202124`, menus and dialogs `#1D1E21`, track `#34363B`; glass keeps the alphas it had), text `#ECECED`, `#AEB1B8` muted and `#7D8087` disabled. Royal blue `#4169E1` is the one accent and is used only for: the default button's fill (white words), focus rings, the outline (`border-accent`, 55 %) and glow (20 %) of menus and dialogs, a 2 px edge on the leading side of a selection (and of the current place, the selected palette result, the current Settings page, the chosen segment and the top of the active tab), and the progress bar. Lines and the progress bar use royal blue lightened to `#7B98F2` (`primary-bright`) so they reach 3:1 on every surface. Selection is neutral (option B): `#3B3D42` with `#F5F5F6` text, `#45474D` under the pointer; the focused but unselected entry `#2A2C30`; hover white at 6 %. Destructive buttons fill `#C42F2F` with white words. Cyan is retired: device usage bars and the activity icon are neutral. Values and their use are in docs/DESIGN.md; `colors.rs` implements and tests them.
- **Rationale:** A neutral base keeps file icons and thumbnails as the colour in the window; one accent kept to buttons, glows and thin edges reads as a brand rather than as the whole surface. Every text pair meets WCAG AA and every focus and state indicator 3:1, in glass (over a white window) and opaque modes.
- **Evidence:** The contrast tests in `crates/rustphin-view/src/colors.rs`; the on-screen checks of W-147 (docs/history/validation.md).
- **Consequences:** The mockups in `docs/mockup/` keep the navy colours; DESIGN.md holds where they differ. Two values moved from the maintainer's starting point to pass the tests: `text-muted` `#A8ABB2` → `#AEB1B8` (4.26:1 → 4.56:1 on glass window over white) and the ring, edge and progress colour `#4169E1` → `#7B98F2` (the alternative the maintainer named for rings; `#4169E1` is 2.8:1 on glass chrome and 1.9:1 beside the selection-hover fill).
- **Alternatives:** Option A, a dark royal-blue selection fill (not chosen); cyan or emerald progress (the maintainer chose royal blue).
- **Reopen criteria:** The maintainer wants a different base or accent; a light theme is added.
- **Confirmed by / date:** The maintainer, 2026-11-14 ("dark charcoal and black/gray tints as base color. With small accents/brands color of royal blue — only buttons and glows"; selection option B; progress in royal blue)
- **Supersedes / superseded by:** supersedes D-017's navy colour values (W-079); its colour values are superseded by D-054 (2026-12-14), its rules of use stand; D-017 stays locked for the accent, corners, fonts, one dark theme and glass; its "device usage bars … are neutral" is superseded by D-039 (W-148)

## D-039 — Drive usage bars in royal blue
- **Status:** locked
- **Date:** 2026-11-14
- **Context:** W-148 turns the places panel's device rows into drive cards after a reference the maintainer gave (a drive card with a coloured usage bar). D-038 had made device usage bars neutral (`text-muted`) and listed the progress bar as royal blue's only bar.
- **Decision:** A drive card's usage bar is filled with `progress` (`#7B98F2`, the lightened royal blue the progress bar uses) on `track`, and with `error` from 90 % used. Everything else in D-038 stands.
- **Rationale:** The maintainer asked for it in the W-148 request ("royal blue fill on `track`"); the bar is a thin line, which D-038 already gives the lightened blue, and it reaches 3:1 on `track` (the contrast test "usage on its track").
- **Evidence:** `crates/rustphin-view/src/colors.rs` contrast tests; W-148 in docs/history/validation.md.
- **Consequences:** Royal blue now marks two bars, progress and usage; the 90 % warning is also said in words ("94% used"), so it is not colour alone.
- **Alternatives:** Keep the neutral `text-muted` bar (D-038).
- **Reopen criteria:** The maintainer wants the bars neutral again.
- **Confirmed by / date:** The maintainer, 2026-11-14 ("The usage bars should be royal-blue please.")
- **Supersedes / superseded by:** supersedes D-038's neutral device usage bars

## D-040 — Release v0.1.0, then v0.2.0 "Daily driver"
- **Status:** locked
- **Date:** 2026-11-15
- **Context:** Slices S1–S12 and the maintainer's requests W-152–W-160 are done. The MVP's success signal (two weeks of daily use) and the maintainer's real-desktop checks are still open, and the maintainer reported that renaming no longer works.
- **Decision:** v0.1.0 is released now, on GitHub, as a tag and a release page, after rename is fixed (W-161), every document is brought up to date (W-162) and the README is made public-facing with screenshots (W-163). The two-week trial and the real-desktop checks move into v0.2.0. v0.2.0 "Daily driver" holds: fixes, hardening and improvements (S13), an Arch `PKGBUILD` in the repository (S14, L-012; the AUR and Flatpak are not in it), KDE service menus (S15, L-003) and quick preview with Space (S16, L-007), in that order (docs/requirements.md).
- **Rationale:** The build is used daily by the maintainer already; a tagged release gives later work a fixed point. Packaging, service menus and quick preview are what a daily file manager is missed for most; finding things (search, information panel, tags) is a release of its own.
- **Evidence:** The maintainer's answers of 2026-11-15; docs/requirements.md, "Release v0.1.0" and "v0.2.0".
- **Consequences:** Phase 7 (release) runs for v0.1.0 before the MVP signal is met; docs/status.md says so. File-name search stays in v0.3.0.
- **Alternatives:** Hold v0.1.0 until the trial ends; add file-name search to v0.2.0; Arch and Flatpak packages together.
- **Reopen criteria:** The trial finds a problem that must block the release; the maintainer reshapes v0.2.0.
- **Confirmed by / date:** The maintainer, 2026-11-15 ("Fixes, Hardening and Improvements should be included into v0.2.0", packaging as a PKGBUILD in the repository, service menus, quick preview; "Tag v0.1.0 and release it on Github")
- **Supersedes / superseded by:** —

## D-041 — Properties in a window of its own, with Dolphin's four tabs less the metadata
- **Status:** locked
- **Date:** 2026-11-19
- **Context:** The maintainer asked, from the daily-driver trial, for Properties to gain Dolphin's tabs (General, Permissions, Checksums, Details), laid out as carefully as the Settings window (W-170). Properties is a 480 px popup over the main window with one page and a 3 × 3 permission grid.
- **Decision:** Properties becomes a window of its own, like Settings (W-157), with four tabs. General: icon, name, type, Open with and Change… (the W-169 chooser, its box ticked), location, size and size on disk, created, modified, accessed. Permissions: Owner, Group and Others as Dolphin's choices (Can view & modify, Can only view, Forbidden) and an Execute box, with Advanced showing the Read/Write/Execute grid; Ownership shows the owner and lets the user change the group to one they belong to, as a new operation of the engine. Checksums: MD5, SHA1, SHA256 and SHA512, each calculated on demand off the Qt thread and cancellable, and a pasted checksum compared. Details: what Rustphin reads from the file itself, such as a picture's dimensions. Tags, rating and comment are never shown, now or later. A mockup (`docs/mockup/40-properties-tabs.html`) is approved by the maintainer before it is built.
- **Rationale:** The maintainer's choices of 2026-11-19; a window can be moved beside the files and several can be open, as in Dolphin.
- **Evidence:** The maintainer's answers of 2026-11-19 and their four Dolphin screenshots.
- **Consequences:** New dependencies `sha1` and `sha2` (RustCrypto, MIT or Apache-2.0); a group change in the operation engine with its fault-injection tests (D-011); R-018's permission criterion is met again through the new tab. ROADMAP's "Later" list loses tags and ratings.
- **Alternatives:** A popup with tabs; today's grid alone; MD5 only; read-only tags, rating and comment.
- **Reopen criteria:** The maintainer changes their mind on the mockup.
- **Confirmed by / date:** The maintainer, 2026-11-19 (own window; Dolphin's choices; change the group; SHA1/SHA256/SHA512; tags and rating "I just don't want that in our app"; HTML mockup first)
- **Supersedes / superseded by:** —

## D-042 — Move the interface from Qt 6 and QML to RUNE
- **Status:** locked
- **Date:** 2026-11-21
- **Context:** The maintainer asked to migrate the interface from Qt to RUNE (Anomaly's GPU-rendered Rust UI framework) "so we can do much more original and creative stuff to make Rustphin look fantastic and feel great", with a roadmap, a regression check, and a full-motion pass planned separately for their review. RUNE has no blur behind the window, no file drops and no drag-out on Wayland, and no edge resize for a borderless window (docs/architecture.md).
- **Decision:** Follow docs/history/plans.md: build the RUNE interface beside the Qt one as `crates/rustphin-rune` (W-173b–h), then switch (W-173i), pinned to one RUNE `dev` revision (`c6df83fe` from the spike). Blur, drag and drop and edge resize are Rustphin's own, in `rustphin-platform::wayland`, on RUNE's Wayland connection (as D-010 did for GPUI). The Qt app stays the shipped one until W-173i.
- **Rationale:** The spike W-173a passed: 129–144 ms to show 500,000 entries again in a running window, no dropped frame while scrolling them, 0.3–0.5 s to the first frame, 19.5 MB after the window closes (Qt 59 MB), blur and drag and drop both ways with Dolphin through Rustphin's own Wayland code, rows over AT-SPI, licences and bans ok, Rust 1.100. RUNE animates every property it draws, which the maintainer's motion goals need.
- **Evidence:** docs/history/validation.md 2026-11-21 (W-173a); docs/history/plans.md "Spike results".
- **Consequences:** A pre-release toolkit pinned by revision; its upgrades are work items. Rustphin owns more Wayland code. The very first start after a driver update takes about 1.1 s (shaders compiled). Edge resize of the own title bar is open (W-173b). Menus stay inside the window. QML, cxx-qt, the C++ shell, the qmllint plugin and qmlformat leave the toolchain at the switch.
- **Alternatives:** Stay on Qt (rejected by the maintainer's request); GPUI again (left at D-034 for its blur, font start-up and churn).
- **Reopen criteria:** A RUNE revision breaks the borrowed Wayland connection with no fix within a slice; the parity check (W-173h) finds a regression that RUNE cannot fix; RUNE is abandoned.
- **Confirmed by / date:** The maintainer's request of 2026-11-21 ("refactor the project to migrate from QT to this new tech called RUNE"); the plan approved by the maintainer on 2026-11-21 ("the docs/history/plans.md, it's approved"), with edge resize through KWin while RUNE draws no frame of its own on Linux, and the upstream issues to be filed
- **Supersedes / superseded by:** supersedes D-034 (since W-173i). D-017's design stays locked
- **Switched:** 2026-11-21 (W-173i), at the maintainer's request ("Switch now"), without the days of use the plan suggested first. `rustphin-rune` became `rustphin`; the QML, the cxx-qt bridges, the C++ shell, `qml-format` and `qml-lint` were removed; the RUNE build serves `org.rustphin.Rustphin` and `FileManager1`. The last Qt version is commit 30215e8.

## D-043 — Full motion as docs/history/plans.md says; blur in transitions and RUNE's effects allowed
- **Status:** locked
- **Date:** 2026-11-21
- **Context:** docs/history/plans.md (W-174) proposed full motion on RUNE and asked six questions, two of them touching D-017's locked design: blur inside the window, and RUNE's effects (glow, shimmer and the like) against "no gradients" and the restricted royal blue.
- **Decision:** docs/history/plans.md is approved as written: the calm, precise feel; the 8 pt directional slide for folder changes; *Follow KDE* as the Animations default with the speed slider; motion built after the switch (W-173i). Amending D-017: a transition may blur what leaves and what arrives (nothing rests blurred inside the window), and RUNE's effects are allowed and used wherever they fit, in the design's colours and never under reduced motion. DESIGN.md's Elevation and Do's and Don'ts say so.
- **Rationale:** The maintainer's answers of 2026-11-21.
- **Evidence:** The maintainer: "Blur during transition is fine with me", "All RUNE's effects should be allowed and you should use them if you think they fit appropriately", "For the full-motion plan it's perfect as written I approve it".
- **Consequences:** W-174 includes `rune-fx` effects through a compositor (`App::compositor`); each effect gets a reduced-motion path and is checked for contrast where it sits under text. The other parts of D-017 (charcoal, one royal-blue accent, 2 px corners, fonts, one dark theme, glass) stay locked.
- **Alternatives:** Keep D-017's blur and gradient rules as they were (rejected by the maintainer).
- **Reopen criteria:** An effect hurts legibility or the frame budget (R-101, D-019).
- **Confirmed by / date:** The maintainer, 2026-11-21
- **Supersedes / superseded by:** amends D-017 (blur inside the window; gradients inside effects)

## D-044 — Service menus and quick preview as their plans say
- **Status:** locked
- **Date:** 2026-11-22
- **Context:** docs/requirements.md (D-040) asks for a plan and mockup the maintainer approves before S15 and S16 are built. docs/history/plans.md with mockup 41 and docs/history/plans.md with mockup 42 were proposed on 2026-11-22, each ending in questions.
- **Decision:** both plans are approved as written, so each question takes what its plan's body says. S15: one Actions submenu as in Dolphin with top-level actions honoured; the Settings › Context menu page with a switch per action is built now; the palette lists matching actions. S16: Space is the key; ←/→ and ↑/↓ both move through the folder; no syntax colouring in v0.2.0; the card fills about 80% of the window. R-022 and R-023 enter docs/requirements.md as the plans propose them.
- **Rationale:** the maintainer's answer of 2026-11-22; the individual questions were not answered separately, so the plans' own proposals stand.
- **Evidence:** the maintainer: "Approve both", to "Do you approve the service-menu and quick-preview plans as written?"
- **Consequences:** S15 is built, then S16. What is left of S13 (the trial, the real-desktop checks) waits on the maintainer and runs beside them. The mockups show layout and content: they were drawn with the older navy stylesheet, so colours come from DESIGN.md's tokens (D-017).
- **Alternatives:** amend either plan first.
- **Reopen criteria:** the trial finds one of the proposals wrong in use.
- **Confirmed by / date:** The maintainer, 2026-11-22
- **Supersedes / superseded by:** none

## D-045 — Service menus follow KIO; quick preview executes nothing
- **Status:** locked
- **Date:** 2026-11-22
- **Context:** D-044 approved two plans whose facts were written from memory and wrong. KIO 6.32.0's source (`kfileitemactions.cpp`) and KConfig's (`kdesktopfile.cpp`), read before building, and the code showed: by docs/history/plans.md's table 1 of the 6 service menus installed on the maintainer's machine would appear (`ServiceTypes` is not required and may hold the types; `X-KDE-AuthorizeAction` is a Kiosk check; `kservices5` is still read); Dolphin puts actions in Actions only when there are more than four; Ark's and KDE Connect's entries are C++ plugins, not service menus. docs/history/plans.md promised SVG, system thumbnailers and a 1024 px size that Rustphin has none of, and running a thumbnailer contradicts R-104 ("Nothing is executed by browsing, previewing or thumbnailing").
- **Decision:** (1) S15 finds, matches and orders service menus by KIO 6.32's rules, as docs/history/plans.md's corrected table lists; a file neither executable nor owned by root is not offered. (2) The actions that are not top-level always go into one Actions submenu, however few, unlike Dolphin. (3) S16 executes nothing: PNG, JPEG, GIF, WebP and BMP and text preview fully; every other type shows a thumbnail already in the shared cache, else its facts.
- **Rationale:** the maintainer's answers, given the corrected facts.
- **Evidence:** the maintainer's choices of 2026-11-22: "Follow KIO", "Always use Actions", "Cached only"; docs/history/validation.md of that date.
- **Consequences:** R-022 and R-023 read as corrected. ROADMAP's S16 no longer promises a PDF's first page. R-104 stands. Kiosk restrictions, `.directory` actions and KIO's C++ action plugins are not supported; Exec lines never go through a shell.
- **Alternatives:** the S15 table as written; Dolphin's more-than-four rule; sandboxed thumbnailer programs; pictures and text only.
- **Reopen criteria:** the trial shows a menu missing, or cached previews prove too few.
- **Confirmed by / date:** The maintainer, 2026-11-22
- **Supersedes / superseded by:** amends D-044 and D-040's description of S16

## D-046 — Folder sizes as their plan says
- **Status:** locked
- **Date:** 2026-11-22
- **Context:** the maintainer asked during the trial for each folder's size in the Size column, as fast as possible. docs/history/plans.md compared the ways by measurement and proposed three defaults.
- **Decision:** the plan as written: a parallel walk on idle-priority threads of its own with large folders split, no index or daemon; calculated by default; the size of the contents, not the space on disk; local disks only (network and FUSE folders, `/proc`, `/sys`, the trash and administrator mode keep the dash); Properties takes the same walk and so the same number. R-025 enters docs/requirements.md.
- **Rationale:** 11-13 times as fast as the walk Properties had, with no privilege, dependency or saved index.
- **Evidence:** the maintainer: "Approve plan", to "Should I build folder sizes as the plan proposes (on by default, size of contents, local disks only)?"; docs/history/validation.md of that date, W-189 research.
- **Consequences:** Properties no longer adds what is mounted below a folder. Totals are kept in memory for the run only (docs/privacy.md unchanged but for the setting).
- **Alternatives:** off by default; space used on disk; network folders too; io_uring; an index.
- **Reopen criteria:** the trial finds counting slow on a cold cache, or that it disturbs the machine.
- **Confirmed by / date:** The maintainer, 2026-11-22
- **Supersedes / superseded by:** none

## D-047 — Selection fades in where it is; nothing moves
- **Status:** locked
- **Date:** 2026-11-22
- **Context:** docs/history/plans.md, approved as D-043, has a selected row's 2 px edge grow from the middle on `snap` (0.20 s). On RUNE that growth slid the row's whole content up from half a row below (W-195), and the maintainer found the motion annoying.
- **Decision:** selecting and deselecting move nothing, in any view: the fill, the edge at its full height (the outline in icons) and the text's colour fade on `instant` (0.10 s). The keyboard's current row keeps its glide.
- **Rationale:** a highlight answers a click at once and leaves what is being read where it is.
- **Evidence:** the maintainer: "whenever I select a files/folders, there is some animation/motion that slide kind of from bottom to the position of the file/folder, it's a bit weird, can you refine/polish that and try to find something that would match more a file/folder being selected"; docs/history/validation.md, W-195.
- **Consequences:** docs/history/plans.md's Selection bullet no longer holds; DESIGN.md says the new motion.
- **Alternatives:** the edge growing over still content (more movement in the place complained of); no transition at all (the rest of the interface fades).
- **Reopen criteria:** the maintainer wants more or less of it.
- **Confirmed by / date:** asked for by the maintainer on 2026-11-22, who left the motion to the agent; the result awaits their look in the trial
- **Supersedes / superseded by:** amends D-043 (the Selection bullet of docs/history/plans.md only)

## D-048 — A shine crosses the row just selected
- **Status:** locked
- **Date:** 2026-11-22
- **Context:** the maintainer asked to try light crossing a selected row from left to right before keeping it (W-197).
- **Decision:** kept as built: in the details view one band of light crosses the row under its text as it gets the selection and the focus, gone after about half a second; one row only, no replay on scrolling, none under reduced motion or with animations off.
- **Rationale:** the maintainer's taste, tried in daily use.
- **Evidence:** the maintainer: "Oh yeah ! THe shine is great"; docs/history/validation.md, W-197.
- **Consequences:** D-047 still holds for the content, which never moves; DESIGN.md has the tokens.
- **Alternatives:** the fade alone (D-047); a shine in icons and compact too (not asked for).
- **Reopen criteria:** it hurts legibility or the frame budget, or tires in daily use.
- **Confirmed by / date:** The maintainer, 2026-11-22
- **Supersedes / superseded by:** adds to D-047

## D-049 — A folder change never shows two folders at once
- **Status:** locked
- **Date:** 2026-11-22
- **Context:** docs/history/plans.md, approved as D-043, has the list left slide 8 pt and fade while the new one comes. On RUNE the one leaving is drawn at the new one's scroll position, so for 0.3 s other entries showed than the one double-clicked; the status words and crumbs of both were also read mixed.
- **Decision:** what is left (list, status words, crumbs) goes at once; what arrives keeps its 8 pt directional slide and fade.
- **Rationale:** the direction still tells depth, and nothing on screen is of a folder one is not in.
- **Evidence:** the maintainer: "whenever I double-click on a folder to get into it, for a quick second it seems like I can see another folder or something else and then the transition to the right folder happens ... investigate that and fix it please"; docs/history/validation.md, W-208.
- **Consequences:** docs/history/plans.md's folder push holds for the arriving list only; DESIGN.md says so.
- **Alternatives:** a scroll viewport for each folder, so the old list fades in place (still two folders overlapped).
- **Reopen criteria:** the maintainer wants more or less of it.
- **Confirmed by / date:** asked for by the maintainer on 2026-11-22 as a fix; the result awaits their look in the trial
- **Supersedes / superseded by:** amends D-043 (the folder push of docs/history/plans.md only)

## D-050 — First-page PDF previews with a sandboxed renderer

- **Status:** locked
- **Date:** 2026-12-08
- **Context:** the maintainer approved first-page PDF previews using a separate resource-limited renderer. D-045 allowed only cached thumbnails for PDFs.
- **Decision:** Space and the Preview panel can render page one through the distribution's fixed Poppler binary inside Bubblewrap. The child gets the selected input on a read-only descriptor, a private network namespace, and read-only mounts for its runtime files and fonts. The parent limits its lifetime and output, and the child runs with CPU and address-space limits. The existing thumbnail and file facts provide fallback.
- **Consequences:** browsing still runs no application or action from file contents. The PDF renderer is optional and can only run with the required sandbox and resource limits. No preview data is written to disk.
- **Confirmed by / date:** the maintainer's explicit approval of the first-page PDF slice on 2026-12-08
- **Supersedes / superseded by:** replaces D-045's cached-only PDF rule. The other choices in D-045 still apply.

## D-051 — Video stills use the preview sandbox

- **Status:** locked
- **Date:** 2026-12-08
- **Context:** the maintainer approved the Luciole video still recommendation as part of the approved follow-on work.
- **Decision:** Space and the Preview panel can use the distribution's FFmpeg binary in the D-050 sandbox. It reads the selected descriptor, decodes one frame from the first video stream without attached artwork, and uses a fixed list of local container formats. The selected descriptor is the only enabled input protocol.
- **Consequences:** video stills use the same renderer limits and fallback as PDF previews. Rustphin adds no playback service and writes no still to disk.
- **Confirmed by / date:** maintainer approval of the Luciole recommendations, 2026-12-08
- **Supersedes / superseded by:** extends D-050 to the fixed video renderer

## D-052 — Show bounded media facts in previews

- **Status:** locked
- **Date:** 2026-12-08
- **Context:** the maintainer approved useful media metadata in the Luciole follow-on work.
- **Decision:** the fixed FFprobe binary uses the preview sandbox and the same single selected descriptor. Its output is limited to named facts. Video shows duration, coded dimensions and codec when available. Audio shows duration, codec, sample rate and channels. The video still and its probe share the render deadline. A failed probe leaves the existing image or file facts available.
- **Consequences:** the preview displays only the selected media facts and starts no player. FFprobe is part of the optional FFmpeg package.
- **Confirmed by / date:** maintainer approval of the Luciole recommendations, 2026-12-08
- **Supersedes / superseded by:** extends D-051 with the fixed metadata probe

## D-053 — Squircle corners at three radii

- **Status:** locked
- **Date:** 2026-12-14
- **Context:** the maintainer found the 2-pixel corners of D-017 old-fashioned and asked for rounded squircle corners everywhere (D-017's reopen criterion: "the user wants a different … radius"). RUNE at 87001aa9 draws Apple's continuous corner curve on any element (`El::continuous_corners`).
- **Decision:** every corner is a squircle. `rounded.md`, 8 px: controls, rows, cells, fields, chips. `rounded.lg`, 12 px: floating surfaces, dialogs, cards and panels. `rounded.sm`, 4 px: marks of 16 px or less (check boxes, swatches, key caps), so they stay square. The maintainer chose 8 / 12 px from four proposals (6 / 10, 8 everywhere, 12 / 16); the 4 px mark size follows from it.
- **Rationale:** a softer, current look; the inner radius stays below the outer one, so nested shapes read as nested.
- **Consequences:** `docs/DESIGN.md` "Shapes" and its tokens, `size::RADIUS`, `RADIUS_LG` and `RADIUS_SM`, and `widgets::Squircle`. The window's own corners stay as KWin draws them.
- **Confirmed by / date:** the maintainer, 2026-12-14
- **Supersedes / superseded by:** supersedes D-017's 2-pixel corners; the rest of D-017 stays locked

## D-054 — Obsidian greys and Figma's royal blue
- **Status:** locked
- **Date:** 2026-12-14
- **Context:** D-038 made the base charcoal, with a slight cool tint (`#141516`, `#AEB1B8`), and the accent `#4169E1`. After the interface refresh (W-259 to W-263) the maintainer asked for the colours "like before": Obsidian base colours and minimal royal-blue accents, naming two references, the "Shades of Obsidian" palette (colordrop.io 77605: `#E0E0E0`, `#B3B3B3`, `#808080`, `#4D4D4D`, `#333333`, `#1A1A1A`, `#0D0D0D`, `#000000`) and Figma's royal blue (`#305CDE`, shades from `#214DCF`, tints to `#C0CDF5`).
- **Decision:** Every surface, text and selection colour is a pure grey, on or between the palette's steps: content `#0D0D0D`, window `#121212`, chrome `#1A1A1A`, tab strip `#222222`, menus and dialogs `#1D1D1D`, panels `#262626`, current `#2A2A2A`, selection and track `#333333`, selection under the pointer `#3D3D3D`, the shine `#4D4D4D`; text `#E0E0E0`, muted `#B3B3B3`, disabled `#808080`, words on a selection `#F5F5F5`. Glass keeps D-038's alphas. Royal blue is `#305CDE` on the default button, `#214DCF` under the pointer, and the tint `#829DEB` for rings, edges, the drop outline and the progress and usage bars; outlines and glows are `#305CDE` at 55 % and 20 %. Where the blue goes is unchanged from D-038 and D-039.
- **Rationale:** The maintainer's references, applied to the existing tokens. Pure greys leave file icons and thumbnails as the only colour; the blue stays to buttons, rings, edges and glows.
- **Evidence:** The contrast tests in `crates/rustphin-view/src/colors.rs` (white on `#305CDE` 5.7:1; `#829DEB` 4.1:1 or more on every surface); the tests that every base colour is a pure grey and the default button is `#305CDE`; W-264 in docs/history/validation.md.
- **Consequences:** `Colors::charcoal` is now `Colors::obsidian`. The mockups in `docs/mockup/` keep their older colours; DESIGN.md holds.
- **Alternatives:** Keep D-038's tinted charcoal; use the palette's steps only (no in-between greys), which would give the window, the menus and the panels the same grey.
- **Reopen criteria:** The maintainer wants another base or accent; a light theme is added.
- **Confirmed by / date:** The maintainer, 2026-12-14 ("Obsidian Base Colors and Minimal Royal Blue accents/brand colors", with the two references)
- **Supersedes / superseded by:** supersedes D-038's colour values (not its rules of use)

## D-055 — Scope of v0.4.0

- **Status:** locked
- **Date:** 2026-12-26
- **Context:** the maintainer asked for recommendations before v0.4.0 and chose from the list.
- **Decision:** v0.4.0 contains these parts, each as its own work item:
  - Video and PDF thumbnails in the file list (W-280).
  - Search of file contents, with filters for type, size and date (W-281).
  - Paste of an image as a file (W-282), a new window with Ctrl+N (W-283), and symbolic links by paste and by drop (W-284).
  - Shortcuts that the user can change (W-285).
  - Pause and resume of operations (W-286), and a desktop notification when a long operation ends (W-287).
  - Git status marks on files (W-288).
  - Permissions for a folder and everything in it (W-289).
  - Polish: the first commit of a large folder (W-205), drag and drop on RUNE (W-210), dependency updates and a gate without warnings (W-278).
- **Consequences:** L-004 moves into the release. Content search reads files directly and does not use Baloo. The release itself, its push and its tag still need the maintainer's word (D-037).
- **Confirmed by / date:** the maintainer, 2026-12-26
- **Supersedes / superseded by:** —

## D-056 — Thumbnails of PDFs and videos in the file list

- **Status:** locked
- **Date:** 2026-12-26
- **Context:** D-050 and D-051 let the sandboxed renderers draw a PDF's first page and a video's first frame for Space and the Preview panel, and wrote nothing to disk. The maintainer chose video and PDF thumbnails for v0.4.0 (D-055).
- **Decision:** the file list uses the same renderers, sandbox and limits. The picture goes into the shared freedesktop thumbnail cache, like a picture's thumbnail. A renderer that is missing, stopped or out of time records no failure.
- **Consequences:** Dolphin and Rustphin share these thumbnails. The largest file previewed (Settings, Views) applies to them, and never more than 128 MiB. A video that starts with a black frame has a black thumbnail.
- **Confirmed by / date:** the maintainer's choice of the feature, 2026-12-26
- **Supersedes / superseded by:** extends D-050 and D-051 to the file list; their previews still write nothing

## D-057 — Scope of v0.5.0

- **Status:** locked
- **Date:** 2026-12-29
- **Context:** 2 rounds of tests found 24 defects in v0.4.0 (W-293, W-294), and a copy loses tags and access lists. The maintainer approved all fixes on 2026-12-27. On 2026-12-29 the maintainer chose the features from the agent's list, from Cajonera, and their own idea.
- **Decision:** v0.5.0 contains the 41 items of the order of work in [v0.5.0-ideas.md](v0.5.0-ideas.md). The fixes come first.
  - 25 fixes: I-01 and F-01 to F-24.
  - 7 features from the agent's list: I-02 to I-08.
  - The maintainer's idea: I-09, drops on the location bar.
  - 5 ideas from Cajonera: I-10 and I-20 to I-23.
  - 3 polish items: I-17 to I-19, added by the maintainer on the same day.
- **Consequences:** L-010 (tags, ratings and comments) moves into the release. The release itself, its push and its tag still need the maintainer's word (D-037).
- **Confirmed by / date:** the maintainer, 2026-12-29
- **Supersedes / superseded by:** —

## D-058 — Thumbnails of videos over 128 MB

- **Status:** locked
- **Date:** 2026-12-29
- **Context:** D-056 gives no thumbnail to a video over 128 MiB, whatever the user sets. The maintainer added thumbnails for such videos to v0.5.0 (I-19, D-057).
- **Decision:** for a video, only the largest file previewed (Settings, Views) applies. That setting now offers 500 MB and 2000 MB too. FFmpeg reads the start and the index of a video, not all of it, with the same limits on time and memory. PDFs, songs, fonts, books and pictures keep the limit of 128 MiB.
- **Confirmed by / date:** the maintainer, 2026-12-29 ("Add the 3 small polish items to the 0.5.0 list")
- **Supersedes / superseded by:** amends D-056
