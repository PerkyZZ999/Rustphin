# Finished plans and design records

Each section below is a plan, brief or study as it was approved or written. They are dated records: the current behaviour is in the living documents in `docs/`.

## Discovery

> **Status (2026-11-14): history.** The findings below are dated records and
> are not rewritten. Several no longer describe the project:
>
> - **Toolkit:** GPUI through GPUI-Kit was replaced by Qt 6 Quick and QML
>   through cxx-qt 0.10 (D-034, W-114i, last GPUI version commit 72ccb06).
>   The `gpui-kit`/`gpui-pre` constraint, the AccessKit note and the W-076e
>   section at the end (input traversal and focus in the GPUI adapter)
>   concern that toolkit only. Accessibility is now Qt's AT-SPI bridge.
> - **Blur:** comes from KDE's `KWindowEffects`, asked for by the C++ shell,
>   with the opaque theme when KWin offers none; Rustphin no longer speaks the
>   background-effect protocol itself (D-010 as amended by D-034). The file
>   clipboard still uses the Wayland data-control protocol from
>   `rustphin-platform`, with an in-app fallback (D-010).
> - **Minimum Rust version:** 1.100 (D-035), not 1.95.
> - **No elevation in the MVP** held for the MVP; acting as administrator was
>   added later through KDE's kio-admin helper (D-027, D-028).
> - Today's constraints and design are in DECISIONS.md, ARCHITECTURE.md,
>   REQUIREMENTS.md and AGENTS.md.

Phase 2 output, 2026-10-12. Each claim is marked **observed** (run or read on this machine today; evidence in VALIDATION.md), **sourced** (read in upstream source or docs), or **assumed**.

### Feasibility stance

**Go, with conditions.**

1. Blur and the file clipboard are owned by Rustphin's platform layer, not by GPUI, and each has a fallback when its Wayland protocol is missing.
2. The visual design does not depend on blurring in-window content behind panels.
3. Directory listing, stat and sort run off the UI thread from the first slice, with the 500k-entry target measured in CI or a repeatable benchmark.
4. The toolkit version is pinned exactly and upgraded deliberately.

### Constraints

| Area | Constraint | Basis |
|---|---|---|
| Platform | Linux, Wayland only; KDE Plasma first (target machine: Plasma 6.7.5) | user decision; observed |
| Language | Rust, MSRV 1.95, edition 2024; installed 1.98.1 | user decision; observed |
| Toolkit | `gpui-kit` 0.7.3 on `gpui-pre` 0.3.9 (states Rust 1.92+). Zed HEAD GPUI pins 1.98.1, so tracking HEAD would break the MSRV | sourced; observed |
| Licence | GPL-3.0-or-later. Dependencies seen so far are Apache-2.0 or MIT/Apache (gpui-kit, wl-clipboard-rs, rayon, wayland-rs), all GPLv3-compatible | sourced; a full licence audit belongs to Release |
| Dolphin source | Reference for behaviour only; reading it makes Rustphin a derived work, which the licence choice already covers | assumed (not legal advice) |
| Team and time | One author plus an AI agent; no deadline. Scope must stay sliceable | assumed |
| Budget | None; no paid services | assumed |
| System integrations present | udisks2 2.11.2 (active), kio-fuse 5.1.1, Baloo 6.30, Breeze icon themes, `ext_data_control_manager_v1`, `ext_background_effect_manager_v1`, `wl_data_device_manager` v3 | observed |
| System integrations absent | `org_kde_kwin_blur_manager` is not advertised by this KWin | observed |

### Proportionate checks

- **Security.** A file manager runs with the user's full file permissions and handles untrusted names and content. Constraints: never execute a file on activation without the same confirmation Dolphin gives for executables and `.desktop` files; treat names as bytes that may not be UTF-8 and may contain control characters; thumbnailers parse untrusted data, so they run out of process or through memory-safe decoders; no elevation in the MVP (no "open as administrator").
- **Data safety.** File operations are the highest-consequence feature. Constraints: delete goes to trash by default; permanent delete, overwrite and cross-device move need explicit confirmation; copy/move never leaves a silently truncated target; undo covers rename, move, copy and trash.
- **Privacy.** No telemetry, no network access by the application itself. Recent locations and palette history stay in local config and can be cleared.
- **Accessibility.** GPUI integrates AccessKit (sourced), but screen-reader behaviour was not tested. Full keyboard operation is a requirement; the command palette supports it. Translucent surfaces need a contrast check and an opaque mode.
- **Data lifecycle.** Rustphin owns only its config, place-group data and palette history under XDG directories. It shares, and must not corrupt, `user-places.xbel` and the freedesktop thumbnail cache.
- **Operations.** A desktop application, no services. Needs structured logs, a crash-safe config write (write-then-rename), and distribution as a source build first (packaging later).

### Place groups and Dolphin's shared places file

Observed in this machine's `~/.local/share/user-places.xbel` (structure only): a flat list of `<bookmark>` elements, each with a KDE `<ID>` and optional `isSystemItem`, `IsHidden`, `OnlyInApp`; devices appear as `<separator>` elements carrying a UDisks `UDI` and `uuid`; there are no `<folder>` elements. Dolphin rewrites this file during normal use (observed: modified during test runs).

Conclusion: the shared file has no place for user-defined groups, and adding unknown structure risks other KDE apps dropping or mangling it. Rustphin therefore reads and writes ordinary places in the shared file and stores group membership and order in its own file, keyed by the bookmark `<ID>`. A place created inside a Rustphin group still appears, ungrouped, in Dolphin and file dialogs. Places whose ID vanishes from the shared file drop out of their group. This confirms D-008 as an assumption to lock in phase 4; whether other apps preserve unknown elements was not tested.

### Directory listing performance

Observed with `spikes/listing-bench` on a 500,000-file directory (XFS, warm cache, 16 threads, release build):

| Step | 1 thread | Parallel (rayon) |
|---|---|---|
| List names and types (`read_dir`) | 63 ms | — |
| Stat every entry | 579 ms | 53–60 ms |
| Natural sort by name | 181 ms | 26–29 ms |

Reading: names for 500k entries arrive in well under 100 ms; the costly part is per-entry metadata, which parallelises about tenfold; a full natural sort is about 30 ms in parallel. The approach this supports: stream names first and show them immediately, fetch metadata lazily (visible rows first, the rest in the background, all of it only when the sort key needs it), sort on a worker pool, and hand the view immutable snapshots. Not measured: cold cache, Btrfs (the home filesystem here), network or FUSE mounts, and UI frame times while results stream in.

### Top risks

| # | Risk | Likelihood | Impact | Response |
|---|---|---|---|---|
| 1 | A file operation loses data (overwrite, interrupted move, bad undo) | Medium | Severe | Mitigate: operation engine in the headless core with property and fault-injection tests against temp directories; trash by default; confirmations; no production use on real data until the engine's gate passes |
| 2 | Toolkit churn: GPUI is pre-1.0 and GPUI-Kit follows its own snapshot | High | Medium | Mitigate: exact version pins; UI-agnostic core (D-002); upgrades as planned work items with the spike re-run as a regression check |
| 3 | Our Wayland code (blur, clipboard, borrowed connection) breaks on a compositor or toolkit update | Medium | Medium | Mitigate: isolate in `rustphin-platform` behind traits; detect protocols at runtime; fall back to an opaque theme and to GPUI's text clipboard; offer the blur change upstream |
| 4 | The frosted-glass design is limited: no in-window backdrop blur, contrast on translucent surfaces | High | Medium | Mitigate: design floating panels as tinted opaque surfaces; define an opaque mode; contrast-check tokens |
| 5 | Scope: Dolphin parity is large for one author | High | Medium | Mitigate: MVP limited to the agreed core workflow; vertical slices; explicit "later" list |
| 6 | Missing network locations and KIO protocols make it unusable as the only file manager | Medium | Medium | Accept for MVP: kio-fuse paths; Dolphin stays installed |
| 7 | Rendering defects in GPUI on Linux (seen: 16 px icons missing while unfocused) and unmeasured scroll frame times | Medium | Low–Medium | Mitigate: reproduce and measure in the first UI slice; report upstream |
| 8 | Accessibility falls short of Dolphin | Medium | Medium | Accept for MVP with keyboard-complete operation required; test with Orca before release |

### Show-stoppers

None known. The three candidates raised before the spike are closed:

- Dragging files out to other apps: works on GPUI-Kit 0.7.3 (observed).
- File clipboard with other apps: works through the data-control protocol outside GPUI (observed).
- Blur: works through `ext-background-effect-v1` outside GPUI (observed on the real desktop with the Zed-HEAD build; request accepted with the GPUI-Kit build).

### Open items carried forward

- Visible blur with the GPUI-Kit build on the real desktop; blur on resize.
- Percent-encoding and non-UTF-8 names in clipboard and drag payloads.
- Frame times for the 500k-row list; cold-cache and Btrfs listing numbers.
- Whether to depend on `wl-clipboard-rs` or implement data-control directly.
- GPUI-Kit components (sidebar, virtual list, command, menu) untried.

### 2026-11-05 — W-076e reverse input traversal and native focus

A current S11 input blocker supersedes the historical no-show-stoppers statement
above for complete keyboard/accessibility acceptance. Named input semantics and
the actual editor track the same FocusHandle. In pinned gpui-pre 0.3.9,
elements/div.rs registers each occurrence; tab_stop.rs keeps both ordered nodes
but maps the shared ID to its final occurrence. Reverse traversal therefore
returns to the preceding occurrence of the same field. This was observed in
batch Replace: Tab reaches Replace with, Shift+Tab leaves it there, and subsequent
typing changes that field instead of Find.

Removing only the semantic wrapper's track_focus temporarily restores reverse
traversal, but a native AT-SPI assertion then fails because Find is not focused.
The original code has been restored. Changing only a cloned handle's public
tab_stop flag has no effect because track_focus clones again; FocusHandle::clone
rebuilds from shared metadata. No per-occurrence tab-registration override was
found in the pinned public API. This is a bounded API/source assessment, not a
proof that every possible application architecture is impossible.

A concrete maintenance candidate is to deduplicate focus IDs in GPUI's
TabStopMap::insert, retaining one ordered position per FocusHandle. A minimal
candidate is to return before inserting an ID already present in by_id. It is a
proposal, not an implemented or verified fix: first-versus-last placement and
metadata updates need review for shared handles, tab groups, disabled controls
and partial frame replay. Required proof is a toolkit regression for repeated
handle registration in both directions, then Rustphin's native focus/Text/range
checks, complete modal traversal, the full gate and large-directory timing.

D-001 locks the exact toolkit and D-010 forbids a GPUI fork. A patched dependency
or toolkit upgrade needs the maintainer's approval and the change-impact loop before
implementation; no registry source, dependency pin, patch section or decision
has been changed. The current acceptance item remains open. Unrelated S11 layout,
fallback and privacy/build checks can continue while that decision is pending.

#### Isolated experiment authorisation (2026-11-05)

The maintainer approved testing the W-076e correction in an isolated toolkit/application
build as a bounded D-001/D-010 exception. Production dependency pins must remain
unchanged, and adopting a patch still requires review. The experiment lives in
ignored target/rust-toolchain/w076e-experiment: a Git archive of 3468898, a copied
gpui-pre 0.3.9, separate build output and explicit provenance hashes. Registry
sources are unchanged. Its application lockfile differs only by replacing that
registry package with the same-version local path package.

The published toolkit's complete lib-test target fails before any correction:
two missing font fixtures, an absent test-only util_macros dependency and a
property-test macro parse failure. This baseline failure is retained rather than
labelled as a passing suite. An experiment-only feature/adapter and explicit
integration-test target exercise the real private focus-map implementation
without building unrelated unavailable unit fixtures; that adapter is not enabled
in the application build. Original unit tests were not disabled or edited.

#### Isolated experiment result (2026-11-05)

The early-return candidate is rejected: it loses cached-child insertion history
and later metadata/group placement. The tested correction instead removes the
previous ordered node when by_id is replaced, then inserts the latest node.
Raw insertion history remains intact. The exact implementation and experiment-only
test adapter are preserved in [W-076e-toolkit.patch](w-076e-toolkit.patch).
This document artifact does not apply a production dependency override.

Seven focused cases pass: distinct stops/wrapping, group ordering, duplicate
forward/reverse traversal, latest disabled metadata, latest group placement,
cached-child partial replay and disabling the sole repeated stop. Untouched and
early-return implementations each fail three of the initial six cases. Deliberate
stop-filter and group-order mutations fail three and two of the final seven;
restored focused tests, formatting and warnings-denied Clippy pass. The isolated
application's full rust-tc doctor passes 416 tests, features, layers, licences,
Rust 1.95 and fuzz-harness checks. Main's fresh doctor also passes 416 tests.

In an isolated KWin/private home, the diagnostic release moves Replace with back
to Find on Shift+Tab while native Find FOCUSED/Text reads alpha2. Pattern → Start
→ Step and reverse reach the expected native-focused fields and retain values.
Inline rename retains native focus, Unicode Text/count, caret offset 2 and the
selection [1,3) = é🦀 in details, icons and compact. All edits were cancelled;
generated names/bytes are preserved. This is field traversal evidence, not a
complete keyboard/modal or Orca pass.

Initial native probes fail because the isolated accessibility daemon's socket
collides with the desktop bus path and its dbus-daemon policy rejects the user.
Successful probes use an experiment-only configuration permitting the current
UID, a unique private socket, a private registry and AT_SPI_BUS_ADDRESS on the
test app/client. Host services/configuration and installed tooling are unchanged.
A Unicode input injection failed; Unicode proof instead reads the generated
Unicode filename. An initial native Unicode assertion targeted the wrong folder
after an appended location; that failed attempt is retained and excluded.

All three 500,000-entry views complete 1,200 scroll frames with zero excluded
gaps. Per-120-frame p95 ranges: details 17.15–21.19 ms, icons 17.19–17.64 ms,
compact 17.00–17.52 ms. Maximum draws are 21.13/9.63/10.46 ms respectively;
startup foreground maxima are 132.50/126.89/274.20 ms. These runs do not pass
R-101; they include startup and enabled accessibility, and no same-environment
unpatched comparison was run. No regression or performance improvement is
attributed to the focus change. The full published toolkit test suite remains
unavailable as described above.

Provenance, failing/passing logs, mutation logs, snapshots and screenshots remain
under ignored target/rust-toolchain/w076e-experiment. The patch dry-run applies
to the pristine registry source without changing it. Application Rust files,
production manifest/lockfile and registry source hashes remain unchanged. The
virtual session is stopped. Adoption, a maintained dependency-source strategy
and a superseding D-001/D-010 decision are not authorised; complete modal checks,
comparative performance assessment and unavailable toolkit suite coverage remain
review considerations. Continue independent S11 tasks with the pinned toolkit.

### 2026-11-06 — W-076i testing unavailable data-control

A connection-specific capability filter supplies the previously unavailable
negative environment without changing Rustphin or the compositor implementation.
The isolated KWin exposes wp_security_context_manager_v1 to the fixture, which
creates a private listening socket and commits test metadata. KWin then hides
restricted globals on connections through that socket. Keep the fixture's close
FD peer alive while using it; no nested context or OS sandbox is created.

Ordinary and restricted wayland-info inventories prove the difference: normal
windowing remains, while both ext and wlr data-control are absent for Rustphin.
The real application consequently selects LocalClipboard and its existing
first-use notice. VALIDATION.md records actual copy/cut/paste/undo/clear and
minimum-window results, with exact byte receipts. Fixture source and its cached
offline build remain under ignored target/rust-toolchain/w076i/context-fixture.
This test context is an acceptance fixture, not a shipping feature.

## Design Brief: Rustphin main window and its surfaces (W-079)

> **Status (2026-11-14): historical.** This brief was the input for the
> W-079 design pass, which adopted [`../DESIGN.md`](../DESIGN.md) on
> 2026-11-08; it is kept as written. Since then D-026 and W-096 made the
> type and rows smaller, and the interface moved from GPUI to Qt 6 and QML
> (D-034, W-114): `theme.rs` and the GPUI toolkit it mentions are gone, the
> colours now live in `crates/rustphin-view/src/colors.rs` and the sizes in
> `metrics.rs`. What the build draws today is in `docs/DESIGN.md` (its
> "Implementation status") and
> [`INFORMATION_ARCHITECTURE.md`](plans.md).

Written 2026-11-08 for the mockup-aligned design pass (W-079). It is the input
for an HTML mockup that the maintainer will produce, and then for the pass itself.
It is read together with:

- [`INFORMATION_ARCHITECTURE.md`](plans.md): what each
  screen contains, in what order, and how the user moves between them;
- [`../DESIGN.md`](../DESIGN.md): the visual system (tokens and component
  rules), adopted by W-079 on 2026-11-08;
- [`../mockup/`](../mockup): the maintainer's HTML mockups of the 34 screens, with
  the changes they make in `00-what-changed.html`;
- [`../mockup.png`](../mockup.png): the original visual reference, 1672 × 941.

`docs/DESIGN.md` stays the record of what the current build implements
(D-017) until W-079 adopts the target. W-079's first step copies the target
`DESIGN.md` over `docs/DESIGN.md`, then changes `theme.rs` to match.

### Decisions taken for this brief

Asked on 2026-11-08; answers by the maintainer.

| Question | Answer |
|---|---|
| Where the documents live | `docs/project/`, with the other project documents |
| Mockup density versus today's tokens | The mockup's roomier density, snapped to the 4-pixel grid |
| Mockup features the app lacks | All four: free space in the status line, a thumbnail in Properties, "Details…" on the error banner, icons and shortcuts in menus |
| Screens the HTML mockup covers | All four groups: main window in the three views; split view and narrow sizes; every dialog; states and opaque mode |

Locked decisions still apply: the theme is dark only (L-009 is later), Wayland
and KDE Plasma only, no blur inside the window (D-017), the toolkit is pinned
(D-001/D-002), place groups live in Rustphin's own configuration (D-008), and
nothing in the design may need a network feature beyond kio-fuse paths.

### Problem

People who live in their file manager move through large folders all day:
they open, compare, copy, rename and clean up. Dolphin does all of it, but
its window is busy with toolbars and panels, its look is generic, and the
quickest way to an action is often a menu hunt. Rustphin already does the
work (it opens 500,000 entries in well under 200 ms), but its window still
reads as a dense prototype: 28-pixel rows, flat controls, text crammed into
the chrome, and states that are correct but plain. The user should feel at
ease in a window they look at for hours, and should never wonder where a
command went.

### Solution

One calm, dark glass window where the files are the brightest thing on
screen. The places panel on the left says where you can go; tabs and an
outlined toolbar say where you are; the list fills the rest. Everything else
appears only when it has something to say: an error banner with its details,
a progress row while something is copying, a status line that counts what is
selected and how much room is left. Every command lives in one searchable
Actions palette and in the right-click menu, each showing its shortcut, so a
newcomer finds it by reading and an expert by typing.

### Experience Principles

1. **The files lead, the chrome follows.** File names are the highest-contrast
   text; chrome is quieter and recessed. If a control competes with the list,
   it moves into Actions.
2. **Room to read over raw density.** 36-pixel rows and 15-pixel names by
   default, because the window is read for hours. Zooming out still reaches
   today's 28-pixel rows for people who want density.
3. **Say it in words, show it once.** Every state, error and question is a
   plain sentence with one clear way forward. Colour always comes with an
   icon, a shape or text. Each command has one label everywhere: in the menu,
   the palette and the tooltip, with the same shortcut.

### Aesthetic Direction

- **Philosophy:** "obsidian glass": a dark, translucent window over the
  compositor-blurred desktop, layered as stacked planes with hairline edges.
  It feels like an instrument (precise, geometric, quiet), not a toy.
- **Tone:** calm, confident, focused. Urgent only when something failed.
- **Reference points:** `docs/mockup.png` above everything else; KDE Plasma's
  Breeze Dark for platform fit; the clarity of Zed and Linear for typography
  and spacing; Dolphin for behaviour.
- **Anti-references:** gradients and soft drop shadows; neon or a rainbow of
  accents; pill buttons and big rounded cards; glassmorphism that blurs
  content inside the window; Windows-style ribbons; dense IDE toolbars full
  of icons.

### Existing Patterns

From `docs/DESIGN.md` and `crates/rustphin-ui/src/theme.rs` (the current
build). The target `DESIGN.md` keeps the system and changes values.

- **Typography:** Inter for names and interface text, JetBrains Mono for
  sizes, dates, paths and counts, Space Grotesk for state headings. Today:
  names 14 px, data 13 px, status 12 px, smallest 11 px.
- **Colours:** obsidian surfaces (`#0B0F17` window), royal-blue selection
  (`#3457D5`), bright accent `#8FA8FF` for focus bars and rings, cyan for live
  activity, emerald for success, salmon `#FF9B9B` on `#3A1A1F` for errors.
  Glass and solid variants of each surface; solid raised surfaces for
  anything floating. Text pairs are contrast-tested in both modes.
- **Spacing:** 4-pixel grid (4, 8, 12, 16, 24, 32).
- **Shape:** one 2-pixel radius everywhere; hairline borders, no shadows
  except the tight accent glow on floating surfaces.
- **Components:** toolbar with Back/Forward/Up, breadcrumb location and the
  labelled Actions button; tab strip; split panes; three views (details,
  icons, compact); places panel with groups and devices; context menu with an
  "Open with" submenu; command palette; dialogs for properties, batch rename,
  conflicts, failures, running programs, empty trash and permanent delete;
  activity lines with progress; trash banner; filter bar; empty, loading and
  hidden-only states; rename field; drag chip; rubber band.
- **Icons:** Lucide through GPUI-Kit for interface icons; the system icon
  theme for file types; thumbnails from the shared freedesktop cache.

### What changes in the target

Measured on `docs/mockup.png` (rows about 39 px apart, name cap height
12 px), then scaled so a row is 36 px:

