# Plan: dependencies to their latest, and what RUNE's drag and drop changes (W-221)

**Status: done (2026-12-02/03).** The maintainer approved all of it; W-221a to W-221c are installed, and the request is anomalyco/rune#3458.
The maintainer asked for the dependencies at their latest and for the best
plan after anomalyco/rune#171 closed (Linux drag and drop complete in RUNE).

## Where things stand (measured 2026-12-02)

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

## What I recommend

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

## Not planned

- X11 (`x11` feature): Rustphin is Wayland only; the feature stays off.
- RUNE's in-app typed drag and drop (#3237): Rustphin's drags inside the
  window work and are tested; nothing to gain now.
