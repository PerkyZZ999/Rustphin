# RUNE: notes and references (W-173)

Notes from reading RUNE for the move away from Qt (RUNE_MIGRATION_PLAN.md).
RUNE is Anomaly's GPU-rendered Rust UI framework: https://github.com/anomalyco/rune.
Read on 2026-11-21 at `dev` revision `c6df83fe` (pinned by the spike, W-173a).
Everything here was read in the source or seen running; anything inferred is
marked so.

## What it is

- A retained, keyed element tree rebuilt by a pure `view(&State, &mut Cx) -> El`
  function; handlers (`on_press`, `on_drag`, `on_key`, …) are queued and run
  between frames with `&mut State`, then the view runs again and the diff
  retargets animated property tracks. Hover and press never re-run the view.
- Its own stack below that: Taffy layout (`row()`, `col()`, `el()`, `text()`,
  flexbox and grid), Parley text with its own glyph rasteriser, wgpu rendering
  (one instanced "uber" pipeline, Vulkan on Linux), winit windows (a vendored
  0.30 fork), AccessKit accessibility (AT-SPI on Linux through
  `accesskit_unix`).
- Crates: `rune` (core), `rune-core` (tokens, colours, themes as data),
  `rune-motion` (springs, tweens, decay, keyframes, loops, choreography),
  `rune-kit` (components with `@opencode/ui`'s names), `rune-fx` (GPU effects),
  `rune-light` (lighting and glass), `rune-text`, `rune-image`, `rune-media`,
  and smaller ones.
- MIT licence (GPLv3-compatible). Pre-release: consumers pin a `dev` revision,
  and "Breaking:" entries appear regularly in CHANGELOG.md. Upstream takes no
  pull requests; bugs and ideas go in as issues.
- Toolchain: edition 2024, pinned to Rust 1.99.1 upstream; builds on 1.100.
  An app must copy Rune's `[patch.crates-io]` table (winit, sctk-adwaita,
  parley_engine, wgpu-hal, accesskit_windows, accesskit_macos) at the same
  revision. Linux build needs libxkbcommon and libwayland-client.

## The parts Rustphin needs, and what RUNE has

