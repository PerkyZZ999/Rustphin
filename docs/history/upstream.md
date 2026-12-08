# Posts to RUNE upstream

The text of each issue and comment as posted.

## anomalyco/rune#2657: the first fallback font blocks layout (2026-11-27)

Linux: the first character the bundled fonts lack blocks the thread laying out text for 240–400 ms (fontconfig collection built there, per thread)

### What happens

In Rustphin, a file manager built on Rune, the first file name in a process that holds a character none of the bundled fonts has (a symbol such as ☃, or CJK such as 漢) stalls that frame's commit for a quarter to almost half a second. A previewed text file does the same. It happens once per thread, which for an app is once per process: the UI thread.

Measured on `dacf5d89` (Linux, KDE Plasma 6, release-profile dependencies), with a headless `Runtime` laying out one `text(...)` and timing the first `frame`. Each line is a fresh process:

| First text of the process | First frame |
|---|---|
| `plain` | 0.8 ms |
| `arrow →` | 1.0 ms |
| `check ✓` | 1.9 ms |
| `snow ☃` | 304 ms |
| `han 漢` | 239 ms |
| `again ☃ 漢` as the very first text | 397 ms |
| `again ☃ 漢` after `snow ☃` | 22 ms |

Arrows and check marks are fast now: the bundled faces cover them (on an earlier revision, `c6df83fe`, `→` cost about 270 ms too). Anything they don't cover pays the system collection's build on first use, plus a few tens of milliseconds per new fallback family afterwards.

### Why

`rune-text/src/fonts/system_fonts/fontconfig.rs` keeps the system collection in a `thread_local!` built on first use:

```rust
thread_local! {
    static SYSTEM: std::cell::RefCell<Option<Collection>> = const { std::cell::RefCell::new(None) };
}

fn with_system<R>(f: impl FnOnce(&mut Collection) -> R) -> R {
    SYSTEM.with_borrow_mut(|system| f(system.get_or_insert_with(|| Collection::new(CollectionOptions { shared: false, system_fonts: true }))))
}
```

`fallback_family_files` (and `family_files`, `monospace`, `emoji`, `installed_families`) reach it through `with_system`, so the first fallback lookup builds fontique's whole system collection on the thread asking, which during layout is the UI thread. Because it is per thread and nothing public fills it, an app cannot warm it on a worker beforehand: building it on another thread builds that thread's copy only.

### What would fix it

