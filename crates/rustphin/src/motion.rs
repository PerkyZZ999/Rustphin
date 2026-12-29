//! DESIGN.md's motion tokens (`rustphin_view::motion`, W-174) as RUNE
//! springs and transitions, and the Animations setting applied to a
//! window's commits. Every motion in the interface comes from here.

use rune::{Cx, Edge, Spring, SpringPair, Transition};
use rustphin_view::motion as tokens;

/// How much faster the clock runs when animations are off: every spring
/// lands within the frame it starts in.
const OFF_SPEED: f32 = 1000.0;

/// A design token as a RUNE spring.
pub fn spring(token: tokens::Spring) -> Spring {
    Spring::new(token.duration, token.bounce)
}

/// Hover fills, press tints, focus rings.
pub fn instant() -> Spring {
    spring(tokens::INSTANT)
}

/// A hover fill leaving: a little slower than it came.
pub fn hover_out() -> Spring {
    Spring::new(tokens::INSTANT.duration * 1.5, 0.0)
}

/// Toggles, chevrons, selection, small moves.
pub fn snap() -> Spring {
    spring(tokens::SNAP)
}

/// Menus, dialogs, panels, rows moving.
pub fn settle() -> Spring {
    spring(tokens::SETTLE)
}

/// Navigation, view switches, shared-element flights.
pub fn reflow() -> Spring {
    spring(tokens::REFLOW)
}

/// A token's entrance with its quicker exit.
pub fn pair(token: tokens::Spring) -> SpringPair {
    SpringPair::new(spring(token), spring(tokens::exit(token)))
}

/// Applies Settings › Appearance › Animations (with KDE's speed under
/// *Follow KDE*) to this commit of a window.
pub fn follow_setting<S>(cx: &mut Cx<S>) {
    // RUNE loads the shaders of scaled layers when an element with such a
    // transition is made. The Split view button also needs them, and a debug
    // build ended there when no menu had opened before (F-17).
    drop(rune::el().transition(menu()));
    let motion = crate::prefs::with(|store| store.motion());
    if motion.reduced {
        cx.reduced_motion(true);
    }
    cx.time_scale(if motion.off { OFF_SPEED } else { motion.speed });
}

/// A menu or submenu: scales from 0.96 at its corner and fades.
pub fn menu() -> Transition {
    Transition::scale(0.96).springs(pair(tokens::SETTLE))
}

/// A dialog or a question over the window: scales from 0.97 and fades.
pub fn dialog() -> Transition {
    Transition::scale(0.97).springs(pair(tokens::SETTLE))
}

/// What the quick preview's body shows giving way to the next (S16).
pub fn crossfade() -> Transition {
    Transition::opacity().springs(pair(tokens::SETTLE))
}

/// The outline of a folder or place files are dragged over: grows from
/// its centre.
pub fn drop_outline() -> Transition {
    Transition::scale(0.9).springs(pair(tokens::SNAP))
}

/// The scrim under a dialog or the palette: fades.
pub fn scrim() -> Transition {
    Transition::opacity().springs(pair(tokens::SETTLE))
}

/// The command palette: drops 8 points and fades.
pub fn drop_in() -> Transition {
    Transition::offset(0.0, -tokens::PUSH)
        .combined(Transition::opacity())
        .springs(pair(tokens::SETTLE))
}

/// A bar that comes up from the bottom edge (the activity line).
pub fn rise() -> Transition {
    Transition::move_edge(Edge::Bottom)
        .combined(Transition::opacity())
        .springs(pair(tokens::SETTLE))
}

/// A bar that comes down from under the toolbar (the filter bar, banners).
pub fn lower() -> Transition {
    Transition::offset(0.0, -tokens::PUSH)
        .combined(Transition::opacity())
        .hold_layout()
        .springs(pair(tokens::SETTLE))
}

/// The second view of a split: in from the trailing edge, as far as it is
/// wide, and back out.
pub fn slide_in() -> Transition {
    Transition::move_edge(Edge::Trailing)
        .combined(Transition::opacity())
        .springs(pair(tokens::REFLOW))
}

/// Something that takes room among its neighbours (a tab, a row, a card):
/// fades as its slot opens and closes.
pub fn grow() -> Transition {
    Transition::opacity()
        .hold_layout()
        .springs(pair(tokens::SETTLE))
}

/// A folder's list replacing another: the new one comes 8 points from the
/// trailing side (from the leading one going back, so the direction tells
/// depth). The old one leaves at once: it is drawn at the new one's scroll
/// position, so fading it showed other entries than were there (W-208).
pub fn push(deeper: bool) -> Transition {
    let way = if deeper { 1.0 } else { -1.0 };
    Transition::offset(way * tokens::PUSH, 0.0)
        .combined(Transition::opacity())
        .springs(SpringPair::new(spring(tokens::REFLOW), Spring::NONE))
}

