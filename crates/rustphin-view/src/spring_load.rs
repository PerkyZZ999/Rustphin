//! Spring-loaded folders (docs/history/plans.md, drag and drop): files held still
//! over a folder while dragged open it, so a drop can reach a folder inside.
//! The rule is here, the folder under the point is the interface's.

use std::time::{Duration, Instant};

/// How long a drag must rest over one place before it opens.
pub const HOLD: Duration = Duration::from_millis(800);
/// How far, in points, the pointer may wander and still be resting.
pub const STILL: f64 = 6.0;

/// Where a drag rests over the window, and since when.
#[derive(Debug, Default, Clone, Copy)]
pub struct SpringLoad {
    resting: Option<((f64, f64), Instant)>,
}

impl SpringLoad {
    /// The drag is at `at` now (`None`: it left or was dropped). Gives the
    /// point to open once it has rested there for [`HOLD`]; resting on
    /// after that opens nothing more until it moves.
    pub fn hover(&mut self, at: Option<(f64, f64)>, now: Instant) -> Option<(f64, f64)> {
        let Some(point) = at else {
            self.resting = None;
            return None;
        };
        match self.resting {
            Some((rest, since)) if near(rest, point) => {
                if now.duration_since(since) >= HOLD {
                    // Opened: rest again from here, so it opens only once.
                    self.resting = Some((rest, far_future(now)));
                    return Some(rest);
                }
                None
            }
            _ => {
                self.resting = Some((point, now));
                None
            }
        }
    }

    /// When the drag resting now would open, to wake for it.
    pub fn due(&self) -> Option<Instant> {
        self.resting.map(|(_, since)| since + HOLD)
    }
}

fn near(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() <= STILL && (a.1 - b.1).abs() <= STILL
}

/// A start no resting reaches again.
fn far_future(now: Instant) -> Instant {
    now + Duration::from_secs(60 * 60 * 24 * 365)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_resting_long_enough_opens_once() {
        let start = Instant::now();
        let mut load = SpringLoad::default();
        assert_eq!(load.hover(Some((100.0, 50.0)), start), None);
        assert_eq!(load.hover(Some((103.0, 52.0)), start + HOLD / 2), None);
        assert_eq!(
            load.hover(Some((104.0, 49.0)), start + HOLD),
            Some((100.0, 50.0))
        );
        assert_eq!(
            load.hover(Some((104.0, 49.0)), start + HOLD * 3),
            None,
            "once"
        );
    }

    #[test]
    fn moving_or_leaving_starts_the_wait_again() {
        let start = Instant::now();
        let mut load = SpringLoad::default();
        load.hover(Some((100.0, 50.0)), start);
        assert_eq!(load.hover(Some((140.0, 50.0)), start + HOLD), None, "moved");
        assert_eq!(load.due(), Some(start + HOLD + HOLD));
        load.hover(None, start + HOLD);
        assert_eq!(load.due(), None);
        assert_eq!(load.hover(Some((140.0, 50.0)), start + HOLD * 3), None);
    }
}
