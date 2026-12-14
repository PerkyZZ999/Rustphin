# Status

Last updated: 2026-12-14.

Read this file before you start work. Update it when you finish a task.

## Snapshot

| Item | Value |
| --- | --- |
| Version | 0.2.1, released 2026-12-14 (tag `v0.2.1`, notes in `docs/releases/v0.2.1.md`): the interface refresh W-259 to W-263 and the Obsidian colours W-264. Since v0.2.1: accent toolbar separators (W-266) and the code-review hardening and performance pass (W-267), and the origami crab logo in royal blue `#305CDE` (W-268). 0.2.0, "Daily driver", was released earlier the same day; 0.1.0 on 2026-11-15. |
| Next release | Not planned yet; the maintainer chooses its scope. |
| Phase | Implement. Slices S1 to S12, S15 and S16 are done. S13 (fixes and hardening) and S14 (the Arch package) are open. |
| Interface | RUNE (D-042), pinned to `dev` at `87001aa9` (W-255). |
| Trial build | `main` after v0.2.1 (W-268), installed 2026-12-14. The maintainer uses it as the default file manager. |
| Pushed | `main` and the tags `v0.2.0` and `v0.2.1`, 2026-12-14. The maintainer asks for each push (D-037). |
| Success signal | The maintainer uses Rustphin in place of Dolphin for 2 weeks. A 500,000-entry folder opens, sorts and scrolls without a visible stall. |

## Authority

The agent decides:

- Implementation choices that are reversible and agree with the locked decisions.
- The structure of the documents.
- Installation of a committed build that passed `rust-tc doctor` as the trial build. The agent quits the maintainer's idle Rustphin for it (standing instruction, 2026-11-22).

The maintainer decides:

- The MVP boundary and changes to a locked decision (toolkit, architecture, licence).
- Destructive actions.
- Publication: a push, a release, a post to another project.
- Anything that uses credentials or paid services.

## Work queue

The maintainer approved items 1 to 10 on 2026-12-08. They come from the Luciole comparison in [history/plans.md](history/plans.md#luciole-and-rustphin-feature-comparison). Do them in order. Give each item a new W number when you start it.

1. Done: nested archives (W-239).
2. Done: groups in Details (W-240) and Icons (W-244), the Items column (W-241).
3. Done: the Folders panel (W-242) and the places drawer (W-243).
4. Done: Miller columns as a fourth view (W-245).
5. Reports of completed operations, then checked redo. Study pause and resume for local copy and move.
6. Disk Usage for a local folder, then a treemap.
7. Select by Pattern, adjacent rename, Duplicate Tab, Move Tab to New Window. Then tab tear-out, link creation and an archive action on drop, when the platform allows them.
8. LUKS unlock through UDisks2 and the system authorization agent.
9. Shortcut overrides, reload of settings that change on disk, icon-theme invalidation, translation infrastructure.
10. Documentation of runtime dependencies by capability, and verification of local release artifacts.

Other open work:

- The interface plan ([UI_REDESIGN_PLAN.md](UI_REDESIGN_PLAN.md)), in 5 stages. Done: stage 1, the toolbar fits the window (W-259); stage 2, tabs and places share one inset shape (W-260); stage 3, steady files (W-261); stage 4, the palette and the quick preview (W-262); stage 5, segments and Properties headings (W-263). Open from the plan: a replay at exactly 480 px with Larger text, and the batch-rename and operation-dialog details of stage 5 that the code already met but no session replayed.

- W-205: the first commit of a 500,000-entry folder takes 20 to 37 ms on the UI thread. R-101 sets 16 ms. The GUI benchmark that measures it is deferred (the maintainer's request).
- W-210: move drag and drop to RUNE. It waits on anomalyco/rune#3458, which gives RUNE's drop target Move and Ask.
- Agent-STE: requirements.md, architecture.md, testing.md and DESIGN.md still have linter errors (W-238). Rewrite each one when a work item changes it.
- W-246: optional Anneal proofs in `verify/` (`rust-tc verify`). One unit is proved: `combine_mode`. A hosted CI job for it waits on the maintainer's approval, because the project has no hosted CI. `verify/README.md` lists the next candidates.
- W-179: the Arch package. Installation and the AUR are the maintainer's steps.
- W-076, W-078: the remaining acceptance checks. [requirements.md](requirements.md) lists each open criterion and who can close it.

## Open checks

The agent cannot do these checks in an isolated KWin session. The maintainer does them on the real desktop:

- The blur of the current build, and contrast over a white window (R-105).
- A real USB drive: mount, unmount, safe removal, and a drive in use (R-013).
- Focus from a real activation token: from the panel, from Chrome's "Show in folder", and after Minimise (R-020).
- "Also start it when you log in", after a real login.
- KDE's portal folder dialog for Extract to….
- Administrator mode with the real kio-admin helper.
- Remote folders on a real sftp or smb server.

Checks that tests cover but no session has shown:

- Power loss during a file operation, and clean-up after a restart (W-070, W-072).
- A cancelled folder measurement in Properties.
- Scroll through a large folder of pictures.

## Known limits

- KWin takes Ctrl+F3 by default, as for Dolphin.
- Redo is not available ([keyboard.md](keyboard.md)).
- `rust-tc fuzz` calls `cargo +nightly`, which is Rust 1.97 on this machine. Rustphin needs 1.100. Use `nightly-2026-11-03` (Rust 1.101) for a fuzz campaign.

## Records

- [history/validation.md](history/validation.md): one dated entry for each check that ran. Newest first.
- [history/work-items.md](history/work-items.md): every work item, done and open, with its date.
- [history/plans.md](history/plans.md): each approved plan and study, as written.
- [history/upstream.md](history/upstream.md): the posts to RUNE.
