# AGENTS.md

## Project overview

Rustphin is a file manager for KDE Plasma on Wayland. The code is Rust. The design starts from KDE's Dolphin, but the code is not a line-by-line port. Rustphin adds a dark frosted-glass look, place groups, a command palette and batch rename.

- Language: Rust, edition 2024, minimum version 1.100 (D-035).
- UI toolkit: RUNE (D-042), a retained-mode Rust toolkit pinned to one revision. `rustphin-platform` adds blur on RUNE's Wayland connection.
- Earlier toolkits: Qt 6 Quick and QML through cxx-qt until W-173i on 2026-11-21 (last Qt commit `30215e8`). GPUI until W-114i (last GPUI commit `72ccb06`).
- Platform: Linux on Wayland only. No X11, macOS or Windows code.
- Licence: GPL-3.0-or-later. Every dependency must be compatible with GPLv3.
- Repository: branch `main`, remote `origin` at `https://github.com/PerkyZZ999/Rustphin.git` (D-037).
- Quality gate: `rust-tc doctor`, run locally. The project has no hosted CI.
- Push only when the maintainer asks, and only commits that passed the gate.

## Read this first

The documents in `docs/` are the source of truth. The dated records are in `docs/history/`.

| File | Use it for |
| --- | --- |
| `docs/status.md` | The snapshot, the authority limits, the work queue and the open checks. Read it before you start. Update it when you finish. |
| `docs/requirements.md` | The brief, requirements `R-nnn` with acceptance criteria, the slices `S1` to `S16`, and the open criteria with their evidence. |
| `docs/decisions.md` | The locked decisions `D-nnn` and the assumptions. |
| `docs/architecture.md` | The crates and modules, data flow, trust boundaries, failure modes, test strategy, RUNE notes, and the administrator-mode threat model. |
| `docs/DESIGN.md` | The visual design (D-017): tokens, screens and the implementation status. The mockups are in `docs/mockup/`. |
| `docs/v0.5.0-ideas.md` | The approved plan for v0.5.0 (D-057): its items, the order of work, the evidence for each defect, and later ideas that are not approved. |
| `docs/testing.md` | The UI scenarios to replay through kwin-mcp after a change to the interface. |
| `docs/keyboard.md` | Every key, compared with Dolphin. A test in `rustphin-view` (`commands`) reads this file. |
| `docs/privacy.md` | Every file that Rustphin reads or writes in the home folder, its content, how to clear it, and the connections. |
| `docs/terminology.md` | One term for each concept. |
| `docs/history/validation.md` | The evidence log. Add an entry for each check that you ran. Newest first. |
| `docs/history/work-items.md` | Every work item `W-nnn`, done and open, with its date. |
| `docs/history/plans.md` | Each approved plan and study, as written: discovery, design brief, screen structure, migrations, feature plans, the Luciole comparison. |
| `docs/history/upstream.md` | The text of each post to RUNE. |

Rules for the documents:

- A change to behaviour updates its document first or in the same commit. Behaviour includes a file that Rustphin writes, a key, a command, a crate's responsibility and the look.
- A document that disagrees with the code is a bug. Fix the one that is wrong.
- Do not rewrite a dated record: an entry in `docs/history/`, or a record in `docs/decisions.md`. Add a new entry.
- `docs/DESIGN.md` is the reference for the look (D-017). Its front-matter tokens are authoritative.
  - `crates/rustphin-view/src/colors.rs` implements the colours and their contrast tests.
  - `crates/rustphin-view/src/metrics.rs` implements spacing, sizes and type.
  - `crates/rustphin/src/theme.rs` gives the tokens to RUNE and decodes sRGB to RUNE's linear colours.
  - Change the document first, then the tokens. Keep its "Implementation status" section true.
  - After you edit it, run `npx @google/design.md lint docs/DESIGN.md` and fix each error.

Rules for the work:

- **Locked decisions are binding.** You must not change or work around D-002, D-003, D-006, D-008 to D-011 and D-017. D-034 superseded D-001 (GPUI). If a locked decision blocks you, stop and tell the maintainer. A change needs their approval and a new record.
- **Evidence over claims.** Record a check as passed only if you ran it. Say what you observed, what you inferred and what you did not verify.
- **One slice at a time.** Do the work items of the current slice. Do not start the features of a later slice.
- Ask the maintainer before you change the MVP scope, lock or change a decision, do a destructive action, or publish.

