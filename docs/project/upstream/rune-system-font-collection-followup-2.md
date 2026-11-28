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