1. One collection per process instead of per thread: behind a `Mutex` (or fontique's `shared: true` with a per-thread handle), so a build on any thread serves them all.
2. A public call that builds it ahead of time, for example `rune::text::prewarm_system_fonts()`, which an app can run on a background thread at start-up. If layout needs it before the warm-up is done, it waits for that build rather than starting a second one.

With both, the first frame that needs fallback finds the collection ready and pays only the fallback family's own load, the 20–90 ms seen above for a second character, which could also move off the UI thread later. An app that never sets `prewarm` behaves as it does today.

I can send a pull request for (1) and (2) if this direction suits you.

### Reproduce

```rust
use rune::{Env, Runtime, col, text};
use std::time::Instant;

fn view(words: &String, _: &mut rune::Cx<String>) -> rune::El {
    col().child(text(words.clone()))
}

fn main() {
    let words = std::env::args().nth(1).unwrap_or_else(|| "snow ☃".into());
    let mut rt = Runtime::new(words, view, (400.0, 200.0), Env::new(true, 1.0));
    let started = Instant::now();
    rt.frame(0.0);
    println!("first frame {:.1} ms", started.elapsed().as_secs_f64() * 1e3);
}
```

Run it once with `plain` and once with `☃`, each in a new process.

## anomalyco/rune#2657: Linux numbers on a146fdc89

Thanks for the quick fix! Here are the Linux numbers you didn't have, on `a146fdc89` (Arch-based Linux, KDE Plasma 6 on Wayland, fontconfig; dependencies built optimised).

It builds and runs fine on Linux, and `prewarm_system_fonts()` does what it says: a folder whose file names hold ☃ and 漢, opened in an app that called it at start, now lays out much faster.

**Headless, one `text` per fresh process, first `frame` timed:**

| First text | Without prewarm | `prewarm_system_fonts()`, then 0.5 s or 3 s, then the text |
|---|---|---|
| `plain` | 0.9 ms | 0.9 ms |
| `snow ☃` | 303–351 ms | 85–98 ms |
| `han 漢` | 243–244 ms | 22–30 ms |

**In the app (Rustphin, two rows named `snow ☃.txt` and `漢字.txt`), from asking for the listing to the frame that shows it:**

- Opened a while after start-up: 372–405 ms before, 142–146 ms with `prewarm_system_fonts()` called in `main`.
- Opened as the very first window at launch: 376 ms before, 289 ms after. The first frame arrives before the background build is done and waits for it, as designed.

**What remains:** the 85–98 ms for ☃ and 22–30 ms for 漢 don't depend on how long the warm-up had: 3 s gives the same as 0.5 s. So it isn't the collection any more but the first use of each fallback family. Here ☃ resolves to DejaVu Sans (`fc-match "sans:charset=2603"`) and 漢 to the CJK family, and their files are loaded and parsed on the thread laying out the text, once per family. That's still over a 16 ms frame on the UI thread.

If it fits your plans, a way to load a fallback family off the layout thread would cover the rest: draw with what's loaded and lay out again once the family is in, or let `prewarm_system_fonts()` also preload the common fallback families (symbols, CJK) in the same background build. Happy to help test either on Linux.

## anomalyco/rune#2657: Linux numbers on 8711d6404

Re-measured on `8711d6404`, same machine (Arch-based Linux, KDE Plasma 6 on Wayland). It builds, Rustphin's 1,438 tests pass without a code change, and the stall is gone.

**Headless, one `text` per fresh process, first `frame` timed:**

| First text | No prewarm | Prewarm, 0.5 s or 3 s grace — `a146fdc89` | Prewarm, 0.5 s or 3 s grace — `8711d6404` |
|---|---|---|---|
| `plain` | 0.9–1.0 ms | 0.9 ms | not run |
| `snow ☃` | 290–337 ms | 85–98 ms | **2.7–2.9 ms** |
| `han 漢` | 217–221 ms | 22–30 ms | **1.0–1.1 ms** |

(No prewarm stays synchronous in a headless runtime, as you described.)

**In Rustphin (a live window, `prewarm_system_fonts()` in `main`), a folder holding `snow ☃.txt` and `漢字.txt`, from asking for the listing to the frame that shows it:**

| | Before #2660 | `a146fdc89` | `8711d6404` |
|---|---|---|---|
| Opened a while after start-up | 372–405 ms | 142–146 ms | **21–24 ms** |
| The first window at launch | 376 ms | 289 ms | **13 ms** debug, 29 ms release |

With `RUNE_COMMIT_BUDGET_MS=16` no commit went over budget in any of these runs, and both names drew with their real glyphs: no missing-glyph boxes left behind after the late load. We also replayed menus and submenus, a modal dialog (identical to the previous build), drag and drop, an inline rename and scroll bars on this revision: no regressions seen.

So on Linux this is fixed for us. Thanks a lot for turning it around so fast, twice!

## anomalyco/rune#3458: drop target actions (2026-12-03)

Wayland drop target: let `on_drop_files` accept Move and Ask, and report the action and keys

### What happens

On Wayland, Rune's drop target always answers an offer with `wl_data_offer.set_actions(Copy, Copy)` (`platform/wayland/drop/wire.rs`, `Effect::SetActions { copy: true }`), and `El::on_drop_files` hands over paths and `Tx::drop_point` but not the action the drop carried. So an app cannot:

- **move** what is dropped: a file manager's drop of files from another file manager is a move when Shift is held, or when the user picks Move from the menu a file manager shows on a plain drop;
- **ask**: offer `Ask` as its preferred action, so that a plain drop opens a Move here / Copy here / Cancel menu (Dolphin's, Nautilus's), while Shift and Ctrl still pick Move and Copy directly;
- tell a **Ctrl drop from a plain one**: both arrive as Copy.

Rustphin (a file manager on Rune) keeps its own `wl_data_device` beside Rune's for this reason, which is the one thing stopping it from using Rune's drop target and drag source for everything now that #171 is complete.

### What I'd propose

1. A way for a drop target to say which actions it takes and which it prefers, for example `El::accepts_operations(DragOperations::COPY | DragOperations::MOVE | DragOperations::ASK)` with `El::prefers_operation(DragOperation::Ask)`. Rune sends those in `set_actions`, as it sends `Copy/Copy` today. The default stays Copy only, so nothing changes for existing apps.
2. The action the compositor chose, and the source's own offer, at the drop: `Tx::drop_operation() -> Option<DragOperation>` (beside `Tx::drop_point`), plus `Tx::drop_source_operations() -> DragOperations`. An app that asked for Ask shows its menu on `Ask`.
3. A drop that ends in Move or Ask finished with that action (`wl_data_offer.finish` once the app has the data), as a Copy is today, so the source sees the drop's real outcome.

One detail from KWin's `chooseDndAction` worth knowing: with no key held, KWin picks the target's preferred action only if the source offers it, then falls back to Copy, Move, Ask in that order. Qt's drag sources (Dolphin) offer Copy and Move but not Ask, so for them a plain drop and a Ctrl drop both arrive as Copy. Reporting the source's actions (point 2) lets an app treat a Copy from a source that offered Move but not Ask as a plain drop, which is what Rustphin does today.

### Why it matters

Without it, a file manager built on Rune copies every file dropped into it from another application, which is the behaviour users notice first. With it, Rustphin can drop its own Wayland drag-and-drop code and use Rune's drop target and `El::drag_out` (whose `DragOperation::Ask` on Wayland it would use for drags out), and we'll report on #171 how drags to and from Dolphin, Nautilus and others behave on a live KDE Plasma desktop.

Happy to test on Linux (KDE Plasma 6, Wayland), with drags to and from Dolphin.

## anomalyco/rune#3458: answers to the design questions (2026-12-04)

Thanks for digging through it! Answers from Rustphin's side:

**1. Declaring accepted + preferred actions:** extending `DropFeedback` inside `El::drop_feedback` suits us best. Our rule is per target: a writable folder takes Copy, Move and Ask and prefers Ask, while the trash or a read-only folder takes nothing. `drop_feedback` already sees the state and the paths, so `DropFeedback::ask().accepts(DragOperations::COPY | DragOperations::MOVE | DragOperations::ASK)` (or `.prefers(DragOperation::Ask)`) there is all we need. Static `El::accepts_operations` / `El::prefers_operation` builders would be a nice shorthand, but we wouldn't use them.

**2. Finishing `Ask` drops:** yes, `Tx::finish_drop(FileDragId, Option<DragOperation>)` fits. Our menu (Move here / Copy here / Cancel) is drawn in the window and answered by a later press, so we'd keep the `FileDragId` with the dropped paths and call `finish_drop` with `Some(Move)`, `Some(Copy)` or `None` from the menu's choice. Auto-cancelling an unresolved offer on window close or the next drag is right for us too.

One data point: KWin's `data_offer_finish` doesn't check the selected action at all (it only returns early without a source), so a `finish` with Ask selected isn't fatal on Plasma today; our own drop target currently does exactly that. Other compositors may enforce `invalid_finish`, so the explicit resolve is still the correct design.

Once it lands we'll move Rustphin's drop target and drags out to Rune and report live results from KDE Plasma 6 (Dolphin as both source and target) here and on #171.
