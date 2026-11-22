# Plan: full motion (W-174)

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

## The idea: motion that explains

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

## Motion tokens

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

## Guardrails for 500,000 entries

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

## What moves, area by area

Each entry: trigger → what moves → token. "Reduced" says what reduced motion
does where it is not simply "snaps, fades in 150 ms".

### The window

- **Glass appears.** When blur arrives or leaves (KWin's effect toggled), the
  surfaces cross between glass and solid colours instead of switching →
  `reflow`.
- **Opening.** KWin already animates windows; Rustphin adds nothing, so the
  two never fight. Contents land settled on the first frame (RUNE's rule).

### Moving through folders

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

### The list itself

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

### Switching views

- **Details ↔ icons ↔ compact:** every entry on screen flies from its old
  place to its new one, icon and name together (shared elements by entry id),
  capped at the rows on screen; the rest appear in place → `reflow`.
- **Hidden files shown or hidden:** hidden rows grow in or fold away (200-row
  rule) → `settle`.
- **Filter bar:** slides down from under the toolbar; rows that stop matching
  fold away, others close up → `settle`.

### Places panel

- **The current place:** its 2 px edge and fill glide to the new place →
  `snap`.
- **Groups:** the chevron turns, the rows unfold with their heights → `settle`.
- **Reordering:** the dragged place lifts (opacity and a 1 px accent outline),
  neighbours step aside, it lands where dropped → `settle`.
- **Devices:** a drive's usage bar fills from empty when it first shows; a
  mounted drive's row grows its details; an ejected one folds away; "Almost
  full" fades in → `reflow`.

### Tabs and split view

- **New tab:** grows from zero width at its place; the others make room →
  `settle`. **Closing:** the reverse, the next tab sliding under the pointer
  (so repeated closes hit the next X).
- **Active tab:** its edge and raised fill glide to the new tab → `snap`.
- **Split (F3):** the second pane slides in from the trailing edge while the
  first narrows; closing reverses it → `reflow`. The active pane's edge glides.
- **Dragging a tab:** it follows the pointer; neighbours step aside.

### Floating surfaces (menus, palette, dialogs)

- **Context menus:** scale from 0.96 at the pointer's corner and fade →
  `settle` (exit faster). Submenus slide 4 pt from their parent item.
- **Command palette:** the scrim fades; the palette drops 8 pt and fades;
  results change by crossfade and the box's height springs; the highlight
  glides between results → `settle`, `snap`.
- **Dialogs and questions:** scale from 0.97 with a fade over the scrim →
  `settle`; on close the focus ring reappears on the control that opened it.
- **Tooltips:** fade in after the existing 600 ms delay → `instant`.

### File operations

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

### Drag and drop

- **Lifting:** the drag chip (2 px radius, solid surface, accent outline)
  springs from the item's place to under the pointer → `snap`.
- **Over a target:** a folder row, a place or a tab takes the `border-accent`
  outline growing from its centre and opens after a held hover (spring-loaded
  folders) with a short fill progress.
- **Dropped inside Rustphin:** the chip flies into the new row or place and
  becomes it (shared element) → `reflow`. Dropped elsewhere: it fades.

### Settings and Properties windows

- **Page or tab change:** content crossfades with an 8 pt slide in the
  direction of the page list; the page list's highlight glides → `settle`.
- **Switches, segments, chips, sliders:** knob and indicator glide → `snap`.
- **Look tiles:** the chosen tile's outline glides between tiles.
- **Properties' folder size:** the size counts up as it is measured
  (`RollingText`); checksums fill their bar, then the verdict draws its mark →
  `confirm`.

### Empty, loading and error states

- **Empty folder:** the icon draws its strokes (RUNE's `draw` transition) and
  the words fade in → `reflow`.
- **Loading over 400 ms:** a calm pulse on the status line's dot
  (`LoopSpec::opacity`); never a spinner on the list.
- **Errors:** the message grows in where the problem is; nothing flashes.

## Settings

Settings › Appearance gains **Animations**: *Follow KDE* (default: KDE's
animation speed and "reduce motion"), *Full*, *Reduced*, *Off* (every change
lands at once), and a speed slider (0.5× to 2×, RUNE's time scale) shown
for *Full*.

## How it is tested

- Each motion gets a headless `Runtime` test on the virtual clock: halfway
  through, the element is between its start and end; at the end it rests
  exactly where layout puts it; under reduced motion it lands in one frame;
  a second input mid-flight retargets without a jump.
- `--video` strips of each area for the maintainer to judge (headless, the
  same renderer), recorded in VALIDATION.md.
- The motion benchmark above, and the scroll benchmark, on 500,000 entries.
- RUNE's debug warnings for views that commit during scrolling stay at zero.

## Order of work (after W-173i)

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

## Questions for the maintainer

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
