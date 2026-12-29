//! The picture under the pointer while several entries are dragged: two
//! cards, one behind the other, and how many there are (I-21). The desktop
//! draws it, so it is rasterized here, as the usage ring is.

use rustphin_view::colors::Color;

/// The picture's size in points.
pub const SIZE: (f32, f32) = (56.0, 40.0);

/// Its colours.
pub struct Colours {
    /// A card, and its outline.
    pub card: (Color, Color),
    /// The badge, and the number on it.
    pub badge: (Color, Color),
}

type Point = (f32, f32);

/// Each digit as a line through points in a box 4 wide and 7 high.
const DIGITS: [&[Point]; 10] = [
    &[
        (1.0, 0.0),
        (3.0, 0.0),
        (4.0, 1.5),
        (4.0, 5.5),
        (3.0, 7.0),
        (1.0, 7.0),
        (0.0, 5.5),
        (0.0, 1.5),
        (1.0, 0.0),
    ],
    &[(0.7, 1.4), (2.4, 0.0), (2.4, 7.0)],
    &[
        (0.0, 1.3),
        (1.0, 0.0),
        (3.0, 0.0),
        (4.0, 1.2),
        (4.0, 2.4),
        (0.0, 7.0),
        (4.0, 7.0),
    ],
    &[
        (0.0, 0.0),
        (4.0, 0.0),
        (1.8, 2.8),
        (3.2, 2.9),
        (4.0, 4.0),
        (4.0, 5.8),
        (3.0, 7.0),
        (1.0, 7.0),
        (0.0, 6.0),
    ],
    &[(3.0, 7.0), (3.0, 0.0), (0.0, 4.9), (4.2, 4.9)],
    &[
        (4.0, 0.0),
        (0.5, 0.0),
        (0.2, 3.1),
        (2.8, 2.7),
        (4.0, 3.9),
        (4.0, 5.7),
        (3.0, 7.0),
        (1.0, 7.0),
        (0.0, 6.0),
    ],
    &[
        (3.4, 0.0),
        (1.2, 1.9),
        (0.0, 4.6),
        (0.4, 6.2),
        (1.4, 7.0),
        (2.8, 7.0),
        (4.0, 5.8),
        (4.0, 4.2),
        (2.8, 3.0),
        (1.4, 3.0),
        (0.1, 4.4),
    ],
    &[(0.0, 0.0), (4.0, 0.0), (1.4, 7.0)],
    &[
        (1.2, 3.2),
        (0.3, 2.3),
        (0.3, 1.0),
        (1.2, 0.0),
        (2.8, 0.0),
        (3.7, 1.0),
        (3.7, 2.3),
        (2.8, 3.2),
        (1.2, 3.2),
        (0.0, 4.4),
        (0.0, 5.9),
        (1.2, 7.0),
        (2.8, 7.0),
        (4.0, 5.9),
        (4.0, 4.4),
        (2.8, 3.2),
    ],
    &[
        (0.6, 7.0),
        (2.8, 5.1),
        (4.0, 2.4),
        (3.6, 0.8),
        (2.6, 0.0),
        (1.2, 0.0),
        (0.0, 1.2),
        (0.0, 2.8),
        (1.2, 4.0),
        (2.6, 4.0),
        (3.9, 2.6),
    ],
];

