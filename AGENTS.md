# AGENTS.md

## Project overview

Rustphin is a file manager for KDE Plasma on Wayland, written in Rust. It is a re-architecture of KDE's Dolphin (not a line-by-line port) with a dark frosted-glass UI, place groups, a command palette and advanced batch rename.

- Language: Rust, edition 2024, minimum version 1.100 (D-035).
- UI: RUNE (D-042), a retained-mode Rust toolkit pinned to one revision, with blur and drag and drop on its Wayland connection from `rustphin-platform`. It replaced Qt 6 Quick and QML through cxx-qt at W-173i (2026-11-21; the last Qt version is commit `30215e8`), which had replaced GPUI at W-114i (the last GPUI version is commit `72ccb06`).
- Platform: Linux on Wayland only. No X11, macOS or Windows code.
- Licence: GPL-3.0-or-later. Every dependency must be GPLv3-compatible.
- Repository: branch `main`, pushed to GitHub at `https://github.com/PerkyZZ999/Rustphin.git` (remote `origin`, D-037). There is no hosted CI: `rust-tc doctor` run locally is the gate. Push only when the maintainer asks, and only commits that passed doctor.

## Read this first

The project follows a gated workflow. Its documents are the source of truth and live in `docs/` (records in `docs/history/`):

| File | Use it for |
|---|---|
| `docs/status.md` | Current phase, blockers and the next action. Read it before doing anything; update it when you finish. |
| `docs/history/work-items.md` | The queue for the current slice. Work from here. |
| `docs/requirements.md` | Slices S1–S16 and which requirement each covers. |
| `docs/requirements.md` | Requirements R-001… with acceptance criteria. `docs/requirements.md` maps the open criteria to their evidence. |
| `docs/decisions.md` | Locked decisions and assumptions. |
| `docs/architecture.md` | Crates and modules, data flow, trust boundaries, failure modes, test strategy. |
| `docs/history/validation.md` | Evidence log. Append an entry for every gate or check you actually ran. |
| `docs/history/plans.md` | Constraints, risks and measurements from the feasibility phase. |
| `docs/testing.md` | The UI checks to replay through kwin-mcp after UI changes. |
| `docs/keyboard.md` | Every key, compared with Dolphin's. A test in `rustphin-view` (`commands`) checks the command table against it. |
| `docs/privacy.md` | Every file Rustphin reads or writes in the home folder, what it holds and how to clear it; connections. |
| `docs/architecture.md` | Administrator mode: design and threat model. |
| `docs/history/plans.md`, `docs/history/plans.md` | The W-079 design pass: brief and screen structure. The screens are drawn in `docs/mockup/` (HTML, one page per screen); `docs/DESIGN.md` holds the adopted design and says what is implemented. |

**The documents in `docs/` are the source of truth for behaviour and design.** A change to behaviour, a file written, a key, a command, a crate's responsibility or the look updates the relevant document first, or in the same commit. A document that disagrees with the code is a bug: fix whichever is wrong, and never leave the two apart. Dated records (docs/history/validation.md entries, docs/decisions.md records, docs/history/plans.md findings) are history and are not rewritten; add a new entry instead.

