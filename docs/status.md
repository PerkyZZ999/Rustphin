# Status

Last updated: 2026-12-27.

Read this file before you start work. Update it when you finish a task.

## Snapshot

| Item | Value |
| --- | --- |
| Version | 0.4.0, released 2026-12-26 (tag `v0.4.0`, notes in `docs/releases/v0.4.0.md`): W-270 to W-290. 0.3.0, 0.2.1 and 0.2.0 were released on 2026-12-14; 0.1.0 on 2026-11-15. |
| Phase | Implement. Slices S1 to S12, S15 and S16 are done. S13 (fixes and hardening) and S14 (the Arch package) are open. |
| Interface | RUNE (D-042), pinned to `dev` at `fe9b5cfd` (W-271). |
| Trial build | v0.4.0. The maintainer uses it as the default file manager. |
| Pushed | `main` up to W-290, 2026-12-26, with the tag `v0.4.0`. The tags `v0.2.0`, `v0.2.1` and `v0.3.0`, 2026-12-14. The maintainer asks for each push (D-037). |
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

The v0.4.0 scope (D-055) is released, but for W-205, which is open on RUNE. The list below comes next.

The ideas for v0.5.0 are in [v0.5.0-ideas.md](v0.5.0-ideas.md). On 2026-12-27 the maintainer approved all fixes for v0.5.0, after more rounds of tests. The other ideas wait for a choice. The fixes are 25 defects: I-01, where a copy loses tags and access lists, and F-01 to F-24 from 2 rounds of tests (W-293, W-294). F-19 ends the application.

The maintainer approved items 1 to 10 on 2026-12-08. They come from the Luciole comparison in [history/plans.md](history/plans.md#luciole-and-rustphin-feature-comparison). Do them in order. Give each item a new W number when you start it.

1. Done: nested archives (W-239).
2. Done: groups in Details (W-240) and Icons (W-244), the Items column (W-241).
3. Done: the Folders panel (W-242) and the places drawer (W-243).
4. Done: Miller columns as a fourth view (W-245).
5. Done: reports of finished operations (W-272) and redo (W-273). Pause and resume of copies and moves (W-286).
6. Done: Disk Usage for a local folder, as a list and a map (W-276).
7. Done: Select by Pattern, adjacent rename, Duplicate Tab, Move Tab to New Window (W-277). Link creation is done (W-284). Open: tab tear-out and an archive action on drop.
8. LUKS unlock through UDisks2 and the system authorization agent.
9. Shortcut overrides are done (W-285). Open: reload of settings that change on disk, icon-theme invalidation, translation infrastructure.
10. Documentation of runtime dependencies by capability, and verification of local release artifacts.

Other open work:

- W-292: `rust-tc explore` tests the application with random users in a sandbox ([testing.md](testing.md)). Its findings are in [v0.5.0-ideas.md](v0.5.0-ideas.md).

- The interface plan ([UI_REDESIGN_PLAN.md](UI_REDESIGN_PLAN.md)), in 5 stages. Done: stage 1, the toolbar fits the window (W-259); stage 2, tabs and places share one inset shape (W-260); stage 3, steady files (W-261); stage 4, the palette and the quick preview (W-262); stage 5, segments and Properties headings (W-263). Open from the plan: a replay at exactly 480 px with Larger text, and the batch-rename and operation-dialog details of stage 5 that the code already met but no session replayed.

- W-205: the last commit of a 500,000-entry folder takes up to about 24 ms on the UI thread, once for each opening. R-101 sets 16 ms. The rest of the time is RUNE's own list of row keys (W-279), so it needs a change in RUNE: let a list that grows start from its first rows, as RUNE does in a window's first frame. A post to RUNE needs the maintainer's yes.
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
- `rust-tc fuzz` calls `cargo +nightly`, which is Rust 1.97 on this machine. Rustphin needs 1.100. Use `nightly-2026-11-03` (Rust 1.101) for a fuzz campaign.

## Records

- [history/validation.md](history/validation.md): one dated entry for each check that ran. Newest first.
- [history/work-items.md](history/work-items.md): every work item, done and open, with its date.
- [history/plans.md](history/plans.md): each approved plan and study, as written.
- [history/upstream.md](history/upstream.md): the posts to RUNE.
