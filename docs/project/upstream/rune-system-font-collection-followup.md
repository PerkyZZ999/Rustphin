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
