//! A drive's usage ring in the places panel's rings style (W-159), drawn
//! as the Qt panel's `Shape` draws it: a track all round, the used part
//! from the top clockwise over it, a dashed empty track for a drive that is
//! not mounted. RUNE draws no arcs, so the ring is rasterized here into a
//! small straight-alpha sRGB picture, made once per fill and colour.

use rustphin_view::colors::Color;

/// The ring's pixels: `side` pixels square, a stroke `stroke` pixels wide,
/// `used` of it (0 to 1) in `fill` over `track`; `None` draws the dashed
/// empty track of a drive that is not mounted. Straight-alpha RGBA8.
pub fn pixels(side: u32, stroke: f32, used: Option<f64>, track: Color, fill: Color) -> Vec<u8> {
    let mut rgba = vec![0u8; (side * side * 4) as usize];
    let centre = side as f32 / 2.0;
    let radius = (side as f32 - stroke) / 2.0;
    let sweep = used.map(|used| used.clamp(0.0, 1.0) as f32 * std::f32::consts::TAU);
    for y in 0..side {
        for x in 0..side {
            let (dx, dy) = (x as f32 + 0.5 - centre, y as f32 + 0.5 - centre);
            let distance = (dx * dx + dy * dy).sqrt();
            // Antialiased coverage of the stroke across its width.
            let cover = (stroke / 2.0 - (distance - radius).abs() + 0.5).clamp(0.0, 1.0);
            if cover <= 0.0 {
                continue;
            }
            // The angle from the top, clockwise.
            let angle = dx.atan2(-dy).rem_euclid(std::f32::consts::TAU);
            let colour = match sweep {
                Some(sweep) if angle < sweep => fill,
                Some(_) => track,
                // Dashes as long as the stroke is wide, as Qt's [1, 1].
                None if (((angle * radius) / stroke) as u32).is_multiple_of(2) => track,
                None => continue,
            };
            let at = ((y * side + x) * 4) as usize;
            rgba[at] = channel(colour.r);
            rgba[at + 1] = channel(colour.g);
            rgba[at + 2] = channel(colour.b);
            rgba[at + 3] = channel(colour.a * cover);
        }
    }
    rgba
}

fn channel(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRACK: Color = Color {
        r: 0.0,
        g: 0.0,
        b: 1.0,
        a: 1.0,
    };
    const FILL: Color = Color {
        r: 1.0,
        g: 0.0,
        b: 0.0,
        a: 1.0,
    };

    /// The pixel's red and blue at (x, y) of a 32-pixel ring.
    fn at(rgba: &[u8], x: u32, y: u32) -> (u8, u8, u8) {
        let i = ((y * 32 + x) * 4) as usize;
        (rgba[i], rgba[i + 2], rgba[i + 3])
    }

    #[test]
    fn the_used_part_runs_clockwise_from_the_top_over_the_track() {
        let ring = pixels(32, 3.0, Some(0.25), TRACK, FILL);
        // On the stroke: the right (a quarter round) is used, the left not.
        assert_eq!(at(&ring, 16, 1).0, 255, "the top starts the used part");
        assert_eq!(at(&ring, 27, 6), (255, 0, 255), "up to the right is used");
        assert_eq!(at(&ring, 1, 16), (0, 255, 255), "the left is the track");
        assert_eq!(at(&ring, 16, 30), (0, 255, 255), "the bottom is the track");
        // Inside and outside the stroke: nothing; it is 3 pixels wide.
        assert_eq!(at(&ring, 16, 4).2, 0, "three pixels inside the line");
        assert_eq!(at(&ring, 16, 16).2, 0);
        assert_eq!(at(&ring, 0, 0).2, 0);
    }

    #[test]
    fn a_drive_not_mounted_has_a_dashed_empty_track() {
        let ring = pixels(32, 3.0, None, TRACK, FILL);
        let stroke: Vec<(u8, u8, u8)> = (0..32)
            .map(|x| at(&ring, x, 1))
            .chain((0..32).map(|y| at(&ring, 30, y)))
            .filter(|(_, _, alpha)| *alpha == 255)
            .collect();
        assert!(
            stroke
                .iter()
                .all(|(red, blue, _)| *red == 0 && *blue == 255),
            "never the fill"
        );
        let drawn = (0..32 * 32).filter(|i| ring[i * 4 + 3] > 0).count();
        let full = pixels(32, 3.0, Some(0.0), TRACK, FILL);
        let all = (0..32 * 32).filter(|i| full[i * 4 + 3] > 0).count();
        assert!(
            drawn * 3 < all * 2 && drawn * 3 > all,
            "about half the track: {drawn} of {all}"
        );
    }
}