| Aspect | Today | Target |
|---|---|---|
| Entry rows (details, compact, default zoom) | 28 px, 20 px icons | 36 px, 24 px icons; zoom levels give 28, 32, 36, 44, 60 px |
| Thumbnails | from 32 px icons (icons view) | also in the details and compact views at 24 px, as the reference shows |
| File names and menu items | Inter 14 px | Inter 15 px |
| Data (sizes, dates, type column) | Mono 13 px; type in Inter | Mono 14 px, type column in mono too |
| Toolbar | 44 px, flat 28 px icon buttons | 52 px, outlined 36 px buttons, outlined location field with a folder icon |
| Tab strip | 32 px, only with two or more tabs | 40 px, tabs with icon, label and close button; still only with two or more tabs |
| Places panel | 220 px, 28 px rows | 240 px, 32 px rows, a "Places" title, collapsible Devices and network groups |
| Status line | 28 px, item counts | 32 px, counts and sizes on the left, free space of the volume on the right |
| Activity line | progress 4 px, 160 px wide | progress 6 px, flexible width, counts and speed in mono, outlined Stop |
| Error banner | sentence and dismiss | sentence, outlined "Details…" button, dismiss |
| Context menu | labels only | leading icon, label, shortcut on the right |
| Palette | results with category and shortcut | adds a title row ("Actions" and its shortcut), leading icons, category as a "View › Show hidden files" trail |
| Properties | 440 px, facts and permissions | 480 px, title row with close button, thumbnail header with name and type, location and exact byte size |
| Surfaces | neutral obsidian `#0B0F17` | navy obsidian `#0D1524`, matching the mockup's tint |
| Selection | `#3457D5` | `#2D4CC8`; the current place in the panel uses a subtle blue `#1D2E6A` |

### Component Inventory

| Component | Status | Notes |
|---|---|---|
| Window frame and title | Exists | Drawn by KWin (server-side decoration). The mockup may show it for context; the title reads "<folder> — Rustphin" |
| Tab strip and tab | Modify | 40 px; type-icon, label, close; active tab joins the toolbar surface with a 2 px accent underline; "+" after the last tab |
| Toolbar | Modify | Outlined icon buttons, outlined location field, "Actions ⌄" button with the shortcut beside it |
| Location field | Modify | Folder icon, the path in mono as clickable segments; Ctrl+L turns it into a text field with everything selected |
| Error banner | Modify | Adds "Details…" (outlined, error colour) |
| Error details dialog | New | Lists each entry that failed and why; Copy and Close |
| Column headings | Modify | 32 px, sort arrow beside the active column |
| Entry row (details) | Modify | 36 px, 24 px icon or thumbnail, mono data, "—" for folder sizes |
| Entry cell (icons, compact) | Modify | Same rules at the new sizes |
| Places panel | Modify | Title, current-place fill, collapsible sections with counts |
| Device row | Modify | Name and mount point, 4 px usage bar, free/total in mono, outlined eject button |
| Context menu | Modify | Icons and shortcuts; disabled items dimmed |
| "Open with" submenu | Modify | Application icons |
| Command palette | Modify | Title row, icons, trail-style categories |
| Properties dialog | Modify | Title row, thumbnail header, location and bytes, three permission columns |
| Batch-rename dialog | Modify | New sizes; layout kept |
| Conflict, failure, run, empty-trash and delete dialogs | Modify | New sizes; title, scrolling body, wrapping action row kept |
| Activity line | Modify | Larger progress, mono figures, outlined Stop |
| Result line (with Undo) | Modify | New sizes |
| Status line | Modify | Two zones: selection and folder totals; free space |
| Filter bar | Modify | New sizes |
| Trash banner | Modify | New sizes |
| Empty, loading, hidden-only, unreadable states | Modify | New type sizes; same wording rules |
| Blur-unavailable status | Exists | Unchanged wording |
| Rename field, drag chip, rubber band | Exists | New sizes only |
| Tooltip | Exists | Shows the command's label and shortcut |
| Checkbox, button (primary, outlined, destructive, ghost) | Modify | Outlined buttons gain a visible `border-strong` outline; heights 32 px |

### Key Interactions

- **Selecting:** click selects one; Ctrl and Shift extend; a drag on empty
  space draws the rubber band. The selected row gets the primary fill, light
  text and a 2 px bright bar on its left edge; a focused, unselected row keeps
  only the bar. The status line updates at once: "1 item selected (6.3 MiB)".
- **Right-click:** a solid menu opens at the pointer (at the focused entry from
  the keyboard). The row under the pointer or keyboard cursor takes the
  selection look. Disabled items stay visible, dimmed, and are skipped.
- **Actions palette (Ctrl+Shift+P, or the Actions button):** the window dims;
  the palette appears near the top with its field focused. Typing filters
  actions, places, tabs and recent folders. Up/Down moves the selection, Enter
  runs, Escape closes and returns focus where it was.
- **Copying or moving:** after 300 ms an activity line appears above the
  status line with a sentence, the progress bar, "6 of 12", bytes and speed,
  and Stop. When it ends the line becomes a one-line result with Undo, which
  leaves after 6 seconds unless it reports a problem.
- **Something failed:** a banner appears under the toolbar with the sentence,
  "Details…" and a close button. The list stays as it was. Details opens a
  dialog listing every entry and its reason.
- **A decision is needed** (name conflict, a failed entry, running a program,
  emptying the trash, deleting for good): a dialog with a short title, the
  full question in a scrolling body and a right-aligned action row; every
  button shows its key; the safe choice is the default.
- **Properties (Alt+Enter):** a dialog with the thumbnail, facts and
  permissions. Ticking a box enables Apply; Apply can be undone.
- **Filtering (Ctrl+I or /):** a bar opens above the status line; the list
  narrows as you type; Escape clears and closes.
- **Hover:** rows, places, tabs, menu items and buttons show the hover fill.
  Nothing is reachable only by hover.
- **Glass and opaque:** when the compositor offers blur, the window is glass;
  when it does not, or the user turns it off, surfaces are solid and a status
  line says why (only when blur is unavailable, not when switched off).

### Responsive Behavior

A desktop window, not a web page: the breakpoints are pane widths and window
sizes. The minimum window is 480 × 320; the default is 960 × 640; the mockup's
window is about 1060 × 770 at the target sizes.

| Pane width | What changes |
|---|---|
| ≥ 820 px | All columns: name, size (96 px), modified (168 px), type (160 px) |
| 600–819 px | Type column hidden |
| 360–599 px | Modified column hidden |
| < 360 px | Size column hidden; the name keeps the width |
| < 400 px | Forward and Up leave the toolbar (still in Actions and on their keys); "Actions" becomes an icon button with a tooltip |
| < 300 px | Back leaves the toolbar too |

- **Split view:** two equal panes with a 1 px divider; each pane applies the
  table above on its own width. The pane that takes keyboard input has a 2 px
  bright line along its top.
- **Places panel:** 240 px; F9 hides it. The window does not hide it by itself.
- **Location:** at narrow widths the leading folders collapse into "…" and the
  last folders stay visible.
- **Dialogs** keep at least 16 px from every window edge, keep their title and
  action row visible at 480 × 320, and scroll the body between them. Action
  rows wrap and stay right-aligned.
- **Status and activity lines** truncate their sentence before their figures
  and buttons; the free-space zone leaves first when space runs out.

### Accessibility Requirements

- **Contrast:** all text at least 4.5:1 (WCAG AA) on every surface it can sit
  on, in the opaque theme and in the glass theme over a white window; icons,
  focus indicators, the usage bar and the progress bar at least 3:1. The target
  token set was checked with a script on 2026-11-08: the lowest text pair is
  muted text on bare window glass over white, 4.92:1. W-079 adds every new pair
  to the tests in `theme.rs`.
- **Never colour alone:** selection has a bar, sorting an arrow, errors an icon
  and words, disabled items are skipped and say so to assistive technology,
  usage bars have numbers beside them.
- **Keyboard:** every command has a key or a palette entry (R-004, `KEYBOARD.md`);
  focus is always visible (bright bar on rows, ring on fields and buttons); a
  dialog traps focus until closed and returns it where it was.
- **Assistive technology:** names and roles through AccessKit as today
  (W-074): rows, places, tabs, menus, palette, dialogs and fields. No Orca
  pass is required (D-023).
- **Sizes:** nothing below 11 px; click targets at least 28 px tall, 32 px for
  buttons. Every icon-only button has a tooltip with its label and key.
- **Motion:** no animation is needed to understand anything; transitions, if
  any, are under 150 ms.

### The HTML mockup

What the maintainer's mockup should contain so W-079 can follow it:

- One page per screen listed in `INFORMATION_ARCHITECTURE.md` (section
  "Screens for the mockup"), or one page with a switcher; each at the sizes
  given there.
- Colours, sizes, spacing and type taken from the target `DESIGN.md` tokens,
  ideally as CSS custom properties named after them, so values can be compared
  one to one with `theme.rs`.
- Generated, realistic data (folder and file names, sizes, dates in
  `YYYY-MM-DD HH:MM`), never real personal files; the user name in paths is
  `alex` as in the reference.
- The glass version over a photograph (as in the reference) and the opaque
  version on its own.
- Fonts: Inter, JetBrains Mono, Space Grotesk; icons: Lucide.
- Anything it adds or changes from the target `DESIGN.md` is noted, so W-079
  can update the document before the code.

### Out of Scope

- A light theme or following the system colour scheme (L-009).
- Features not in the MVP: search, terminal panel, information panel,
  service menus, version-control overlays, tags and ratings, archives, quick
  preview, Miller columns (L-001 to L-014).
- The window title bar, which belongs to KWin.
- Network browsing: the reference's "Network (2)" is a place group holding
  network bookmarks that open through kio-fuse; there is no network
  neighbourhood view.
- Blur of anything inside the window, and custom shadows other than the
  floating-surface glow.
- Changing keyboard shortcuts, operation behaviour or wording rules, except
  where this brief says so (free space, Details, menu icons and shortcuts,
  thumbnails in Properties and in the list).
- Animations and transitions beyond simple state changes.

## Information Architecture: Rustphin (W-079)

Written 2026-11-08 from [`DESIGN_BRIEF.md`](plans.md) for the W-079
design pass; brought in line with the Qt 6 and QML interface as built
(`crates/rustphin/qml/`, W-114 onwards) on 2026-11-14. Since W-173i (2026-11-21) the interface is RUNE
(`crates/rustphin/src/`), built to the same structure. The visual rules are
in [`../DESIGN.md`](../DESIGN.md); the screens are drawn in
[`../mockup/`](../mockup); keys are in [`KEYBOARD.md`](../keyboard.md) and,
for the build, in `crates/rustphin-view/src/commands.rs`.

Rustphin is a desktop application, not a web site: its "pages" are windows
made of regions, plus the surfaces that float over them. Where the skill's
template asks for URLs, this document uses locations (the paths and addresses
the location field shows) and command names.

### Site Map

One Rustphin per session (W-110, D-031): it owns `org.rustphin.Rustphin` and
can keep running with no window. Each window holds tabs, each tab one pane or
two side by side. A later launch, or another application asking for a folder,
opens a tab or a window as Settings, General says.

