# Plan: quick preview (S16, L-007)

Roadmap slice S16 (D-040): "Space shows a large preview of the focused entry
without opening an application." ROADMAP.md asks for a plan and mockup the
maintainer approves before it is built.

**Status: approved by the maintainer on 2026-11-22 (D-044), corrected the same
day against the code (D-045: nothing is executed to preview).** The questions
at the end are answered in D-044. The mockup is
`docs/mockup/42-quick-preview.html`; its colours are the older stylesheet's, so
DESIGN.md's tokens win, and its footer gains ↑ and ↓.

## What it does

- **Space** on the focused entry opens the preview; **Space** or **Escape**
  closes it; Page Up and Page Down scroll a text; **←/→** (and **↑/↓**) move the focus through the folder in the
  view's order and the preview follows; **Enter** opens the file with its
  application and closes the preview. Space is free today (KEYBOARD.md);
  type-ahead keeps Space when a name is being typed (a Space within the
  type-ahead interval goes to the name, as in Dolphin's type-ahead).
- The preview is a card over the window, as dialogs are: solid, accent
  outline and halo, on the scrim (D-017; never blurred). It fills about 80%
  of the window and follows its size. Its header names the entry with its type
  icon, then type, size and, for pictures, the dimensions; on the right, "Open
  with <application>" and a close button. Its footer gives the keys and "3 of
  24".
- Motion (MOTION_PLAN.md): the entry's icon flies into the card (shared
  element, `reflow`) and back on close; moving through the folder crossfades
  the body (`settle`); reduced motion fades only.

## What it shows

| Entry | Preview | Bound |
|---|---|---|
| PNG, JPEG, GIF (first frame), WebP, BMP | the picture fitted, the way up its EXIF says, never upscaled past 2× | decoded off the UI thread with the shared image decoder’s limits (128 MiB, 16,384 px, 512 MiB of memory) and Settings' thumbnail size limit; past that limit the facts |
| Text and source (`text/*`, types whose parent is `text/plain` but pictures, audio and video, so an SVG is no source; a file whose name tells no type and whose content is text) | up to 512 KiB or 8,192 lines in the data font, with line numbers and a Copy excerpt button | bytes decoded lossily for display. Selected text and the full shown excerpt can be copied (W-232) |
| PDF | first page through the optional sandboxed renderer, then a cached thumbnail or file facts on failure | the picture-preview file-size limit, 1.5 seconds, 512 MiB of address space, and a 1536 px output edge (W-229, D-050) |
| Video | a still from the first decodable video frame with duration, dimensions and codec when available, then a cached thumbnail or file facts on failure | FFmpeg reads one open descriptor in the same sandbox and with the same bounds as PDF (W-230, D-051) |
| Audio | duration, codec, sample rate and channels when available, alongside any cached thumbnail | a bounded FFprobe call in the same sandbox (W-231, D-052) |
| Any other file (SVG, other documents) | a thumbnail another application already left in the shared cache, the largest up to 512 px; else the facts | a cache lookup; no program is ever started (R-104, D-045) |
| Folders | the number of entries and the first 20 names | counting stops at 100,000 entries and says "more than" |
| Anything without those | the type icon, Type, Size, Modified, Location, "No preview for this type." | — |

While a preview is read the body shows a calm skeleton block and "Reading the
picture…" (no spinner, DESIGN.md); a read that fails says what happened
("This picture could not be read: …") with the facts beneath.

Every read runs on a worker thread, is cancelled when the focus moves on, and
is bounded in size and time (2 s, then the facts view with "Taking too long to
preview"). Previews write no file. PDF and video previews can start their fixed sandboxed renderer (D-050, D-051).

## Requirement R-023

- **Priority:** should (v0.2.0, D-040).
- **Acceptance:**
  - [x] Space on a picture shows it within 200 ms for a 12-megapixel JPEG on
    the maintainer's machine; Space or Escape closes it and the focus is where
    it was.
  - [x] ←/→ move through the folder in the view's order, the preview following;
    Enter opens the file with its default application.
  - [x] Text shows up to 512 KiB or 8,192 lines (W-232). A 1 GiB text file previews as fast as a
    small one.
  - [ ] A file that cannot be previewed shows its facts and says so; a
    damaged picture says it could not be read; no read blocks the UI thread
    over 16 ms (R-101's rule).
  - [x] The card is announced as a dialog named for the entry; every control
    has a name and the keys work without a pointer (R-107).
- **Validation:** headless window tests (opening, moving, closing, the
  states), bounded-read unit tests, the frame log while moving through a
  folder of pictures, an isolated-session scenario (UI_SCENARIOS.md, new
  QP1–QP4).

## Where the code goes

- `rustphin-view::preview`: what an entry previews as (picture, text,
  thumbnail, folder, facts), the bounds, the header's words, the footer's
  position, moving through the folder.
- `rustphin-platform`: reading the text head and the large thumbnail (both
  exist in part: `images`, `thumbnails`).
- `rustphin::preview`: the card, the keys (through the command table), the
  motion.
- W-227 moved the reads to `rustphin::image_work`, shared across windows with pane thumbnails. Space is prioritized and the two-second fallback remains. A completed folder refresh or a size-limit change refreshes the shown entry.
- W-228 adds a non-modal Preview panel for the active pane’s single selection (L-005). It shares the body, read size and limits with Space. Its lease is released when the selection changes or the panel closes or folds away.

## Questions for the maintainer

1. **Space** as the key (Dolphin has none; GNOME Files and macOS use Space)?
2. Should **↑/↓** move too, or only **←/→** (↑/↓ could scroll a long text)?
3. Syntax colouring for source files: later, or wanted in v0.2.0?
4. Is 80% of the window the right size, or a full-window view?
