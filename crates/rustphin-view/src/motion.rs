//! The motion tokens of DESIGN.md (W-174, MOTION_PLAN.md) and how the
//! Animations setting, KDE's animation speed and reduced motion combine.
//! Plain data: the interface turns each token into its toolkit's spring.

use serde::{Deserialize, Serialize};

/// A spring as the design names it: how long it takes to settle, and how
/// far past its rest it goes (0, none).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spring {
    /// Seconds to settle.
    pub duration: f32,
    /// 0 is critically damped; above 0 overshoots.
    pub bounce: f32,
}

/// Hover fills, press tints, focus rings.
pub const INSTANT: Spring = Spring {
    duration: 0.10,
    bounce: 0.0,
};
/// Toggles, chevrons, selection, small moves.
pub const SNAP: Spring = Spring {
    duration: 0.20,
    bounce: 0.0,
};
/// Menus, dialogs, panels, rows moving.
pub const SETTLE: Spring = Spring {
    duration: 0.30,
    bounce: 0.0,
};
/// Navigation, view switches, shared-element flights.
pub const REFLOW: Spring = Spring {
    duration: 0.40,
    bounce: 0.0,
};
/// Success marks only: a finished operation.
pub const CONFIRM: Spring = Spring {
    duration: 0.25,
    bounce: 0.15,
};

/// Everything leaves faster than it came: an exit's share of its entry.
pub const EXIT: f32 = 0.75;
/// The gap between staggered items, in seconds.
pub const STAGGER_GAP: f32 = 0.012;
/// At most this many items stagger; the rest appear at once.
pub const STAGGER_MAX: usize = 8;
/// Rows travel to new places only when at most this many on screen move;
/// more cross-fade in one step (R-101).
pub const MOVE_LIMIT: usize = 200;
/// How far a folder's list slides when the folder changes, in points.
pub const PUSH: f32 = 8.0;

/// The spring an exit takes after entering on `entry`.
pub fn exit(entry: Spring) -> Spring {
    Spring {
        duration: entry.duration * EXIT,
        bounce: 0.0,
    }
}

/// The delay before item `index` of a staggered group enters; items past
/// [`STAGGER_MAX`] enter with the last one.
pub fn stagger_delay(index: usize) -> f32 {
    index.min(STAGGER_MAX - 1) as f32 * STAGGER_GAP
}

/// Whether `moved` rows on screen travel to their new places, rather than
/// the list cross-fading in one step.
pub fn rows_travel(moved: usize) -> bool {
    moved <= MOVE_LIMIT
}

/// Settings › Appearance › Animations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Animations {
    /// KDE's animation speed, and none when KDE turns them off.
    #[default]
    FollowKde,
    /// Every animation, at Rustphin's own speed.
    Full,
    /// Travel lands at once; things appear and leave with a short fade.
    Reduced,
    /// Every change lands at once.
    Off,
}

impl Animations {
    /// The setting's id in the settings file and the Settings page.
    pub fn id(self) -> &'static str {
        match self {
            Self::FollowKde => "follow-kde",
            Self::Full => "full",
            Self::Reduced => "reduced",
            Self::Off => "off",
        }
    }

    /// The setting an id names; unknown ids follow KDE.
    pub fn from_id(id: &str) -> Self {
        match id {
            "full" => Self::Full,
            "reduced" => Self::Reduced,
            "off" => Self::Off,
            _ => Self::FollowKde,
        }
    }
}

/// The speed slider's range and step, in percent of the design's speed.
pub const SPEED_MIN: u32 = 50;
/// The fastest speed, in percent.
pub const SPEED_MAX: u32 = 200;
/// The slider's step, in percent.
pub const SPEED_STEP: u32 = 10;

/// A speed kept within the slider's range.
pub fn clamp_speed(percent: u32) -> u32 {
    percent.clamp(SPEED_MIN, SPEED_MAX)
}

