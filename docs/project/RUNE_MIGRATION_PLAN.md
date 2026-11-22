# Plan: moving the interface from Qt 6 and QML to RUNE (W-173)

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

## Short answer

The spike passed every criterion that decides whether RUNE can carry
Rustphin, including the three things RUNE itself lacks on Wayland (blur
behind the window, files dropped in, files dragged out), which Rustphin's
platform layer now does on RUNE's own Wayland connection. Two things need work
before the switch: resizing a window that draws its own title bar (RUNE has no
edge resize), and the very first start with an empty shader cache (1.1 s). Both
have a plan below. **Recommendation: build the RUNE interface beside the Qt
one (W-173b–h), then switch (W-173i).**

## Spike results (W-173a, 2026-11-21)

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

## What would improve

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

## What would not improve, and what costs more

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

## Rules for the RUNE interface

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

## Crates after the switch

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

## How the move is done

As for Qt: built beside, no new features in either interface during the move
except fixes, then one switch commit. `rust-tc layers` gains the rule that
RUNE stays out of `rustphin-core`, `rustphin-platform` and `rustphin-view`.

## Work items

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

## Decisions for the maintainer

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

## Size and risk

The largest change since the move to Qt: about 10,000 lines of QML and 10,000
of bridge Rust become RUNE views, with the core, `rustphin-view` and the
platform kept. Risks: RUNE's API churn (pinned), the borrowed Wayland
connection (spike-proven, kept as scenarios), rune-kit components that do not
fit DESIGN.md's look (Rustphin draws its own where they don't), and the time
the parity check takes.