`docs/DESIGN.md` is the reference for the visual design (decision D-017). Its front-matter tokens are authoritative and `crates/rustphin-view/src/colors.rs` (colours, with the contrast tests) and `metrics.rs` (spacing, sizes, type) implement them; `crates/rustphin/src/theme.rs` hands them to RUNE (decoding the sRGB tokens to RUNE's linear colours). Change the document first, then the tokens, and keep its "Implementation status" section true. After editing it, run `npx @google/design.md lint docs/DESIGN.md` and fix any errors.

Rules that follow from it:

- **Locked decisions are binding.** D-002, D-003, D-006, D-008 to D-011 and D-017 may not be changed or worked around (D-001, the GPUI toolkit, was superseded by D-034). If one blocks you, stop and raise it with the user; changing it needs their approval and a superseding record.
- **Evidence over claims.** Never record a check as passed unless you ran it. Say what was observed, inferred or not verified.
- **One slice at a time.** Implement the current slice's work items; do not start later slices' features.
- Ask the user before: changing MVP scope, locking or changing a decision, anything destructive, publishing anything.

## After every task

A task is one work item or one coherent step. When it is done, in this order:

1. Run all checks: `rust-tc doctor`. Fix every failure; do not suppress findings to get a pass.
2. Update `docs/` (`docs/history/work-items.md`, `docs/history/validation.md`, `docs/status.md`) to match what was done and what was actually verified.
3. Commit (see [Commits](#commits)).

Do not start the next task with failing checks or uncommitted work.

## Required skills

Load and follow these skills whenever the work matches. They are mandatory for this project.

| Work | Skill |
|---|---|
| Writing, reviewing, fixing or auditing any test | `~/.agents/skills/devops-quality/testing-suite` (read its `references/rust.md`) |
| Any frontend, visual design or UI/UX work | `~/.agents/skills/web-design/craft-beautiful-frontend` |
| Adding, choosing or reviewing icons | `~/.agents/skills/web-design/iconography-frontend-ui` |

Notes on applying them here:

- Testing: every new test must pass the two litmus tests (fails when the behaviour breaks; survives a refactor). Prove new tests by breaking the code under test and seeing them fail. A bug fix starts with a failing regression test.
- The two design skills are written for web CSS. Apply their rules, tables and quality gates to the RUNE interface: all visual values come from `docs/DESIGN.md` through the tokens in `crates/rustphin-view/src/colors.rs` and `metrics.rs` (4-pixel spacing grid, semantic colour names, one 2-pixel corner radius); text meets WCAG AA and is covered by the contrast tests there; state is never shown by colour alone; every empty, loading and error state says what happened and what to do; interface icons are the bundled Lucide SVGs (`crates/rustphin/icons`, turned into RUNE icons by `build.rs`), file-type icons come from the icon theme (`rustphin-platform`'s `icons`), all sized on the 4/8-pixel grid, and icon-only buttons carry a tooltip.

## Architecture rules

Cargo workspace, dependencies point one way: `rustphin` (RUNE) → `rustphin-view` → `rustphin-platform` → `rustphin-core`.

| Crate | Contains | Must not |
|---|---|---|
| `rustphin-core` | The directory model and its snapshots (`model`, `entry`, `details`), its folders' totals and their counting (`folders`, `model/counting`), sorting, the name filter, selection, recent folders, fuzzy matching (`search`), permission bits (`mode`), the batch-rename plan (`rename`), archive formats with the entry-name and link rules (`archive`), and the operation engine (`ops`: requests, undo, the batch-rename journal, compress and extract, a fault-injecting filesystem for tests). The engine reaches the filesystem, the trash and the archive formats it does not read itself only through the `Fs`, `Trash` and `ForeignReader` traits it is given, and folders' sizes only through `FolderWalker` | Depend on RUNE, cxx, Wayland or D-Bus crates, or on libarchive (which reaches the engine through `ForeignReader`) |
| `rustphin-platform` | XDG locations and atomic writes of Rustphin's files (`xdg`, `config`), the file clipboard, UDisks2 devices, the freedesktop trash, thumbnails, the quick preview's bounded reads (`preview`), KDE's places file, MIME types, icon themes, applications and `mimeapps.list`, KDE service menus (`service_menus`), `kdeglobals`, templates, the terminal, properties (with the user's groups and a picture's header), the parallel walk behind folders' sizes (`tree_size`) and checksums (`checksum`), the FileManager1 and single-instance services, autostart, `/proc` facts, the C allocator's arena limit, large-block threshold and release of free memory (`memory`), KWin's window menu (`window_menu`), blur behind a window and drag and drop with other applications on the toolkit's Wayland connection (`wayland`, D-042), the administrator helper client (`AdminFs`), kio-fuse remote folders, the byte-preserving `file://` URI codec, and the reader of other archive formats (`libarchive`, `archive_tool::ForeignArchives` with its 7-Zip/unrar fallback). The only crate allowed `unsafe` | Depend on RUNE or cxx |
| `rustphin-view` | Interface logic free of any toolkit, as plain data and functions: the command table and keys (`commands`); one pane's state between snapshots (`pane_state`) and its wording (`pane`); the details view's columns, their order and fit (`columns`); what an action on the selection means (`selection_actions`); one entry's Properties as both interfaces show them (`properties_entry`); the operations' sequencing, wording, questions and speed (`operation_board`, `operations`, `questions`, `transfer`); tabs and split views (`workspace`, `tabs`, `session`); the places panel's state, rows and groups (`places_panel`, `groups`, `place_menu`, `place_icons`) and a drive's Properties (`drive_properties`) and an entry's Properties window (`properties_window`); context menus (`menu`, with `OpenMenu`), where service menus' actions go (`service_menus`) and Open with's application chooser (`app_chooser`); palette results and recent folders (`palette`, `history`); what previews as what and the quick preview's words (`preview`); settings, Settings pages, each folder's view, the size new windows open at and the policy for damaged saved files (`settings`, `settings_form`, `preferences`, `folder_views`, `window_size`, `saved_file`); the toolbar's items, dialogs, Properties, archive menus, remote-folder wording, view geometry, formats (with the words for folders' sizes), icon names; the design tokens (`colors`, `metrics`) | Depend on RUNE or cxx |
| `rustphin` | The binary and its interface on RUNE (W-173, D-042): one process per session that serves later launches and `FileManager1` (`service`), the window (`app`), its own title bar (`chrome`), the tabs and split views (`tabs`, `tabs_view`), the pane (`pane`), the toolbar and location bar (`toolbar`), keys and commands from `rustphin_view::commands` (`keys`, `commands`), the command palette and recent folders (`palette`, `history`), the Space card and shared preview body (`preview`), the optional Preview panel (`preview_panel`), and the shared pane thumbnail and preview scheduler (`image_work`, `pane_thumbs`), menus drawn in the window (`menu`), the file operations' hub, notices, questions, transfer and problems dialogs (`hub`, `ops_view`, `pane_ops`), pictures it rasterizes (`ring`, `graph`), an entry's Properties window (`properties`), a drive's Properties (`drive_view`), batch rename, Compress to… and Extract to… (`op_dialogs`), Settings (`settings`, the window in `settings_window`), administrator mode (`admin`), shared controls, dialog cards and scrims, sections and dividers (`widgets`), the element keys of panes and places and what a picked path names (`target`), DESIGN.md's motion tokens as springs and transitions (`motion`), what the window starts outside itself (`launch`), the service menus' shared reading and matching off the UI thread (`services`), remote folders (`remote`), the places panel (`places`) and its icon picker (`place_icon_view`), its Wayland services (`desktop`), DESIGN.md's tokens as RUNE colours (`theme`, decoding sRGB to RUNE's linear colours), the Lucide icons from `build.rs` (`icons`) | Touch the filesystem directly for changes; hold logic that `rustphin-view` can hold; depend on GPUI or cxx |

The layering is enforced by `rust-tc layers` (part of `rust-tc doctor`): the core may not depend on GPUI, Wayland, zbus, cxx or RUNE crates; the platform layer and `rustphin-view` not on GPUI, cxx or RUNE; `rustphin` not on GPUI or cxx. `deny.toml` bans `gpui-kit` and `gpui-pre`, and every HTTP client, TLS stack and telemetry crate (R-108, D-018).

- Listing, metadata, sorting and file operations run off the UI thread and reach the UI as immutable snapshots over channels. Pane thumbnails and Space previews share a process-wide worker pool (W-227). No Tokio or other general async runtime in the core (D-009).
- All file mutations go through the core's operation engine (D-011): write under a temporary name then rename; verify before deleting a move's source; never overwrite or permanently delete without an explicit user choice; delete means trash.
- File names are bytes. Never assume UTF-8; never `unwrap` a name conversion. Paths stay `PathBuf` and names `Vec<u8>` through the interface; lossy text is for display only.
- Rustphin's own files are written through `config::write_atomic` (private temporary file, sync, rename). A saved file that cannot be read, is damaged or is from a newer format is kept as it is for the whole run and the user is told (`saved_file` for settings, place groups and folder views; `session` for the saved tabs). docs/privacy.md lists every such file.
- The file clipboard lives in `rustphin-platform` behind a trait with runtime detection and a fallback (D-010). Blur is asked for with `ext-background-effect-v1` on RUNE's Wayland surface (`rustphin-platform::wayland`), with the opaque theme when KWin offers none.
- Place groups are stored in Rustphin's own config, never inside KDE's `user-places.xbel` (D-008).

## Setup

Requirements: Rust through rustup (stable, plus the `1.100.0` toolchain for the minimum-version check), a Wayland session with Vulkan (RUNE draws through wgpu), libwayland 1.23 or later, libarchive (linked by `rustphin-platform`), and the Rust-Toolchain tools: `rust-tc`, `just`, `cargo-deny`, `cargo-shear`, `cargo-nextest`, `cargo-hack` (`cargo-llvm-cov` for optional coverage, `cargo-mutants` for mutation testing, nightly Rust with `cargo-fuzz` and Miri for fuzzing and `rust-tc miri`). Install instructions are in `../Rust-Toolchain/RUST-TOOLCHAIN.md`. At run time Rustphin also uses, when installed: kio-fuse (remote folders), kio-admin (administrator mode), 7-Zip or unrar (archives libarchive cannot read).

```bash
rust-tc run                # build (release) and run, opening the home folder
rust-tc run ~/Documents    # open a specific folder
```

Arguments after `--rune` go to RUNE's own tools (`--rune --snap out.png` renders headless; give it an isolated `HOME`; `RUSTPHIN_RUNE_TOOLS_WINDOW=settings` or `=properties` renders the Settings window or the folder's Properties instead).

Command line: `rustphin [folder…]` opens the folders (a file opens the folder that holds it), else the saved tabs; `--background` starts without a window; `--quit` ends the running Rustphin.

Environment variables: `RUSTPHIN_ADMIN_BUS=session` (UI tests only) makes administrator mode look for KDE's kio-admin helper on the session bus, where `cargo run -p rustphin-platform --example fake_admin_helper -- <sandbox>` stands in for it; never test administrator mode against the real helper, which would ask for the maintainer's password on the real desktop (docs/testing.md, AD1–AD4). `RUSTPHIN_OPAQUE=1` forces the opaque theme; `RUSTPHIN_LOG=debug` sets the log level (default `info`; logs go to stderr). In test sessions the window shows over AT-SPI once the session's accessibility bus is enabled (Known gotchas, RUNE). `RUSTPHIN_FRAME_LOG=1` makes each opened folder log a "first entries" line on stderr: the time from asking for the listing to the frame that showed its rows, and Rustphin's own memory (W-073g), and each quick preview a "preview" line: the time from Space or an arrow to the frame that showed it (R-023). `RUSTPHIN_SCROLL_BENCH=1` does the same and also makes the active list scroll itself, once a folder of more than 1,000 entries has finished loading; every 1,200 frames it logs a "scroll benchmark result" line, counting as dropped each interval over 1.5 × the median and passing at most 5% dropped (D-019, `pane::frame_report`). `RUSTPHIN_MOTION_BENCH=1` instead switches the active list's view and sort order every second on such a folder, each change animated, and logs a "motion benchmark result" line by the same rule, idle gaps between changes left out (docs/history/plans.md); it leaves the folder's saved view on its last step, so give it an isolated `HOME`. That is how frame rate is measured (see W-013 and W-085 in `docs/history/validation.md`). Tests of the core also use `RUSTPHIN_TEST_KILL_*` and `RUSTPHIN_TEST_BATCH_MODE` for their child processes; never set them yourself.

Dependencies are optimised even in debug builds, so a debug window opens about as fast as a release one. `crates/rustphin/build.rs` turns every Lucide SVG in `icons/` into a RUNE icon: a new icon needs no list edited.

## Quality gate: Rust-Toolchain

`rust-tc` is the only check entry point. It wraps the repository `justfile`; do not tell anyone to run `just` directly, and do not add parallel homemade check scripts.

| Command | Runs | When |
|---|---|---|
| `rust-tc check` | compiler only | fastest feedback while editing |
| `rust-tc quick` | format, check, clippy, tests, doctests | after meaningful edits |
| `rust-tc doctor` | format, clippy, tests, doctests, `cargo-deny`, `cargo-shear`, feature checks, `layers`, `msrv`, `fuzz-check` (the fuzz harness's format, clippy and dependency policy) | after every task, before committing |
| `rust-tc build` | the locked release application, linked, not launched | when a linked build is the evidence (R-109) |
| `rust-tc validate` | doctor, then both headless benchmarks | before acceptance work |
| `rust-tc fuzz <target> [seconds]` | bounded `uri`, `places`, `desktop`, `images`, `admin_entry`, `archive_entry` or `service_menu` parser campaign; defaults to 30 seconds | after relevant parser changes; requires nightly and cargo-fuzz; see `fuzz/README.md` |
| `rust-tc bench-listing` | 500,000-entry listing benchmark; fails if R-101's thresholds are missed | after changing listing, sorting or the model |
| `rust-tc bench-palette` | fuzzy ranking of 10,000 recent locations; fails above R-015's 50 ms | after changing `search` or the palette's candidates |
| `rust-tc deep`, `mutants`, `miri`, `coverage` | feature powerset; cargo-mutants; Miri on nightly; LCOV report | on demand, not after every edit |

Hard rules:

- Do not add `cargo-audit` (`cargo-deny` owns advisories). Do not invoke the separate `rust-doctor` binary. Do not add SonarQube.
- Do not blanket-allow lints. An `allow` needs an understood, intentional reason, the narrowest scope, and a comment when not obvious.
- Do not invent fuzz targets to satisfy the toolchain.
- `deny.toml` is reviewed for this project. Its three advisory ignores record reviewed "unmaintained" notices for zbus 5 crates that only RUNE's accessibility (AccessKit's AT-SPI bridge) still brings, Rustphin itself being on zbus 6 (W-212); re-check them at every RUNE upgrade. New licences, exceptions or ignores need a comment saying why; a banned network, TLS or telemetry crate needs a new decision (D-018).
- `rust-tc miri` is expected for changes to the `unsafe` code in `rustphin-platform` where it can run.

## Development workflow

- Check the upstream RUNE `dev` head when starting Rustphin work. Advance the toolkit and its workspace patches to the latest available commit in a separate planned work item. Keep the verified revision pinned in `Cargo.toml` and `Cargo.lock`.
- Add dependencies sparingly and check the licence first.
- `spikes/` is throwaway reference code from Discovery, outside the workspace. Port ideas from it; do not depend on it or extend it.
- When unsure of a RUNE API, read its source under `~/.cargo/git/checkouts/rune-*/<revision>/crates/rune/src/`; docs/architecture.md keeps what was learned.

## Testing

Follow the testing-suite skill. Layout and tools:

- Every test gets a throwaway home, runtime folder and bus address from the runner (`.config/nextest.toml`, W-182), because code paths fall back to the user's own. So run tests through `rust-tc` or `cargo nextest`, never plain `cargo test` (the doctests and the package's core-only `check()` are the exceptions; they touch no home).
- Unit tests live in `#[cfg(test)] mod tests` beside the code (or a `tests.rs` beside a large module); runner is `cargo-nextest` through `rust-tc` (`.config/nextest.toml`).
- Core: behaviour through the public model and engine APIs where possible; fakes of the `Fs` trait instead of mocks; fault injection through `ops/faults.rs` (the real filesystem failing at chosen steps; other crates' tests get it with the `test-support` feature) for every file operation; kill tests run a child process of the test binary; property tests with `proptest` (failures kept in `proptest-regressions/`); no sleeps (wait on model or engine events).
- Platform: fixture and contract tests (`tests/fixtures/`, temporary homes through injectable XDG locations); D-Bus services against a private peer-to-peer bus; stand-in scripts for 7-Zip and unrar.
- View: every decision in `rustphin-view` is tested headlessly; the command table is checked for clashing keys and against docs/keyboard.md.
- Interface: the RUNE windows are tested headlessly through `rune::Runtime` (clicks, keys, what is drawn and announced), beside the code in `crates/rustphin/src`; the UI scenarios cover the rest.
- Parsers of untrusted input have fuzz targets (`fuzz/`, `rust-tc fuzz`); turn a finding into a regression test beside the parser.
- Mutation testing: `rust-tc mutants` (cargo-mutants). A surviving mutant is killed by a new test or recorded as equivalent, with the reason, in docs/history/validation.md (W-134, W-139, W-142).
- UI: verify it yourself. After any change to the interface (`crates/rustphin`), replay the relevant scenarios in `docs/testing.md` through the kwin-mcp tools (load the `anthropic-skills:kwin-mcp` skill) and record what you saw. Do not ask the user to launch the app and report back; ask them only about matters of taste, or what the tools cannot show.
- UI: pure logic (selection movement, path expansion, formatting, token contrast) is unit-tested. Interaction is checked by scripted scenarios in an **isolated KWin session with an isolated home directory** (kwin-mcp `session_start` with `isolate_home: true`). Never run test instances of Rustphin or Dolphin against the user's real home, and never use the user's real files as test data. Wait for the window before sending input: the app takes a moment to start.
- File-operation UI must not be enabled before the operation engine's fault-injection suite passes.

Performance targets on a 500,000-entry directory (R-101): first entries within 200 ms, re-sort within 500 ms, 60 fps scrolling, no UI-thread task over 16 ms.

## Code style

- `cargo fmt` and `cargo clippy` clean, with warnings denied (both run by `rust-tc`). Workspace lints deny `unwrap`, `expect`, `dbg!` and `todo!` outside tests.
- Errors: typed errors in library crates (`thiserror`-style enums); no `unwrap`/`expect` on fallible I/O outside tests.
- `unsafe` only in `rustphin-platform`, each block with a `// SAFETY:` comment.
- Public items in `rustphin-core` and `rustphin-platform` carry doc comments.
- No telemetry and no network access anywhere in the application.

## Commits

- Commits on `main`; small and focused, one work item or coherent step each. Push to `origin` only when the maintainer asks (D-037).
- Message: imperative summary line (≤ 72 characters), blank line, then why. Reference the work item or requirement, for example `W-004` or `R-101`.
- Commit after every task, once `rust-tc doctor` passes and `docs/` reflects what changed. Never commit with failing checks.

## Reference material

- RUNE: https://github.com/anomalyco/rune (the pinned revision's source is the reference)
- KWindowEffects (KF6 WindowSystem): https://api.kde.org/frameworks/kwindowsystem/html/
- Dolphin source, for behaviour reference only: https://github.com/kde/dolphin

## Known gotchas

Interface:

- Keys are written once, in `rustphin_view::commands` (docs/keyboard.md); the window's `on_key` runs them (`commands::key`). The table's tests refuse two commands on one sequence.
- Blur is behind the window only. Menus, the palette and dialogs are solid surfaces by design (D-017, `docs/DESIGN.md`).
- The app bundles static faces of the design's fonts (`crates/rustphin/fonts/`, listed in `theme::FONTS`); a new weight in `docs/DESIGN.md` needs a new face there and in that list.

RUNE:

- `rune::Color` is linear light; DESIGN.md's tokens are sRGB. Convert through `theme::color` (it decodes), never by writing the token's numbers into a `Color`.
- Return does not press a focused button (Space does): in anything with an Enter default use `widgets::dialog_button` or `dialog_icon_button`, or Enter on a focused Cancel runs the default (W-202).
- A modal never starts with the keyboard on itself: RUNE focuses its `autofocus` control or first Tab stop. A dialog that reads its own keys wraps its card in `widgets::modal` so the card takes the focus, or Enter presses the first button (W-221b).
- `on_press` runs on release inside the element. Anything that must act while the button is held (a window edge, a drag out) uses `on_drag` with `Phase::Down` or the first `Phase::Move` (an element that drags out to other applications gets no `Phase::Down`).
- Never let a Wayland object that receives new-id events (a data device) die with its window on RUNE's connection: the next event ends the process (W-206).
- `El::pin` takes (left, top, right, bottom).
- An element with both `on_drag` and `on_press` gets the press at the release that ends a drag too: a handler that must not run after a drag (an empty-space click clearing a band's selection) checks for it.
- `virtual_rows` asks every row's key whenever the row count changes: keys must not allocate per row (the pane lends keys made on the model's thread), and nothing in the view may walk all entries per commit (cache it).
- The headless `rune::Runtime` carries no modifier state with pointer presses and runs no `poll` or `on_key` by itself: tests call `app::poll`, `app::on_key` and the press handling through `rt.update`.
- AT-SPI shows RUNE windows only once the session's accessibility bus is enabled (`busctl --user set-property org.a11y.Bus /org/a11y/bus org.a11y.Status IsEnabled b true` on the isolated session's bus).
- Never put a character the bundled fonts lack (stars, most symbols, CJK) in the interface's own text: the first one makes RUNE load system fonts on the UI thread, 240–400 ms (W-184, W-185; anomalyco/rune#2657). Since W-211 the bundled faces cover → and ✓, but draw a bundled icon anyway.
- A `role("text")` loses its label over AT-SPI, and an element that is words stays a text whatever role it is given: put the label on a `role("group")` container around it (W-186).
- `RUNE_COMMIT_BUDGET_MS=16` prints every commit over budget with where its time went.
- Rustphin serves `org.rustphin.Rustphin` and `FileManager1`: test it only in an isolated kwin-mcp session, which has its own session bus, so it never answers the maintainer's desktop.

Testing with kwin-mcp:

- The user's Dolphin reports Ctrl+V as an ambiguous shortcut; in UI tests paste through Dolphin's context menu.
- Drags need waypoints with pauses of about 100 ms, and a short last move before the release, or the application does not see a drag or a drop. Holding a modifier during a drag (`keyboard_key_down`) is refused in this environment.
- RUNE takes a click's modifiers at the frame after the release, so kwin-mcp's instant Shift or Ctrl click may lose them: give such clicks `hold_ms` of about 150.
- Stop test instances by PID or by their exact path (`pkill -f target/debug/rustphin`). Never `pkill -x rustphin`: it also ends the maintainer's own Rustphin on the real desktop. A crashed test instance may need `kill -9 <pid>`.
- KDE adds its built-in places (Home, Trash, Network, …) to `user-places.xbel` the first time one of its applications reads a file that lacks them, so the file changes under Rustphin right after Dolphin starts in a fresh home.
- A debug build can take ten seconds or more to show its window in a kwin-mcp session; a small screenshot (a few KB) means nothing is on screen yet, not that the app crashed.
- Isolated kwin-mcp sessions still share the machine's system bus: the devices listed there are the user's real drives, and the trash menu lists their trashes. Never click a device row, its eject button or another volume's trash in a test; mount and unmount are tested against the mock service in `rustphin-platform`.
- A file operation's first progress report arrives when its plan is ready, before any change; tests that cancel "after n reports" count from there.
- kwin-mcp's smooth `mouse_scroll` does not move the list and its discrete scroll sends one event; use the scroll benchmark for sustained scrolling.
- Spell punctuation keys literally (`ctrl+=`, `ctrl+-`, `ctrl+shift+,`); names like `equal`, `minus` or `comma` are accepted but do nothing. Page Up is `Page_Up`, not `Prior`.
- Isolated KWin sessions may shift every window's colours between screenshots (Nautilus too); judge colour by the tokens and their contrast tests, not by a screenshot.
- Isolated KWin sessions offer blur, so Rustphin shows its glass theme there, over whatever the session draws behind the window (black, or white in frames taken with a delay). Pass `RUSTPHIN_OPAQUE=1`, or choose Opaque in Settings, to compare colours with the opaque mockups. How the blur looks can only be judged on the real desktop. Until W-146c Rustphin asked KWin about blur too early and always started opaque.
- Rustphin keeps running after its last window closes (W-110, D-031) and later launches hand over to it. After installing a new build, run `rustphin --quit` (or Ctrl+Q in a window), or the old process keeps answering launches. Isolated kwin-mcp sessions have their own session bus, so a test Rustphin never hands over to the maintainer's.
- Compare the app with the mockups as in docs/testing.md "Mockup comparison": `tests/ui/make-mockup-home.sh` builds the scene in an isolated home.