- **Window** (`Main.qml`), titled "<folder name> — Rustphin"
  - **Title bar** (`TitleBar.qml`): logo, title, Minimise, Maximise or
    Restore, Close window
  - **Toolbar** (`Toolbar.qml`; items and order from Settings, Toolbar)
    - Act as administrator
    - Back · Forward · Up one folder · Reload
    - Location field (crumbs; Ctrl+L, Alt+D or F6 edits it as text)
    - New › *New menu* · Open terminal here
    - View › *View menu* · Split view · Show hidden files · Filter by name
    - any palette command added in Settings
    - Command palette (opens the palette) and Settings (opens Settings), two
      icon buttons, Settings last (W-154, W-156)
  - **Administrator bar** (only while acting as administrator), with "Stop
    acting as administrator"
  - **Body**
    - **Places panel** (`PlacesPanel.qml`; F9 shows or hides it)
      - Title "Places" with New group
      - Places: Home, Desktop, Documents, Downloads, Pictures, Music, Videos,
        Trash, and any added folder (shared with KDE in `user-places.xbel`)
      - Place groups (Rustphin's own, D-008), each foldable, with a count when
        folded; a group may hold network bookmarks (`sftp://`, `smb://`…)
      - Remote: network bookmarks outside any group, foldable
      - Devices: a card per mounted or unmounted volume (name, used and
        total, usage bar, filesystem and traits, percent used), foldable
        → *Drive menu*
      - Hidden places (only when listed)
      - → *Places menu*
    - **Tab strip** (`TabStrip.qml`, always shown): one tab per location,
      reorderable by dragging; "+" adds one
    - **Pane** (`Pane.qml`; one, or two side by side in split view)
      - Re-read banner (a folder that failed to re-read keeps its listing)
      - Trash banner (while a trash is shown) → *Trash actions menu*
      - Path bar (split view only)
      - Column headings (details view only): Name, then the columns chosen in Settings (default Type, Size, Modified)
      - Entry list in one of three views: Icons, Compact, Details
      - States in place of the list: Loading…, This folder is empty, This
        folder has only hidden items, Nothing matches "…", a folder that
        cannot be opened
      - Filter bar (Ctrl+I or /)
      - Status line: selection · folder totals · free space
      - → *Context menu*
  - **Window lines** (`NoticeBar.qml`, only while there is something to say)
    - Activity line while an operation runs, with Details (→ *Transfer
      dialog*) and Stop
    - Notice line after one ends (Undo, Details → *Problems dialog*) or while
      "Connecting to <address>…"
- **Floating surfaces** (solid; the palette and dialogs over a dimmed window)
  - Actions palette (Ctrl+Shift+P)
  - Context menu (`JsonMenu.qml`) → Open with ›, Extract ›, Compress ›
  - New menu, Trash actions menu, Places menu (→ Move to group ›), Drive menu
  - View menu (`ViewMenu.qml`): modes and size
  - Tooltips
  - Dialogs
    - Settings (Ctrl+Shift+,), with a search of its pages (Ctrl+F): Rustphin
      (General, Appearance), Browsing (Views, Toolbar, Places), Behaviour
      (Confirmations, Shortcuts), and About apart at the foot
    - Properties (Alt+Enter)
    - Batch rename (F2 with two or more selected)
    - Compress to…
    - Extract to… (the desktop's folder dialog, starting in the folder shown)
    - Questions (`QuestionDialog.qml`): name conflict, failed entry, archive
      password (and wrong password), Run "…"?, Move to the
      trash? (when Settings asks), Delete for good?, Empty the trash?, Close
      the window? (several tabs, when Settings asks)
    - Problems (what an operation left out, and why)
    - Transfers (every running operation: progress, speed, time remaining,
      the current entry, a speed graph, Stop)

### Navigation Model

- **Primary navigation:** the places panel (where you can go) and the location
  field (where you are). Back, Forward and Up move through the pane's history.
  Double-click or Enter opens a folder in the same pane (a single click when
  Settings or KDE says so); the middle button opens it in a new tab.
- **Secondary navigation:** tabs (several locations in one window) and split
  view (two locations side by side, F3). A tab remembers each pane's history
  and its split; a folder's view can be remembered per folder (Settings,
  Views). Tab moves the keyboard between the views and the places panel.
- **Utility navigation:** the Actions palette is the index of everything:
  every command, every place, every open tab and recent folders, searchable
  by name. The context menu offers what applies to the selection, or paste
  and new entries on empty space. There is no menu bar. Settings is a window
  of its own, kept above the window that opened it (Ctrl+Shift+, or
  "Workspace: Settings…"); the view mode, hidden files,
  folders first and zoom are also commands, the View menu and toolbar
  toggles.
- **Mobile navigation:** not applicable (desktop only). The narrow-window
  equivalents are in "Responsive behaviour" below.

Depth: a location is one step away from the places panel or the palette, and
every command is at most two steps away (palette → command, or right-click →
item). R-106 requires this.

### Content Hierarchy

#### Main window (the view where people spend almost all their time)

1. **Entry names**: the reason the window exists; highest contrast.
2. **Selection and focus**: which entries an action will apply to (fill,
   bar and outline).
3. **Where am I**: the location field, the active tab, the current place in
   the panel, and the window title, all saying the same thing.
4. **Entry data**: size, modified date, type, muted, aligned in columns.
5. **What is happening**: the re-read banner (above the list, because it
   changes what the user does next), the activity and notice lines (at the
   bottom, because they run on their own).
6. **Status line**: counts, sizes, free space; read only when wanted.
7. **Chrome**: navigation buttons and Actions; quiet until used.

#### Places panel

1. The current place (selection fill and royal-blue edge).
2. Places and groups, in the user's order.
3. Remote places and devices, with usage figures.
4. Section titles, in small capitals, quieter than the rows.

#### Actions palette

1. The search field (focused on open).
2. The selected result: icon, name, trail ("View › Show hidden files"), key.
3. Other results, at most seven visible.
4. A status line when nothing matches or history needs attention.

#### Context menu

Groups, separated by hairlines, in this order (Dolphin's order):

1. Open, Open with ›
2. Cut, Copy, Paste, Copy location, Duplicate here
3. Rename, Move to trash (Restore in the trash), Delete…
4. Extract › (archives) and Compress › (anything but one archive), not in the
   trash or as administrator
5. Properties

On empty space: Paste, New folder, New file. The trash's own actions (Restore,
Empty trash…, other volumes' trashes) are on the trash banner's menu.

#### Drive menu (W-148)

On a drive card in the places panel (right-click, Menu key, Shift+F10), in
groups separated by hairlines:

1. Open, Open in new tab (an unmounted drive is mounted first)
2. Mount (not mounted) or Unmount (mounted); Safely remove (removable or
   power-off capable drives). Neither Unmount nor Safely remove for the
   volumes the system and the home folder run from.
3. Copy location (mounted)
4. Properties (W-153)

#### Drive Properties dialog (W-153)

1. Title row: "<name> — Properties", close.
2. Header: drive icon, name, filesystem and traits.
3. A ring of used and free space with its legend (Used, Free, Total), or the
   sentence saying why there is none.
4. Facts: mounted at, size when not mounted, device, filesystem, UUID,
   access, encrypted, drive, kind, connection, removable (only those known).
5. Action row: Close (Esc).

#### Properties dialog

1. Title row: "<name> — Properties", close.
2. Header: thumbnail (or type icon), name, type.
3. Facts: location, size (with exact bytes), modified, accessed, created, a
   link's target.
4. Permissions: the mode in words and octal, then Owner, Group, Others, each
   Read, Write, Execute.
5. Action row: Close (Esc), Apply (Enter).

#### Dialogs that ask a question

1. A short title that is the question or the fact ("Delete for good?").
2. The sentence, the facts and the names it is about.
3. The action row: the safe choice is the default; each button shows its key.

#### Problems dialog

1. Title: what the operation was, then "what was left out".
2. One row per entry left out: its path and the reason in words.
3. Close.

#### Transfer dialog

1. Title: "Running operations".
2. One card per operation, oldest first: what it is doing and its Stop; its
   progress bar; items and bytes done, speed and time remaining; the entry
   being worked on now; the speed over the last minute.
3. Close. The dialog also closes by itself when the last operation ends.

#### Settings

1. The page list on the left, the current page filled.
2. The page's title and one sentence.
3. Groups of settings, each a row with its label and control; hints under
   them.
4. "Changes apply at once." and Reset to defaults, on pages with settings.

### User Flows

#### Open a folder and find a file

1. User opens Rustphin; the window shows the last tabs, the home folder or a
   chosen folder (Settings, General).
2. User clicks a place, types a path after Ctrl+L, or picks a recent folder in
   the palette.
   - If the location does not exist or cannot be read → the list area says so
     in place, with Back or Up and Home folder.
   - If it is a remote address → "Connecting to <address>…", then the folder,
     or a notice saying what to do (for example install kio-fuse).
3. The entries appear (Loading… shows until the first entries arrive).
4. User types to jump to a name, or Ctrl+I to filter.
5. User opens the file with Enter or a double-click.
   - If it is an executable or a `.desktop` file → *Run "…"?* (unless
     Settings, Confirmations says otherwise).

#### Act on files

1. User selects one or more entries (click, Ctrl/Shift-click, rubber band,
   keyboard).
2. The status line shows "N items selected (size)".
3. User right-clicks, presses Shift+F10 or the Menu key, uses a key, or
   searches the palette.
4. User picks the action.
   - Rename one → the name becomes a field with the stem selected.
   - Rename several → *Batch rename* with a live preview.
   - Move to trash → done at once (or after *Move to the trash?*); the
     notice line offers Undo.
   - Delete… → *Delete for good?*
   - Extract or Compress → done with the name shown, or *Compress to…* /
     *Extract to…*.
   - Properties → *Properties*.

#### Copy or move between two folders

1. User presses F3 for split view and opens the destination in the other pane.
2. User drags the selection across, or uses Copy/Cut and Paste, or Shift+F5 /
   Shift+F6 (copy or move to the other view).
   - Drop without a modifier → a menu where it landed: Move here, Copy here, Cancel (W-213)
3. After 300 ms the activity line shows progress, counts, speed, the time
   remaining, Details and Stop.
   - Details, or "Files: Show running operations" in the palette →
     *Transfer dialog*: every running operation on its own card, each with
     its own Stop.
4. A name already exists → *Name conflict* (Skip, Replace or Merge, Keep both,
   "Do the same for all other conflicts").
5. An entry fails → *Failed entry* (Skip, Try again, Stop).
6. The notice line says what was done, with Undo.
   - Some entries were left out → the notice offers Details, or "Files: Show
     what the last operation left out" in the palette → *Problems*.

#### Clean up the trash

1. User opens Trash from the places panel or the palette.
2. The trash banner says items stay until the trash is emptied and offers
   "Trash actions".
3. User restores a selection (context menu or banner menu), or chooses
   Empty trash… → *Empty the trash?*

#### Use a removable drive

1. A drive appears under Devices when plugged in, with its usage.
2. User clicks it: it mounts and opens.
3. User right-clicks it (or presses the Menu key or Shift+F10 on it) and
   chooses Unmount or Safely remove: it unmounts
   (and a removable drive powers off) and the card updates.
   - If it is busy → a notice names the problem.

#### Find any command

1. User presses Ctrl+Shift+P or clicks the Command palette button.
2. User types part of a name ("hidden", "split", "trash").
3. The best result is selected; Enter runs it; the key is shown so the user
   learns it.

#### Change a setting

1. User presses Ctrl+Shift+, or runs "Workspace: Settings…".
2. User picks a page (or Up and Down in the list) and changes a control; the
   change applies at once.
3. Escape or Close returns to the files.

### Naming Conventions

Pick one word and use it everywhere: menu, palette, tooltip, notices.

| Concept | Label in UI | Notes |
|---|---|---|
| A file or folder in the list | entry; "item" in counts | "3 items", never "3 files" when folders may be included |
| Folder | folder | Never "directory" |
| The panel on the left | Places | Dolphin's word; the title of the panel |
| A user-made section in Places | group | "New group", "Move selected place to next group" |
| A volume | device or drive; the section is "Devices" | Its name, "used / total", "NN% used", its filesystem |
| Removing a device | Unmount, or Safely remove for removable or power-off capable drives | Drive menu only (no key) |
| Sending to the trash | Move to trash | Undoable |
| Deleting without the trash | Delete… / "Delete for good?" | Always asks; cannot be undone |
| The trash | Trash | Capital T only as a place name and title |
| The command palette | Command palette | The toolbar button (W-154, before it "Actions"); the palette itself has no title row |
| Searching names in the current folder | Filter | "Filter by name"; not "Search" (search is L-001) |
| Files starting with a dot | hidden files | "Show hidden files" |
| Two panes | split view | "Toggle split view" |
| A copy, move, rename, trash, delete, extract or compress in progress | operation | Activity and notice lines |
| Undoing the last operation | Undo | "Undo (Ctrl+Z)" on the notice line |
| Several renames at once | batch rename | |
| Network folder | remote folder; network bookmark in Places | Addresses shown without passwords |
| Command names | "Category: Verb object" in `commands.rs`; the palette shows the name and the category as a trail | Categories: Navigation, View, Files, Trash, Selection, Workspace, Places |
| Ellipsis | "…" only when the command asks something before acting | "Delete…", "Empty trash…", "Compress to…"; not "Properties…" |
| Capitalisation | Sentence case everywhere | The reference's "Move to Trash" and "Rename…" become "Move to trash" and "Rename" |

### Component Reuse Map

| Component | Used on | Behaviour differences |
|---|---|---|
| Solid floating surface (raised, `border-strong` outline) | Palette, context menu and its submenus, New, trash and places menus, View menu, all dialogs | Menus open at the pointer or under their button; the palette under the toolbar; dialogs centred over the scrim |
| Selection look (neutral `selection` fill, light text, 2 px royal-blue edge) | Entry rows and cells, the current place, palette results, the current Settings page, dialog segments | The edge is on the leading side (segments: along the bottom); menus use the hover fill instead (D-038) |
| Focus outline | Rows (1 px `primary-bright` outline, with the `current` fill when not selected), places rows (outline), fields and buttons (2 px ring) | |
| Icon button | Title bar, toolbar, tab close and "+", New group, dismiss, Stop, Settings steppers and lists | Toggles show the subtle fill when on |
| Outlined button | Trash actions, Undo, Details, state actions, Stop acting as administrator, dialog secondary buttons | |
| Default button | Default action of a dialog (Apply, Rename, Compress, a question's default) | Destructive defaults use the error colours |
| Window line (icon, sentence, actions, dismiss) | Activity line, notice line | A problem uses the error surface |
| Progress or usage bar | Activity line, transfer cards, drives in the places panel | Both `progress` (lightened royal blue) on `track`: activity 6 px; a drive's bar 4 px (or its ring, in the rings style), `error` from 90 % used with "Almost full" in words (D-039, W-159) |
| Scrolling dialog body | Every dialog | |
| State block (icon, heading, reason, actions) | Empty, loading, hidden-only, filter-empty, unreadable folder | |
| Text field | Location (editing), filter, palette search, rename field, batch-rename rules, Compress name, group names, Settings fields | The rename field sits inside a row |
| Section heading with chevron and count | Places groups, Remote, Devices | Folded headings show "(n)" |

### Content Growth Plan

- **Entries:** folders can hold 500,000 entries or more. The list is
  virtualised, never paginated; sorting, filtering and type-to-jump scale with
  it; the status line gives totals. Counts use grouped digits ("500,000 items").
- **Places and groups:** grow with the user; groups fold, and a folded group
  shows its count. The panel scrolls.
- **Devices:** a handful; listed in the order the system reports.
- **Tabs:** shrink evenly from 160 to 96 px, then the strip scrolls and keeps
  the active tab in view; the last six closed tabs can be reopened
  (Ctrl+Shift+T).
- **Recent folders and palette history:** bounded, local, clearable from the
  palette (R-108).
- **Operations:** several may run at once; the activity line shows the
  oldest with "(and N more)", and the transfer dialog shows them all.
- **Problems:** an operation that left many entries out lists them all in
  the problems dialog, which scrolls; the notice stays one line.

### URL Strategy

Locations are what the location field shows and accepts:

- **Local paths:** absolute (`/home/alex/Pictures`), with `~` expanded. Names
  are bytes: a name that is not valid UTF-8 is shown with replacement
  characters but opened by its real bytes (the interface passes folders to
  QML as `file:` URIs, W-132).
- **Trash:** each volume's trash is a location; the home trash is the
  "Trash" place.
- **Remote:** `sftp://`, `smb://`, `fish://`, `ftp://`, `webdav://`, `nfs://`
  and other KIO addresses open through kio-fuse; the field and tabs keep the
  address, never the password. A malformed `scheme://` address is refused.
- **Commands:** `commands.rs` names each command by a stable id
  (`toggle-hidden`) and a label "Category: Verb object"; the palette shows the
  same category in the trail, and the toolbar saves commands by id.
- **Session:** tabs, their panes, locations and splits are restored at the
  next start when Settings, General says so.

### Responsive behaviour

Breakpoints are per pane or window width:

- Columns leave in the order Type (below 820 px), Modified (600 px), Size
  (360 px); the name always stays.
- Items leave the toolbar from the right end inwards; they stay in the
  palette and on their keys. The location field and the Command palette
  button always stay.
- The location shows at most four crumbs (fewer in narrower windows) and
  collapses the leading ones into "…".
- Tabs shrink, then scroll; below 128 px only the active tab and the hovered
  one show a close button.
- Dialogs keep their title and action row visible and scroll the body.
- The status line drops the free space below 600 px, and below 440 px shows
  only the selection while there is one.
- The window cannot be made smaller than 480 × 320 px.

### Screens for the mockup

The W-079 mockup list. Each screen at the size given, in the glass theme over
a photograph unless it says opaque. Data is generated: user `alex`, folders
and files like the reference's. Screens 1–34 were drawn for W-079; 35 (the
top bar redesign, W-096), 36 (Settings, W-106) and 37 (Compress to…, W-111)
were added later. Several screens show what the build has since changed:
the tab strip is always shown (5), the error banner has no Details… and
problems are listed from the notice line (1, 23), and no blur status line is
drawn (33); [`../DESIGN.md`](../DESIGN.md) says what is built.

#### Main window, all three views (1280 × 800)

1. **Details view, the reference scene:** three tabs (Home, Pictures,
   Downloads), Pictures active; error banner "Couldn't copy “IMG_4821.jpg”:
   Permission denied." with Details…; places with Pictures current, Devices
   open (System, Data with eject), a folded "Network (2)" group; twelve entries
   with thumbnails, IMG_4821.jpg selected; context menu open on it; activity
   line copying 12 items; status line with selection, totals and free space.
2. **Icons view:** same folder, no menu, two entries selected, one hovered,
   a rubber band in progress.
3. **Compact view:** a folder of mixed documents, one entry focused but not
   selected, one cut (half opacity), one symbolic link (italic).
4. **Actions palette open** over the details view, query "hid", the first
   result selected.
5. **Single tab:** the result line "Moved 3 items to “Archive”." with Undo.
6. **Filter bar open** with "img", status "5 of 12 items match “img”".
7. **Renaming in place:** the rename field on a row, stem selected.
8. **Dragging:** three items over a folder that shows the hover fill.

#### Split view and narrow sizes

9. **Split view (1280 × 800):** Pictures left, `/data/Backup` right, right pane
   active, copying from left to right.
10. **Default window (960 × 640),** details view.
11. **Narrow pane (split at 960 × 640):** each pane about 360 px: Type and
    Modified columns gone, a shorter toolbar.
12. **Minimum window (480 × 320):** places hidden, one pane, Size column only,
    Actions as an icon button; then the same with a dialog open.

#### Every dialog (1280 × 800, over the dimmed window)

13. Properties of a picture (the reference); Apply enabled after ticking a box.
14. Properties of a folder while "Calculating size…".
15. Batch rename: Replace mode with a preview of five names, one problem line.
16. Batch rename: Pattern mode ("Holiday ###"), Rename disabled because nothing
    would change.
17. Name conflict for a file (Skip, Replace, Keep both, "Do the same for all").
18. Failed entry (Skip, Try again, Stop).
19. The drop menu (Move here, Copy here, Cancel) after a drop.
20. Run this file? for an executable (Cancel, Open, Run).
21. Empty the trash? with its count.
22. Delete for good? for three items.
23. Error details: 2 of 12 entries failed, each with its reason (built as the
    problems dialog).

#### States and opaque mode

24. Loading… (a large folder still listing).
25. This folder is empty.
26. This folder has only hidden items, with "Show hidden".
27. Nothing matches the filter, with "Clear filter".
28. Could not open this folder (permission denied).
29. Trash shown: trash banner with "Trash actions" open.
30. Devices could not be listed (note in the places panel).
31. Places empty: "No places yet…" hint.
32. Connecting to `sftp://alex@nas.local/photos`…
33. **Opaque theme:** screen 1 again with solid surfaces.
34. **Opaque theme at the minimum window** with a dialog.

#### Later screens

35. **Top bar redesign (W-096):** the window's own title bar, one toolbar
    across the window, the tab strip over the panes, path bars in split view,
    the administrator bar.
36. **Settings (W-106):** one scene per page and a narrow window.
37. **Compress to… (W-111).**

## Plan: moving the UI from GPUI to Qt 6 and QML (W-114)

Requested by the maintainer on 2026-11-13. This plan proposes how, and on what
evidence, Rustphin's interface would move from GPUI (through GPUI-Kit) to
Qt 6 Quick with QML. Nothing here is decided: switching toolkits reverses
a locked decision (D-001) and needs the maintainer's approval and a superseding
record. The plan asks for that approval in two steps: first for a
measured spike, then, on its results, for the switch itself.

**Approved 2026-11-13:** decisions A–D as recommended (D-033). E follows the spike's numbers.

> **Status (2026-11-14): done; this plan is kept as history.** cxx-qt 0.10
> was chosen (D-034) and the switch shipped in W-114i on 2026-11-14, after
> W-114a–h, at the maintainer's request and without the planned week of
> daily use first; the last GPUI version is commit 72ccb06. The Qt quality
> pass followed (W-116: `qmllint` with the BestPractices plugin and
> `qmlformat` in `rust-tc doctor`, scenarios replayed). The current design is
> in ARCHITECTURE.md, DECISIONS.md (D-034, D-035), DESIGN.md and AGENTS.md.
> How the result differs from this plan:
>
> - **Crates:** `rustphin-core` → `rustphin-platform` → `rustphin-view` →
>   `rustphin`. There is no `rustphin-ui` and no `rustphin-qt`: the Qt
>   interface was built as `rustphin-qt` beside the GPUI app and renamed
>   `rustphin` at the switch, when `rustphin-ui` was deleted. The binary crate
>   holds the QML (`crates/rustphin/qml`), the cxx-qt objects
>   (`crates/rustphin/src`, each bridge alone in a `*_bridge.rs` file) and a
>   small C++ shell (`crates/rustphin/cpp`) that owns the QML engine and asks
>   `KWindowEffects` for blur.
> - **Tokens:** the QML singleton is `Tokens`, fed from
>   `rustphin_view::colors` and `metrics` (`crates/rustphin/src/tokens.rs`),
>   not `Theme` from `theme.rs`.
> - **More moved to `rustphin-view` than planned:** besides the lists here,
>   the command and key table (`commands`, W-123), each pane's arrival logic
>   (`pane_state`, W-122), the operations' sequencing (`operation_board`,
>   W-124), the selection actions (`selection_actions`, W-126), the places
>   panel (`places_panel`, W-127), menus' shared holder (`menu::OpenMenu`,
>   W-131) and the tabs of split panes (`workspace`, W-130).
> - **Platform:** the GPUI-only modules (blur, blur watch, activation, font
>   pre-read) were removed; the data-control file clipboard stayed, since
>   Qt's clipboard cannot exchange file lists with other applications either.
> - **Layers:** `rust-tc layers` forbids Qt and cxx below the interface crate
>   and GPUI everywhere; `deny.toml` bans `gpui-kit` and `gpui-pre`. The
>   minimum Rust version is now 1.100 (D-035), not 1.95.
> - **Open after the switch:** KWin's window menu on the title bar is not
>   offered (needs private Qt Wayland API); some Settings choices are saved
>   but not applied (SETTINGS_PLAN.md status); UI_SCENARIOS.md lists what has
>   been replayed on Qt.

### Spike results (W-114a, 2026-11-13)

Two throwaway spikes in `spikes/qt-cxx` (cxx-qt 0.10) and `spikes/qt-bridge`
(QtBridge 0.4.1) show a details list over `rustphin-core`. Both were
measured in an isolated KWin session at 60 Hz, release builds, on the
500,000-entry benchmark folder (`rust-tc bench-listing`: core alone 48 ms
to first entries, re-sorts 56–91 ms). Rustphin on GPUI was measured in
the same session for reference.

