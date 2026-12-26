# Rustphin interface redesign

**Handoff for the implementation agent · 2026-12-14 · Based on 0.2.0 (`d3f1420`)**

**Status, 2026-12-26:** all 5 stages are built (W-259 to W-263) and released since 0.2.1. The text below is the plan as it was written. [status.md](status.md) lists the two checks that are still open.

Start with the toolbar and the places panel. In Pictures, put the files first.
Keep the active folder visible across two panes and a preview.
Use Apple's approach to spacing, continuity and immediate feedback within Rustphin's KDE conventions.

The [design reference](DESIGN.md#overview) defines the target. The [release baseline](DESIGN.md#release-baseline-and-pending-changes) lists the gaps.
All stages below are proposals. No application changes accompany this plan.

## What the review found

I reviewed the RUNE source and rendered Pictures, Settings and Properties with an isolated sample home.
The debug executable I used predates the squircle change. Use the renders for composition only.
I also reviewed the [Icons](screenshots/rustphin.png), [Details](screenshots/details.png) and [quick preview](screenshots/preview.png) captures from 0.2.0.
The [W-256 record](history/validation.md#2026-12-14--w-256-squircle-corners) covers the new curves.

| Observation | Design response | What to preserve |
| --- | --- | --- |
| Pictures appears in the title, path, tab and places panel. The active tab and current place touch their boundaries. | Keep the title quiet. Give the tab and place inset highlights, with a common shape and stronger labels. | The full path, title, tab close target and current place still serve different functions. |
| At 560 px the sample toolbar cuts through a button after New. Command palette sits outside the visible area. | Fit whole controls to the available width. Reserve the drawer button, Location and Command palette before optional controls. | Saved order, custom labels, shortcuts and the ability to reopen the places panel. |
| New and New tab both show a plus. Only New opens a menu. | Add the small down chevron to New. Keep New tab beside the tabs. | View cycles through all 4 view modes. Keep its button free of a menu indicator. |
| The Details view already fits names and 3 data columns at the default width. | Put breathing room inside the highlights. Keep secondary figures quiet and align them with their headings. | The 32 px row pitch, zoom, sorting and number of visible entries. |
| The [command palette](screenshots/palette.png) repeats “View › Action · active pane” beneath consecutive commands. | Show “View · active pane” under the name. Keep target scope, shortcut, accessible description and matching intact. | Commands, places and tabs remain distinct even when names coincide. |
| In [Settings](screenshots/settings.png) and [batch rename](screenshots/batch-rename.png), each segment has a separate rectangular border. | Draw one continuous 8 px contour around the group. Keep one hairline at each internal seam. | The chosen segment keeps its bottom marker and radio state. |
| Settings and Properties share panels. In Properties, a heading can repeat its only label, such as Location or Size. | For a single fact, keep the label beside its value and omit the repeated heading. Keep headings for groups such as Dates. | The accessible label, pending changes, Apply and the difference between the two windows. |

## Target composition

The sketches show relationships. Words stand for controls. Brackets mark the active tab and current place.
Use the [geometry table](DESIGN.md#composition-for-the-next-interface) for sizes.

```text
1000 × 700   Pictures in Details, standard toolbar

  Rustphin                         Pictures — Rustphin                    −  □  ×
  Shield   ←  →  ↑  Reload   [ Home › Pictures             ]   New ▾  Terminal …

  Home                  [ Pictures   × ]   Documents     +
  Desktop                Name ↑                    Type         Size     Modified
  Documents              Projects                  Folder                14:21
  Downloads              IMG_4819.jpg              JPEG image   1.5 MiB  16:41
 [Pictures         ]     notes.txt                 Plain text      15 B  11:02
  Music
                         12 entries                                    Free space

560 × 600    Places in the drawer, long folder name

  Places   Shield   ←  →  ↑  Reload   [ … › Pictures          ]   Command palette
  [ Pictures   × ]   +
  Name ↑                                      Type                       Size
```

The ellipsis after Terminal abbreviates the sketch. Keep the existing controls in their saved order.
At narrow widths, calculate which optional controls fit. The sketch does not prescribe a fixed list.

## Implementation order

Use one independently verifiable change per stage. Split a stage further if it touches unrelated behaviour.
Check the current branch and the other agent's changes before editing.

Keep [D-053](decisions.md#d-053--squircle-corners-at-three-radii) intact.
Reuse `widgets::Squircle` with 8 px controls, 12 px surfaces and 4 px marks.
KWin owns the window corners. Leave the toolkit's tooltip corners alone.

### 1. Fit the toolbar to the window

**Start in** `rustphin-view/src/toolbar_items.rs`, then `rustphin/src/toolbar.rs`, `toolbar/completion.rs` and `settings_window/pages.rs` under `crates/`.

- Reproduce the clipped toolbar first. Cover fixed controls, repeated separators, a labelled palette and a long custom command.
- Reconcile `Toolbar::fit` with the drawn widths. In 0.2.0 the model budgets a chevron for View and estimates label widths.
- Let RUNE measure text. Keep the choice of visible controls in the toolkit-independent view crate.
- Reserve the 280 px field, both end insets, all gaps and the palette icon. Below 640 px include Places.
- Fit optional controls from the saved order. Collapse empty groups and trailing separators. Restore controls as the window grows.
- Align crumbs, edit mode and suggestions to the same field. Preserve the full editable path and the order of Escape actions.
- Show a persistent mark for Split, Show hidden files and Filter by name when active. Keep the administrator warning and exit action visible.

**Pass when** the palette and complete controls fit at 480, 560, 639, 640 and 1000 px.
Tab never lands on a hidden control. Resizing restores the same toolbar without rewriting preferences.
Check the Settings preview against the actual toolbar.

### 2. Give tabs and places one visual language

**Start in** `chrome.rs`, `tabs_view.rs`, `places.rs`, `folders.rs` and `widgets.rs`.

- Keep the title and toolbar on one tone. Retain the centred title, resize edges, window menu and KDE title bar option.
- Place the active tab on an inset fill with a short top marker. Remove the repeated vertical tab rules.
- Give the current place the same contour with a leading marker. Keep group chevrons and folded counts aligned.
- Reserve label width for both weights. Keep neighbouring titles still when the pointer moves over Close.
- Keep drag and drop, reordering, the Folders tree and the drawer on the original hit areas.

**Pass when** the current place, active tab and focused pane remain distinguishable in a greyscale capture.
Verify a 96 px tab, a 128 px tab, overflow scrolling, long names and a folded place group.

### 3. Keep files steady

**Start in** `pane.rs`, `miller.rs`, `rustphin-view/src/columns.rs` and `rustphin-view/src/layout.rs`.

- Keep the existing 4 px inset in Details. Keep the selection marker separate from the icon and the focus outline inside the target.
- Align Size and Items on the right. Preserve the 200 px Name budget before dropping optional columns.
- Compare single, adjacent and non-adjacent selections. Preserve every name position through hover, selection, inline rename and thumbnail arrival.
- In Icons, preserve the image aspect ratio and label space. In Compact, preserve vertical reading order and horizontal scrolling.
- In Columns, distinguish the parent path from focus. In a split view, keep the active path underline visible.
- Keep grouping, partial folder totals, link marks, hidden and cut states legible. Avoid extra work per entry outside the visible range.

**Pass when** the first and last fully visible rows match the baseline at the same zoom and size.
Selection moves no text. The Details shine runs once on the focused selection and never during scrolling.

### 4. Clarify search, previews and transient surfaces

**Start in** `menu.rs`, `palette.rs`, `preview.rs`, `preview_panel.rs` and `archive_browser.rs`.

- Keep the palette for commands, Ctrl+F for filename search and Ctrl+I for the current folder filter.
- Align icons, names and trails. Omit the repeated word “Action” from visible command trails. Keep shortcut labels on the right. Use different empty messages for each scope.
- Anchor menus to their trigger. Keep the last action reachable near every window edge.
- Let the picture or text occupy the preview. Put the name first and secondary facts underneath.
- Keep F11 non-modal. Space opens a solid card over one scrim. Return focus to the originating entry on dismissal.
- In Browse Archive, distinguish keyboard focus from extraction checkboxes. Keep the count and the inner archive restriction visible.

**Pass when** Escape closes the nearest surface first. Switching entries quickly never pairs a name with the previous preview.
Narrowing and widening the window restores the Preview panel width and the original selection.

### 5. Align forms, questions and operation feedback

**Start in** `widgets.rs`, `settings_window.rs`, `properties.rs`, `op_dialogs.rs` and `ops_view.rs`.

- Give the segments in Settings, batch rename and Compress to… the same outer contour. Preserve the individual keyboard targets.
- For a single fact in Properties, omit the repeated heading. Keep the label beside the value.
- Put related settings on one surface. Align labels and controls. Move wide controls below their labels before text overlaps.
- Keep Settings immediate and Properties explicit. Retain the pending change count near Apply.
- In batch rename, align current and proposed names. Put the problem beside the field and mark the affected names.
- Keep the question, target and consequence visible. Preserve the existing safe defaults, confirmation rules and focused button behaviour.
- Keep the operation sentence and destination above the figures. Preserve Stop, Details, Undo eligibility and persistent problem notices.

**Pass when** Larger text fits at the minimum window size. The dialog body scrolls independently of its title and actions.
Focus returns to the caller. Cancel leaves the sample files unchanged.

## Verification for the implementation agent

Use [testing.md](testing.md) for actions and [DESIGN.md](DESIGN.md) for visual expectations.
Older scenarios mention Actions, a View menu and earlier window sizes. Record differences against the RUNE baseline.

| Compare before and after | Exercise | Reject the change if |
| --- | --- | --- |
| 1000 × 700 and 1280 × 800 | Pictures, tabs, split panes, toolbar customisation. T1 to T5, TB2 to TB8, D1 to D3. | A target moves on hover, a visible name disappears or the active pane is ambiguous. |
| 480 × 360 and 560 × 600 | Long path, suggestions, drawer, Folders, file search. N5e, N8, PD1, FT1. | A control clips, focus disappears or an action requires a pointer. |
| 639 and 640 px main window, 719 and 720 px Settings | Cross each threshold in both directions. Use Normal and Larger text. | A panel preference changes, two navigation controls appear or a page becomes unreachable. |
| All 4 view modes | SE1 to SE3, DC1 to DC4, GR1 to GR3, MC1. Include long names, links and mixed selections. | Text moves on selection, the edge clips or a thumbnail changes row height. |
| Menus, palette, previews and forms | Q1, Q7, PP1 to PP3, AB1, PR1, M5 to M7. Check keyboard-only use. | A scrim doubles, the wrong button handles Enter or Escape loses the previous selection. |
| Glass and Opaque | Use a white backdrop for contrast calculations. Check focus, selected hover, hidden names and the peak of the shine. | Normal text falls below 4.5:1 or a meaningful state indicator falls below 3:1 against its surroundings. |
| Follow KDE, Full, Reduced and Off | Reverse a panel transition. Select a range. Change folders twice. | Input waits, old contents linger, Reduced shows travel or shine, or Off animates. |

Use an isolated KWin session with `isolate_home: true` and the sample scene from `tests/ui/make-mockup-home.sh`.
Use temporary files only. Avoid real devices, other volumes' trash and the real administrator helper.

Keep before and after captures at the same scale. Inspect the focus order and accessible names through AT-SPI.
Record real desktop blur separately. An isolated session cannot close that part of R-105.

Use [AGENTS.md](../AGENTS.md) for regression tests, the gate and commits.
Keep the existing colour, font and motion decisions. Define any missing metric in the design reference before adding it to `metrics.rs`.

Run `npx @google/design.md lint docs/DESIGN.md` after design edits and `rust-tc doctor` for each implementation step.
Compare frame timings with the baseline under R-101. Keep the open W-205 issue separate.
Record the replay results and update [Implementation status](DESIGN.md#implementation-status) only for changes that pass.
