# Acceptance reconciliation (W-078)

Every open acceptance criterion in REQUIREMENTS.md, with the evidence in
VALIDATION.md, what is missing, and who can close it. First mapped on
2026-11-08 from the evidence log; brought up to date on 2026-11-14 after the
switch to the Qt interface (W-114i) and the work that followed (W-115–W-144).
Nothing here is ticked without a recorded check.

Since W-173i (2026-11-21) the shipped interface is RUNE. The rows below
name the Qt evidence they were mapped from; for the interface's own
behaviour that evidence now needs a replay on RUNE, which W-173h began
(UI_SCENARIOS.md, "Replay status") and the quality pass (W-176) continues.

**Closable by the agent** means an isolated KWin session with generated data
can show it. **Needs the maintainer** means a decision, the real desktop or real
hardware.

## Closed by the agent

On 2026-11-08: W-085 closed R-101's 60 fps criterion under D-019 (details
0.25%, icons 0.08%, compact 0% dropped), and D-022 (startup outside R-101) let
W-073f/g close its first-entries and 16 ms criteria. Replays K14–K17 and J4,
the token audit and the floating-surface test closed the rest: the Dolphin
listing comparison, back/forward/up with per-tab history, content changes with
selection and scroll kept, per-tab view modes, case-insensitive sort with the
folders-first toggle, zoom in all modes, the Page keys, design tokens, opaque
floating surfaces and secondary controls (with the filter bar, W-082). R-105's
opaque-mode contrast was accepted by the maintainer on token-level tests,
without a per-screen audit. The maintainer dropped the Orca pass (D-023), and
R-107's names-and-roles criterion was ticked on W-074a–i. K15 found two
symlink display differences from Dolphin, fixed in W-081.

On 2026-11-14: R-010's drag out to a non-KDE application is ticked on W-114g
(a file dragged from Rustphin into Nautilus arrived, original kept, in an
isolated session). R-101, R-107 names and roles and R-020's memory criterion
were re-measured or re-checked on the Qt interface (W-114c3, W-114d, W-114h);
REQUIREMENTS.md says per criterion what was and was not repeated on Qt.

## Closable by the agent: the Qt interface

| Requirement · criterion | State | What is needed |
|---|---|---|
| R-004 · every action has a keyboard path; Dolphin defaults | One command table, tested against KEYBOARD.md (W-123); keys replayed on Qt (W-114h, W-123); on RUNE the transfer dialog, Enter and the rings (W-202, W-204) | The rest of K9 to K23 replayed on RUNE |
| R-107 · keyboard-complete with visible focus everywhere | Keyboard-only pass of the window and six surfaces, Shift+Tab included (W-076t, K20, K21); on RUNE the transfer dialog, Enter and the rings (W-202, W-204) | The rest of K9 to K23 replayed on RUNE |
| R-019 · Settings reachable by keyboard | On RUNE: opening key, page list and General's controls by Tab, each ringed (W-202, W-203) | Tab through the other pages' controls |
| R-019 · every change applies in every window | Applies at once, survives restarts, damaged files kept (W-140); a second window seen following Look on RUNE (W-203) | Look is the one change seen across windows |

## Code and acceptance disagree

| Requirement · criterion | What the code does | Needed |
|---|---|---|
| R-101 · no UI-thread task over 16 ms; R-023 · no read blocks the UI thread | RUNE loads system fonts on the UI thread at the first symbol in a file name or previewed text: 266–308 ms, once per process (W-181c) | W-185: the maintainer chooses after the trial (FONT_LOADING_PLAN.md) |
| R-019 · each page's settings do what SETTINGS_PLAN.md describes | Look and Title bar, which the Qt interface ignored, work on RUNE (W-203) | A pass over the other settings on RUNE |
| R-101 · no UI-thread task over 16 ms | The first commit of 500,000 entries: 20–37 ms in details and icons, once per opening; none over while scrolling (W-204) | W-205 |
| R-109 · a missing optional service degrades with a visible notice | Blur seen on RUNE, both ways and without an input (W-200, AP6); UDisks2 and data-control were seen on the Qt interface | Those two replayed on RUNE |

## Needs the maintainer: real desktop or hardware

| Requirement · criterion | State | What is needed |
|---|---|---|
| R-013 · mount, unmount, safely remove; hot-plug updates | Mock service and generated private service only | A real USB drive on the real desktop |
| R-013 · busy unmount shows the reason | Mock service only | A real drive kept busy, then unmount |
| R-105 · the DESIGN.md theme with compositor blur | Blur confirmed with the Qt spike (W-114b2); tokens applied | A look at the current build on the real desktop |
| R-105 · AA over blur with a white window behind | Token tests against white | A look on the real desktop over a white window |
| R-020 · a new window takes the focus with an activation token | Token handed to Qt as `XDG_ACTIVATION_TOKEN` (W-114c3, W-120); delivery tested on a private bus | A launch from the panel and Chrome's "Show in folder" on the real desktop |

Also for the maintainer, outside any criterion: administrator mode with the
real helper (W-098e, the checklist at the end of ADMIN_MODE.md).

## Not part of any criterion yet

Remote folders (W-080–W-080c) have no requirement of their own; their
evidence is in VALIDATION.md and UI_SCENARIOS W1–W11. They have not been
tried against a real sftp or smb server, nor replayed on the Qt interface
(no kio-fuse mount in the test session).
