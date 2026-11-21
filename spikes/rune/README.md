# W-173a spike: the details list on RUNE (throwaway)

A 500,000-row details list over `rustphin-core` on RUNE (pinned at `dev`
`c6df83fe`), in a translucent window that asks KWin for blur through
`ext-background-effect-v1`, with drag and drop to and from other
applications through a `wl_data_device` of its own on RUNE's Wayland
connection (`src/wl.rs`). Results are in `docs/project/RUNE_MIGRATION_PLAN.md`
("Spike results") and VALIDATION.md.

    cargo build --release
    target/release/rune-spike <folder> [--scroll] [--resort] [--close]

F5 opens the folder again; the column titles sort; a row dragged out offers
its `file://` URI. Measurements go to stderr, prefixed `spike:`. Not part of
the workspace; do not depend on it.
