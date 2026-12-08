# Project state

- **Name:** Rustphin
- **Version:** 0.1.0 (workspace `Cargo.toml`)
- **Artifact root:** docs/
- **Workflow profile:** product — intended as a real, daily-usable file manager; file operations touch user data, so full gates and automated validation apply. Not regulated, so not high-risk.
- **Current phase:** 6 (Implement) for v0.2.0 "Daily driver", Slice S13 — v0.1.0 released 2026-11-15 (tag `v0.1.0`, GitHub release); S1–S10 and S12 done, S11's remaining checks moved into v0.2.0 (D-040); the interface is RUNE since W-173i (2026-11-21, D-042), after Qt 6 and QML through cxx-qt from W-114i (D-034)
- **Status:** active — 2026-11-22: the rest of the motion plan (W-177), undo of what can be undone (W-178), W-176 follow-ups, the PKGBUILD (W-179), the S15/S16 plans approved (D-044; W-180, W-181), tests isolated from the real home (W-182), S15 service menus (W-180) and S16 quick preview (W-181) built, with one R-023 criterion open on W-185. 2026-11-21: the interface moved to RUNE (W-173, D-042; switched at W-173i, the last Qt version is commit 30215e8). Earlier: Slice S12 done: W-147 charcoal colours, W-148 drive cards, W-149 transfer details (2026-11-14), W-146 UI completion, W-117 Qt leftovers and W-146f KWin's window menu on the title bar (2026-11-15); W-115 memory on reload, W-076t keyboard pass, W-152 separators in the places panel, W-153 drive Properties, W-154 Settings and Command palette buttons, W-155 Settings restyled after the maintainer's mockup, W-156 toolbar order, centred rows and tooltips below, W-157 Settings window, W-158 every Settings option working, W-159 drives in three styles, W-160 the window keeps its size (2026-11-15); v0.2.0 planned (D-040); v0.1.0 released: W-161 rename works again, W-162 documents, W-163 public README, W-164 tag and GitHub release (2026-11-15)
- **MVP success signal:** author uses Rustphin instead of Dolphin as default for two consecutive weeks; a 500,000-entry directory opens, sorts and scrolls without visible stalls (agreed 2026-10-12)
- **Last updated:** 2026-12-08

## Authority boundaries
- Agent may decide: stack-local, reversible implementation details consistent with locked decisions; document structure; disposable spike code; installing a committed build that passed doctor as the maintainer's trial build, quitting their idle Rustphin for it (the maintainer's standing instruction, 2026-11-22).
- Human confirmation required: MVP boundary, locking toolkit/architecture/licence decisions, destructive actions, publishing (pushing to the GitHub repository, releases), anything involving credentials or paid services.

