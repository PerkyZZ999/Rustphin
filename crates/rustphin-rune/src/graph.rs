//! The speed graph of a running operation (W-149), drawn as the Qt
//! transfer dialog's `Shape` draws it: a 1-point line in the activity
//! colour through the last minute's speeds, the newest at the right. RUNE
//! draws no lines, so it is rasterized here into a straight-alpha sRGB
//! picture.

use rustphin_view::colors::Color;

/// The graph's pixels, `width` by `height`: `points` (each 0 to 1 of the
/// peak, oldest first) placed `span` to the width, newest at the right
/// edge, joined by a `line`-pixel-wide antialiased line in `ink`.
pub fn pixels(
    width: u32,
    height: u32,
    points: &[f32],
    span: usize,
    line: f32,
    ink: Color,
) -> Vec<u8> {
    let mut rgba = vec![0u8; (width * height * 4) as usize];
    let (w, h) = (width as f32, height as f32);
    let step = w / (span.max(2) - 1) as f32;
    let last = points.len().saturating_sub(1);
    let at: Vec<(f32, f32)> = points
        .iter()
        .enumerate()
        .map(|(i, part)| {
            (
                w - (last - i) as f32 * step,
                h - 1.0 - part.clamp(0.0, 1.0) * (h - 2.0),
            )
        })
        .collect();
    // Each segment covers the pixels near it; where two meet, the nearer wins.
    let reach = line / 2.0 + 1.0;
    for pair in at.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let span_of = |low: f32, high: f32, limit: u32| {
            let first = (low - reach).floor().max(0.0) as u32;
            let last = ((high + reach).ceil().max(0.0) as u32).min(limit);
            first..last
        };
        for y in span_of(a.1.min(b.1), a.1.max(b.1), height) {
            for x in span_of(a.0.min(b.0), a.0.max(b.0), width) {
                let distance = segment_distance((x as f32 + 0.5, y as f32 + 0.5), a, b);
                let alpha = channel(ink.a * (line / 2.0 - distance + 0.5).clamp(0.0, 1.0));
                let i = ((y * width + x) * 4) as usize;
                if alpha > rgba[i + 3] {
                    rgba[i] = channel(ink.r);
                    rgba[i + 1] = channel(ink.g);
                    rgba[i + 2] = channel(ink.b);
                    rgba[i + 3] = alpha;
                }
            }
        }
    }
    rgba
}

/// How far `p` is from the segment `a`–`b`.
fn segment_distance(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = dx * dx + dy * dy;
    let t = if length > 0.0 {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (cx, cy) = (a.0 + t * dx, a.1 + t * dy);
    ((p.0 - cx).powi(2) + (p.1 - cy).powi(2)).sqrt()
}

fn channel(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    const INK: Color = Color {
        r: 1.0,
        g: 0.0,
        b: 0.0,
        a: 1.0,
    };

    fn alpha(rgba: &[u8], width: u32, x: u32, y: u32) -> u8 {
        rgba[((y * width + x) * 4 + 3) as usize]
    }

    #[test]
    fn the_line_runs_through_the_speeds_newest_at_the_right() {
        // Two points, flat at the bottom then at the top, over the whole width.
        let graph = pixels(20, 10, &[0.0, 1.0], 2, 1.0, INK);
        assert!(alpha(&graph, 20, 0, 8) > 0, "the oldest at the bottom left");
        assert!(alpha(&graph, 20, 19, 1) > 0, "the newest at the top right");
        assert_eq!(alpha(&graph, 20, 0, 1), 0, "nothing above the old speed");
        assert_eq!(alpha(&graph, 20, 19, 8), 0, "nothing under the new speed");
    }

    #[test]
    fn a_short_history_sits_at_the_right_and_one_point_draws_nothing() {
        // Two points of a span of five: the left three-quarters stay empty.
        let graph = pixels(40, 10, &[0.5, 0.5], 5, 1.0, INK);
        assert!((0..10).all(|y| alpha(&graph, 40, 10, y) == 0));
        assert!((0..10).any(|y| alpha(&graph, 40, 35, y) > 0));
        let single = pixels(10, 10, &[1.0], 5, 1.0, INK);
        assert!(single.iter().all(|byte| *byte == 0));
        assert!(
            pixels(10, 10, &[], 5, 1.0, INK)
                .iter()
                .all(|byte| *byte == 0)
        );
    }
}