| # | Criterion | cxx-qt | QtBridge | GPUI today | Verdict |
|---|---|---|---|---|---|
| 1 | First entries ≤ 200 ms (folder opened in a running window) | 7–13 ms (4 reopens); 148–203 ms when it is the window's first frame | 52–90 ms at start | 59–78 ms (W-073g) | pass |
| 1 | Re-sort shown ≤ 500 ms, details loaded | 75–115 ms | 156–248 ms | 92.7 ms (W-078) | pass |
| 2 | Scrolling, ≤ 5% dropped frames | 2 of 1,200 (0.17%) | 2 of 1,200 (0.17%) | 0–0.25% (W-085) | pass |
| 3 | Launch to first frame < 1 s | 0.31–0.44 s | 0.65 s | about 9.9 s to first entries in the same session (3.2 s reading 9,018 font files, 5.9 s warming font caches) | pass |
| 4 | Own memory (RssAnon) | 59 MB with a small folder; 59 MB after the window closed with the QML engine kept; 7.5 MB as a windowless process; 78 MB with 500,000 entries | 116–187 MB with 500,000 entries | 41 MB after closing (W-110e), 11.6 MB windowless, 73 MB with 500,000 entries | pass if the window and QML engine are released when the last window closes |
| 5 | Blur on the real desktop, opaque without it | translucency works; KWin reports no blur effect in an isolated session; **on the maintainer's desktop blur works** (the maintainer, 2026-11-13) | not reachable (C++ API) | — | pass |
| 6 | Drag to Dolphin; clipboard both ways | drag: Dolphin offered Copy Here and copied the file; copy → Dolphin's "Paste One File"; Dolphin's copy read back as the path | not reachable (C++ API) | Rustphin's own protocol code (D-010) | pass with Dolphin; a non-KDE application not tried |
| 7 | Rows named and selected over AT-SPI | list items by name, "selected" state | — | W-074 | pass |
| 8 | Licences and Rust 1.95 | deny.toml licences ok; builds with 1.95.0 | — | — | pass (inside `rust-tc doctor` from W-114c) |
| 9 | Which bridge | everything above, model rows made on demand, C++ helpers for KDE | every row stored as a Rust value (memory 1.5–2.4×, re-sorts 2×); no C++ reach; QML errors go to the journal and the program exits 0 silently; needs `qmake` on the PATH (Qt 5's here) | — | **cxx-qt** |

**Also found:** reloading the 500,000-entry folder grows memory by about
25 MB each time, in today's Rustphin (73 → 211 MB after six reloads) as in
the spike. The growth is in the core or the allocator, not in Qt: W-115.

**Not measured:** a true cold start with emptied disk caches (the numbers
above are warm); KWin's focus from a launcher token; icons and thumbnails
in the delegates (the spike draws a coloured square).

**Recommendation for E:** switch, with cxx-qt. Criteria 1–4 and 6–9 pass,
startup is more than ten times faster, and the file exchange with Dolphin
works with no protocol code of ours. Blur (5) was confirmed on the maintainer's desktop afterwards ("Blur is fine
with KWin").

### Short answer

Yes, the switch would improve Rustphin, but mainly through maturity and
KDE integration, not through raw speed. The speed targets are already met
on GPUI. What Qt would fix are the problems that keep coming back because
GPUI is a young toolkit that was never built for the KDE desktop.

### What would improve

Each point names the open item or workaround it would remove.

- **Starting from cold.** Plasma already keeps Qt in memory, and Qt finds
  fonts through fontconfig's cache. GPUI scans every font file itself;
  even read in parallel (W-109) a cold start takes about 3 seconds. Qt
  should remove most of that, and background mode (W-110) would matter
  less.
- **Blur.** KDE's own `KWindowEffects` blurs a Qt window through KWin's
  blur protocol. Today `rustphin-platform` borrows GPUI's Wayland
  connection with `unsafe` code to do the same (D-010).
- **Clipboard and drag-and-drop with other applications.** Qt exchanges
  files through `text/uri-list` the way Dolphin does. GPUI's clipboard
  cannot carry files, so Rustphin implements its own (D-010). Dragging
  out to applications other than KDE's is still unproved (R-010).
- **Window focus on launch.** Qt handles `xdg_activation_v1` tokens
  itself. W-110d had to add this by hand.
- **Text fields, focus and accessibility.** Qt's AT-SPI support and text
  input are mature. Reverse focus traversal is blocked by a defect in the
  pinned toolkit (W-076e). Single-letter dialog keys typed inside fields
  (W-111e) and the offset focus ring are other GPUI-specific problems.
- **Fonts.** Qt applies a variable font's weight axis. With GPUI the app
  has to bundle static faces (W-088).
- **A stable, documented toolkit.** Qt 6 has long-term releases and a
  documented API. GPUI-Kit is pre-1.0 and pinned exactly, and its API
  differs from Zed's own GPUI. Many entries in AGENTS.md "Known gotchas"
  only exist because of GPUI (re-entrant entity panics, opaque root
  background, theme tokens not reaching components, input sizing).
- **KDE's own pieces when wanted.** A file dialog that opens in a chosen
  folder (W-113), the Breeze icon theme through `QIcon`, KDE's colour and
  scaling settings, and later KIO for remote folders, instead of
  kio-fuse.

### What would not improve, and what costs more

- **Scrolling and sorting speed.** These are not a reason to switch. On
  GPUI, first entries of a 500,000-entry folder appear in 59–78 ms,
  scrolling drops 0–0.25% of frames, and a re-sort takes 92.7 ms
  (R-101, W-073g, W-085, W-078). The slow work is in `rustphin-core`,
  which stays. Qt Quick's virtualised views should match these numbers,
  but the spike has to show it.
- **Memory.** A QML engine and scene graph usually use more memory than
  GPUI. Idle Rustphin uses 41 MB today, against R-020's limit of 60 MB.
  Qt's shared libraries are already loaded for Plasma, but Rustphin's own
  memory has to be measured.
- **The work.** `rustphin-ui` is 30,700 lines in 49 files. All of it would
  be rewritten: the item views (details, icons, compact, with rubber-band
  selection, type-ahead and drag), places, tabs, split view, the palette,
  every dialog, Settings, and every mockup screen re-compared. The
  core (13,800 lines) and most of the platform layer (12,600 lines) stay.
- **The build.** It needs a C++ compiler, Qt 6 development packages and
  `qmake` on the path. `rust-tc doctor`, `cargo-deny` (LGPL-3.0 licences)
  and the minimum-version check all have to work with them.
- **Logic drifting into QML.** D-001 rejected Qt in October partly
  because the interface logic would sit outside Rust. The rule below
  keeps it in Rust.

### Which bridge: QtBridge or cxx-qt

| | QtBridge for Rust | cxx-qt (KDAB) |
|---|---|---|
| Version | 0.4.1, labelled "Technical Preview" (tag 0.4.0, 2026-10-27) | 0.10.0 on crates.io; used by KDE projects |
| Exposes Rust to QML | `#[qobject]`, `#[qslot]`, `#[qsignal]`, `qproperty!`; `QListModel` and `QTableModel` | `#[cxx_qt::bridge]` modules; any `QAbstractItemModel` subclass |
| Calls C++-only Qt and KDE APIs | No. Its README says to use cxx-qt for that | Yes, through `cxx` |
| From worker threads | `QThreadHandle` (since 0.4.0) | `CxxQtThread` queue |
| Requires | Qt 6.10 or later, Rust 1.88 | Qt 6, Rust stable |
| Licence | LGPL-3.0-only or Qt commercial | MIT or Apache-2.0 |

Both licences are compatible with GPL-3.0-or-later (D-003). Qt itself is
LGPL-3.0. QtBridge itself is built on cxx-qt.

**Recommendation:** cxx-qt as the foundation, with QtBridge tried in the
spike. Rustphin needs `KWindowEffects` for blur, a custom
`QAbstractItemModel` for 500,000 rows, and later KIO. QtBridge cannot
reach the first and third, and its API is still changing (0.4.0 removed
calling QML from Rust as unsound). If the spike shows QtBridge covering
all three, through its planned interoperability with cxx-qt, it can be
used for the simpler objects. Decision B below.

### Rules for the Qt interface

These carry the existing architecture rules over to Qt.

- **QML only declares.** QML holds layout, bindings and animation. State,
  selection, key handling decisions, menus' contents and text all come
  from Rust objects. Short JavaScript expressions in bindings are fine;
  functions with logic are not.
- **Models in Rust.** Each pane's entries are one Rust
  `QAbstractItemModel` over the core's snapshot. Rows are produced on
  demand, so QML only ever creates delegates for visible rows.
- **The UI thread contract stays (D-009).** Core workers send snapshots
  over channels. A cxx-qt thread queue hands them to the Qt thread, which
  swaps the model's snapshot and emits a reset or range change. No
  listing, sorting or file I/O happens on the Qt thread.
- **File names stay bytes.** QML receives display strings. Rust keeps
  the bytes and refers to entries by row or id, never by display name.
- **One look, from DESIGN.md (D-017 unchanged).** `theme.rs` keeps the
  tokens and the contrast tests and exports them to a QML `Theme`
  singleton, so DESIGN.md remains the authority. QML uses the Basic
  style, not Breeze or Kirigami controls, so the custom design is drawn
  as specified.
- **Layers (D-002 unchanged).** `rustphin-core` and `rustphin-platform`
  never depend on Qt. Qt and cxx-qt appear only in the UI crate and the
  binary. The cargo-deny ban that keeps `gpui-kit` out of the lower
  layers becomes a ban on `cxx-qt` there.

### Crates after the switch

| Crate | Change |
|---|---|
| `rustphin-core` | Unchanged |
| `rustphin-platform` | Keeps trash, thumbnails, places, MIME, devices, admin, instance, autostart, archive tools. Loses GPUI-only pieces once Qt covers them: blur through GPUI's surface, data-control clipboard, activation, font pre-read (each removed only after the Qt version is verified) |
| `rustphin-view` (new) | Toolkit-free interface logic moved out of `rustphin-ui` first: menu facts and entries, archive naming, selection movement, palette commands and matching, formatting, settings model, session save. Unit-tested without any toolkit |
| `rustphin-ui` | Rewritten: cxx-qt objects and models over `rustphin-view`, plus QML files in `crates/rustphin-ui/qml/` compiled ahead of time with `qmlcachegen` |
| `rustphin` | Wiring only |

Moving the logic to `rustphin-view` is worth doing whatever is decided. It
shrinks what has to be rewritten, and the GPUI interface keeps working
on top of it in the meantime.

### How the move is done

The Qt interface is built beside the GPUI one rather than in place of it.
Until the switch, `rustphin` stays the GPUI app and the maintainer keeps using
it. The Qt one is a second binary, `rustphin-qt`, over the same core.
When it reaches parity and passes the UI scenarios, the binaries swap and
GPUI is removed in one commit. No features are added to either interface
during the move, except fixes.

### Work items

- **W-114a — Spike (Discovery, in `spikes/qt/`, throwaway).** A Qt Quick
  window with a 500,000-row details list over a Rust model fed by the
  core's listing, built once with cxx-qt and once with QtBridge. It
  measures what the go/no-go criteria below ask, then reports to the maintainer.
  *Decision point: D-033.*
- **W-114b — `rustphin-view`.** Move the toolkit-free logic out of
  `rustphin-ui`, with its tests. The GPUI app is unchanged on screen.
  This is useful even if the switch is not approved.
- **W-114c — The Qt shell.** `rustphin-qt` binary, toolchain in
  `rust-tc doctor` (layers, deny, msrv), `Theme` singleton from
  `theme.rs`, a window with title bar and toolbar, blur through
  `KWindowEffects` with the opaque fallback, fonts, single instance and
  hand-over (W-110) and background mode.
- **W-114d — Item views.** Details, icons and compact over the Rust
  model: selection, rubber band, keyboard movement and type-ahead,
  inline rename, thumbnails, sorting and columns, hidden files. Checked
  against R-101 on 500,000 entries.
- **W-114e — Around the views.** Places panel and groups, devices, tabs,
  split view, location bar and breadcrumbs, status bar, the palette, the
  context menu (including Extract and Compress), filter.
- **W-114f — Operations and dialogs.** Progress and the notice bar,
  conflicts, errors, passwords, Undo, Properties, batch rename, Compress
  to…, Settings (every page), administrator mode, remote folders.
- **W-114g — Exchange with the desktop.** Clipboard and drag-and-drop
  with Dolphin and with a non-KDE application, opening with other
  applications, the default file manager over D-Bus, the portal file
  dialog starting in the folder shown (W-113).
- **W-114h — Parity check.** Every scenario in UI_SCENARIOS.md replayed
  on `rustphin-qt` in an isolated session, KEYBOARD.md re-checked, the
  mockup comparison redone, accessibility (W-074) and performance (R-101,
  R-020) measured again.
- **W-114i — The switch.** `rustphin-qt` becomes `rustphin`, GPUI and
  GPUI-Kit are removed with their workarounds and gotchas, and AGENTS.md,
  ARCHITECTURE.md, DECISIONS.md and deny.toml are updated. The maintainer uses
  it for a week first; the commit before the switch keeps the GPUI app
  recoverable.

### Go/no-go criteria for the spike (W-114a)

Measured on the maintainer's machine in an isolated session, with release
builds and the existing benchmark folder:

1. First rows of the 500,000-entry folder within 200 ms of opening, and
   a re-sort shown within 500 ms (R-101).
2. Sustained scrolling drops at most 5% of frames (D-019).
3. Cold start to first frame under 1 second (today about 3 seconds).
4. Idle memory of its own (RssAnon) after the window closes: at most
   60 MB (R-020).
5. Blur behind the window on the real desktop, and the opaque fallback
   without it.
6. A file dragged to Dolphin and to a non-KDE application, and copied
   and pasted both ways with Dolphin.
7. Rows announced by name and selection over AT-SPI.
8. `rust-tc doctor` passes with Qt in the build, including licences and
   the 1.95 minimum.
9. Which bridge meets 1–8 with less code, and whether QtBridge can reach
   `KWindowEffects`.

If 1, 2, 4 or 8 fails and cannot be fixed within the spike, the
recommendation becomes "stay on GPUI" and the plan stops after W-114b.

### Decisions for the maintainer

- **A. Run the spike?** *Recommended: yes.* Approving A does not approve
  the switch.
- **B. Bridge.** *Recommended: cxx-qt, with QtBridge for simple objects
  if the spike shows it can work alongside.* Alternative: QtBridge only,
  which depends on a technical preview and cannot reach C++-only KDE
  APIs.
- **C. Look.** *Recommended: keep DESIGN.md's own look (D-017), drawn
  with plain Qt Quick.* Alternative: Kirigami and Breeze controls, which
  look native but would mean redesigning against DESIGN.md.
- **D. File operations.** *Recommended: keep the core's engine (D-011).*
  KIO would be available, but it would replace tested behaviour
  (conflicts, Undo, fault-injection suite). It can be reconsidered later
  for remote folders only.
- **E. After the spike: switch (D-033, superseding D-001).** Decided on
  the spike's numbers.

### Size and risk

This is the largest change since the MVP: about as much interface code
as was written in slices S1–S11, though with the core, the decisions and
the designs already done. It is gated: the maintainer sees measurements after
W-114a, and the GPUI app stays usable until W-114i. The main risks are
QtBridge's preview status (avoided by recommendation B), QML delegates
for the icons view on very large folders (measured in W-114d), and the
memory limit (measured in W-114a).

## Settings window: plan for the maintainer to approve (W-106)

Status: **approved as written 2026-11-12 (D-029, R-019) and built the same
day (W-106b–g).** Three differences from this plan were accepted by
the maintainer (D-030): no "system format" for dates, hidden files fade from 60 %
(WCAG AA), toolbar items move by buttons rather than dragging.

> **Status (2026-11-14): built; the plan below is kept as history.** The
> window was built on GPUI in W-106b–g and moved to Qt in W-114f. The current
> behaviour is described in REQUIREMENTS.md (R-019), DESIGN.md (the Settings
> dialog), ARCHITECTURE.md, and UI_SCENARIOS.md (ST, GN, VW, AP, CF, PL,
> TB10–TB15, SC). As built:
>
> - A 760 × 560 dialog over the dimmed window (`SettingsDialog.qml`) with the
>   eight pages in this order: General, Appearance, Views, Toolbar, Places,
>   Confirmations, Shortcuts, About; the page list becomes tabs below 720 px.
>   Pages are data in `crates/rustphin-view/src/settings_form.rs`; changes
>   apply at once; each page but Shortcuts and About has Reset to defaults.
> - General also holds the background-mode switches (W-110c, D-031). The
>   Shortcuts page lists the command table (`commands.rs`, W-123).
> - The model is in `rustphin-view` (`settings.rs`, `preferences.rs`), not
>   `rustphin-ui`. `~/.config/rustphin/settings.toml` is now format 3 with the
>   tables `[general]`, `[appearance]`, `[confirm]`, `[places]`, `[toolbar]`
>   and `[view]`. Place groups stay in `place-groups.toml`, and each folder's
>   own view is in `~/.local/state/rustphin/views.toml`. A damaged,
>   unreadable or newer file is kept unchanged, saving is turned off for the
>   run and the user is told (`saved_file`, W-140, W-143), rather than read
>   leniently and written over.
> - **Known gaps on Qt** (found 2026-11-14, not yet work items): Window look
>   (Glass/Opaque) and Title bar (KDE's) are saved but not applied (glass
>   depends only on KWin's blur and `RUSTPHIN_OPAQUE`; the window is always
>   frameless with Rustphin's bar), and Text size takes effect only when the
>   QML engine next starts, not at once (UI_SCENARIOS.md AP2–AP5).

### What it is

One **Settings** window for Rustphin, like Dolphin's "Configure Dolphin…",
reached from:

- the Actions menu ("Settings…") and the palette ("Workspace: Settings"),
- **Ctrl+Shift+,** (Dolphin's key for its settings).

Layout: a dialog of about **760 × 560 px** over the dimmed window, drawn
with the same surfaces as Properties (D-017: menus and dialogs are solid).
A **list of pages on the left** (icon and name, 200 px), the chosen page on
the right, scrolling on its own. At narrow widths the list becomes a row of
tabs above the page.

**Changes apply at once**, as in KDE's newer settings pages; no OK/Apply.
Each page has **"Reset to defaults"** at the bottom, and the window has a
Close button (Esc). A change that cannot apply at once (for example the
title bar style) says "Applies to new windows".

### Pages

#### 1. General

| Setting | Choices | Default | Today |
|---|---|---|---|
| When Rustphin starts | Restore the last tabs · Open the home folder · Open a chosen folder | Restore | always restores |
| Folders opened by other applications | In a new tab of the open window · In a new window | New tab | new tab |
| Default file manager | Shows whether Rustphin opens folders for the desktop, with "Make Rustphin the default" | n/a | desktop entry only |
| Terminal | Shows KDE's terminal ("Ghostty"), with "Use another…" (command) | KDE's | KDE's (W-108) |
| Open files and folders with | A single click · A double click | KDE's setting | double click |

#### 2. Appearance

| Setting | Choices | Default | Today |
|---|---|---|---|
| Window look | Glass (blur when the desktop offers it) · Opaque | Glass | `RUSTPHIN_OPAQUE` variable |
| Title bar | Rustphin's own · KDE's (the desktop draws it) | Rustphin's | Rustphin's |
| Hidden files | Faded (the opacity, 30–100 %) | 60 % | 60 % fixed |
| Text size | Smaller · Normal · Larger (the whole interface, on the type scale) | Normal | fixed |
| Animations (W-174a, MOTION_PLAN.md) | Follow KDE · Full (with a speed, 0.5× to 2×) · Reduced · Off | Follow KDE | none before W-174 |

The design stays dark only (BRIEF.md); no light theme or accent colour
choice in this plan.

#### 3. Views

| Setting | Choices | Default | Today |
|---|---|---|---|
| Default view | Icons · Compact · Details, and its size | Details, 24 px | remembered globally |
| Remember the view for each folder | On · Off (one view everywhere) | Off | one view everywhere |
| Sort by, direction, folders first | as the view menu | Name, ascending, folders first | remembered globally |
| Show hidden files | On · Off | Off | toggle |
| Folder sizes | Calculate · Off (W-189, D-046) | Calculate | Calculate |
| Details columns | Type · Size · Modified · Created · Accessed · Permissions · Owner · Group: on/off each, and the order of those on (W-188) | Type, Size, Modified | Type, Size, Modified |
| Dates | "2026-11-12 14:32" · "Today 14:32" · system format | ISO | ISO |
| Sizes | Binary (KiB, MiB) · Decimal (kB, MB) | Binary | binary |
| Previews | Show thumbnails · up to N MB per file | On, 50 MB | on |

#### 4. Toolbar (customisation, W-106 as the maintainer asked)

As Dolphin's "Configure Toolbars…": two lists side by side, **Available
actions** and **On the toolbar**, with search, add, remove, move up/down,
drag between and within the lists, and **separators**. Each toolbar item can
show its icon only, or its icon and words. "Reset to defaults" restores
today's toolbar. A small preview of the toolbar sits above the lists. The
responsive rules (what leaves at 1000, 760 and 560 px) apply to whatever the
user chose, from the right end inwards.

#### 5. Places

| Setting | Choices | Default |
|---|---|---|
| Sections | Show Devices · Show Remote (each on/off) | both on |
| Hidden places | Show them (faded) · Keep them hidden | hidden |
| Groups | The list of groups: rename, reorder, delete (as in the panel) | n/a |
| Panel width | 200–360 px, also by dragging the panel's edge | 240 px |

#### 6. Confirmations

| Ask before | Default | Today |
|---|---|---|
| Moving to the trash | Off | off |
| Deleting for good | On (cannot be turned off) | on |
| Emptying the trash | On | on |
| Running an executable file | Ask · Always open as text · Always run | Ask | ask |
| Closing a window with several tabs | Off | off |

#### 7. Shortcuts (read-only first)

The keyboard table of KEYBOARD.md, searchable, grouped as in the palette.
Changing keys is later work.

#### 8. About

The logo, name and version; "File manager for KDE Plasma"; the licence
(GPL-3.0-or-later, with the full text one click away); credits (Dolphin and
KDE for the behaviour it follows; GPUI and GPUI-Kit; Lucide icons; Inter,
Space Grotesk and JetBrains Mono with their licences); the privacy line ("No
telemetry. Rustphin never uses the network."); where its files are
(settings, place groups, session) with **Open settings folder**. No links
are fetched.

### Storage and code

- Everything in `~/.config/rustphin/settings.toml` (today's file, version 3),
  in sections `[general]`, `[appearance]`, `[view]`, `[toolbar]`,
  `[places]`, `[confirmations]`; written atomically; read leniently (unknown
  or damaged values fall back to defaults, a newer file is never
  overwritten), as today.
- The settings model is pure Rust in `rustphin-ui` with unit tests (parse,
  defaults, migration from version 2); one shared settings entity that every
  window observes, so changes show at once everywhere.
- The window is a new view, `settings_dialog.rs`, with one module per page;
  each control is labelled for screen readers and reachable by keyboard
  (Tab, arrows in the page list, Space/Enter).

### Order of work (after approval)

| Step | Content |
|---|---|
| W-106a | Requirement, decisions and HTML mockups of the window and each page, for the maintainer to approve |
| W-106b | Settings model and storage, the window with its page list, About, Ctrl+Shift+, |
| W-106c | General and Views (moving today's remembered settings in) |
| W-106d | Appearance (window look, title bar, faded hidden files, text size) |
| W-106e | Confirmations and Places |
| W-106f | Toolbar customisation |
| W-106g | Shortcuts (read-only) |

Each step: design first, tests, on-screen check in an isolated session,
`rust-tc doctor`, one commit, reinstall.

### Decisions for the maintainer

1. **Dialog over the window** (recommended, like Properties) or a separate
   window?
2. **Apply at once** with "Reset to defaults" (recommended) or OK / Apply /
   Cancel?
3. **The pages:** keep, drop, rename or add any? ("Customizations" is
   proposed as **Toolbar**; it can hold more later, such as the context
   menu's entries.)
4. **Remember the view for each folder** as an option (Dolphin's
   default), or keep one view everywhere only?
5. Anything in the tables you do not want, or something missing?

## Compress and extract (W-111): plan for approval

> **Status (2026-11-14): built; this plan is kept as history.** Option A was
> built in W-111a–g (2026-11-13) and moved to the Qt interface in W-114e–f.
> The current behaviour is described in REQUIREMENTS.md (R-021),
> ARCHITECTURE.md (`rustphin-core` `archive.rs` and `ops/archive.rs`;
> `rustphin-platform` `libarchive.rs` and `archive_tool.rs`), the menus in
> `crates/rustphin-view/src/menu.rs` and the dialog in `dialogs.rs`, and
> UI_SCENARIOS.md (AR1–AR10). How it differs from this plan:
>
> - **No Ark.** Formats the core does not read itself (RAR, ISO, CAB, CPIO,
>   lone `.gz` and others) are read through libarchive inside Rustphin's own
>   engine, with the same progress, Stop, conflict and password questions,
>   undo and entry checks; 7-Zip (`7z`, `7zz`, `7za`), then unrar, only for
>   what libarchive cannot open (D-036, W-119). The reader is handed to the
>   engine with `Fs` and `Trash` (`archive::ForeignReader`, W-129), so the
>   core has no C dependency. Writing stays ZIP, TAR and 7Z.
> - **Compress to…** offers ZIP, TAR.GZ, TAR.XZ, TAR.ZST and 7Z at three
>   levels (Fast, Normal, Smallest), as planned; it is a QML dialog, and
>   Extract to… uses Qt's folder dialog, which starts in the folder shown
>   (W-113, W-114g), not the GPUI portal prompt.
> - **Several archives** get "Extract each into its own folder" in place of
>   "Extract into "name/"", and "Extract and trash archives".
> - **Read-only folders** (W-146e): the three entries that extract into the
>   folder shown are disabled there and the first reads "Extract here
>   (read-only folder)"; from the palette they say "This folder is
>   read-only. Use Extract to… and choose another folder." "Actions menu"
>   in this plan is the command palette (Files: Extract here, …).
> - **Trash and administrator:** no Extract or Compress in either, from the
>   menu or the palette (W-140); links whose target climbs out after a name
>   are left out (W-133).

**Approved 2026-11-13 with all five recommendations (D-032, R-021).**

The maintainer asked on 2026-11-13 for compressing and extracting from the context menu, with several choices: extract here, into a new folder, and into a folder followed by removing the archive. This plan says what Dolphin offers, how Rustphin would do it, and what the maintainer needs to decide.

### What Dolphin does

Dolphin's menus come from Ark's two plugins (Ark's `compressfileitemaction.cpp` and `extractfileitemaction.cpp`, read 2026-11-13). They run Ark's code inside Dolphin's process; they do not start the `ark` program.

- **Compress ›** (local files, one or more, except a single archive): `Compress to "name.tar.gz"`, `Compress to "name.zip"`, `Compress to…`. The last opens Ark's dialog, where you choose the name, format and options. The name comes from the selection: one item's name, or the common start of several names, or "Archive". In a read-only folder the first two are disabled. The new archive is selected when it is done.
- **Extract ›** (one or more archives Ark can read):
  - `Extract here`: if the archive holds a single folder or file, it lands here as it is. Otherwise a new folder named after the archive is made first.
  - `Extract and trash archive`: the same, then the archives go to the trash, but only if every one succeeded.
  - `Extract to…`: Ark's dialog asks where to extract.

  If the archive's folder is read-only, only `Extract to…` is offered.
- Progress appears in Plasma's notifications, and errors in message boxes. Archives extract one after another, and the first failure stops the rest.

### The menus Rustphin would show

Same order and wording as Dolphin, plus the "new folder" choice the maintainer asked for:

- **Extract ›**
  - **Extract here.** As Ark: a single top-level folder or file lands as it is; anything else goes into a new folder named after the archive.
  - **Extract into "name/".** Always into a new folder named after the archive.
  - **Extract and trash archive.** As "Extract here", then the archive goes to the trash, only if everything extracted. Trash, not permanent deletion (D-011), so it can be undone.
  - **Extract to….** KDE's folder dialog (through the desktop portal, which the pinned GPUI supports), then as "Extract here" into the chosen folder.
- **Compress ›**
  - **Compress to "name.zip"**
  - **Compress to "name.tar.gz"**
  - **Compress to….** A small Rustphin dialog in the design's style: name, format (ZIP, TAR.GZ, TAR.XZ, TAR.ZST, 7Z) and compression level (fast, normal, smallest).

The menus appear on the selection in every view, in the palette ("Files: Extract here", …) and, for archives, in the Actions menu. Nothing appears in the trash or in administrator mode. In a read-only folder the "here" entries are disabled and say why.

### Who does the work

This is decision 1. Three ways:

- **A. Rustphin's own engine, with Ark for the rest (recommended).** ZIP, TAR (plain, .gz, .bz2, .xz, .zst) and 7Z are read and written by Rust libraries inside the core's operation engine, like copy and move today:
  - progress, Stop and errors in Rustphin's own operation bar;
  - name clashes through the existing "already exists" question (skip, replace, keep both);
  - Undo trashes what was made;
  - fault injection through `Fs`, as for every other operation;
  - every write uses a temporary name, and nothing is overwritten without asking (D-011).

  Formats the libraries cannot handle (RAR, ISO, CAB, LHA, …) are handed to Ark when it is installed, or to the 7-Zip or unrar programs. There is no RAR library that is free and compatible with Rustphin's licence. Those extractions show Ark's progress and dialogs, not Rustphin's.
- **B. Ark for everything.** Rustphin runs `ark --batch --autosubfolder …` and `ark --batch --add-to …`. It is quick to build, reads every format Ark knows, and Ark asks for passwords and name clashes itself. But progress shows in Plasma's notifications instead of Rustphin, there is no Undo and no Stop in Rustphin, it needs Ark installed, and the files are written outside Rustphin's engine, so D-011's guarantees (temporary names, no silent overwrite) rest on Ark.
- **C. Rustphin's own engine only.** As A, but no RAR or ISO at all.

### Safety (A and C)

Archives are untrusted input:
- **No escaping the destination.** Entries with absolute paths, `..` steps or links that lead outside the destination are refused and named in the report.
- **Ordinary files and folders only.** Device nodes and pipes are skipped; set-user-ID and set-group-ID bits are dropped.
- **Space is checked first.** Archives that declare their sizes (ZIP, 7Z) are compared with the free space before starting; a stream that keeps growing past it is stopped.
- **Fuzzing.** The code that checks entries before anything is written gets its own fuzz target (`archive_entry`).
- **Passwords.** For an encrypted ZIP or 7Z, Rustphin asks once per archive in its own dialog. The password is kept only for that operation, never logged and never saved. A wrong password is asked again, then skipped with a reason.
- **Names are bytes.** Names that are not UTF-8 are kept as bytes (ZIP marks the encoding; TAR names are bytes).

### Requirement (draft, R-021, after approval)

- **Extract** offers here, into "name/", to a chosen folder, and extract-then-trash, as listed above, for ZIP, TAR (plain, .gz, .bz2, .xz, .zst) and 7Z; with option A, also every format Ark or 7-Zip can read.
- **Compress** makes ZIP and TAR.GZ named as Dolphin does, and Compress to… offers the five formats and three levels.
- **Name clashes** go through the existing conflict question; nothing is overwritten without a choice; partial results of a stopped or failed operation are cleaned up.
- **Progress and Stop** in the operation bar; **Undo** removes what the operation made (to the trash); extract-then-trash restores the archive too.
- **Hostile archives** cannot write outside the destination, cannot create devices or set-ID files, and cannot fill the disk unnoticed; an archive that is damaged or has a wrong password ends with a readable reason.
- **Encrypted ZIP and 7Z** ask for a password, which is never shown in logs or kept.

### Order of work

- **W-111a — reading:** list and extract ZIP, TAR (all five) and 7Z in the core engine, with the entry checks, conflicts, progress, Stop, cleanup and fault injection; the fuzz target.
- **W-111b — the Extract menu:** the four entries, the palette and the Actions menu; "Extract to…" through the portal's folder dialog; extract-then-trash; Undo.
- **W-111c — writing:** ZIP and TAR.GZ (Compress to "name.…"), then TAR.XZ, TAR.ZST and 7Z with three levels; naming as Dolphin; selecting the result.
- **W-111d — Compress to…:** the dialog, with mockup first (`docs/mockup/`), as for Settings.
- **W-111e — passwords:** the password question for encrypted ZIP and 7Z.
- **W-111f — other formats (only with A):** handing other formats to Ark, then 7-Zip or unrar, with a readable message when none is installed.
- **W-111g — UI scenarios and docs:** UI_SCENARIOS (each entry, a clash, Stop, Undo, a hostile archive), DESIGN.md and KEYBOARD.md if needed.

New dependencies, each checked for licence before it is added: `zip` (MIT), `tar` (MIT or Apache-2.0), `flate2` (already in the build), `bzip2`, `liblzma` or `lzma-rust2`, `zstd` and `sevenz-rust2` (MIT or Apache-2.0). All are GPLv3-compatible as listed; this is confirmed again when each is added.

### For the maintainer to decide

1. **Who does the work:** A (recommended), B or C, as above.
2. **The extra "Extract into "name/"" entry:** keep it, as you asked, or offer only Ark's three? Recommended: keep it.
3. **ZIP or TAR.GZ first under Compress?** Ark puts TAR.GZ first. Recommended: ZIP first, since it opens everywhere, including Windows and phones.
4. **Making encrypted archives in Compress to…:** recommended later, not in this work. Opening encrypted archives is in.
5. **Opening the folder after extracting:** Ark has a setting for it, off by default. Recommended: do not open it, and select the result in the current view instead.

## Background mode (W-110): plan for approval

> **Status (2026-11-14): built; this plan is kept as history.** Built on the
> GPUI interface in W-110a–f (2026-11-13), then on Qt in W-114c3. The current
> behaviour is described in REQUIREMENTS.md (R-020), ARCHITECTURE.md, the
> General page in `crates/rustphin-view/src/settings_form.rs`, and
> UI_SCENARIOS.md (BG1–BG9). As built:
>
> - One Rustphin per session owns `org.rustphin.Rustphin`
>   (`rustphin-platform` `instance.rs`); a later launch hands over its folders
>   and activation token and exits, or starts on its own after 2 s without an
>   answer. `--background` and `--quit` work as planned ("Rustphin is not
>   running." when none runs).
> - "Keep Rustphin running after its last window closes" defaults to on, "Also
>   start it when you log in" to off (it writes or removes
>   `~/.config/autostart/rustphin.desktop`); Ctrl+Q ends the process; no tray
>   icon. The bus name stayed the placeholder.
> - **Different from the plan:** the GPUI details here (`QuitMode::Explicit`,
>   the font scan the plan set out to avoid, the activation-token check of
>   W-110d) left with GPUI at W-114i. On Qt, the C++ shell
>   (`crates/rustphin/cpp/app.cpp`) keeps the process when the last window
>   closes, deletes the QML engine and returns freed memory (`malloc_trim`);
>   the next window builds a new engine. The window takes focus with the
>   caller's token (W-120, not verifiable in an isolated session). The
>   memory figures in "What was found" are GPUI's; R-020's 60 MB limit was
>   measured on GPUI (W-110e) and in the Qt spike (W-114a), and the Qt build's
>   idle figure needs measuring again (UI_SCENARIOS.md BG3, BG7).

**Approved 2026-11-13 with all five recommendations (D-031, R-020).**

The maintainer asked on 2026-11-13 for Rustphin to stay running after its last window closes and to be able to start at login, so that windows open at once. This plan says what that means, what was measured before writing it, how it would be built, and what the maintainer needs to decide.

### Why

A Rustphin process spends most of its start in the UI toolkit's font scan, which Rustphin cannot change (D-010). With the fonts cached the first frame comes after about 0.6 s. When other programs push the fonts out of memory, it takes about 3.5 s even with the parallel pre-read (W-109b), and 8.5–9 s before it. A process that is already running skips all of that.

### What was found

- **Dolphin does not do this.** `dolphin --daemon` (Dolphin's `main.cpp`) opens no window. It only answers `org.freedesktop.FileManager1` requests, and for each one it starts a new `dolphin` process (`Dolphin::openNewWindow`, through `KIO::ApplicationLauncherJob`). A normal Dolphin process quits when its last window closes. Dolphin starts fast because Qt reads fontconfig's cache; Rustphin's toolkit cannot. The nearest model is Nautilus: its D-Bus service starts `nautilus --gapplication-service`, one resident process that opens every window itself. This plan follows Nautilus. Where Rustphin can, it follows Dolphin's rules for where a folder opens.
- **The toolkit allows it.** GPUI quits when its last window closes unless the app sets `QuitMode::Explicit`. In a throwaway test (isolated session, release build, not committed), Rustphin with that mode kept running after Ctrl+Q closed its only window. Three seconds later it opened a new one: **27 ms** from the request to a frame describing the folder.
- **Memory while idle:** 139.5 MB resident with no window, the same as with one window open (139–146 MB). About 40–45 MB of that is Rustphin's own memory. About 100 MB is mapped files (libraries, fonts, the type database), which the kernel can drop and re-read when it needs memory. Nothing was released on close in that test, so this is the starting point, not the target.
- **Today:** every `rustphin` launch is a whole new process that pays the full start. The `FileManager1` service belongs to the first process, and its requests are handled by an open window.

### How it would work

1. **One Rustphin per session.** The running Rustphin owns a session-bus name of its own (proposed: `org.rustphin.Rustphin`). `rustphin [folders]` first asks the bus whether that name has an owner. If it does, the launch forwards its folders and its Wayland activation token, then exits in milliseconds without starting the UI toolkit. Otherwise it becomes the running Rustphin. As in Dolphin, a launch with no folders opens a new window. Folders named on the command line, or sent by other applications, follow the General page's "folders from other applications" choice (new tab or new window).
2. **The last window closes, the process stays.** When the setting is on, closing the last window leaves Rustphin running with no window, no tray icon and nothing on the taskbar. Before that it saves the session, as today, and lets go of what only windows need: listings, watchers, thumbnails in memory, and the places watcher. Requests from other applications then open a new window.
3. **Quitting for good:** Ctrl+Q, "Workspace: Quit" in the palette, `rustphin --quit` (for scripts, and before reinstalling a new build), or logging out. The window's close button only closes that window.
4. **Start at login:** `rustphin --background` starts with no window. When the Settings switch is on, Rustphin writes an autostart entry (`~/.config/autostart/rustphin.desktop`); when it is off, Rustphin removes it. Nothing else on the system changes.
5. **Settings, General page:** "Keep Rustphin running after its last window closes", and under it "Also start it when you log in" (only available while the first is on). The page says how much memory the running Rustphin uses.
6. **Windows get the focus.** KWin only lets a window take the focus when it carries the activation token of the click that asked for it. The launch passes its token to the running Rustphin. GPUI currently logs "activate is not implemented on Linux", so this needs checking early (W-110d). Without it, new windows might open behind others.
7. **When it goes wrong:** if the running Rustphin does not answer within 2 s, the launch starts a process of its own and logs why, so a hung Rustphin never stops a window from opening. A crash leaves nothing behind; the next launch becomes the running Rustphin.

### Requirement (draft, R-020, after approval)

- With the setting on, closing the last window leaves Rustphin running, and the next window (from the launcher, a folder sent by another application, or the command line) shows its folder within 200 ms of the request on a warm machine, whatever the font cache holds.
- Only one Rustphin process runs per session. A second launch hands its request to the first and exits without starting the UI toolkit.
- With no window open, Rustphin's own memory is at most 60 MB after the last window closes and it uses no CPU while nothing happens (no timers).
- Ctrl+Q, the palette's Quit and `rustphin --quit` end the process. Closing windows does not.
- The login switch adds or removes exactly one autostart entry and changes nothing else.
- New windows get the focus when the request carries an activation token.
- With the setting off, Rustphin behaves exactly as today.

### Order of work

- **W-110a — one Rustphin per session:** the bus name, forwarding launches, `--quit`, and the 2 s fallback. Tested against a private bus, as the `FileManager1` service is.
- **W-110b — staying without windows:** `QuitMode::Explicit` when the setting is on; releasing per-window resources; opening a window for requests when none is open.
- **W-110c — `--background` and the Settings switches:** the autostart entry and the General page.
- **W-110d — window focus through the activation token:** a check of what the pinned GPUI supports, then a fix inside Rustphin if possible. If it needs the toolkit, raise it rather than fork it (D-010).
- **W-110e — idle cost:** measure memory and CPU wake-ups with no window, then trim until the requirement is met.
- **W-110f — UI scenarios and docs:** UI_SCENARIOS (close and reopen, a second launch, quit, the login entry); the reinstall step becomes `rustphin --quit`, then replace the binary.

### For the maintainer to decide

1. **Default for "keep running":** on or off for new installs? Recommended: on. It is the point of the feature, and the cost is roughly 40–60 MB.
2. **Default for "start at login":** recommended off, so that installing Rustphin never adds an autostart entry by itself. You would turn it on once.
3. **Ctrl+Q:** today it closes the window. Recommended: in background mode it quits Rustphin entirely (every window, and the process), as in Nautilus and most applications, after the usual question when several tabs are open. The close button keeps closing one window.
4. **No tray icon:** recommended, as in Dolphin and Nautilus. Quitting is Ctrl+Q, the palette or logging out.
5. **The bus name:** `org.rustphin.Rustphin` is a placeholder; any reverse-domain name works.

## Plan: full motion (W-174)

Asked for by the maintainer on 2026-11-21: "I'd like for the app to be full
motion with great animations … make a plan just for the full motion
implementation and let me review the plan before you go for it."

**Status: approved by the maintainer on 2026-11-21 (D-043): "perfect as
written".** Built after the RUNE switch (W-173i), on RUNE's motion (RUNE_NOTES.md,
"Motion vocabulary"). The answers to the questions at the end: the feel as
written; blur during transitions allowed; RUNE's effects allowed and used
wherever they fit (DESIGN.md amended); the directional slide kept; *Follow KDE*
and the speed slider; after the switch.

**Built 2026-11-21 (W-174a–h):** the tokens and the Animations setting; hover,
press, selection, the gliding current row and places edge; the folder push
both ways with the first rows staggered; breadcrumbs and the location field;
thumbnails; view switches; the filter bar; tabs and split view; menus, the
palette, dialogs and scrims; the activity line, a finished operation's check,
transfer cards; Settings and Properties pages; empty states; the checksum
verdict; the sort arrow. **Built 2026-11-22:** the reload icon's turn and
"Reloaded" line, rolling status digits, the loading pulse, drive bars filling,
the look tiles' gliding outline, the refused name's shake, spring-loaded
folders, the drop target's outline, places lifting while reordered, Ctrl+wheel
zoom around the pointer, and the motion benchmark (1.83% dropped on 500,000
entries). Not built, and why, in DESIGN.md's "Implementation status". The
review strip is in VALIDATION.md (W-174h).

### The idea: motion that explains

Rustphin is "a precise instrument: geometric, legible and calm" (DESIGN.md).
Full motion here does not mean decoration. It means **nothing on screen jumps**:
every change of place, size, colour or presence moves, so the eye can follow
where things went and why. Three rules follow from it:

1. **Motion carries meaning.** Each animation answers a question: where did this
   come from, where did it go, what changed, did my action work. One without an
   answer is not added.
2. **Fast, then quiet.** Feedback is immediate (≤ 100 ms to start, ≤ 150 ms to
   finish); travel settles in 250–400 ms; nothing makes the user wait. A
   keystroke never waits for an animation: every animation retargets
   mid-flight (RUNE keeps position and velocity), so key repeat and fast
   clicks stay exact.
3. **Respectful.** Reduced motion is honoured everywhere: travel snaps and
   presence uses a 150 ms fade (RUNE's `REDUCED_FADE`). It follows KDE's
   animation speed setting by default, and Settings can override it.

### Motion tokens

Added to DESIGN.md's front matter and to `rustphin-view` (a `motion` module
beside `colors` and `metrics`), mapped onto RUNE's springs. Five durations,
all critically damped (no bounce) except one:

| Token | Spring (duration, bounce) | RUNE token | Used for |
|---|---|---|---|
| `motion.instant` | 0.10 s, 0 | `INSTANT` | hover fills, press tints, focus rings |
| `motion.snap` | 0.20 s, 0 | `SNAP` | toggles, chevrons, selection, small moves |
| `motion.settle` | 0.30 s, 0 | `SETTLE` | menus, dialogs, panels, rows moving |
| `motion.reflow` | 0.40 s, 0 | `REFLOW` | navigation, view switches, shared-element flights |
| `motion.confirm` | 0.25 s, 0.15 | `POP` | success marks only (a finished operation) |
| `motion.stagger` | 12 ms per item, at most 8 items | `Stagger` | first rows of a folder, cards, results |
| `motion.exit` | 0.75 × the entry | pairs | everything leaves faster than it came |

Colours, opacity and blur animate on the same springs; text colour leads its
background (RUNE does this), so contrast holds during every change.

### Guardrails for 500,000 entries

Motion must never cost R-101 or D-019:

- Rows of a virtual list are built only where they show; rows that mount
  while scrolling never play an entrance (RUNE never replays them).
- Staggers touch at most the first 8 rows on screen; the rest appear at once.
- Rows move to new places (a sort, a rename, live updates) only when at most
  200 rows on screen change places; otherwise the list crossfades in one step.
- Moves that only follow the pointer (rubber band, drag chip, column resize)
  use `Live` values and `Tx::live_only`, so they never re-run the view.
- A motion benchmark joins the scroll benchmark: opening, sorting and switching
  views on the 500,000-entry folder, at most 5% dropped frames (D-019).

### What moves, area by area

Each entry: trigger → what moves → token. "Reduced" says what reduced motion
does where it is not simply "snaps, fades in 150 ms".

#### The window

- **Glass appears.** When blur arrives or leaves (KWin's effect toggled), the
  surfaces cross between glass and solid colours instead of switching →
  `reflow`.
- **Opening.** KWin already animates windows; Rustphin adds nothing, so the
  two never fight. Contents land settled on the first frame (RUNE's rule).

#### Moving through folders

- **Into a folder** (Enter, double-click, a crumb deeper): the old list slides
  8 pt toward the leading edge and fades; the new one comes from the trailing
  side 8 pt and fades in; its first 8 rows stagger → `reflow`, `stagger`.
- **Back, Up, a crumb higher:** the same, mirrored, so direction tells depth.
- **Breadcrumbs:** crumbs that stay keep their place and slide to their new
  position; new crumbs grow in from the end; dropped crumbs fade →
  `settle`.
- **Location bar to text and back** (Ctrl+L): the crumbs' box morphs into the
  field (one matched element), the text crossfades → `snap`.
- **Arrival while loading:** the status line's count rolls up as entries come
  (odometer digits, `RollingText`); no spinner for under 400 ms.

#### The list itself

- **Hover:** fill fades in `instant`, out a little slower. No movement.
- **Selection:** the `selection` fill and the 2 px royal-blue edge come in on
  `snap`; the edge grows from the row's middle to its full height.
- **The keyboard's current row:** one focus outline glides from row to row
  (a matched element) instead of jumping, under key repeat too → `snap`.
- **Rubber band:** the rectangle follows the pointer exactly (live); rows
  joining the selection fill in `instant`.
- **Live changes:** a created file grows in (height then opacity), a deleted
  one fades and its gap closes, a renamed one moves to its sorted place →
  `settle`. Large bursts (a copy of 10,000 files) fall under the 200-row
  rule and land at once.
- **Sorting:** rows travel to their new places (the 200-row rule) and the
  header's arrow turns → `reflow`.
- **Inline rename:** the name becomes a field in place (crossfade, no shift);
  an invalid name shakes the field twice, 4 pt, and its message grows in under
  it → `snap`.
- **Thumbnails:** a thumbnail replaces the type icon with a crossfade and a
  scale from 0.96 → `settle`.
- **Zoom (Ctrl+wheel):** rows and icons resize continuously, the row under the
  pointer staying put → `snap`.

#### Switching views

- **Details ↔ icons ↔ compact:** every entry on screen flies from its old
  place to its new one, icon and name together (shared elements by entry id),
  capped at the rows on screen; the rest appear in place → `reflow`.
- **Hidden files shown or hidden:** hidden rows grow in or fold away (200-row
  rule) → `settle`.
- **Filter bar:** slides down from under the toolbar; rows that stop matching
  fold away, others close up → `settle`.

#### Places panel

- **The current place:** its 2 px edge and fill glide to the new place →
  `snap`.
- **Groups:** the chevron turns, the rows unfold with their heights → `settle`.
- **Reordering:** the dragged place lifts (opacity and a 1 px accent outline),
  neighbours step aside, it lands where dropped → `settle`.
- **Devices:** a drive's usage bar fills from empty when it first shows; a
  mounted drive's row grows its details; an ejected one folds away; "Almost
  full" fades in → `reflow`.

#### Tabs and split view

- **New tab:** grows from zero width at its place; the others make room →
  `settle`. **Closing:** the reverse, the next tab sliding under the pointer
  (so repeated closes hit the next X).
- **Active tab:** its edge and raised fill glide to the new tab → `snap`.
- **Split (F3):** the second pane slides in from the trailing edge while the
  first narrows; closing reverses it → `reflow`. The active pane's edge glides.
- **Dragging a tab:** it follows the pointer; neighbours step aside.

#### Floating surfaces (menus, palette, dialogs)

- **Context menus:** scale from 0.96 at the pointer's corner and fade →
  `settle` (exit faster). Submenus slide 4 pt from their parent item.
- **Command palette:** the scrim fades; the palette drops 8 pt and fades;
  results change by crossfade and the box's height springs; the highlight
  glides between results → `settle`, `snap`.
- **Dialogs and questions:** scale from 0.97 with a fade over the scrim →
  `settle`; on close the focus ring reappears on the control that opened it.
- **Tooltips:** fade in after the existing 600 ms delay → `instant`.

#### File operations

- **Activity line:** slides up from the bottom edge after the existing 300 ms
  delay → `settle`. The progress bar's width follows the operation smoothly
  (a `Live` value, so it never re-runs the view); speed and counts roll as
  digits.
- **Finishing:** the bar fills, turns `tertiary` (emerald), and a check draws
  itself → `confirm`; the sentence ("Copied 12 items…") crossfades in.
- **Transfer cards:** stagger in; a finished card folds away → `settle`.
- **Undo:** the restored entries grow back into the list (live-change rule).
- **Problems:** the notice slides in, its icon `triangle-alert` with no
  bounce.

#### Drag and drop

- **Lifting:** the drag chip (2 px radius, solid surface, accent outline)
  springs from the item's place to under the pointer → `snap`.
- **Over a target:** a folder row, a place or a tab takes the `border-accent`
  outline growing from its centre and opens after a held hover (spring-loaded
  folders) with a short fill progress.
- **Dropped inside Rustphin:** the chip flies into the new row or place and
  becomes it (shared element) → `reflow`. Dropped elsewhere: it fades.

#### Settings and Properties windows

- **Page or tab change:** content crossfades with an 8 pt slide in the
  direction of the page list; the page list's highlight glides → `settle`.
- **Switches, segments, chips, sliders:** knob and indicator glide → `snap`.
- **Look tiles:** the chosen tile's outline glides between tiles.
- **Properties' folder size:** the size counts up as it is measured
  (`RollingText`); checksums fill their bar, then the verdict draws its mark →
  `confirm`.

#### Empty, loading and error states

- **Empty folder:** the icon draws its strokes (RUNE's `draw` transition) and
  the words fade in → `reflow`.
- **Loading over 400 ms:** a calm pulse on the status line's dot
  (`LoopSpec::opacity`); never a spinner on the list.
- **Errors:** the message grows in where the problem is; nothing flashes.

### Settings

Settings › Appearance gains **Animations**: *Follow KDE* (default: KDE's
animation speed and "reduce motion"), *Full*, *Reduced*, *Off* (every change
lands at once), and a speed slider (0.5× to 2×, RUNE's time scale) shown
for *Full*.

### How it is tested

- Each motion gets a headless `Runtime` test on the virtual clock: halfway
  through, the element is between its start and end; at the end it rests
  exactly where layout puts it; under reduced motion it lands in one frame;
  a second input mid-flight retargets without a jump.
- `--video` strips of each area for the maintainer to judge (headless, the
  same renderer), recorded in VALIDATION.md.
- The motion benchmark above, and the scroll benchmark, on 500,000 entries.
- RUNE's debug warnings for views that commit during scrolling stay at zero.

### Order of work (after W-173i)

1. **W-174a** — Tokens: DESIGN.md, `rustphin_view::motion`, the Animations
   setting, KDE's speed and reduced motion followed.
2. **W-174b** — Feedback: hover, press, focus glide, selection, toggles,
   tooltips.
3. **W-174c** — Navigation: folder push, breadcrumbs, location morph, arrival.
4. **W-174d** — The list: live changes, sorting, rename, thumbnails, zoom,
   view switches, filter, hidden files; the motion benchmark.
5. **W-174e** — Places, tabs, split view.
6. **W-174f** — Floating surfaces: menus, palette, dialogs.
7. **W-174g** — Operations, drag and drop, Settings and Properties, empty and
   error states.
8. **W-174h** — Review: video strips of every area for the maintainer; tuning.

### Questions for the maintainer

1. **Overall feel.** The plan above is *calm and precise* (no bounce except
   success marks, short distances). Would you rather have it more expressive
   (springier, longer travel), or is this the feel?
2. **D-017: blur during motion.** DESIGN.md says "Don't blur … anything inside
   the window." RUNE can blur content in motion (`Transition::blur_replace`:
   the old list blurs out as the new one sharpens in, very smooth for folder
   changes). Allow transient blur in transitions only, or keep the rule?
3. **D-017: light and glow effects.** RUNE's effects (`rune-fx`: shimmer on
   loading, a glow pulse on a drop target, a sheen across a finished progress
   bar) go against "no gradients" and the restricted use of royal blue. Allow
   a few, chosen together with mockups, or none?
4. **Folder navigation as a slide.** Keep the 8 pt directional slide, or only
   a crossfade?
5. **Settings.** Is *Follow KDE* the right default, and do you want the speed
   slider?
6. **Order.** Motion after the switch (as planned), or a first motion slice
   during the RUNE build for the shell and the list?

## Plan: moving the interface from Qt 6 and QML to RUNE (W-173)

Requested by the maintainer on 2026-11-21: "migrate from QT to this new tech
called RUNE … so we can do much more original and creative stuff to make
Rustphin look fantastic and feel great". RUNE is Anomaly's GPU-rendered Rust UI
framework (https://github.com/anomalyco/rune); what it offers and lacks is in
RUNE_NOTES.md.

The move supersedes a locked decision (D-034, Qt through cxx-qt). The
maintainer's request is the approval to go ahead; as with the move to Qt
(QT_MIGRATION_PLAN.md), it is gated by a measured spike (W-173a) whose
go/no-go criteria are below, and the Qt app stays the shipped one until the
switch (W-173i). The decision is recorded as D-042.

**Done 2026-11-21:** W-173a–h built the RUNE interface beside Qt, and W-173i
switched at the maintainer's request ("Switch now"), skipping the days of use
suggested below. The last Qt version is commit 30215e8.

**Approved by the maintainer on 2026-11-21** ("the RUNE_MIGRATION_PLAN.md, it's
approved"). Decision B: RUNE draws no window frame of its own on Linux (its
`Titlebar` and `Chrome` keep the system's frame there), so the own title bar
resizes through KWin's "Window Resize" from the right and bottom edges, as
built in W-173c. Decision C: the three already had open issues upstream, so
Rustphin's findings went there as comments on 2026-11-21: Wayland drag and drop
(anomalyco/rune#171), the display handle with blur through
`ext-background-effect-v1` for `system_material` on Linux (anomalyco/rune#1149),
and edge resize (anomalyco/rune#915). RUNE takes no pull requests ("We don't
take pull requests", its README), so fixes come from its maintainers; when they
land, the platform workarounds go (after a pinned-revision upgrade, a work item).

### Short answer

The spike passed every criterion that decides whether RUNE can carry
Rustphin, including the three things RUNE itself lacks on Wayland (blur
behind the window, files dropped in, files dragged out), which Rustphin's
platform layer now does on RUNE's own Wayland connection. Two things need work
before the switch: resizing a window that draws its own title bar (RUNE has no
edge resize), and the very first start with an empty shader cache (1.1 s). Both
have a plan below. **Recommendation: build the RUNE interface beside the Qt
one (W-173b–h), then switch (W-173i).**

### Spike results (W-173a, 2026-11-21)

`spikes/rune` (throwaway): a details list of the 500,000-entry benchmark folder
over `rustphin-core`, on RUNE `dev` `c6df83fe`, release build, isolated KWin
session at 60 Hz, Intel Arc B580 over Vulkan.

| # | Criterion | Result | Verdict |
|---|---|---|---|
| 1 | First entries within 200 ms in a running window; a re-sort shown within 500 ms (R-101, D-022) | Folder opened again in the running window: 143.7, 129.6, 128.8 ms to the frame showing all 500,000 rows. First sort by size while sizes load: 224.1 ms | Pass |
| 2 | Sustained scrolling drops at most 5% of frames (D-019) | Chained glides at 3,000 pt/s through 500,000 rows: 2 × 1,200 intervals, median 16.66 ms, p95 18.4 ms, max 24.9 ms, **0 dropped** | Pass |
| 3 | Start to first frame under 1 second | 0.30–0.47 s (five launches); **1.10 s** on the very first launch, with Mesa's shader cache empty | Pass, with the cold case to improve (W-173c) |
| 4 | Own memory (RssAnon) after the window closes at most 60 MB (R-020) | **19.5 MB** (4-entry folder, window closed, GPU released); Qt: 59 MB. With 500,000 entries held: 96–122 MB (Qt 78 MB) | Pass |
| 5 | Blur behind the window, opaque fallback without it | `ext-background-effect-v1` asked for on RUNE's `wl_surface`; KWin blurred Dolphin's window behind the spike in the isolated session. The look on the real desktop is the maintainer's check | Pass (isolated session) |
| 6 | Drag and drop and clipboard with Dolphin | A row dragged into Dolphin gave its drop menu, Copy Here copied `a.txt` ("alpha"); a file dragged from Dolphin arrived as `file://…/from-dolphin.txt`. The file clipboard is `rustphin-platform`'s data-control code, which does not depend on the toolkit | Pass |
| 7 | Rows announced by name over AT-SPI | Rows are "table row" by name with a click action, once the session's accessibility bus is enabled (`org.a11y.Status.IsEnabled`, as `QT_LINUX_ACCESSIBILITY_ALWAYS_ON` was for Qt) | Pass |
| 8 | Licences, bans and the minimum Rust version | `cargo deny check licenses bans` with Rustphin's `deny.toml`: ok (duplicate-version warnings only); builds with Rust 1.100 | Pass |
| 9 | The window's own title bar | `.window_drag()` moves the window and `Tx::toggle_maximized`, `minimize`, `close_window` exist; **no edge resize** for a borderless window (winit has `drag_resize_window`, RUNE does not expose it) | Open: W-173b |

What the spike's Wayland code does (`spikes/rune/src/wl.rs`, to become
`rustphin-platform::wayland`): it takes the window's `wl_surface` from
`App::on_window` → `WindowHandle::with_raw_handle`, finds its display with
libwayland's `wl_proxy_get_display` (RUNE does not hand out the display
handle), and opens event queues of its own on that connection: one asks for
blur (the GPUI-era `blur.rs` of commit 72ccb06, unchanged in substance), one
holds a `wl_data_device` and a `wl_pointer` of its own for the seat. Drops
arrive there (enter, accept `text/uri-list`, drop, read the pipe, finish);
a drag out uses the serial of the button press our pointer saw and
`start_drag` with a data source offering `text/uri-list`.

### What would improve

- **Motion everywhere, cheaply.** Every property RUNE draws is an animated
  track: layout, colours, opacity, scale, blur, presence, shared-element
  flights, sticky headers, scroll glides, all retargeting with their velocity
  and all honouring reduced motion. Qt Quick needs a `Behavior` or a state
  machine per property. This is what MOTION_PLAN.md builds on.
- **One language.** The interface becomes Rust: no QML, no cxx-qt bridges,
  no C++ shell, no qmlcachegen, qmllint plugin or qmlformat, no Qt or KF6
  build dependency. `rustphin-view`'s decisions are called directly instead of
  through JSON and QObject properties; paths stay `PathBuf` and names stay
  bytes up to the text that draws them (the `qml_path` boundary of W-132 goes
  away).
- **Tests of the interface itself.** RUNE's headless `Runtime` runs a view,
  lays it out and animates it on a virtual clock in a unit test: tests press,
  type, read presented rects and the accessibility tree. Every debug build
  also takes `--snap`, `--tree` and `--script`. Much of UI_SCENARIOS.md becomes
  automated; kwin-mcp stays for what needs the desktop.
- **Memory when idle:** 19.5 MB after the window closes, against Qt's 59 MB.
- **Scrolling:** no dropped frame at a fast wheel's speed on 500,000 rows.

### What would not improve, and what costs more

- **Pre-release toolkit.** RUNE pins by revision, breaks its API often, and
  takes issues but no pull requests. Rustphin pins one revision (as D-001 did
  for GPUI-Kit); upgrades are work items of their own.
- **Wayland gaps are ours** (D-010 again): blur, drops in, drags out and edge
  resize live in `rustphin-platform` on a borrowed connection. A RUNE upgrade
  that changes its winit fork can break them, so the spike's checks become
  scenarios.
- **Menus stay inside the window.** rune-kit's menus are in-app (no
  `xdg_popup`); a context menu near the window's edge opens inwards. Qt's
  QML menus behave the same today.
- **Memory with a huge folder** is higher than Qt (96–122 MB against 78 MB
  with 500,000 entries); idle memory is far lower.
- **The first launch after a driver update** compiles RUNE's shaders (1.1 s).
- **Build size and time:** wgpu, naga and Parley compile with the app; a
  release binary with debug info was 329 MB in the spike (stripped it is far
  smaller; measured in W-173c).
- **A GPU is required.** Without one, Mesa's software Vulkan (lavapipe) draws.

### Rules for the RUNE interface

These replace the Qt rules in AGENTS.md at the switch:

- Views are functions of state: `fn view(&State, &mut Cx<State>) -> El`.
  Handlers change state; nothing else does. Decisions stay in
  `rustphin-view`; the interface crate turns them into elements.
- No filesystem changes from the interface (D-011): handlers call the hub,
  which owns the engine's runners. Listing, thumbnails and measurements stay on
  the core's workers; results arrive through channels and the app's `Waker`,
  and `poll` takes them on the UI thread. `rune::Latest` for latest-wins
  questions (palette ranking, completions).
- File names are bytes until they are drawn; a lossy string is for display
  only. Rows are keyed by the core's entry id, never by index; lists of
  thousands use `virtual_rows` with `virtual_rows_version`.
- Every colour, size, radius, font and duration comes from DESIGN.md's tokens
  (`rustphin_view::colors`, `metrics`, and new motion tokens), through one
  theme module. Interface icons stay the bundled Lucide SVGs; file-type icons
  come from the icon theme through `ImageCache`.
- Motion only through the tokens in MOTION_PLAN.md, and never under reduced
  motion.
- Every view module has headless `Runtime` tests; new UI checks are scripted
  where the headless runtime can show them.

### Crates after the switch

| Crate | Change |
|---|---|
| `rustphin-core` | Unchanged |
| `rustphin-platform` | Gains `wayland` (surface and display from a raw handle, blur through `ext-background-effect-v1`, drag and drop through `wl_data_device`, edge resize if W-173b chooses it); everything else unchanged |
| `rustphin-view` | Unchanged at first; gains motion tokens and whatever logic the QML held that the RUNE views would otherwise duplicate |
| `rustphin` | Rewritten on RUNE: `app` (windows, lifetime, single instance), `theme` (tokens → RUNE colours, type, a `rune_kit::Kit`), `shell` (title bar, toolbar, tabs, location bar), `pane` (details, icons, compact), `places`, `palette`, `ops` (notice bar, transfers, questions), `dialogs`, `settings`, `properties`, `hub` (kept, minus Qt) |

During the move the new interface is a second binary crate,
`crates/rustphin-rune`, over the same three crates; `rustphin` stays the Qt
app the maintainer uses. At the switch `rustphin-rune` becomes `rustphin` and
cxx-qt, the QML, the C++ shell and the Qt recipes of `rust-tc` go in one
commit, as at W-114i.

### How the move is done

As for Qt: built beside, no new features in either interface during the move
except fixes, then one switch commit. `rust-tc layers` gains the rule that
RUNE stays out of `rustphin-core`, `rustphin-platform` and `rustphin-view`.

### Work items

- **W-173a — Spike** (done, 2026-11-21): the results above.
- **W-173b — The platform's Wayland module.** `rustphin-platform::wayland`
  from the spike, with tests against a private Wayland compositor where one can
  run, else the protocol objects unit-tested: blur with the opaque fallback and
  the watch for blur appearing or leaving (the GPUI-era `blur_watch`), drops
  in, drags out with Copy, Move and Link, and edge resize for the own title
  bar. Edge resize, in order of preference: (1) RUNE exposes winit's
  `drag_resize_window` (an upstream issue, which needs the maintainer's
  approval to file); (2) a press on the window's edge asks KWin's global
  shortcut "Window Resize" over D-Bus, as `window_menu` does for the window
  menu; (3) until then, a window with KWin's frame (Settings already offers
  "Title bar: KWin's").
- **W-173c — The shell.** `crates/rustphin-rune`: toolchain (layers, deny,
  msrv, doctor), the theme from DESIGN.md's tokens, the bundled fonts,
  Lucide icons, a window with its own title bar (drag, double-click maximise,
  KWin's window menu on right-click), blur with the opaque fallback, single
  instance and hand-over, background mode, `FileManager1`, the window size kept
  (W-160). Cold start: try RUNE's shader prewarm and Mesa's cache on a first
  run; measure stripped size.
- **W-173d — The item views.** Details, icons and compact over the core's
  snapshots: selection, rubber band, keyboard movement and type-ahead, inline
  rename, thumbnails (`Pixels`), sorting and columns, hidden files, each
  folder's view. R-101 measured on 500,000 entries in all three views.
- **W-173e — Around the views.** Places panel and groups with separators,
  devices in three styles, tabs, split view, location bar and breadcrumbs,
  status bar, the palette, context menus (Open with, Extract, Compress, New),
  the filter.
- **W-173f — Operations and dialogs.** The notice bar and transfers,
  questions (conflicts, errors, passwords), Undo, the Properties window (four
  tabs), drive Properties, batch rename, Compress to…, the application
  chooser, the Settings window (every page), administrator mode, remote
  folders.
- **W-173g — Exchange with the desktop.** Drag and drop with Dolphin and a
  non-KDE application through `wayland`, inside the app between panes, tabs
  and places; the file clipboard; opening with other applications; the portal
  folder dialog; activation tokens.
- **W-173h — Parity check.** Every scenario in UI_SCENARIOS.md replayed on
  `rustphin-rune` in an isolated session or as a headless script, KEYBOARD.md
  re-checked, the mockup comparison redone, accessibility and performance
  (R-101, R-020) measured again.
- **W-173i — The switch.** `rustphin-rune` becomes `rustphin`; Qt, cxx-qt,
  the QML, the C++ shell and the Qt tooling are removed; AGENTS.md,
  ARCHITECTURE.md, DECISIONS.md (D-034 superseded), DESIGN.md's implementation
  status, PRIVACY.md and deny.toml updated. The maintainer uses the RUNE build
  for some days first; the commit before the switch keeps the Qt app
  recoverable.

After the switch: MOTION_PLAN.md (W-174, once the maintainer approves it),
then the architecture pass (W-175) and the quality pass (W-176) the maintainer
asked for.

### Decisions for the maintainer

- **A. Build the RUNE interface beside Qt, then switch** (D-042). Asked for on
  2026-11-21; the spike supports it.
- **B. Edge resize** while RUNE lacks it: the order in W-173b. *Recommended:
  ask upstream (needs your approval to open an issue on anomalyco/rune), and
  meanwhile try KWin's "Window Resize" shortcut.*
- **C. Upstream issues.** Three would remove Rustphin-side workarounds:
  expose `drag_resize_window`, expose the display handle, and Wayland file drag
  and drop in RUNE's winit. Filing them publishes text on GitHub, so it waits
  for your yes.
- **D. Pinning.** One RUNE revision for the whole move; an upgrade is a work
  item.

### Size and risk

The largest change since the move to Qt: about 10,000 lines of QML and 10,000
of bridge Rust become RUNE views, with the core, `rustphin-view` and the
platform kept. Risks: RUNE's API churn (pinned), the borrowed Wayland
connection (spike-proven, kept as scenarios), rune-kit components that do not
fit DESIGN.md's look (Rustphin draws its own where they don't), and the time
the parity check takes.

## Test run: findings

> Dated record: the maintainer's run of the GPUI build `fdd9361` (2026-11-09). That interface was replaced by Qt at W-114i (2026-11-14); the build, install notes and findings below describe it, not the current app.

Rustphin build `fdd9361`, installed 2026-11-09 at `~/.local/bin/rustphin`.
Start it from the desktop icon or the application menu (Rustphin, under System).
Dolphin stays your default for folders; nothing here changes that.

For each item, tick the box once tried and write what you saw under **Notes**.
"Fine" is a useful answer too. Anything not listed goes under "Other findings"
at the end. If something crashes or freezes, note the time: the log is in
`journalctl --user --since "<time>"`.

How to rate: **OK** works as expected · **Odd** works but feels wrong · **Broken** fails.

---

### 1. Look and feel (things only your desktop can show)

- [x] **Glass.** Open Rustphin over your wallpaper and over a white window (a web page). Is the frosted background pleasant? Is all text easy to read over the white window?
  Rating: OK · Notes:Perfect.
- [x] **Headings.** "Places", dialog titles and "This folder is empty" should look semibold, like the mockups.
  Rating:OK · Notes:
- [x] **Overall impression** compared with the mockups in `docs/mockup/`. Anything that looks off (spacing, colours, icons)?
  Rating:OK · Notes:

### 2. Daily browsing

- [x] Open your usual folders from Places, the breadcrumb, Back/Forward/Up (Alt+Left, Alt+Right, Alt+Up, Backspace).
  Rating:OK · Notes:
- [x] Switch views with the three modes (details, icons, compact) and zoom (Ctrl+= / Ctrl+-). Are the choices remembered after restarting?
  Rating:OK · Notes:
- [x] **Compact view with your mouse wheel:** does one wheel step scroll a sensible distance sideways?
  Rating:OK· Notes:
- [x] Sorting by Name, Size, Modified (click the headings). Folders stay on top?
  Rating:OK · Notes:
- [x] A very big folder (thousands of files): does it open quickly and scroll smoothly?
  Rating:Odd · Notes: Seems fine, but I don't see any scrollbar on the right where it should be showing ... even when I scroll lol.
- [x] Thumbnails of your photos (JPEG, PNG, WebP, GIF). Do they appear, and quickly enough?
  Rating:OK · Notes:
- [x] Hidden files (Ctrl+H), the filter bar (Ctrl+I or /), type-ahead (type the start of a name).
  Rating:Odd · Notes: Hidden files/folders are shown when enabled but there isn't any visual difference with a regular file/folder, we should reduce opacity of the hidden files/folders so that user can know that they are hidden files/folders... Like Dolphin does...
- [x] Tabs (Ctrl+T, Ctrl+W, Ctrl+Shift+T) and split view (F3). After closing and reopening Rustphin, are your tabs back?
  Rating:OK · Notes:
- [x] A folder you can't open (for example `/root`): "Could not open this folder" with a Back button.
  Rating:OK · Notes:

### 3. File operations (please try on copies, not irreplaceable files)

- [x] Copy, cut and paste (Ctrl+C/X/V) within Rustphin, and between Rustphin and Dolphin, both ways.
  Rating: · Notes:
- [x] Drag and drop between folders, tabs and the split view; drop onto Places.
  Rating: · Notes:
- [x] **Drag a file into an application that isn't a KDE one** (Firefox, Chrome, a GTK app). Does it accept the file?
  Rating: · Notes:
- [x] Rename (F2), new folder (F10), duplicate (Ctrl+D), then undo (Ctrl+Z).
  Rating: · Notes:
- [x] Move to trash (Delete), restore from Trash, empty Trash. Delete for good (Shift+Delete) asks first?
  Rating: · Notes:
- [x] A name conflict (paste where the same name exists): are the choices clear?
  Rating: · Notes:
- [ ] A large copy (a few GB): progress, speed, stopping it halfway. Is anything left behind after stopping?
  Rating: · Notes:
- [ ] Batch rename (select several, F2): try replacing text and numbering.
  Rating: · Notes:
- [x] Properties (Alt+Enter) on a file and a folder; change permissions on a test file.
  Rating:OK · Notes:

### 4. Devices and network (need your hardware)

- [ ] **USB drive:** plug it in; mount it from Devices; open it; eject it.
  Rating: · Notes: Didnt try for now will do later.
- [ ] **Busy drive:** with a file on the USB drive open in another app, try to eject. Does Rustphin say why it can't?
  Rating: · Notes: Didnt try for now will do later.
- [ ] A network folder you use (sftp://, smb://), typed in the location bar (Ctrl+L) or from a bookmark.
  Rating: · Notes: I do not see my Remote folders under/above the Devices in the left sidebar , there should be like in Dolphin ...

### 5. Keyboard and palette

- [x] Actions palette (Ctrl+Shift+P): find and run a few commands; jump to a recent folder.
  Rating:OK · Notes:
- [ ] Any shortcut you use in Dolphin that doesn't work, or does something else here? (See `docs/project/KEYBOARD.md`.)
  Rating: · Notes:

### 6. Opening things

- [x] Double-click files of different types: do they open in the right application? "Open with" lists sensible apps?
  Rating:Odd · Notes: In the context-menu right click, the Open With option shows all the apps but their icons are not the right ones they are folder icons ...
- [x] Running a script or program asks first?
  Rating:Odd · Notes: It does but the popup buttons are "Run (R)" and "Keep (ENTER)" which I dont understand what "Keep" would mean here ... I'd replace that with Do Not Run or Cancel maybe ...
- [ ] "Show in folder" from another app (for example Firefox's downloads) opens Rustphin?
  Rating: · Notes: Wasn't able to test since I gotta make Rustphin the default file manager but I didnt do that.. Ill do it later on.

---

### Other findings

| When | What you did | What happened | What you expected |
| ---- | ------------ | ------------- | ----------------- |
|      |              |               |                   |

### Overall

- Would you use it instead of Dolphin for a day? Why or why not: Not right now. But really soon yes, it needs some refinements on the UI/UX side of things.
- The three things to fix first:
  1. Custom Window Titlebar that fits the design and UI of the app.
     
     2. I would make a switch and put the tab bar where the topbar (action, path bar, etc..) is (see screenshot attached to my message.)
        
        3. Some of the actions that are in the Command Palette / Actions button should be directly in the topbar where back, up ,forward buttons are and on the right side of the path bar too ... (we gotta discuss which actions we would put there.)
        
        4. I would use way more Icons for buttons everywhere.

## Plan: folder sizes in the Size column (W-189)

Asked by the maintainer on 2026-11-22: show each folder's size in the Size
column, calculated fast enough to feel good.

**Status: approved by the maintainer on 2026-11-22 (D-046), all three
proposals as written.**

### In short

Count every child folder at once on an idle-priority thread pool of its own,
splitting very large folders between threads, and show each total as it
arrives, remembering it for the run. Measured here, that is 11–13 times as
fast as the walk Properties does today, and for folders already in the
kernel's cache every size arrives in 44–117 ms, even for `/usr`'s 650,000
files. It needs no daemon, index, root or new dependency.

### What was measured

A throwaway C program totalled every child folder of a folder, read-only,
with the kernel's cache warm; medians of three runs on the maintainer's
machine (16 threads, NVMe).

| Method | `/usr` (btrfs, 651k files) | `/usr/share` (269k) | `/usr/lib` (275k) | build folder (XFS, 571k, 500k in one folder) |
|---|---|---|---|---|
| GNU `du -s` | 1,336 ms | — | — | — |
| one thread, full paths (Properties today) | 1,379 | 567 | 607 | 815 |
| one thread, relative to the open folder (as Dolphin) | 1,062 | 418 | 495 | 639 |
| io_uring, one ring | 1,010 | 359 | 494 | 368 |
| io_uring, 8 rings | 198 | 88 | 99 | 247 |
| 8 threads | 175 | 78 | 71 | 530 |
| 16 threads | 118 | 61 | 53 | 530 |
| 32 threads | 130 | 62 | 58 | 542 |
| **16 threads, large folders split** | **117** | **44** | **54** | **63** |
| **the same at idle priority** | **114** | **48** | **53** | **64** |

- The first folder's size arrived within 0.1–1.2 ms, half of them within
  0.3–27 ms. A folder the size of this repository's `crates` took 0.4 ms.
- More threads than the processor has gain nothing.
- A plain pool cannot speed up one huge flat folder (530 ms): its listing
  must be split between the threads (63 ms).
- io_uring used 1.5–2 times the CPU time and was slower than the threads.
- Idle priority cost nothing on a quiet machine. Its effect on frame times
  has not been measured.
- Memory stayed under 10 MB.
- **Not measured: a cold cache** (dropping it needs root), ext4, spinning
  disks and network filesystems. One indication: a first pass over `/var/lib`
  (72k files) took 249 ms and the second 17 ms, so expect the first visit
  after a boot to be some 15 times slower or worse.

### What others do

- **Dolphin** (its `kdirectorycontentscounterworker.cpp`, read 2026-11-22):
  one thread for all views; stops silently at 10 levels (0.9% of `/usr`'s
  bytes are deeper); counts a hard link each time; reports every 200 ms;
  stays on one filesystem; trusts a cached total while the folder's own
  time is unchanged, which misses a file growing deeper inside.
- **gdu, dua, diskus**: parallel walks of the same kind. Their own published
  tables show about 2–10 times `du`, most on a cold cache.

### Shortcuts that do not work

| Idea | Why not |
|---|---|
| Believe a total until the folder's time changes | the time changes only when its direct entries do |
| Watch every folder below with inotify | one watch a folder, from a limit shared by all the user's programs (524,288 here), and slow to set up |
| fanotify on the whole filesystem | needs `CAP_SYS_ADMIN` |
| btrfs quota groups | per subvolume, not per folder; an administrator must switch them on; btrfs only |
| An index or daemon | work while nobody looks, and a file of the user's folder names to keep (PRIVACY.md) |

### Behaviour

- **Setting:** Settings, Views, "Folder sizes": Calculate (proposed default)
  or Off (the dash, as today).
- **When:** the details view with the Size column on, or a sort by size.
  The rows in view are counted first, then the others. Leaving the folder
  cancels what is left.
- **While counting:** a folder that takes over 100 ms shows its running
  total with an ellipsis ("1.2 GiB…") five times a second. No spinner.
- **Again:** a folder seen before in this run shows its last total at once
  and is recounted behind it. Kept in memory only, for at most 100,000
  folders. Rustphin's own operations, Reload and a change the open folder's
  watch reports also recount.
- **What a size is:** the bytes of the files inside, hidden ones included,
  no depth limit; a hard link once for each folder counted; links not
  followed; other filesystems below not entered. Properties gives the same
  number, through the same walk.
- **Honest gaps:** a total with folders that could not be read shows "+"
  after it and says why in its tooltip. Network and FUSE folders, `/proc`
  and `/sys`, the trash and administrator mode keep the dash.
- **Sorting by size:** folders take their places once every total is in, so
  rows do not jump under the pointer.

### Where the code goes

- `rustphin-platform`: the walk (`openat`, `getdents`, `statx` through
  rustix, already a dependency) with its pool, cancelling, idle priority and
  the filesystem check; Properties' `folder_size` becomes a caller of it.
- `rustphin-core`: totals beside the details, and the sort by them, given
  through a trait as `Trash` is.
- `rustphin-view`: the words and the setting; `rustphin`: draws them.

### Requirement R-025

- [x] With a warm cache every child's size of a 500,000-file tree shows
  within 250 ms on the maintainer's machine, a folder under 10,000 files
  within 50 ms.
- [x] Totals equal `du -s --apparent-size` less the folders' own sizes, on
  fixtures with hard links, links, unreadable folders and deep trees.
- [x] Leaving a folder stops its counting within 50 ms.
- [x] While counting, scrolling keeps R-101 (at most 5% dropped frames) and
  R-102's memory limits hold.

### Order of work

1. The walk, with fault and equality tests, and Properties on it; benchmark.
2. Totals in the model, the sort, the remembered totals.
3. The column, the setting, scenarios on screen, the scroll benchmark while
   counting.

### The maintainer's answers (D-046)

1. **On by default.**
2. **The size of the contents** (it matches the Size of files), not the
   space used on disk.
3. **Local disks only.**

## Plan: KDE service menus (S15, L-003)

Roadmap slice S15 (D-040): "The actions other applications install as service
menus appear in the context menu as in Dolphin." ROADMAP.md asks for a plan and
mockup the maintainer approves before it is built.

**Status: approved by the maintainer on 2026-11-22 (D-044), corrected the same
day against KIO 6.32.0's source (D-045).** The questions at the end are
answered in those two decisions. The mockup is
`docs/mockup/41-service-menus.html`; its colours are the older stylesheet's, so
DESIGN.md's tokens win.

### What it is

Applications and users install small `.desktop` files that add actions to a
file manager's context menu: Filelight's "View Disk Usage Statistics",
KRename's "Rename with KRename", Konsole's "Run In Konsole", scripts users
write themselves. Dolphin reads them through KIO; Rustphin reads the same files
by the same rules. The entries Dolphin gets from C++ plugins (Ark's, KDE
Connect's) are not service menus and cannot be loaded.

### Where they come from

- `kio/servicemenus/*.desktop` under `$XDG_DATA_HOME`, then each
  `$XDG_DATA_DIRS` folder; then `kservices5/*.desktop` there, for files whose
  `ServiceTypes` name `KonqPopupMenu/Plugin`. The first file of a name wins.
- A file is offered only when it is executable or owned by root (KDE's rule
  for running one: a downloaded action cannot run until the user marks it so).
- Read again on a worker thread whenever a window starts, a context menu or
  the palette opens, or Settings › Context menu shows, so a new file needs no
  restart and no watch.

### What a file says, and what Rustphin honours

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

### In the context menu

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

### Safety (R-104)

- The files are untrusted input: the parser is bounded (file size 64 KiB,
  100 actions per file, 500 files), takes bytes, never panics, and
  gets a fuzz target `service_menu` (a real parser, so a real target).
- Running an action is starting a program the user installed and chose from
  a menu, as Dolphin does; it goes through the same launcher as "Open with"
  (no shell, arguments as bytes).
- A file that does not parse is skipped and logged once; the menu never fails
  because of one.

### Requirement R-022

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

### Where the code goes

- `rustphin-platform::service_menus`: finding, reading and parsing the files,
  matching a selection (types, counts), the executable rule.
- `rustphin-view::menu`: placing the actions (top level, Actions, submenus)
  in the menu model; Settings' page in `settings_form`.
- `rustphin`: the menu draws them as other items; launching through
  `launch`.

### Order of work

1. Parser, matching and fixtures, with the fuzz target.
2. The menu's placement and the launcher.
3. Settings › Context menu and the saved switches.
4. Scenarios, documents (KEYBOARD.md unchanged; PRIVACY.md, ARCHITECTURE.md,
   DESIGN.md's status), VALIDATION.

### Questions for the maintainer

1. Actions in one **Actions** submenu as Dolphin does, or all at the top
   level?
2. The **Settings › Context menu** page with a switch per action: wanted now,
   or later?
3. Should the palette list matching actions too?

## Plan: quick preview (S16, L-007)

Roadmap slice S16 (D-040): "Space shows a large preview of the focused entry
without opening an application." ROADMAP.md asks for a plan and mockup the
maintainer approves before it is built.

**Status: approved by the maintainer on 2026-11-22 (D-044), corrected the same
day against the code (D-045: nothing is executed to preview).** The questions
at the end are answered in D-044. The mockup is
`docs/mockup/42-quick-preview.html`; its colours are the older stylesheet's, so
DESIGN.md's tokens win, and its footer gains ↑ and ↓.

### What it does

- **Space** on the focused entry opens the preview; **Space** or **Escape**
  closes it; Page Up and Page Down scroll a text; **←/→** (and **↑/↓**) move the focus through the folder in the
  view's order and the preview follows; **Enter** opens the file with its
  application and closes the preview. Space is free today (KEYBOARD.md);
  type-ahead keeps Space when a name is being typed (a Space within the
  type-ahead interval goes to the name, as in Dolphin's type-ahead).
- The preview is a card over the window, as dialogs are: solid, accent
  outline and halo, on the scrim (D-017; never blurred). It fills about 80%
  of the window and follows its size. Its header names the entry with its type
  icon, then type, size and, for pictures, the dimensions; on the right, "Open
  with <application>" and a close button. Its footer gives the keys and "3 of
  24".
- Motion (MOTION_PLAN.md): the entry's icon flies into the card (shared
  element, `reflow`) and back on close; moving through the folder crossfades
  the body (`settle`); reduced motion fades only.

### What it shows

| Entry | Preview | Bound |
|---|---|---|
| PNG, JPEG, GIF (first frame), WebP, BMP | the picture fitted, the way up its EXIF says, never upscaled past 2× | decoded off the UI thread with the shared image decoder’s limits (128 MiB, 16,384 px, 512 MiB of memory) and Settings' thumbnail size limit; past that limit the facts |
| Text and source (`text/*`, types whose parent is `text/plain` but pictures, audio and video, so an SVG is no source; a file whose name tells no type and whose content is text) | up to 512 KiB or 8,192 lines in the data font, with line numbers and a Copy excerpt button | bytes decoded lossily for display. Selected text and the full shown excerpt can be copied (W-232) |
| PDF | first page through the optional sandboxed renderer, then a cached thumbnail or file facts on failure | the picture-preview file-size limit, 1.5 seconds, 512 MiB of address space, and a 1536 px output edge (W-229, D-050) |
| Video | a still from the first decodable video frame with duration, dimensions and codec when available, then a cached thumbnail or file facts on failure | FFmpeg reads one open descriptor in the same sandbox and with the same bounds as PDF (W-230, D-051) |
| Audio | duration, codec, sample rate and channels when available, alongside any cached thumbnail | a bounded FFprobe call in the same sandbox (W-231, D-052) |
| Any other file (SVG, other documents) | a thumbnail another application already left in the shared cache, the largest up to 512 px; else the facts | a cache lookup; no program is ever started (R-104, D-045) |
| Folders | the number of entries and the first 20 names | counting stops at 100,000 entries and says "more than" |
| Anything without those | the type icon, Type, Size, Modified, Location, "No preview for this type." | — |

While a preview is read the body shows a calm skeleton block and "Reading the
picture…" (no spinner, DESIGN.md); a read that fails says what happened
("This picture could not be read: …") with the facts beneath.

Every read runs on a worker thread, is cancelled when the focus moves on, and
is bounded in size and time (2 s, then the facts view with "Taking too long to
preview"). Previews write no file. PDF and video previews can start their fixed sandboxed renderer (D-050, D-051).

### Requirement R-023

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
    over 16 ms (R-101's rule).
  - [x] The card is announced as a dialog named for the entry; every control
    has a name and the keys work without a pointer (R-107).
- **Validation:** headless window tests (opening, moving, closing, the
  states), bounded-read unit tests, the frame log while moving through a
  folder of pictures, an isolated-session scenario (UI_SCENARIOS.md, new
  QP1–QP4).

### Where the code goes

- `rustphin-view::preview`: what an entry previews as (picture, text,
  thumbnail, folder, facts), the bounds, the header's words, the footer's
  position, moving through the folder.
- `rustphin-platform`: reading the text head and the large thumbnail (both
  exist in part: `images`, `thumbnails`).
- `rustphin::preview`: the card, the keys (through the command table), the
  motion.
- W-227 moved the reads to `rustphin::image_work`, shared across windows with pane thumbnails. Space is prioritized and the two-second fallback remains. A completed folder refresh or a size-limit change refreshes the shown entry.
- W-228 adds a non-modal Preview panel for the active pane’s single selection (L-005). It shares the body, read size and limits with Space. Its lease is released when the selection changes or the panel closes or folds away.

### Questions for the maintainer

1. **Space** as the key (Dolphin has none; GNOME Files and macOS use Space)?
2. Should **↑/↓** move too, or only **←/→** (↑/↓ could scroll a long text)?
3. Syntax colouring for source files: later, or wanted in v0.2.0?
4. Is 80% of the window the right size, or a full-window view?

## Plan: the first symbol's font loading (W-185)

**Status: done (2026-11-27, W-219, W-220; anomalyco/rune#2660 and #2679).**
Proposed on 2026-11-22; on 2026-11-27 the maintainer chose A, and
it went upstream as anomalyco/rune#2657 (the text is in
`upstream/rune-system-font-collection.md`).** Nothing here is built. Since
RUNE `dacf5d89` (W-211) the bundled faces cover → and ✓; the pause below
remains for characters they lack (☃ 304 ms, 漢 239 ms).

### The problem

The first text holding a symbol (U+2100–2BFF: arrows, check marks, stars)
makes RUNE build fontconfig's system collection on the thread that lays the
text out, the UI thread: 266–308 ms, once per process (VALIDATION.md, W-181c).
A file name or previewed text with such a character is enough. R-101's 16 ms
criterion and R-023's fourth are open on it. Rustphin keeps running after its
last window, so it is usually once a session.

The collection is a `thread_local` in RUNE
(`rune-text/src/fonts/system_fonts/fontconfig.rs`), made with `shared: false`,
and no public call fills it: nothing Rustphin does on another thread can warm
it (W-184).

### The choices

| | What | Cost | Needs |
|---|---|---|---|
| A | Change RUNE: one collection for the process, behind a lock, with a public call to build it on a worker at start | a small patch, and the pinned revision becomes a fork until upstream takes it | the maintainer's decision (the toolkit is pinned, D-042), and their yes to publish the fork or an upstream report |
| B | Warm it without changing RUNE: lay out one symbol on the UI thread before the first window is shown | about 0.3 s added to each process start, unseen with "Also start it when you log in" | a measurement first: that a text laid out before the window fills the same collection is not yet tried |
| C | Leave it | one hitch of about 0.3 s a process | a waiver of the two criteria |

### Recommendation

**A, at the next planned RUNE upgrade**: it removes the pause instead of
moving it. Until then C, unless the trial shows the hitch bothers, in which
case B is measured and tried.

### Done when

A name with an arrow, as the first symbol of a process, commits within 16 ms
(`RUNE_COMMIT_BUDGET_MS=16`), a previewed text likewise, and the first window
is no slower than today except as chosen.

## Plan: dependencies to their latest, and what RUNE's drag and drop changes (W-221)

**Status: done (2026-12-02/03).** The maintainer approved all of it; W-221a to W-221c are installed, and the request is anomalyco/rune#3458.
The maintainer asked for the dependencies at their latest and for the best
plan after anomalyco/rune#171 closed (Linux drag and drop complete in RUNE).

### Where things stand (measured 2026-12-02)

- **RUNE:** pinned at `8711d6404` (2026-11-27). Its `dev` is at `e598e8f9b`,
  517 commits on. In a throwaway worktree, Rustphin compiled against it
  without a change (adding `accesskit_unix` to the patch table, which RUNE now
  patches too). Tests: 1,435 of 1,438 pass. The three that fail:
  - `enter_presses_a_dialog_s_focused_button` and
    `enter_on_a_focused_cancel_deletes_nothing`: Return on a focused dialog
    button. Rustphin works around RUNE not pressing buttons on Return (W-202);
    `dev` seems to have changed that, so the workaround and RUNE may now both
    act. To be read in RUNE's source before any change.
  - `a_place_s_icon_is_changed_from_its_menu_and_kept`: the icon picker
    (Enter applies), probably the same cause.
- **crates.io:** only compatible updates wait: jiff 1.1, zbus 6.6, zip 9.9,
  sha2 0.11.3, image-webp 0.2.5. The one newer major release is libc 1.0,
  still an alpha: not taken.
- **RUNE's drag and drop on Wayland (`dev`):**
  - Drags out: `El::drag_out` with a `DragItem` (file URIs, Copy, Move, Link,
    Ask, a snapshot of the element as drag image, `within_app`).
  - Drops in: `El::on_drop_files` with `on_drop_hover`, `on_drop_move`,
    `Tx::drop_point`, and a window-level `App::on_file_drag`. **But its
    `wl_data_offer` only ever accepts Copy** (`set_actions(Copy, Copy)`), and
    the callback is not told which action or keys the drop carried. That is
    the behaviour W-213 fixed in Rustphin's own target (a drop copied instead
    of asking).
- **Rustphin's own drag and drop** (`rustphin-platform::wayland::dnd`, 696
  lines and 622 of tests, plus `desktop.rs`): one `wl_data_device` that both
  takes drops (preferring Ask, then the Move here / Copy here menu, W-213) and
  starts drags out (Copy, Move, Ask). Since W-211 RUNE has a data device of
  its own beside it. A drop from another application (Dolphin) has not been
  seen on screen since then (VALIDATION.md, W-213 to W-217 replay).
- **Minimise:** still KWin's "Window Minimize" shortcut (W-198), though
  RUNE's `Tx::minimize` works on a borderless window since #1998, which is in
  our pin; `Cx::is_maximized` can tell Maximise from Restore.

### What I recommend

1. **W-221a, first: a drop from Dolphin on the build you use.** Two data
   devices now listen on the same window. If RUNE's answers an offer before
   ours (with Copy, or with nothing since we register no `on_drop_files`), a
   drop from Dolphin may copy, ask nothing, or do nothing. Replay G1 with a
   drop from Dolphin in an isolated session before anything else. If it is
   broken, it is fixed first and installed on its own.
2. **W-221b, every dependency at its latest:** RUNE to `dev`'s head of the day
   (`e598e8f9b` or newer) with its patch table, and `cargo update` for the
   compatible updates. Read the Return change in RUNE and either drop
   Rustphin's workaround (if RUNE now presses the focused button on Return,
   and does not also run the default) or adapt it; the three tests say which.
   Re-check `deny.toml`'s three zbus 5 ignores (still RUNE's AccessKit).
   Replay the main scenarios as for W-220. One commit, installed.
3. **W-221c, Minimise and Maximise through RUNE:** `Tx::minimize` in place
   of the KWin shortcut, and the one button showing Maximise or Restore from
   `Cx::is_maximized`. Replay W-198's check, restoring from the panel too. A
   small change that deletes the workaround.
4. **Drag and drop stays Rustphin's own for now.** Moving drags out alone to
   RUNE would keep `dnd.rs` (the drops need it) and save little, while adding
   a second drag source on the seat. Moving drops in would bring W-213's bug
   back. Instead, **with your yes, a feature request upstream**: let
   `on_drop_files` accept the actions a target supports (Copy, Move, Ask),
   take the compositor's choice and the keys held, and report them
   (`Tx::drop_operation` or a parameter). With that, Rustphin can delete its
   drop target and drag source and use RUNE's for both, as W-210 meant to.
   They have answered each request within hours so far.
5. **W-210 becomes "after that request":** delete `wayland::dnd` and the
   second data device, move drops and drags out to RUNE, replay every drag
   scenario (G1, the places, between windows, to and from Dolphin), and post
   the live Linux results on #171, which they asked for.

Order: 1, then 2 and 3 (each its own commit, doctor, replay, install), the
request posted alongside 2. The trial week keeps the build of `ccd8a49` until
2 is installed.

### Not planned

- X11 (`x11` feature): Rustphin is Wayland only; the feature stays off.
- RUNE's in-app typed drag and drop (#3237): Rustphin's drags inside the
  window work and are tested; nothing to gain now.

## Luciole and Rustphin feature comparison

Reviewed December 8, 2026. Luciole baseline is upstream `4399c6ca`, which includes changes after the published `v1.0.0` tag (`785dcadc`). Rustphin baseline is local `main` at `96487d4`, including the W-223 performance work in the maintainer’s `e5f9c6b` trial build. Feature assessments use source and documented behavior. Neither app was exercised side by side, so performance and compositor behavior remain unverified in this comparison. [Luciole source][luciole] · [Luciole v1.0.0][release] · [Rustphin state](../status.md) · [Rustphin validation](validation.md)

**Recommendation.** After the current daily-driver work, start with location completion and recursive filename search. Both solve frequent navigation problems and fit the existing model. Next, give previews one shared work budget and a persistent side panel. Follow with read-only archive browsing. Reuse Luciole’s measurement approach immediately for the open W-205 check. Treat the rest as candidates for future slices.

Rustphin has since implemented folder completion (W-225), recursive filename search (W-226), the shared thumbnail and Space scheduler (W-227), and the optional Preview panel (W-228). The maintainer deferred the reproducible GUI benchmark. [Implementation evidence](validation.md)

### Feature comparison

“Gap” describes an observable difference in the reviewed revisions. Where evidence is incomplete, the table says what could be established. Rustphin roadmap items are marked where applicable.

#### Browsing and navigation

| Feature | Luciole | Rustphin | Gap and evidence |
| --- | --- | --- | --- |
| Views and sorting | Grid, List and Miller columns. Zoom, sortable metadata and optional per-folder views. | Icons, Details and horizontally virtualized Compact. Zoom, sortable metadata and optional per-folder views. | Miller columns show successive folder levels. Compact shows one folder across columns. Both are useful. Rustphin lists Miller columns as L-006. [Luciole views][views] · [Rustphin pane](../../crates/rustphin/src/pane.rs) |
| Grouping and columns | Type and modified-date groups in Grid and List. Extra Items and Location columns. | Reorderable, optional metadata columns with background folder totals. | Rustphin lacks file grouping, a direct child-count column and a location column. Location would be useful first in search results. [Luciole grouping][views] · [Rustphin columns](../../crates/rustphin-view/src/columns.rs) |
| Folder tree and sidebar | Optional sidebar tree and expandable list folders. A narrow window temporarily turns the sidebar into a keyboard-scoped drawer. | Toggleable Places with collapsible custom groups, separators and drive rows. | A folder hierarchy and temporary narrow-window drawer would complement Rustphin’s groups. [Luciole sidebar][sidebar] · [Adaptive sidebar][architecture] · [Rustphin Places](../../crates/rustphin/src/places.rs) |
| Location entry | Breadcrumbs, inline and dropdown completion, always-show-path option and file-path reveal. Completion supports mounted remote locations. | Breadcrumbs and editable location for typed paths, with relative paths, home expansion and remote addresses. | Rustphin’s toolbar has no suggestion flow. File-path reveal is worth wiring to the same flow. [Luciole location controller][location] · [Rustphin toolbar](../../crates/rustphin/src/toolbar.rs) |
| Search and selection | Recursive filename search and current-folder filtering as separate scopes. Pattern selection and reveal in containing folder. | Current-folder substring/glob filtering, type-to-jump, selection inversion and fuzzy palette search. | Recursive search and selecting matches without hiding other rows are separate gaps. Filename search is part of L-001. Luciole excludes content indexing. [Luciole navigation][navigation] · [Luciole scope][scope] · [Rustphin commands](../../crates/rustphin-view/src/commands.rs) · [Rustphin filter](../../crates/rustphin-core/src/filter.rs) |
| Tabs and split windows | Tabs with reopen/duplicate, split panes, tab tear-out, optional single-window policy and last-window session restoration. | Tabs with reopen, drag reorder and keyboard movement, split-pane copy/move, saved tabs and one process serving multiple windows. | Tear-out and a direct Duplicate Tab action are the ideas to borrow. Reorder, reopen and split already exist. [Luciole tabs][tabs] · [Rustphin tab strip](../../crates/rustphin/src/tabs_view.rs) · [Rustphin workspace](../../crates/rustphin-view/src/workspace.rs) |
| Places and recent history | GTK-compatible bookmarks with headings/separators. Optional GVfs Recent view records local files opened or picked. | Dolphin-compatible KDE places and separate foldable personal groups. Searchable, clearable recent folder history in the palette. | Luciole’s Recent answers “which file did I open?” Rustphin’s history answers “which folder was I in?” Shared GTK file history has its own privacy consequences. [Luciole Recent][recent] · [Luciole sidebar][sidebar] · [Rustphin privacy](../privacy.md) |

#### Files, previews and storage

| Feature | Luciole | Rustphin | Gap and evidence |
| --- | --- | --- | --- |
| Thumbnails and Quick Look | Image thumbnails, optional video stills/embedded covers, audio artwork, first PDF page, installed thumbnailers, text previews and media metadata. Shared freedesktop cache. | Space preview for supported raster images, text and folders. Other formats can show a cached thumbnail or file facts. Shared freedesktop cache, bounded reads and separate thumbnail workers per pane. | The gap is generating more formats and richer metadata. Rustphin already has Space preview and shared caching. Luciole’s capabilities depend on installed helpers. [Luciole preview][preview] · [Luciole image pipeline][render] · [Rustphin preview policy](../../crates/rustphin-view/src/preview.rs) · [Rustphin thumbnail policy](../../crates/rustphin-view/src/thumbs.rs) |
| Persistent preview | Resizable, selection-driven side preview that collapses on narrow windows, alongside Space preview. | Space preview and separate Properties. | Add a toggleable side panel using the same preview results as Space. L-005 already describes an information panel. [Luciole preview][preview] · [Rustphin preview UI](../../crates/rustphin/src/preview.rs) |
| Copy, move and conflict handling | Background operations, folder merges, replace/skip/rename choices and apply-to-all. | Background engine, staged copies/moves, folder merges, replace/skip/keep-both and apply-to-all, with retry/skip on failures. | Core overlap. Rustphin’s operation engine and verified cross-filesystem copy-before-delete remain the implementation boundary. [Luciole operations][operations] · [Rustphin engine](../../crates/rustphin-core/src/ops.rs) |
| Transfer controls and results | Pause/resume for local copies and moves, cross-window operation list, bounded finished reports, retry failed items and copy report. | Stop, live transfer cards and speed charts, conflict/failed-item prompts and last-operation problems. | A retained, copyable result report and retry of the failed subset add more value first. Pause/resume touches the execution engine and needs separate work. [Luciole operations][operations] · [Rustphin operation board](../../crates/rustphin-view/src/operation_board.rs) · [Rustphin transfer UI](../../crates/rustphin/src/ops_view.rs) |
| Undo and redo | One shared in-memory operation. Undo and redo preflight and refuse unsafe changes. Some mounted-network jobs are eligible. | In-memory undo stack capped at 100 records with preflight. No redo. | Keep Rustphin’s deeper history. Add checked redo incrementally. Luciole documents that Replace does not restore the overwritten destination. [Luciole undo/redo][undo] · [Rustphin undo](../../crates/rustphin-core/src/ops/undo.rs) |
| File creation, rename and links | Templates, inline adjacent-item rename, batch rename, explicit symlink/hardlink creation and clipboard-image paste. | Templates, inline rename, regex/case/counter batch plans and explicit journal recovery for interrupted batches. Copies symbolic links as links. | Adjacent-item rename, explicit link creation and image paste are separate additions. Rustphin’s recoverable batch plan is a strength. [Luciole operations][operations] · [Rustphin requests](../../crates/rustphin-core/src/ops.rs) · [Rustphin batch recovery](../../crates/rustphin-core/src/ops/batch.rs) |
| Trash and drag/drop | Trash/restore and spring-open folder/Up targets. Dropping an archive on a folder can offer Extract Here. | Freedesktop Trash/restore, spring-open targets and compositor-mediated file clipboard/drop. | Spring opening and trash already exist. An archive action on a suitable drop would be new. W-210 tracks RUNE drop action negotiation. [Luciole operations][operations] · [Rustphin pane operations](../../crates/rustphin/src/pane_ops.rs) · [Rustphin work items](work-items.md) |
| Archive create/extract | ZIP, TAR families and 7z creation. Password prompts and provider-dependent extraction, including split ZIP input. | ZIP, TAR families and 7Z creation and extraction, ZIP/7Z password prompts and foreign-format extraction through libarchive/installed helpers. Includes extract-then-trash and an optimized archive pipeline. | Rustphin already covers archive creation, extraction and encrypted inputs. Split ZIP handling and dropping an archive to extract it are narrower ideas. Format support depends on the reader. [Luciole archives][archives] · [Rustphin archive formats](../../crates/rustphin-core/src/archive.rs) · [Rustphin archive engine](../../crates/rustphin-core/src/ops/archive.rs) |
| Archive browser | Read-only archive tree with sortable members, selective extraction, nested archive navigation and member opening. | Whole-archive operations. Archive browsing is planned in L-011. | Start with read-only listing and selected-member extraction. Nested archives and opening members add scratch storage and lifecycle policy. [Luciole archive controller][archive-controller] · [Rustphin requirements](../requirements.md#later-not-in-the-mvp) |
| Folder sizes and disk usage | Background sizes and a separate treemap/sunburst based on allocated blocks, with hardlink deduplication, scan limits, mount boundaries and actions to free space. | Background recursive folder sizes, Properties totals and drive-capacity rings. | An interactive breakdown of which children use the disk is new. A drive-capacity ring answers a different question. [Luciole Disk Usage][disk] · [Rustphin tree walker](../../crates/rustphin-platform/src/tree_size.rs) · [Rustphin drive view](../../crates/rustphin/src/drive_view.rs) |
| Properties and bulk changes | Image/video/PDF facts, symlink target and status, multi-item/recursive permission and ownership jobs, ACL editor and per-item report. | Properties with permission editing, image facts, links and checksum calculation/verification. | Media facts, bulk permissions and ACLs add capability. Rustphin’s checksum verification is a differentiator in the reviewed UI. [Luciole Properties][preview] · [Rustphin Properties](../../crates/rustphin/src/properties.rs) |
| Drives and encrypted volumes | Drive management and an explicit UDisks2 LUKS unlock prompt. | UDisks2 drive discovery, mount/unmount/eject and display of already-unlocked encrypted volumes. | Rustphin has no passphrase/unlock path in the inspected device actions. [Luciole drives][sidebar] · [Rustphin UDisks2](../../crates/rustphin-platform/src/devices.rs) |

#### Desktop integration and distribution

| Feature | Luciole | Rustphin | Gap and evidence |
| --- | --- | --- | --- |
| File manager and picker | FileManager1 and a separate xdg-desktop-portal FileChooser backend for Open/Save, selected through portal configuration. | FileManager1 and desktop folder-dialog use for Extract to…. | Providing a system file picker is a new product surface. Calling a picker and serving FileManager1 do not provide it. [Luciole FileManager1][fm] · [Luciole picker][picker] · [Rustphin FileManager1](../../crates/rustphin-platform/src/file_manager.rs) · [Rustphin archive plan](plans.md) |
| Remote browsing and devices | SFTP/SMB/WebDAV through GVfs, plus Network discovery, mounted shares and MTP with provider-specific transfer behavior. | kio-fuse integration recognizes SFTP, SMB, WebDAV and other KIO schemes, including saved Dolphin network-folder links. Live remote interoperability remains open in STATE. | Protocol labels overlap. Network discovery and a first-class phone workflow are differences. Test what KIO exposes before designing a new backend. Luciole’s discovery performs network I/O. [Luciole network][network] · [Luciole operations][operations] · [Rustphin remote integration](../../crates/rustphin-platform/src/remote.rs) |
| Administrator mode and extensions | GVfs `admin:///` with Polkit, Open With, terminal and user-installed executable scripts. | KDE kio-admin helper, Open With, terminal and KDE service menus. | Administrator mode and extension actions exist in both. Rustphin can borrow action discoverability while retaining its KDE integration. [Luciole operations][operations] · [Luciole scripts][scripts] · [Rustphin admin design](../architecture.md) · [Rustphin service-menu UI](../../crates/rustphin/src/services.rs) |
| Settings, themes and shortcuts | In-app Settings, file-watched TOML, palette and icon-theme updates, configurable bindings and translations. | Searchable Settings, TOML persistence, changes broadcast between windows when made in-app, frosted/opaque design and a searchable shortcut reference. | External reload, rebinding and translations are gaps. Preserve Rustphin’s semantic design tokens and damaged-settings protection. [Luciole configuration][config] · [Luciole theming][theming] · [Rustphin preferences](../../crates/rustphin/src/prefs.rs) · [Rustphin settings](../../crates/rustphin-view/src/settings_form.rs) |
| Accessibility | Keyboard navigation and defined focus handling. A screen-reader integration equivalent to Rustphin’s was not established in the reviewed sources. | RUNE/AccessKit with AT-SPI roles and recorded checks. Remaining keyboard and acceptance replays are tracked. | Retain native accessibility checks as new views are added. [Luciole navigation][navigation] · [Luciole architecture][architecture] · [Rustphin acceptance](../requirements.md) |
| Packaging and verification | Multi-distribution packages and Nix configuration, hosted CI and a release signature policy. | In-tree Arch PKGBUILD and local `rust-tc doctor` gate. | Borrow release verification and clearer install/optional-capability docs. Hosted CI would require revisiting D-037. [Luciole packaging][packaging] · [Luciole signing policy][maintainers] · [Rustphin Arch package](../../packaging/arch/PKGBUILD) · [Rustphin decisions](../decisions.md) |

#### Rustphin strengths to preserve

- **Keyboard navigation and Plasma integration.** Rustphin’s fuzzy palette combines commands, places, tabs and recent folders. Its Compact view, foldable user-defined Places groups, KDE service menus and KWin blur fit the current desktop workflow. Luciole’s closest equivalents are list/column navigation, bookmark headings and executable script actions. [Rustphin palette](../../crates/rustphin/src/palette.rs) · [Rustphin architecture](../architecture.md) · [Luciole views][views] · [Luciole scripts][scripts]
- **Recovery and inspection.** Keep the 100-entry undo history, interrupted batch-rename recovery, file checksum verification and live transfer speed charts. Luciole offers one-operation redo and richer media inspection. [Rustphin undo](../../crates/rustphin-core/src/ops/undo.rs) · [Batch recovery](../../crates/rustphin-core/src/ops/batch.rs) · [Properties](../../crates/rustphin/src/properties.rs) · [Transfer UI](../../crates/rustphin/src/ops_view.rs) · [Luciole undo/redo][undo] · [Luciole Properties][preview]

### What Rustphin should adopt

#### Highest value

1. **Asynchronous location completion.** Offer a short keyboard-operable list of folder suggestions from the existing location field, with Tab to complete and Escape to dismiss. Use the active pane and edit generation to reject late answers. Start with local paths, preserve raw filename bytes, and let users submit an unavailable remote address without waiting on suggestions. [Luciole completion worker][completion] · [Location controller][location]
2. **Cancellable recursive filename search.** Make search scope explicit and preserve the current filter and type-to-jump defaults. Stream bounded results off the UI thread, show each result’s containing folder, and reveal the selected result in place. Keep the first pass local and part of L-001. [Luciole search worker][search] · [Luciole navigation][navigation]
3. **A reproducible GUI benchmark using isolated profiles.** Borrow Luciole’s nested-compositor driver, cold/warm thumbnail cache scenarios and sampled process-tree memory. Exercise Rustphin’s current RUNE build at 500,000 entries with its own first-row, longest commit and frame-pacing signals. Sample image-heavy scroll, two windows and rapid preview changes. Luciole’s mapped-window and CPU-idle timings measure different endpoints from Rustphin’s R-101. Re-measure W-205 after W-223. Consider Luciole’s viewport-driven metadata batches only if traces show metadata is a remaining bottleneck. [Luciole GUI benchmark][bench] · [Luciole architecture][architecture] · [Rustphin recorded measurements](validation.md) · [R-101](../requirements.md#r-101--responsiveness-at-scale)
4. **One bounded scheduler for preview and thumbnail work.** Give explicit previews priority over visible-row thumbnails and prefetch. Deduplicate requests across panes, cancel when the last interested view leaves, key results by file revision and target size, and budget decoded images by bytes. Supervise heavier document and video decoders in resource-limited child processes with restricted file/network access and a metadata fallback. Check cross-app thumbnail reads, stale completions and same-second edits while preserving the freedesktop disk cache. [Luciole rendering design][render] · [Luciole decoder process][provider] · [Rustphin per-pane thumbnail state](../../crates/rustphin-view/src/thumbs.rs)
5. **An optional side preview and broader preview types.** Reuse Space preview’s data and fallback. Add a side pane with a saved width, automatic collapse on narrow windows and keyboard access. Add PDF first page, a video still and useful metadata in that order. Text selection/copy and a larger text excerpt surface are smaller improvements. Defer arbitrary installed thumbnailers until dependency and sandbox behavior are settled. [Luciole preview][preview] · [Luciole rendering design][render]
6. **Read-only archive browsing.** Add an explicit Browse Archive action and virtual member listing. Route selective extraction through Rustphin’s existing path checks, staging and conflict handling. Add nested browsing and member opening after private scratch cleanup and size limits are designed. [Luciole archive browser][archives] · [Rustphin archive engine](../../crates/rustphin-core/src/ops/archive.rs)

#### Good follow-on slices

7. **Type/date grouping and a direct Items column.** Group in Details and Icons, preserve selection through metadata updates, and keep group headings compatible with virtualization. Count direct children separately from recursive bytes. Start with grouping by modified date for Downloads and screenshots. [Luciole views][views]
8. **Adaptive Places and lazy tree navigation.** Preserve the user’s docked preference when a narrow window temporarily uses a drawer. Keep focus and drops inside the open drawer. Grow a folder tree lazily and independently from pinned-place groups. [Luciole sidebar][sidebar] · [Adaptive sidebar design][architecture]
9. **Miller columns as an additional view.** Prototype one directory per column, explicit keyboard focus, bounded live columns and branch-specific cancellation. Test where Paste, Create Folder and breadcrumbs point when focus is in a parent column. Keep Compact available. [Luciole Miller columns][miller] · [Luciole views][views]
10. **Clearer completed-operation reports and checked redo.** Name the undo action, retain a small list of finished jobs, allow copying a report and retry only failed items. Start redo with creation/rename using identity checks, conflict revalidation and normal engine requests. Consider local copy/move pause separately, with explicit safe pause points and cancellation while paused. [Luciole operations][operations] · [Luciole undo/redo][undo]
11. **Disk Usage for a local folder.** Start with a ranked list of allocated space, same-filesystem walking, hardlink deduplication and clear partial results. Reuse the walker’s cancellation and mount-boundary policy. Add a keyboard-operable treemap after the ranking is reliable. [Luciole disk usage][disk] · [Luciole scanner][disk-src]
12. **Small actions with repeat use.** Add Select by Pattern, adjacent-item rename, duplicate tab and a keyboard-accessible Move Tab to New Window before implementing drag tear-out. Add explicit symlink creation before hardlink creation and keep both in the operation engine. Show an archive-specific extraction action on supported drops when drop negotiation is settled. [Luciole views][views] · [Luciole tabs][tabs] · [Luciole operations][operations]
13. **A real LUKS unlock flow.** Use the existing UDisks2 layer and the system authorization agent. Represent locked and unlocked devices separately, handle cancellation/failed unlock and keep passphrases out of settings and logs. Verify through the fake service before a hardware trial. [Luciole drives][sidebar] · [Rustphin UDisks2](../../crates/rustphin-platform/src/devices.rs)
14. **Validated shortcuts and external settings reload.** Add per-context shortcut overrides to the existing central command table. Keep collision and text-input behavior covered. Apply external TOML changes only after a complete parse and retain the last usable configuration on a failed edit. Invalidate icon caches on KDE icon-theme changes. Add translation infrastructure when there is a need to localize UI, including plural forms and keyboard names. [Luciole keybindings][keys] · [Luciole configuration][config] · [Luciole icon invalidation][render-icons] · [Rustphin commands](../../crates/rustphin-view/src/commands.rs)
15. **Release packaging and verification.** Document optional dependencies by capability. Adopt Luciole’s verified release-tag and source-archive workflow within Rustphin’s maintainer-controlled release process. Publishing a signed checksum alongside artifacts would make download verification easier. Start with the existing Arch target and local quality gate. [Luciole packaging][packaging] · [Luciole signing policy][maintainers] · [Luciole release workflow][workflow]

#### Defer until there is demand or a scope decision

- **Focused additions.** Clipboard-image paste, custom folder icons, and bulk/recursive permission editing each have a clear use case. Bulk edits need a scoped preview, a symlink/mount policy and a per-item report before they operate on a tree. For Recent Files, consider an opt-in local list with a clear action before sharing state with other desktop apps. [Luciole operations][operations] · [Luciole Properties][preview] · [Luciole Recent][recent]
- **FileChooser portal.** Consider only if Rustphin should serve Open/Save for other applications. Modal parenting, selection policy, filtering, supported URI schemes and fallback picker behavior deserve a separate slice. [Luciole picker][picker] · [Luciole chooser policy][chooser]
- **Network discovery, MTP and distribution breadth.** Confirm real KIO-backed remote workflows first. Assess phone integration within the existing provider boundary. In-process discovery or a move to GVfs would change Rustphin’s KDE or network commitments. Additional packages and hosted CI can follow maintainer demand and the project’s release decisions. [Luciole network][network] · [Rustphin decisions](../decisions.md)
- **Keep the existing foundations.** Both apps already use background jobs, Linux directory/metadata fast paths, virtualized views, a shared thumbnail disk cache and a single process for multiple windows. Rustphin should keep RUNE, its KDE service menus, byte-safe paths, operation-engine checks and recoverable batch rename. Luciole’s C++/OpenGL stack and script menu are implementation choices with little benefit to Rustphin’s current architecture. [Luciole architecture][architecture] · [Rustphin architecture](../architecture.md) · [Rustphin W-223 evidence](validation.md)

### Baseline notes

- Rustphin’s README still frames quick preview and service menus as upcoming. Both have active UI entry points in local `main`, and `packaging/arch/PKGBUILD` is present. The guide above treats those as implemented. The fallback to cache/facts for unsupported preview formats is a current limit. [README](../../README.md) · [Preview command](../../crates/rustphin-view/src/commands.rs) · [Service-menu UI](../../crates/rustphin/src/services.rs)
- The existing W-205 status still reflects earlier first-commit measurements. W-223 documents later improvements and headless results. A matching side-by-side compositor run would be required to rank the apps for startup, large-directory responsiveness or memory. [Rustphin validation](validation.md) · [Luciole benchmark driver][bench]
- Luciole’s source is MIT licensed. These recommendations use its behavior and architecture as references for Rustphin-native implementations. Any later source reuse should carry the required notices and receive the project’s usual dependency/license review. [Luciole license][license]

[luciole]: https://github.com/noctalia-dev/luciole/tree/4399c6ca297478292e8ce2de66490bdfb1195f11
[release]: https://github.com/noctalia-dev/luciole/releases/tag/v1.0.0
[views]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/docs/user/views.md
[navigation]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/docs/user/navigation.md
[sidebar]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/docs/user/sidebar.md
[scope]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/SCOPE.md
[tabs]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/docs/user/tabs-and-windows.md
[recent]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/docs/user/recent.md
[preview]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/docs/user/preview-and-properties.md
[operations]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/docs/user/file-operations.md
[undo]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/docs/user/undo-redo.md
[archives]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/docs/user/archives.md
[disk]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/docs/user/disk-usage.md
[picker]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/docs/user/file-picker.md
[network]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/docs/user/network.md
[scripts]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/docs/user/scripts.md
[config]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/docs/user/configuration.md
[theming]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/docs/user/theming.md
[keys]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/docs/user/keybinds.md
[architecture]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/docs/design/architecture.md
[render]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/docs/design/rendering-images.md#thumbnail-and-preview-pipeline
[render-icons]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/docs/design/rendering-images.md#icon-theme-updates
[provider]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/src/thumbnails/provider_process.cpp
[location]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/src/app/page/location_bar_controller.cpp
[completion]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/src/browser/path_completion.cpp
[search]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/src/fs/recursive_search.cpp
[bench]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/tools/bench/gui_bench.py
[archive-controller]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/src/app/page/archive_controller.cpp
[disk-src]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/src/fs/disk_usage_walk.cpp
[miller]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/src/browser/miller_columns.cpp
[fm]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/src/app/file_manager_service.cpp
[chooser]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/src/browser/chooser_policy.cpp
[packaging]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/PACKAGING.md
[maintainers]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/MAINTAINERS.md
[workflow]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/.github/workflows/release.yml
[license]: https://github.com/noctalia-dev/luciole/blob/4399c6ca/LICENSE
