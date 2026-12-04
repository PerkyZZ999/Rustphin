Thanks for digging through it! Answers from Rustphin's side:

**1. Declaring accepted + preferred actions:** extending `DropFeedback` inside `El::drop_feedback` suits us best. Our rule is per target: a writable folder takes Copy, Move and Ask and prefers Ask, while the trash or a read-only folder takes nothing. `drop_feedback` already sees the state and the paths, so `DropFeedback::ask().accepts(DragOperations::COPY | DragOperations::MOVE | DragOperations::ASK)` (or `.prefers(DragOperation::Ask)`) there is all we need. Static `El::accepts_operations` / `El::prefers_operation` builders would be a nice shorthand, but we wouldn't use them.

**2. Finishing `Ask` drops:** yes, `Tx::finish_drop(FileDragId, Option<DragOperation>)` fits. Our menu (Move here / Copy here / Cancel) is drawn in the window and answered by a later press, so we'd keep the `FileDragId` with the dropped paths and call `finish_drop` with `Some(Move)`, `Some(Copy)` or `None` from the menu's choice. Auto-cancelling an unresolved offer on window close or the next drag is right for us too.

One data point: KWin's `data_offer_finish` doesn't check the selected action at all (it only returns early without a source), so a `finish` with Ask selected isn't fatal on Plasma today; our own drop target currently does exactly that. Other compositors may enforce `invalid_finish`, so the explicit resolve is still the correct design.

Once it lands we'll move Rustphin's drop target and drags out to Rune and report live results from KDE Plasma 6 (Dolphin as both source and target) here and on #171.
