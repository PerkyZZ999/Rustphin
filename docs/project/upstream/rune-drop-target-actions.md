Wayland drop target: let `on_drop_files` accept Move and Ask, and report the action and keys

## What happens

On Wayland, Rune's drop target always answers an offer with `wl_data_offer.set_actions(Copy, Copy)` (`platform/wayland/drop/wire.rs`, `Effect::SetActions { copy: true }`), and `El::on_drop_files` hands over paths and `Tx::drop_point` but not the action the drop carried. So an app cannot:

- **move** what is dropped: a file manager's drop of files from another file manager is a move when Shift is held, or when the user picks Move from the menu a file manager shows on a plain drop;
- **ask**: offer `Ask` as its preferred action, so that a plain drop opens a Move here / Copy here / Cancel menu (Dolphin's, Nautilus's), while Shift and Ctrl still pick Move and Copy directly;
- tell a **Ctrl drop from a plain one**: both arrive as Copy.

Rustphin (a file manager on Rune) keeps its own `wl_data_device` beside Rune's for this reason, which is the one thing stopping it from using Rune's drop target and drag source for everything now that #171 is complete.

## What I'd propose

1. A way for a drop target to say which actions it takes and which it prefers, for example `El::accepts_operations(DragOperations::COPY | DragOperations::MOVE | DragOperations::ASK)` with `El::prefers_operation(DragOperation::Ask)`. Rune sends those in `set_actions`, as it sends `Copy/Copy` today. The default stays Copy only, so nothing changes for existing apps.
2. The action the compositor chose, and the source's own offer, at the drop: `Tx::drop_operation() -> Option<DragOperation>` (beside `Tx::drop_point`), plus `Tx::drop_source_operations() -> DragOperations`. An app that asked for Ask shows its menu on `Ask`.
3. A drop that ends in Move or Ask finished with that action (`wl_data_offer.finish` once the app has the data), as a Copy is today, so the source sees the drop's real outcome.

One detail from KWin's `chooseDndAction` worth knowing: with no key held, KWin picks the target's preferred action only if the source offers it, then falls back to Copy, Move, Ask in that order. Qt's drag sources (Dolphin) offer Copy and Move but not Ask, so for them a plain drop and a Ctrl drop both arrive as Copy. Reporting the source's actions (point 2) lets an app treat a Copy from a source that offered Move but not Ask as a plain drop, which is what Rustphin does today.

## Why it matters

Without it, a file manager built on Rune copies every file dropped into it from another application, which is the behaviour users notice first. With it, Rustphin can drop its own Wayland drag-and-drop code and use Rune's drop target and `El::drag_out` (whose `DragOperation::Ask` on Wayland it would use for drags out), and we'll report on #171 how drags to and from Dolphin, Nautilus and others behave on a live KDE Plasma desktop.

Happy to test on Linux (KDE Plasma 6, Wayland), with drags to and from Dolphin.