## After every task

A task is one work item or one step that is complete on its own. When it is done, do these steps in this order:

1. Run `rust-tc doctor`. Fix each failure. Do not suppress a finding to get a pass.
2. Update `docs/status.md`, add a line to `docs/history/work-items.md` and add an entry to `docs/history/validation.md`. Record only what you did and verified.
3. Commit. See [Commits](#commits).

Do not start the next task while a check fails or work is not committed.

## Required skills

Load and follow these skills when the work matches. The skills are mandatory for this project.

| Work | Skill |
| --- | --- |
| Write, review, fix or audit a test | `~/.agents/skills/devops-quality/testing-suite` (read its `references/rust.md`) |
| Frontend, visual design or UI/UX work | `~/.agents/skills/web-design/craft-beautiful-frontend` |
| Add, choose or review an icon | `~/.agents/skills/web-design/iconography-frontend-ui` |
| Write or change a document | `~/.agents/skills/documentation/agent-ste`, with `docs/terminology.md` as the glossary |

How the skills apply here:

- Each new test must pass two checks. It fails when the behaviour breaks. It survives a refactor. Prove a new test: break the code under test and see the test fail.
- A bug fix starts with a regression test that fails.
- The two design skills are written for web CSS. Apply their rules, tables and quality gates to the RUNE interface:
  - All visual values come from `docs/DESIGN.md` through the tokens in `colors.rs` and `metrics.rs`.
  - Spacing is on a 4-pixel grid. Colours have semantic names. All corners are squircles: 8 px on controls, 12 px on floating surfaces and cards, 4 px on small marks (D-053).
  - Text meets WCAG AA. The contrast tests in `colors.rs` cover it.
  - Colour alone never shows a state.
  - Each empty, loading and error state says what happened and what to do.
  - Interface icons are the bundled Lucide SVGs in `crates/rustphin/icons`. `build.rs` turns them into RUNE icons.
  - File-type icons come from the icon theme (`icons` in `rustphin-platform`).
  - Icon sizes are on the 4-pixel or 8-pixel grid. Each icon-only button has a tooltip.

## Architecture rules

The Cargo workspace has 4 crates. Dependencies go in one direction: `rustphin` (RUNE), then `rustphin-view`, then `rustphin-platform`, then `rustphin-core`.

| Crate | Contains | Must not |
| --- | --- | --- |
| `rustphin-core` | The directory model and its snapshots (`model`, `entry`, `details`), folder totals and their counting (`folders`, `model/counting`), sorting, the name filter, selection, recent folders, fuzzy matching (`search`), permission bits (`mode`), the batch-rename plan (`rename`), archive formats with the entry-name and link rules (`archive`), and the operation engine (`ops`: requests, undo, redo, pause, the batch-rename journal, compress and extract, a fault-injecting filesystem for tests). The engine reaches the filesystem, the trash and the archive formats that it does not read itself only through the `Fs`, `Trash` and `ForeignReader` traits. It reaches folder sizes only through `FolderWalker`. | Depend on RUNE, cxx, Wayland or D-Bus crates, or on libarchive. libarchive reaches the engine through `ForeignReader`. |
| `rustphin-platform` | XDG locations and atomic writes of Rustphin's files (`xdg`, `config`), the file clipboard, UDisks2 devices, the freedesktop trash, thumbnails, the bounded reads of the quick preview (`preview`), KDE's places file, MIME types, icon themes, applications and `mimeapps.list`, KDE service menus (`service_menus`), `kdeglobals`, templates, the terminal, properties (with the user's groups and a picture's header), the parallel walk for folder sizes (`tree_size`), the search by name and contents (`filename_search`, `content_search`), the space of a folder's entries on the disk (`disk_usage`) and checksums (`checksum`), the FileManager1 and single-instance services, autostart, `/proc` facts, the C allocator's arena limit, large-block threshold and release of free memory (`memory`), KWin's window menu (`window_menu`), desktop notifications (`notify`), Git's status of a folder in the preview sandbox (`git`), tags, ratings and comments (`marks`), the search for duplicate files (`duplicates`), KDE Connect (`phones`), book covers (`ebook`), blur behind a window on the toolkit's Wayland connection (`wayland`, D-042), the administrator helper client (`AdminFs`), kio-fuse remote folders, the byte-preserving `file://` URI codec, and the reader of other archive formats (`libarchive`, `archive_tool::ForeignArchives` with its 7-Zip and unrar fallback). It is the only crate that may use `unsafe`. | Depend on RUNE or cxx. |
| `rustphin-view` | Interface logic without a toolkit, as plain data and functions: the command table, its keys and the user's own keys (`commands`); the filters of the search (`filename_search`); what gets a thumbnail (`thumbs`); the state of one pane between snapshots (`pane_state`) and its wording (`pane`); the Details columns, their order and fit (`columns`); what an action on the selection means (`selection_actions`); the Properties of one entry (`properties_entry`); the sequence, wording, questions and speed of operations (`operation_board`, `operations`, `questions`, `transfer`) and the finished ones (`reports`); tabs and split views (`workspace`, `tabs`, `session`); the state, rows and groups of the places panel (`places_panel`, `groups`, `place_menu`, `place_icons`); the Folders panel's tree (`folder_tree`); a drive's Properties (`drive_properties`), the ranking and the map of Disk Usage (`disk_usage`), the groups of duplicate files (`duplicates`), the tags dialog (`edit_marks`), the Properties of several entries (`properties_several`) and an entry's Properties window (`properties_window`); context menus (`menu`, with `OpenMenu`), the destination of service-menu actions (`service_menus`) and the application chooser of Open with (`app_chooser`); palette results and recent folders (`palette`, `history`); what previews as what and the words of the quick preview (`preview`); settings, Settings pages, the view of each folder, the size of a new window and the policy for damaged saved files (`settings`, `settings_form`, `preferences`, `folder_views`, `window_size`, `saved_file`); the toolbar items, dialogs, Properties, archive menus, remote-folder wording, view geometry, formats (with the words for folder sizes), icon names; the design tokens (`colors`, `metrics`). | Depend on RUNE or cxx. |
| `rustphin` | The binary and its interface on RUNE (W-173, D-042): one process for each session that serves later launches and `FileManager1` (`service`); the window (`app`) and its title bar (`chrome`); tabs and split views (`tabs`, `tabs_view`); the pane (`pane`); the toolbar and location bar (`toolbar`); keys and commands from `rustphin_view::commands` (`keys`, `commands`); the command palette and recent folders (`palette`, `history`); the quick preview card and the shared preview body (`preview`), the optional Preview panel (`preview_panel`), and the shared scheduler for pane thumbnails and previews (`image_work`, `pane_thumbs`); Git's marks in the pane (`git_marks`); menus drawn in the window (`menu`); the operations hub, notices, questions, transfer and problems dialogs (`hub`, `ops_view`, `pane_ops`); pictures that it rasterizes (`ring`, `graph`); an entry's Properties window (`properties`); a drive's Properties (`drive_view`); batch rename, Compress to… and Extract to… (`op_dialogs`); Browse Archive (`archive_browser`); Disk Usage (`disk_usage`); Find duplicates (`duplicates`); the tray (`tray`); the picture of a drag (`drag_picture`); the Tags column (`marks_shown`); the devices of KDE Connect (`phones`); Settings (`settings`, the window in `settings_window`); administrator mode (`admin`); shared controls, dialog cards and scrims, sections and dividers (`widgets`); the element keys of panes and places and what a picked path names (`target`); the motion tokens of `docs/DESIGN.md` as springs and transitions (`motion`); what the window starts outside itself (`launch`); the shared reading and matching of service menus off the UI thread (`services`); remote folders (`remote`); the places panel (`places`) and its icon picker (`place_icon_view`); the Folders panel (`folders`); the side columns of the Columns view (`miller`); its Wayland services (`desktop`); the tokens of `docs/DESIGN.md` as RUNE colours (`theme`); the Lucide icons from `build.rs` (`icons`). | Change the filesystem directly. Hold logic that `rustphin-view` can hold. Depend on GPUI or cxx. |

`rust-tc layers` (part of `rust-tc doctor`) enforces the layers:

- The core must not depend on GPUI, Wayland, zbus, cxx or RUNE crates.
- `rustphin-platform` and `rustphin-view` must not depend on GPUI, cxx or RUNE.
- `rustphin` must not depend on GPUI or cxx.

`deny.toml` bans `gpui-kit`, `gpui-pre`, every HTTP client, every TLS stack and every telemetry crate (R-108, D-018).

Rules:

- Listing, metadata, sorting and operations run off the UI thread. Their results reach the UI as immutable snapshots over channels.
- Pane thumbnails and quick previews share one worker pool for the whole process (W-227).
- The core uses no Tokio and no other general async runtime (D-009).
- All changes to files go through the operation engine (D-011):
  - Write under a temporary name, then rename.
  - Verify the destination before you delete the source of a move.
  - Never overwrite or delete permanently without an explicit choice of the user.
  - Delete means move to the trash.
- File names are bytes. Never assume UTF-8. Never `unwrap` a name conversion. Paths stay `PathBuf` and names stay `Vec<u8>` through the interface. Lossy text is for display only.
- Rustphin writes its own files through `config::write_atomic`: a private temporary file, sync, rename.
- A saved file can be unreadable, damaged or from a newer format. Then Rustphin keeps the file unchanged for the whole run and tells the user. A `settings.toml` that is damaged while Rustphin runs is kept until it is repaired (W-317). `saved_file` does this for settings, place groups and folder views. `session` does it for the saved tabs. `docs/privacy.md` lists each such file.
- The file clipboard is in `rustphin-platform` behind a trait, with runtime detection and a fallback (D-010).
- Rustphin asks for blur with `ext-background-effect-v1` on RUNE's Wayland surface (`rustphin-platform::wayland`). If KWin offers no blur, Rustphin uses the opaque theme.
- Rustphin stores place groups in its own configuration, never in KDE's `user-places.xbel` (D-008).

## Setup

Install these tools:

- Rust through rustup: stable, plus the `1.100.0` toolchain for the minimum-version check.
- A Wayland session with Vulkan. RUNE draws with its own Vulkan backend.
- libwayland 1.23 or later.
- libarchive. `rustphin-platform` links it.
- The Rust-Toolchain tools: `rust-tc`, `just`, `cargo-deny`, `cargo-shear`, `cargo-nextest`, `cargo-hack`.
- Optional: `cargo-llvm-cov` for coverage, `cargo-mutants` for mutation tests, nightly Rust with `cargo-fuzz` and Miri for fuzzing and `rust-tc miri`.
- Optional: `cargo-anneal` 0.2.0-alpha.17, then `cargo anneal setup`, for the formal proofs in `verify/`.

The installation instructions are in `../Rust-Toolchain/RUST-TOOLCHAIN.md`.

At run time, Rustphin also uses these optional programs: kio-fuse (remote folders), kio-admin (administrator mode), 7-Zip or unrar (archives that libarchive cannot read), Git with bubblewrap (status marks).

```bash
rust-tc run                # build (release) and run, opening the home folder
rust-tc run ~/Documents    # open a specific folder
```

Arguments after `--rune` go to RUNE's own tools. They need the `tools` feature (`cargo run -p rustphin --features tools -- --rune …`):

- `--rune --snap out.png` renders the window headless. Give it an isolated `HOME`.
- `RUSTPHIN_RUNE_TOOLS_WINDOW=settings` or `=properties` renders the Settings window or the folder's Properties.

Command line:

- `rustphin [folder…]` opens the folders. A file opens the folder that holds it. With no argument, Rustphin opens the saved tabs.
- `--background` starts without a window.
- `--quit` ends the running Rustphin.

Environment variables:

| Variable | Effect |
| --- | --- |
| `RUSTPHIN_ADMIN_BUS=session` | UI tests only. Administrator mode looks for KDE's kio-admin helper on the session bus. `cargo run -p rustphin-platform --example fake_admin_helper -- <sandbox>` stands in for the helper there. Never test administrator mode against the real helper: it asks for the maintainer's password on the real desktop (`docs/testing.md`, AD1 to AD4). |
| `RUSTPHIN_OPAQUE=1` | Forces the opaque theme. |
| `RUSTPHIN_LOG=debug` | Sets the log level. The default is `info`. Logs go to stderr. |
| `RUSTPHIN_FRAME_LOG=1` | Each opened folder logs a "first entries" line on stderr: the time from the listing request to the frame that shows its rows, and Rustphin's own memory (W-073g). Each quick preview logs a "preview" line: the time from Space or an arrow key to the frame that shows it (R-023). |
| `RUSTPHIN_SCROLL_BENCH=1` | Does what `RUSTPHIN_FRAME_LOG` does. When a folder of more than 1,000 entries has finished loading, the active list also scrolls itself. Every 1,200 frames it logs a "scroll benchmark result" line. An interval over 1.5 × the median counts as dropped. The benchmark passes at 5% dropped or less (D-019, `pane::frame_report`). |
| `RUSTPHIN_MOTION_BENCH=1` | On such a folder, switches the view mode and sort order of the active list every second, each change animated. It logs a "motion benchmark result" line by the same rule, without the idle gaps between changes (MOTION_PLAN in `docs/history/plans.md`). It leaves the folder's saved view on its last step, so give it an isolated `HOME`. |
| `RUSTPHIN_TEST_KILL_*`, `RUSTPHIN_TEST_BATCH_MODE` | The core tests set them for their child processes. Never set them yourself. |

The two benchmark variables are how the project measures frame rate (W-013 and W-085 in `docs/history/validation.md`).

In test sessions, the window shows over AT-SPI after you enable the session's accessibility bus. See [Known gotchas](#known-gotchas).

Debug builds optimise the dependencies, so a debug window opens about as fast as a release window. `crates/rustphin/build.rs` turns every Lucide SVG in `icons/` into a RUNE icon. A new icon needs no change to a list.

## Quality gate: Rust-Toolchain

`rust-tc` is the only entry point for checks. It wraps the repository `justfile`. Do not tell anyone to run `just` directly. Do not add other check scripts.

| Command | Runs | When |
| --- | --- | --- |
| `rust-tc check` | The compiler only. | For fast feedback while you edit. |
| `rust-tc quick` | Format, check, clippy, tests, doctests. | After a large edit. |
| `rust-tc doctor` | Format, clippy, tests, doctests, `docs` (rustdoc with warnings denied), `cargo-deny`, `cargo-shear`, feature checks, `layers`, `msrv`, `fuzz-check` (format, clippy and dependency policy of the fuzz harness). | After every task, before you commit. |
| `rust-tc build` | The locked release application, linked, not started. | When a linked build is the evidence (R-109). |
| `rust-tc validate` | `doctor`, then both headless benchmarks. | Before acceptance work. |
| `rust-tc fuzz <target> [seconds]` | A bounded campaign on one parser: `uri`, `places`, `desktop`, `images`, `admin_entry`, `archive_entry`, `service_menu`, `git_status` or `ebook`. The default is 30 seconds. | After a change to a parser. Needs nightly and cargo-fuzz. See `fuzz/README.md`. |
| `rust-tc bench-listing` | The 500,000-entry listing benchmark. Fails if the thresholds of R-101 are missed. | After a change to listing, sorting or the model. |
| `rust-tc bench-palette` | Fuzzy ranking of 10,000 recent locations. Fails above 50 ms (R-015). | After a change to `search` or the palette candidates. |
| `rust-tc explore [seconds] [seeds]` | Random users on a debug build in a sandbox, with checks of the files on the disk (`tests/ui/explore.py`). Needs bubblewrap. See "Exploratory testing" in `docs/testing.md`. | After a change to operations or the interface. Before a release. |
| `rust-tc deep`, `mutants`, `miri`, `coverage` | Feature powerset; cargo-mutants; Miri on nightly; LCOV report. | On demand. |
| `rust-tc verify` | The Anneal proofs in `verify/batch.json` (alpha, optional). Refuses any other `cargo-anneal` version. | After a change to a file that a unit in `verify/` names. |

Hard rules:

- Do not add `cargo-audit`. `cargo-deny` owns the advisories. Do not call the separate `rust-doctor` binary. Do not add SonarQube.
- Do not allow a lint for a whole crate or module. Each `allow` needs an understood reason, the narrowest scope and a comment if the reason is not obvious.
- Do not invent fuzz targets to satisfy the toolchain.
- The project reviewed `deny.toml`. It ignores no advisory since W-271.
- A new licence, exception or ignore in `deny.toml` needs a comment that says why. A banned network, TLS or telemetry crate needs a new decision (D-018).
- Run `rust-tc miri` after a change to the `unsafe` code in `rustphin-platform`, where Miri can run it.

## Development workflow

- When you start work on Rustphin, check the head of RUNE `dev` upstream. Move the toolkit to the latest commit as a separate work item. Compare the feature list in `Cargo.toml` with RUNE's `default` features: a part whose feature is off becomes a silent stub (W-271). Keep the verified revision pinned in `Cargo.toml` and `Cargo.lock`.
- Add a dependency only when it is necessary. Check its licence first.
- `spikes/` holds throwaway reference code from Discovery, outside the workspace. Port ideas from it. Do not depend on it or extend it.
- If you are not sure of a RUNE API, read its source under `~/.cargo/git/checkouts/rune-*/<revision>/crates/rune/src/`. The RUNE notes in `docs/architecture.md` keep what the project learned.

## Testing

Follow the testing-suite skill.

- The test runner gives each test a throwaway home folder, runtime folder and bus address (`.config/nextest.toml`, W-182). Code paths fall back to the user's own folders when these are not set. Run tests through `rust-tc` or `cargo nextest`, never plain `cargo test`. The doctests and the core-only `check()` are the exceptions: they touch no home folder.
- Unit tests are in `#[cfg(test)] mod tests` beside the code, or in a `tests.rs` beside a large module.
- Core:
  - Test behaviour through the public model and engine APIs where possible.
  - Use fakes of the `Fs` trait, not mocks.
  - Test each operation with fault injection through `ops/faults.rs`: the real filesystem fails at chosen steps. Other crates get it with the `test-support` feature.
  - Kill tests run a child process of the test binary.
  - Property tests use `proptest`. Failures are kept in `proptest-regressions/`.
  - Use no sleeps. Wait on model or engine events.
- Platform: fixture and contract tests (`tests/fixtures/`, temporary home folders through injectable XDG locations). D-Bus services run against a private peer-to-peer bus. Stand-in scripts replace 7-Zip and unrar.
- View: test each decision in `rustphin-view` headlessly. The tests check the command table for clashing keys and against `docs/keyboard.md`.
- Interface: test the RUNE windows headlessly through `rune::Runtime` (clicks, keys, what is drawn and announced), beside the code in `crates/rustphin/src`. The UI scenarios cover the rest.
- Each parser of untrusted input has a fuzz target (`fuzz/`, `rust-tc fuzz`). Turn a finding into a regression test beside the parser.
- Formal proofs: `verify/` holds Anneal proofs of production functions (`verify/README.md`). Follow the Anneal skills (`cargo-anneal`, `spec-authoring`, `proof-scaling`). Write the specification from the docs, tests and callers first. Never weaken a specification, skip an obligation or add an assumption for a passing proof. A proof that breaks after a change to its function needs a new proof, or the maintainer's decision on the specification.
- Mutation tests: `rust-tc mutants`. Kill a surviving mutant with a new test, or record it as equivalent with the reason in `docs/history/validation.md` (W-134, W-139, W-142).
- UI: verify it yourself.
  - After a change to the interface (`crates/rustphin`), replay the relevant scenarios in `docs/testing.md` through the kwin-mcp tools. Load the `anthropic-skills:kwin-mcp` skill. Record what you saw.
  - Do not ask the maintainer to start the app and report back. Ask them only about taste, or about what the tools cannot show.
  - Unit-test pure logic: selection movement, path expansion, formatting, token contrast.
  - Check interaction with scripted scenarios in an isolated session: kwin-mcp `session_start` with `isolate_home: true`.
  - Never run a test instance of Rustphin or Dolphin against the maintainer's real home folder. Never use the maintainer's real files as test data.
  - Wait for the window before you send input. The app needs up to 10 seconds to start.
- Do not enable a UI for an operation before the fault-injection suite of the operation engine passes.

Performance targets on a folder of 500,000 entries (R-101):

- First entries within 200 ms.
- Sort again within 500 ms.
- Scroll at 60 frames per second.
- No task on the UI thread over 16 ms.

## Code style

- `cargo fmt` and `cargo clippy` are clean, with warnings denied. `rust-tc` runs both.
- The workspace lints deny `unwrap`, `expect`, `dbg!` and `todo!` outside tests.
- Library crates use typed errors (`thiserror`-style enums). No `unwrap` or `expect` on fallible I/O outside tests.
- `unsafe` only in `rustphin-platform`. Each `unsafe` block has a `// SAFETY:` comment.
- Public items in `rustphin-core` and `rustphin-platform` have doc comments.
- No telemetry and no network access anywhere in the application.

## Commits

- Commit on `main`. Keep each commit small: one work item or one complete step.
- Push to `origin` only when the maintainer asks (D-037).
- Message: a summary line in the imperative (72 characters or fewer), a blank line, then the reason. Refer to the work item or requirement, for example `W-004` or `R-101`.
- Commit after every task, when `rust-tc doctor` passes and the documents show what changed. Never commit while a check fails.

## Reference material

- RUNE: https://github.com/anomalyco/rune. The source of the pinned revision is the reference.
- KWindowEffects (KF6 WindowSystem): https://api.kde.org/frameworks/kwindowsystem/html/
- Dolphin source, for behaviour reference only: https://github.com/kde/dolphin

## Known gotchas

Interface:

- Keys are defined once, in `rustphin_view::commands` (`docs/keyboard.md`). The window's `on_key` runs them (`commands::key`). The table's tests refuse two commands on one key sequence.
- Blur is behind the window only. Menus, the palette and dialogs are solid surfaces by design (D-017, `docs/DESIGN.md`).
- The app bundles static faces of the design's fonts in `crates/rustphin/fonts/`, listed in `theme::FONTS`. A new weight in `docs/DESIGN.md` needs a new face in that folder and in that list.

RUNE:

- `rune::Color` is linear light. The tokens in `docs/DESIGN.md` are sRGB. Convert them through `theme::color`, which decodes. Never write a token's numbers into a `Color`.
- Return does not press a focused button. Space does. In a dialog with an Enter default, use `widgets::dialog_button` or `dialog_icon_button`. Otherwise Enter on a focused Cancel runs the default (W-202).
- A modal never starts with the keyboard on itself. RUNE focuses its `autofocus` control or its first Tab stop. If a dialog reads its own keys, wrap its card in `widgets::modal` so that the card takes the focus. Otherwise Enter presses the first button (W-221b).
- `on_press` runs on release inside the element.
- If an element must act while the button is held (a window edge), use `on_drag` with `Phase::Down` or the first `Phase::Move`.
- An element with `drag_out` never runs its `on_drag`. Use `on_press` and `on_double_press` beside it.
- Dolphin offers Copy and Move but not Ask, so KWin gives Copy when no key is held. `desktop::settled` turns that Copy into the question (W-210, W-221a).
- Never let a Wayland object that receives new-id events (a data device) die with its window on RUNE's connection. The next event ends the process (W-206).
- `El::pin` takes (left, top, right, bottom).
- An element with both `on_drag` and `on_press` also gets the press at the release that ends a drag. If a handler must not run after a drag, it checks for the drag. Example: an empty-space click that clears a band's selection.
- `virtual_rows` asks for the key of every row when the row count changes. Keys must not allocate for each row: the pane writes them on the stack (`virtual_rows_key_with`). Nothing in the view may walk all entries on each commit. Cache the result.
- The headless `rune::Runtime` carries no modifier state with pointer presses. It runs no `poll` or `on_key` by itself. Tests call `app::poll`, `app::on_key` and the press handling through `rt.update`.
- AT-SPI shows RUNE windows only after you enable the session's accessibility bus: `busctl --user set-property org.a11y.Bus /org/a11y/bus org.a11y.Status IsEnabled b true` on the bus of the isolated session.
- Never put a character that the bundled fonts lack (stars, most symbols, CJK) in the interface's own text. The first such character makes RUNE load system fonts on the UI thread: 240 to 400 ms (W-184, W-185, anomalyco/rune#2657). Since W-211 the bundled faces include the arrow and check-mark characters. Draw a bundled icon in any case.
- A `role("text")` loses its label over AT-SPI. An element that holds words stays a text, whatever role it has. Put the label on a `role("group")` container around it (W-186).
- `RUNE_COMMIT_BUDGET_MS=16` prints each commit over budget, with where its time went.
- Rustphin serves `org.rustphin.Rustphin` and `FileManager1`. Test it only in an isolated kwin-mcp session. That session has its own session bus, so Rustphin never answers the maintainer's desktop.

Testing with kwin-mcp:

- `session_start` can fail with `ServiceUnknown: org.kde.KWin`: it waits for KWin's socket, not for its name on the bus. The application starts all the same. If you need input, stop the session and start it again.
- The maintainer's Dolphin reports Ctrl+V as an ambiguous shortcut. In UI tests, paste through Dolphin's context menu.
- A drag needs waypoints with pauses of about 100 ms, and a short last move before the release. Otherwise the application sees no drag or drop.
- This environment refuses a modifier held during a drag (`keyboard_key_down`).
- RUNE reads a click's modifiers at the frame after the release. kwin-mcp's instant Shift or Ctrl click can lose them. Give such clicks a `hold_ms` of about 150.
- Stop test instances by PID or by their exact path (`pkill -f target/debug/rustphin`). Never use `pkill -x rustphin`: it also ends the maintainer's own Rustphin on the real desktop. A crashed test instance can need `kill -9 <pid>`.
- KDE adds its built-in places (Home, Trash, Network and others) to `user-places.xbel` the first time one of its applications reads a file without them. So the file changes under Rustphin just after Dolphin starts in a new home folder.
- A debug build can need 10 seconds or more to show its window in a kwin-mcp session. A screenshot of less than 10 KB means that nothing is on the screen yet, not that the app crashed.
- Isolated sessions share the machine's system bus. The devices there are the maintainer's real drives, and the trash menu lists their trashes.
  - Never click a device row, its eject button or the trash of another volume in a test.
  - Tests of mount and unmount use the mock service in `rustphin-platform`.
- The first progress report of an operation arrives when its plan is ready, before any change. A test that cancels "after n reports" counts from there.
- kwin-mcp's smooth `mouse_scroll` does not move the list. Its discrete scroll sends one event. Use the scroll benchmark for sustained scrolling.
- Spell punctuation keys literally: `ctrl+=`, `ctrl+-`, `ctrl+shift+,`. kwin-mcp accepts names such as `equal`, `minus` or `comma`, but sends no key for them. The key name for Page Up is `Page_Up`, not `Prior`.
- Isolated sessions can shift the colours of every window between screenshots (Nautilus too). Judge colour by the tokens and their contrast tests, not by a screenshot.
- Isolated sessions offer blur, so Rustphin shows its glass theme there. Behind the window, the session draws black, or white in frames taken after a delay.
  - Set `RUSTPHIN_OPAQUE=1`, or choose Opaque in Settings, to compare colours with the opaque mockups.
  - Only the real desktop can show how the blur looks.
  - Until W-146c, Rustphin asked KWin about blur too early and always started opaque.
- Rustphin keeps running after its last window closes (W-110, D-031). Later launches hand over to it. After you install a new build, run `rustphin --quit` (or press Ctrl+Q in a window). Otherwise the old process keeps answering launches.
- Each isolated session has its own session bus, so a test Rustphin never hands over to the maintainer's.
- To compare the app with the mockups, follow "Mockup comparison" in `docs/testing.md`. `tests/ui/make-mockup-home.sh` builds the scene in an isolated home folder.