/// What another takes the place of on a folder change (a crumb): fades in,
/// and leaves at once, so two are never read mixed (W-208).
pub fn replaced() -> Transition {
    Transition::opacity()
        .hold_layout()
        .springs(SpringPair::new(spring(tokens::SETTLE), Spring::NONE))
}

/// The status words of another folder: both ways at once. Fading in, they
/// would also hold back their digits' rolling while they did.
pub fn swapped() -> Transition {
    Transition::opacity().springs(SpringPair::NONE)
}

/// A page or tab of Settings or Properties: content cross-fades with a
/// short slide.
pub fn page() -> Transition {
    Transition::asymmetric(
        Transition::offset(0.0, tokens::PUSH).combined(Transition::opacity()),
        Transition::opacity(),
    )
    .springs(pair(tokens::SETTLE))
}

/// A success mark (a finished operation, a matching checksum): pops in.
pub fn confirm() -> Transition {
    Transition::scale(0.9).springs(SpringPair::new(
        spring(tokens::CONFIRM),
        spring(tokens::exit(tokens::CONFIRM)),
    ))
}

/// A places section unfolding: uncovered from its heading down while what is
/// below makes room on the same spring, and covered again as it folds, a
/// little faster, so the two never overlap. Nothing in it travels (W-192).
/// Under `reduced` motion what is below lands at once, so what folds leaves
/// at once too.
pub fn unfold(reduced: bool) -> Transition {
    let mut springs = pair(tokens::SETTLE);
    if reduced {
        springs.exit = Spring::NONE;
    }
    Transition::reveal(Edge::Top)
        .combined(Transition::opacity())
        .springs(springs)
}

/// The shine's crossing (W-197): an element two rows wide, its band in the
/// right half, comes from its own width to the left and rests where the
/// row's clip hides the band. Leaving, it only fades, quickly.
pub fn shine() -> Transition {
    Transition::asymmetric(Transition::move_edge(Edge::Leading), Transition::opacity())
        .springs(SpringPair::new(spring(tokens::SHINE), instant()))
}

/// A drive's usage bar the first time it shows: it fills from the leading
/// edge.
pub fn fill_in() -> Transition {
    Transition::reveal(Edge::Leading).springs(pair(tokens::REFLOW))
}

/// A digit of rolling figures (an odometer): the new one comes up from
/// below as the old one leaves upward.
pub fn roll() -> Transition {
    let shift = |y: f32| Transition::offset(0.0, y).combined(Transition::opacity());
    Transition::asymmetric(shift(tokens::PUSH), shift(-tokens::PUSH)).springs(pair(tokens::SNAP))
}

/// The spring a refused field comes back on: bouncy, so it shakes.
pub fn shake() -> Spring {
    Spring::new(0.35, 0.8)
}

/// A calm pulse for something still loading after 0.4 s; never a spinner.
pub fn loading_pulse() -> rune::LoopSpec {
    rune::LoopSpec::opacity(1.2, 0.4, 0.55, 1.0)
}

/// A thumbnail replacing its type icon: scales from 0.96 and fades.
pub fn thumbnail() -> Transition {
    Transition::scale(0.96).springs(pair(tokens::SETTLE))
}

/// The delay before item `index` of a staggered group enters.
pub fn stagger(index: usize) -> f32 {
    tokens::stagger_delay(index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exits_are_quicker_than_entrances() {
        let springs = pair(tokens::SETTLE);
        assert!(springs.exit.duration < springs.enter.duration);
        assert_eq!(springs.exit.bounce, 0.0);
    }

    #[test]
    fn going_back_mirrors_going_deeper() {
        let (deeper, back) = (push(true), push(false));
        assert_eq!(deeper.insertion.offset.x, tokens::PUSH);
        assert_eq!(back.insertion.offset.x, -tokens::PUSH);
    }

    /// D-049: fading, the list left showed other folders at the new one's
    /// scroll position, and the words of both folders read mixed.
    #[test]
    fn what_a_folder_change_replaces_is_gone_at_once() {
        for leaving in [push(true), push(false), replaced()] {
            assert!(leaving.springs.exit.duration < 0.001, "{leaving:?}");
            assert!(leaving.springs.enter.duration > 0.1, "what comes moves");
        }
        assert!(swapped().springs.exit.duration < 0.001, "the status words");
    }
}