## Current evidence
- Latest passed gate: 5 Architecture (2026-10-12)
- Quality gate restored on 2026-12-08 (W-224) with the targeted `serde_json` 1.0.157 update. See [validation](history/validation.md#2026-12-08--w-224-restore-the-dependency-gate).
- Latest recorded trial build: `e5f9c6b` installed on 2026-12-05 (W-223a–e, docs/history/validation.md).
- The December 8 [Luciole comparison](history/plans.md) led to local folder completion in Location (W-225), recursive filename search (W-226) and a shared worker pool for pane thumbnails and Space previews (W-227). Each passed its isolated KWin replay. W-227 also verified freedesktop cache sharing with Dolphin in both directions.
- W-228 added the optional Preview panel, W-229 added sandboxed first-page PDF previews, W-230 added video stills and W-231 added media facts. W-232 added larger selectable text previews and passed TXT1–TXT3 in isolated KWin. W-233 added Browse Archive and W-234 added selective extraction. AB1–AB5 passed in isolated KWin.
- W-235 advanced RUNE to `f22ab04c`, the upstream `dev` head checked on 2026-12-08. The full gate and the headless and native smoke checks passed. W-236 added archive member text preview; the next approved Luciole work is nested archives, then date and type grouping. The reproducible GUI benchmarks for W-205 remain deferred.
- Acceptance: docs/requirements.md lists every open criterion and who can close it (re-mapped 2026-11-14 for the Qt interface; since W-173i its interface rows need a replay on RUNE).

## Open loops
- Task: W-205: the first commit of a 500,000-entry folder takes 20–37 ms on the UI thread (R-101).
- Task: W-221 (docs/history/plans.md): dependencies to their latest, a drop from Dolphin checked, Minimise through RUNE; W-210 (drag and drop through RUNE) waits on anomalyco/rune#3458, RUNE's drop target taking Move and Ask; RUNE asked two design questions there (2026-12-04); answered with the maintainer's yes (text in `upstream/rune-drop-target-actions-reply.md`).
- Task: R-101 on Qt: per-task times on the Qt thread are not measured separately (only through dropped frames, all views now measured, W-150); nothing measured on a physical display.
- Task: `rust-tc fuzz` uses `cargo +nightly`, and that toolchain (1.97) is below the 1.100 minimum. The installed `nightly-2026-11-03` (1.101) runs campaigns (`cargo +nightly-2026-11-03 fuzz run …` with the recipe's arguments; W-180a ran `service_menu` so). All seven targets ran 40 seconds each on 2026-11-22 without a finding.
- Task: remote folders (W-080–W-080c) not tried against a real sftp or smb server, nor replayed on Qt (no kio-fuse mount in the test session).
- Task: compact view on Qt not scrolled with a real wheel (the benchmark scrolled it sideways through 500,000 entries, W-150); drops on a tab and onto a place from another application not seen.
- Task: thumbnails: scrolling a large picture folder not observed (sharing the cache with Dolphin both ways and JPEG, GIF and WebP pictures seen, W-151).
- Task: Properties' folder measurement cancelled on screen not seen (a warm cache measures too fast to cancel by hand; unit-tested); another volume's trash never exercised (real volumes are not test data).
- Task: data safety beyond the tests: physical power loss, partial source-tree deletion after a cross-filesystem move, and restart cleanup remain unproved (W-070, W-072).
- Product: Ctrl+F3 is bound but KWin takes it by default, as for Dolphin; redo is not offered (docs/keyboard.md).
- Manual (the maintainer): blur look of the current build and contrast over a white window (R-105); a real USB drive mounted, unmounted, safely removed and kept busy (R-013); focus (and, since W-198, the return from minimised) from a real activation token, from the panel and from Chrome's "Show in folder" (R-020, W-120); "Also start it when you log in" after a real login; KDE's portal folder dialog for Extract to…; administrator mode with the real helper (W-098e).
- Open items carried forward from Discovery are listed in docs/history/plans.md.

## Blockers
- None for the agent. The real-desktop and hardware checks above wait on the maintainer.

## Next action
- **The maintainer daily-drives the build of `e5f9c6b` (installed 2026-12-05, W-223a–e performance pass with ThinLTO, RUNE `852f162f`; before it, `877523d` on 2026-12-03, W-222; before that W-221a–c and W-211 to W-220) and reports issues in a batch; those are fixed, with W-205, on the way to v0.2.0.** Nothing is pushed.
- S15 and S16 are built and replayed (W-180, W-181, 2026-11-22). The trial's first requests are done as W-187 and W-188 (2026-11-22); W-189 (folder sizes, D-046) is built and replayed, and W-191 fixed administrator mode's listing of the open tabs (broken in every trial build since d5ed2e5); both are installed. W-192 (a places group unfolds in place; drops on places work) is built, replayed and installed. W-193 (Properties was out of sight in the context menus) is built, replayed and installed, as are W-195 (selecting moves nothing, D-047), W-196 (Empty trash from the places), W-198 (Minimise), W-199 (selected data readable) and W-197 (the selection shine, kept: D-048). W-194 (the trial's CPU since folder sizes) is fixed. Next for the agent: plan W-185 (it changes RUNE, which is pinned) (W-186 is fixed). For the maintainer: the trial runs `31da198` since 2026-11-22 (W-180 to W-199 included, but W-185, W-186 and W-194); try `packaging/arch/PKGBUILD` (`makepkg -si` in that folder) when convenient; the AUR stays your step.
- The RUNE interface (D-042, docs/history/plans.md) is done: W-173a–h built and checked it beside Qt on 2026-11-21, and W-173i switched the same day at the maintainer's request ("Switch now", without the days of use the plan suggested): `rustphin` is the RUNE crate, serving `org.rustphin.Rustphin` and `FileManager1`; Qt, cxx-qt, the QML, the C++ shell and `qml-format`/`qml-lint` are gone (the last Qt version is commit 30215e8). W-174 (full motion, D-043) done the same day, with the parts RUNE's virtual list does not allow listed in DESIGN.md. W-175 (architecture pass) done the same day. W-176 (quality pass) done the same day, its open items in docs/history/work-items.md. Next: the maintainer uses Rustphin daily for two weeks (installed as the default file manager on 2026-11-21) and reports issues in batches; the RUNE replays still owed (docs/testing.md "Replay status") are checked along the way. Open from the migration: R-101 in the icons and compact views and the ~17 ms commits during a growing 500,000-entry listing; the newest window stands for the last active one for later launches; the upstream RUNE findings (anomalyco/rune#171, #1149, #915, and the modifier timing of clicks). Nothing is pushed: the maintainer asks for pushes (D-037).
- v0.2.0, Slice S13 (docs/requirements.md, docs/history/work-items.md): the rest of S13: the maintainer's real-desktop checks and the two-week trial (W-165 to W-172 done 2026-11-19) (W-168–W-170 are the maintainer's first daily-driver findings, 2026-11-19: Reload's feedback, Open With missing, Properties in tabs).
- Then v0.2.0 "Daily driver": S13 fixes and hardening (the trial and the real-desktop checks move here), S14 the PKGBUILD, S15 service menus, S16 quick preview.
- For the maintainer on the real desktop: after installing a build, run `rustphin --quit` once so the new build answers launches; then the checks under "Manual" above.

## Phase checklist
- [x] 0 Intake
- [x] 1 Idea
- [x] 2 Discovery
- [x] 3 Spec
- [x] 4 Decision lock
- [x] 5 Architecture
- [x] 6 Implement (v0.1.0; v0.2.0 starts again here, D-040)
- [x] 7 Release (v0.1.0, 2026-11-15)
- [ ] 8 Observe
