# Plan: the first symbol's font loading (W-185)

**Status: done (2026-11-27, W-219, W-220; anomalyco/rune#2660 and #2679).**
Proposed on 2026-11-22; on 2026-11-27 the maintainer chose A, and
it went upstream as anomalyco/rune#2657 (the text is in
`upstream/rune-system-font-collection.md`).** Nothing here is built. Since
RUNE `dacf5d89` (W-211) the bundled faces cover → and ✓; the pause below
remains for characters they lack (☃ 304 ms, 漢 239 ms).

## The problem

The first text holding a symbol (U+2100–2BFF: arrows, check marks, stars)
makes RUNE build fontconfig's system collection on the thread that lays the
text out, the UI thread: 266–308 ms, once per process (VALIDATION.md, W-181c).
A file name or previewed text with such a character is enough. R-101's 16 ms
criterion and R-023's fourth are open on it. Rustphin keeps running after its
last window, so it is usually once a session.

The collection is a `thread_local` in RUNE
(`rune-text/src/fonts/system_fonts/fontconfig.rs`), made with `shared: false`,
and no public call fills it: nothing Rustphin does on another thread can warm
it (W-184).

## The choices

| | What | Cost | Needs |
|---|---|---|---|
| A | Change RUNE: one collection for the process, behind a lock, with a public call to build it on a worker at start | a small patch, and the pinned revision becomes a fork until upstream takes it | the maintainer's decision (the toolkit is pinned, D-042), and their yes to publish the fork or an upstream report |
| B | Warm it without changing RUNE: lay out one symbol on the UI thread before the first window is shown | about 0.3 s added to each process start, unseen with "Also start it when you log in" | a measurement first: that a text laid out before the window fills the same collection is not yet tried |
| C | Leave it | one hitch of about 0.3 s a process | a waiver of the two criteria |

## Recommendation

**A, at the next planned RUNE upgrade**: it removes the pause instead of
moving it. Until then C, unless the trial shows the hitch bothers, in which
case B is measured and tried.

## Done when

A name with an arrow, as the first symbol of a process, commits within 16 ms
(`RUNE_COMMIT_BUDGET_MS=16`), a previewed text likewise, and the first window
is no slower than today except as chosen.