/// How the window animates: what the interface hands its toolkit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Motion {
    /// Travel lands at once; presence fades briefly.
    pub reduced: bool,
    /// Every change lands at once.
    pub off: bool,
    /// How much faster than the design's springs the clock runs.
    pub speed: f32,
}

impl Motion {
    /// Every animation at the design's speed.
    pub const FULL: Self = Self {
        reduced: false,
        off: false,
        speed: 1.0,
    };
}

/// The motion `setting` asks for, with `speed_percent` for *Full* and
/// KDE's `AnimationDurationFactor` (`kde_factor`, a duration multiplier:
/// 0 turns animations off) for *Follow KDE*.
pub fn resolve(setting: Animations, speed_percent: u32, kde_factor: Option<f32>) -> Motion {
    match setting {
        Animations::Full => Motion {
            speed: clamp_speed(speed_percent) as f32 / 100.0,
            ..Motion::FULL
        },
        Animations::Reduced => Motion {
            reduced: true,
            ..Motion::FULL
        },
        Animations::Off => Motion {
            reduced: true,
            off: true,
            speed: 1.0,
        },
        Animations::FollowKde => match kde_factor {
            Some(factor) if factor.is_finite() && factor <= 0.0 => {
                resolve(Animations::Off, 100, None)
            }
            // KDE's slider runs from 8× slower to 8× faster.
            Some(factor) if factor.is_finite() => Motion {
                speed: (1.0 / factor).clamp(0.125, 8.0),
                ..Motion::FULL
            },
            _ => Motion::FULL,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exits_are_quicker_than_their_entries_and_never_bounce() {
        let leaving = exit(CONFIRM);
        assert!((leaving.duration - 0.1875).abs() < 1e-6);
        assert_eq!(leaving.bounce, 0.0);
    }

    #[test]
    fn only_the_first_eight_items_stagger() {
        assert_eq!(stagger_delay(0), 0.0);
        assert!((stagger_delay(3) - 0.036).abs() < 1e-6);
        assert_eq!(stagger_delay(7), stagger_delay(500));
    }

    #[test]
    fn rows_travel_up_to_two_hundred_then_cross_fade() {
        assert!(rows_travel(200));
        assert!(!rows_travel(201));
    }

    #[test]
    fn follow_kde_takes_kde_s_speed_and_its_off() {
        assert_eq!(
            resolve(Animations::FollowKde, 100, None),
            Motion::FULL,
            "no kdeglobals: the design's speed"
        );
        assert_eq!(resolve(Animations::FollowKde, 100, Some(0.5)).speed, 2.0);
        assert_eq!(
            resolve(Animations::FollowKde, 100, Some(100.0)).speed,
            0.125
        );
        let off = resolve(Animations::FollowKde, 100, Some(0.0));
        assert!(off.off && off.reduced);
        assert_eq!(
            resolve(Animations::FollowKde, 100, Some(f32::NAN)),
            Motion::FULL
        );
    }

    #[test]
    fn full_takes_the_slider_and_ignores_kde() {
        let full = resolve(Animations::Full, 150, Some(0.0));
        assert!(!full.off && !full.reduced);
        assert_eq!(full.speed, 1.5);
        assert_eq!(resolve(Animations::Full, 10, None).speed, 0.5, "clamped");
    }

    #[test]
    fn reduced_and_off_land_travel_at_once() {
        let reduced = resolve(Animations::Reduced, 100, None);
        assert!(reduced.reduced && !reduced.off);
        let off = resolve(Animations::Off, 100, None);
        assert!(off.reduced && off.off);
    }

    #[test]
    fn ids_round_trip_and_unknown_ones_follow_kde() {
        for setting in [
            Animations::FollowKde,
            Animations::Full,
            Animations::Reduced,
            Animations::Off,
        ] {
            assert_eq!(Animations::from_id(setting.id()), setting);
        }
        assert_eq!(Animations::from_id("wild"), Animations::FollowKde);
    }
}