/// The picture of `count` entries at `scale` pixels to a point: its width
/// and height, and its straight-alpha RGBA8 pixels.
pub fn pixels(count: usize, scale: f32, colours: &Colours) -> (u32, u32, Vec<u8>) {
    let digits: Vec<usize> = count
        .min(99_999)
        .to_string()
        .bytes()
        .map(|digit| usize::from(digit - b'0'))
        .collect();
    let number = digits.len() as f32 * 6.0 - 2.0;
    let badge_width = (number + 10.0).max(16.0);
    let badge = (
        (SIZE.0 - badge_width).min(20.0),
        SIZE.1 - 16.0,
        badge_width,
        16.0,
    );
    let start = (badge.0 + (badge_width - number) / 2.0, badge.1 + 4.5);
    let (width, height) = (
        (SIZE.0 * scale).ceil() as u32,
        (SIZE.1 * scale).ceil() as u32,
    );
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let at = ((x as f32 + 0.5) / scale, (y as f32 + 0.5) / scale);
            let mut under = [0.0; 4];
            let cover = |distance: f32| (0.5 - distance * scale).clamp(0.0, 1.0);
            for card in [(8.5, 0.5, 26.0, 30.0), (2.5, 5.5, 26.0, 30.0)] {
                let distance = outside(at, card, 4.0);
                paint(&mut under, colours.card.0, cover(distance));
                paint(&mut under, colours.card.1, cover(distance.abs() - 0.5));
            }
            paint(&mut under, colours.badge.0, cover(outside(at, badge, 8.0)));
            let ink = digits
                .iter()
                .enumerate()
                .flat_map(|(n, &digit)| {
                    let left = start.0 + n as f32 * 6.0;
                    let local = (at.0 - left, at.1 - start.1);
                    DIGITS[digit]
                        .windows(2)
                        .map(move |line| to_line(local, line[0], line[1]))
                })
                .fold(f32::MAX, f32::min);
            paint(&mut under, colours.badge.1, cover(ink - 0.65));
            rgba.extend(under.map(|channel: f32| (channel.clamp(0.0, 1.0) * 255.0).round() as u8));
        }
    }
    (width, height, rgba)
}

/// How far `at` is outside the rectangle `(x, y, w, h)` with corners of
/// `radius`; negative inside.
fn outside(at: Point, (x, y, w, h): (f32, f32, f32, f32), radius: f32) -> f32 {
    let dx = (at.0 - x - w / 2.0).abs() - w / 2.0 + radius;
    let dy = (at.1 - y - h / 2.0).abs() - h / 2.0 + radius;
    dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius
}

/// The distance of `at` from the line between `a` and `b`.
fn to_line(at: Point, a: Point, b: Point) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let along = ((at.0 - a.0) * dx + (at.1 - a.1) * dy) / (dx * dx + dy * dy);
    let along = along.clamp(0.0, 1.0);
    (at.0 - a.0 - along * dx).hypot(at.1 - a.1 - along * dy)
}

/// Lays `colour` over `under`, straight alpha, as much as `cover` says.
fn paint(under: &mut [f32; 4], colour: Color, cover: f32) {
    let alpha = colour.a * cover;
    let behind = under[3] * (1.0 - alpha);
    let out = alpha + behind;
    if out <= 0.0 {
        return;
    }
    for (channel, over) in under.iter_mut().zip([colour.r, colour.g, colour.b]) {
        *channel = (over * alpha + *channel * behind) / out;
    }
    under[3] = out;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(count: usize) -> Vec<u8> {
        let colour = |r, g, b| Color { r, g, b, a: 1.0 };
        let colours = Colours {
            card: (colour(0.0, 0.0, 0.0), colour(0.0, 0.0, 0.0)),
            badge: (colour(0.0, 0.0, 1.0), colour(1.0, 1.0, 1.0)),
        };
        let (width, height, rgba) = pixels(count, 2.0, &colours);
        assert_eq!((width, height), (112, 80));
        assert_eq!(rgba.len(), 112 * 80 * 4);
        rgba
    }

    #[test]
    fn the_picture_changes_with_the_count_and_its_corner_is_clear() {
        let blue = |rgba: &[u8]| {
            let on = |pixel: &&[u8]| pixel[2] > 200 && pixel[3] > 200;
            rgba.chunks(4).filter(on).count()
        };
        let (two, three, many) = (picture(2), picture(3), picture(12_345));
        assert_ne!(two, three);
        assert!(blue(&many) > blue(&two) * 2, "a long number has room");
        assert_eq!(two[3], 0);
    }
}