| Need | RUNE | Where |
|---|---|---|
| 500,000-row details list | `El::virtual_rows(count, est_h, key, build)` on a growth stack in a scroll viewport: only the mounted window is built; `virtual_rows_version` skips the per-row key calls | `crates/rune/src/el/virtual_rows.rs` |
| Icons view (grid) | Virtual rows are vertical only: a grid is rows of N cells (`examples` `tree_swap.rs`) | |
| Table with columns, sort, resize | `rune_kit::Table` (virtualised, 100k rows at 0.4 ms/frame p50) | `crates/rune-kit/src/containers/table.rs` |
| Places panel, split view | `rune_kit::shell::{Sidebar, SplitView, PaneState}`, rows with rename-in-place and drag to reorder | `crates/rune-kit/src/shell/` |
| Tabs | `rune_kit::shell::tab_strip` | |
| Context menus | `rune_kit::context_menu`, `Menu` (submenus, checkbox and radio items), in-app, clipped to the window; native menus are macOS/Windows only | `crates/rune-kit/src/overlays/menu.rs` |
| Dialogs, toasts, popovers, selects, comboboxes, tooltips | `rune_kit::{Dialog, Toast, Popover, Select, Combobox}`, `El::help` | `crates/rune-kit/src/overlays/` |
| Command palette | `examples/launcher` (a palette window), `Combobox`, `PopupList`, `rune::Latest` for latest-wins background queries | |
| Text fields, inline rename | `text_input`, `rune_kit::TextInput`, IME, undo, `.truncate_middle()` for names | README "Text fields" |
| Keyboard | `Chord`/`Keybind` (`"mod+shift+t"`), focus groups with type-select, `on_key` routing order documented | README "Key routing" |
| Several windows (Settings, Properties) | `App::window`, `run_windows`, `WindowSpec`, each with its own state type | README "Multiple windows" |
| Background mode (W-110) | `App::windowless()`, `keep_running()`, `release_gpu_when_closed()`, `AppHandle::{open, activate(token), update}` from any thread | README "App lifetime" |
| Thumbnails, icon theme | `Pixels` (thread-safe RGBA, latest wins), `ImageCache` (PNG, JPEG, SVG through resvg, mips), `cache.app_icon` | `crates/rune-image` |
| Lucide icons | `icon(&Icon, size)` takes SVG bodies into the glyph atlas | |
| Fonts | `AppSpec::fonts` (bundled faces), `AppSpec::families`, `Family::Named` | |
| Translucent window | `WindowOptions { transparent: true }` | `crates/rune/src/window/spec.rs` |
| Raw window handle | `App::on_window(|w| w.with_raw_handle(..))` gives the `wl_surface`; the display handle is not exposed (libwayland's `wl_proxy_get_display` recovers it) | `crates/rune/src/window/handle.rs:178` |
| Clipboard | text, HTML, PNG through arboard; file lists stay ours (`rustphin-platform::clipboard`, data-control) | |
| Portal file dialogs | `tx.open_folder(..)` with the `native-file-dialog` feature (XDG portal over zbus) | Enabled on the pinned RUNE revision for W-234. |
| Reduced motion | read from KDE's animation duration factor; `Cx::reduced_motion` | |
| Tests without a window | `Runtime::new(state, view, size, env)`, `rt.find`, `rt.pointer_down/up`, `rt.key`, `rt.presented(key)`, `rt.accessibility_json()`; `--snap`, `--tree`, `--script` on any debug binary | README "Agent tooling" |

## Gaps on Linux and Wayland

Confirmed in the source at `c6df83fe`:

1. **Files dropped in from other applications:** none on Wayland. Rune only
   consumes winit's `DroppedFile`, and the winit fork has no `wl_data_device`
   on Wayland (X11 only). Fixed upstream on `dev` at `1680ee54e` (2026-11-24,
   anomalyco/rune#171), after the pinned revision: W-210.
2. **Dragging files out to other applications:** macOS and Windows only
   (`drag_out::SUPPORTED`).
3. **Blur behind the window:** Rune never asks for it. The winit fork has
   `set_blur` (`org_kde_kwin_blur`, which current KWin no longer
   advertises, D-010) and Rune does not call it. `system_material` is macOS
   only; `backdrop_blur` blurs Rune's own content, not the desktop.
4. **Native popup menus:** none; rune-kit's in-app menus are clipped to the
   window (no `xdg_popup`).
5. **Window position:** cannot be set or read on Wayland (as with Qt).
6. **Interactive layer-shell overlays:** unavailable on Wayland (not needed).
7. **Media playback and recording:** none on Linux (not needed today).
8. **System fonts load on the UI thread:** the first text with a character
   the bundled faces lack has fontconfig's collection made in a
   thread-local of `fonts/system_fonts/fontconfig.rs`: 240–400 ms, once per
   process (on `c6df83fe` also → and ✓, 257–308 ms; on `dacf5d89` they are
   covered and cost 1–2 ms, while ☃ costs 304 ms and 漢 239 ms). A worker
   cannot warm a thread-local, and walking the font folders first changes
   nothing (W-184). Rustphin's own words use icons for such characters; file
   names and file contents wait on W-185, reported as anomalyco/rune#2657.
   Since `a146fdc89` the collection is one per process and
   `rune::text::prewarm_system_fonts()` builds it on a thread of RUNE's;
   Rustphin calls it at start (W-219). Since `8711d6404` (#2679) the warm-up
   also loads the common fallback families (symbols, emoji, CJK, monospace),
   and a live window loads any other on a thread of RUNE's, drawing with what
   it has and laying out again when the family arrives; headless runtimes
   stay synchronous. Closed for Rustphin with W-185 (W-220).

Rustphin closes 1–3 itself in `rustphin-platform`, on Rune's own Wayland
connection, the way D-010 did for GPUI: `ext-background-effect-v1` for blur
(the GPUI-era `blur.rs`, recoverable from commit 72ccb06) and a
`wl_data_device` of our own on the window's surface for drops in and drags
out. The spike (W-173a) checks both.

## Motion vocabulary (for MOTION_PLAN.md)

Learned in W-202:

- Space presses a focused button, Return does not: it goes on to the
  default or the app's `on_key`. A button that must take it has an `on_key`
  of its own (`widgets::dialog_button`), which runs before its ancestors'.
- The default focus ring is 3 px of a half clear system blue and a text field
  has none: set `Cx::focus_ring` on every view run, and `focus_within_ring`
  on a field's box.
- A focused field that goes away passes the keyboard to the next control:
  `Tx::blur` when the list should have it.

Learned in W-221b (the upgrade to `bbfb54de`, 2026-12-02; 539 commits):

- A modal opens with the keyboard on its `autofocus` control, else its first
  Tab stop, and never on itself any more: `autofocus` on the modal element is
  ignored. A dialog whose card reads its own keys got its first button
  focused, which Enter then pressed (the icon picker's Enter cancelled). The
  modal is now a wrapper around the card (`widgets::modal`), and the card
  takes the focus.
- Return still does not press a focused button unless `Cx::press_on_return`
  or `El::press_on_return` says so; Rustphin keeps `dialog_button` (W-202).
- RUNE patches `accesskit_unix` too: it joins the patch table.
- RUNE's drop target (`on_drop_files`) accepts Copy only and reports neither
  the action nor the keys; Rustphin's own data device stays (W-221, W-210).

Learned in W-211 (the upgrade to `dacf5d89`, 2026-11-27):

- A key holding `/` is now one escaped path segment: `#!` then the key with
  `%` and `/` as `%25` and `%2F`. Read picked paths through
  `target::unescaped`. `rune::path_segment` writes a key as RUNE does.
- A press outside a `modal` element is outside even when it lands on a sibling
  drawn beside it: the menu's modal is its whole layer, submenus included.
- RUNE has its own `wl_data_device` per seat now (for `El::on_drop_files`),
  beside Rustphin's (W-206).

Learned in W-208:

- What leaves a scroll viewport is drawn at the viewport's current offset, and
  `Runtime::elements()` does not list it: an exit is judged on screen. Content
  replaced together with its scroll position takes an exit of `Spring::NONE`.

Learned in W-206:

- Dropping a wayland-client backend made from RUNE's display destroys its
  proxies without their requests. libwayland then discards their events, and
  one that carried a new id (`data_offer`) breaks the connection at the next:
  such an object lives as long as the display.

Learned in W-204:

- `layout_size` is `None` until the element was laid out: the first view of
  a list must not take that as boundless.

Learned in W-203:

- `open_window` silently opens nothing for a key already open, and still
  returns a handle: a window's key names its owner.

Learned in W-200:

- A wake only runs `poll`: news draws only if `poll` then says changed. A
  source read from a channel needs both, a wake and that answer.
- KWin keeps `ext_background_effect_manager_v1` while its Blur effect is off
  and tells by the capability. The effect is asked for once a surface, so ask
  whenever the manager is there.

Learned in W-198:

- `Tx::minimize` does nothing in a `borderless` window (logged only by a debug
  build). Rustphin's own title bar asks KWin ("Window Minimize") instead;
  look again at a RUNE upgrade. Fixed upstream at `d792f566` (2026-11-24,
  anomalyco/rune#1998), with `Cx::is_maximized`; since W-221c the title bar
  calls `Tx::minimize` and KWin is no longer asked.

Learned in W-195:

- A row of a growth or virtual list slides its whole content by its first
  child's jump: never animate that child's size or place (a growing edge took
  the name and cells with it). An optional child before unkeyed ones renumbers
  them too: put it last, with `paint_order` to draw it underneath.

Learned in W-192:

- An element's identity is its key path. A key made from an index makes RUNE
  animate one item into the one that takes its index (children slide to the
  other's layout). Key by what the item is.
- A picked element's path joins every key from the window down, and a key may
  itself hold slashes (`places/rows` under `places`): a parser of paths needs
  a segment of its own, tested on a path the runtime picked, not a made-up one.
- `Transition::reveal` paints only: rects and opacity do not show it, so it is
  checked on screen. Under reduced motion layout lands at once while an exit
  still fades 0.15 s over it, unless the exit spring is `Spring::NONE`.


- Springs: `Spring::new(duration, bounce)`; tokens in `rune_core::tok::motion`
  as (duration s, bounce), enter/exit: INSTANT .1/.1, SNAP .25/.2, SETTLE
  .3/.24, REFLOW .4/.32, GLIDE .32/.26, MORPH .3+.16/.27+.08, POP .25+.15/.2+.05,
  DRIFT .85/.6, CAMERA 1.2; `CSS_ENTER`, `CSS_EXIT`, `REDUCED_FADE` (.15 s).
- Every animated property retargets with its velocity kept. Layout animates
  per edge; `.lead()`, `.width_leads()`, `.ride_trailing()`.
- Presence: `.transition(Transition::…)` with `opacity`, `scale`,
  `scale_anchor`, `offset`, `move_edge`, `push`, `slide`, `blur_replace`,
  `blur`, `draw`, `reveal`, `asymmetric`, `.hold_layout()`.
- Stagger: `Stagger::new(gap).from(..)`, `.enter_delay(stagger.delay(i, n))`;
  rows remounted by a virtual list never replay their entrance.
- Shared elements: `El::matched(id)` (SwiftUI's matchedGeometryEffect).
- `.press_scale(0.97)`, `.scale`, `.rotate`, `.origin`, `.offset`, `.blur(σ)`,
  `.dissolve()` crossfades, `RollingText` (odometer digits), `Sequence`/`Beat`
  for finite choreography, `LoopSpec` for loops, `Choreography` with cues.
- `Live<T>` values move opacity, offset, scale, colours and rects without
  re-running the view (progress bars, drag ghosts).
- Sticky headers (`.sticky_top`, `.stuck_shadow`), scroll edge fades
  (`.scroll_edge_fade`), glides (`Tx::scroll_to_with`), `Tx::keep_on_screen`.
- `rune-fx`: glow, pulse, shimmer, sparkle, grain, aurora, distortion and fills;
  `rune-light`: soft shadows, bevels, highlights, refracting glass. Both through
  `App::compositor`.
- Reduced motion is honoured everywhere: spatial travel snaps and fades take
  `REDUCED_FADE`.

## Testing with RUNE

- Headless `Runtime` in unit tests (`examples/hello` has one): the view runs,
  lays out and animates on a virtual clock; tests press, type and read
  presented rects and the accessibility tree. This covers much of what
  UI_SCENARIOS.md replays through kwin-mcp today.
- Every debug build takes `--snap out.png`, `--tree` (elements and
  accessibility as JSON), `--script steps.json`, `--trace`, `--video`.
- kwin-mcp still drives the real window over AT-SPI for scenarios that need
  the desktop (drag and drop, blur, activation).

## References

- Overview: https://github.com/anomalyco/rune
- Core docs: https://github.com/anomalyco/rune/blob/dev/crates/rune/README.md
- Components: https://github.com/anomalyco/rune/blob/dev/crates/rune-kit/README.md
- Examples: https://github.com/anomalyco/rune/tree/dev/examples
- Demos: https://github.com/anomalyco/rune/tree/dev/demo
- Changelog: https://github.com/anomalyco/rune/blob/dev/CHANGELOG.md
