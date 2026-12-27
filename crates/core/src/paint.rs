//! What tools put on the canvas: patterns, shades, gradients, and the areas
//! they fill.

use crate::color::{Color, Pixel};
use crate::geometry::{Point, Rect, pt};
use crate::image::Image;

/// How dense a dither pattern is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Density {
    Light,
    Half,
    Heavy,
}

/// An even spread of 0 to 15 that repeats every 4 pixels.
fn bayer(p: Point) -> i32 {
    const ORDER: [[i32; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
    ORDER[p.y.rem_euclid(4) as usize][p.x.rem_euclid(4) as usize]
}

impl Density {
    /// Whether the pattern paints this pixel. It depends on the place on the
    /// canvas, so separate strokes fit together.
    pub fn paints(self, p: Point) -> bool {
        bayer(p)
            < match self {
                Density::Light => 4,
                Density::Half => 8,
                Density::Heavy => 12,
            }
    }
}

/// Lightness, and position between green and red, and blue and yellow, where
/// equal steps look equally large. (Björn Ottosson's Oklab.)
fn to_oklab(c: Color) -> [f32; 3] {
    let linear = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    let (r, g, b) = (linear(c.r), linear(c.g), linear(c.b));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

fn from_oklab([l, a, b]: [f32; 3], alpha: u8) -> Color {
    let x = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let y = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let z = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    let encode = |v: f32| {
        let v = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
        (v.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    Color {
        r: encode(4.076_741_7 * x - 3.307_711_6 * y + 0.230_969_93 * z),
        g: encode(-1.268_438 * x + 2.609_757_4 * y - 0.341_319_4 * z),
        b: encode(-0.004_196_086_3 * x - 0.703_418_6 * y + 1.707_614_7 * z),
        a: alpha,
    }
}

/// The palette colour that looks like the next step lighter or darker than `c`.
pub fn shade(c: Color, palette: &[Color], lighter: bool) -> Option<Color> {
    let [l, a, b] = to_oklab(c);
    let cost = |&other: &Color| {
        let [l2, a2, b2] = to_oklab(other);
        let step = if lighter { l2 - l } else { l - l2 };
        // Small steps are preferred, but staying near the same hue matters as
        // much, and a grey should not turn colourful.
        let brighter = (a2.hypot(b2) - a.hypot(b)).max(0.0);
        (step > 0.02).then(|| (step - 0.12).abs() * 0.8 + (a2 - a).hypot(b2 - b) + brighter * 0.6)
    };
    let best = palette.iter().filter(|p| p.a == 255).filter_map(|p| Some((cost(p)?, *p)));
    best.min_by(|x, y| x.0.total_cmp(&y.0)).map(|(_, p)| Color { a: c.a, ..p })
}

/// Colour of a gradient at `p`, or `None` to leave the pixel as it is.
pub fn gradient(p: Point, start: Point, end: Point, colors: [Color; 2], smooth: bool) -> Option<Color> {
    let (dx, dy) = ((end.x - start.x) as f32, (end.y - start.y) as f32);
    let length = dx * dx + dy * dy;
    let along = (p.x - start.x) as f32 * dx + (p.y - start.y) as f32 * dy;
    let t = if length == 0.0 { 0.0 } else { (along / length).clamp(0.0, 1.0) };
    let [from, to] = colors;
    if !smooth {
        // Only the two colours, mixed by the dither pattern.
        let c = if t * 16.0 > bayer(p) as f32 + 0.5 { to } else { from };
        return (c.a != 0).then_some(c);
    }
    // Towards nothing means the same colour fading away.
    let hue = |c: Color, other: Color| to_oklab(if c.a == 0 { other } else { c });
    let (a, b) = (hue(from, to), hue(to, from));
    let mix = |a: f32, b: f32| a + (b - a) * t;
    let alpha = mix(from.a as f32, to.a as f32).round() as u8;
    if t == 0.0 || t == 1.0 {
        return Some(if t == 0.0 { from } else { to });
    }
    Some(from_oklab([mix(a[0], b[0]), mix(a[1], b[1]), mix(a[2], b[2])], alpha))
}

/// The pixels with the same value as the one at `at`: those connected to it,
/// or all of them. Row by row for the whole canvas.
pub fn same_value(
    image: Option<&Image>,
    canvas: Rect,
    allowed: impl Fn(Point) -> bool,
    at: Point,
    connected: bool,
    wrap: bool,
) -> Vec<bool> {
    let value = |p: Point| image.map_or(Pixel::CLEAR, |i| i.get(p));
    let old = value(at);
    if !connected {
        return canvas.points().map(|p| value(p) == old && allowed(p)).collect();
    }
    let index = |p: Point| (p.y * canvas.w + p.x) as usize;
    let mut found = vec![false; (canvas.w * canvas.h) as usize];
    let mut todo = vec![at];
    while let Some(p) = todo.pop() {
        // Take this row both ways, noting where rows above and below continue.
        let open = |found: &[bool], p: Point| canvas.contains(p) && !found[index(p)] && value(p) == old && allowed(p);
        if !open(&found, p) {
            continue;
        }
        let mut x = p.x;
        while open(&found, pt(x - 1, p.y)) {
            x -= 1;
        }
        let (mut above, mut below) = (false, false);
        while open(&found, pt(x, p.y)) {
            found[index(pt(x, p.y))] = true;
            for (y, was) in [(p.y - 1, &mut above), (p.y + 1, &mut below)] {
                let is = open(&found, pt(x, y));
                if is && !*was {
                    todo.push(pt(x, y));
                }
                *was = is;
            }
            if wrap {
                let across = [
                    (x == 0, pt(canvas.w - 1, p.y)),
                    (x == canvas.w - 1, pt(0, p.y)),
                    (p.y == 0, pt(x, canvas.h - 1)),
                    (p.y == canvas.h - 1, pt(x, 0)),
                ];
                todo.extend(across.into_iter().filter(|a| a.0).map(|a| a.1));
            }
            x += 1;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::DEFAULT_PALETTE;

    #[test]
    fn oklab_round_trips() {
        for c in DEFAULT_PALETTE.into_iter().chain([Color::rgb(0, 0, 0), Color::rgb(255, 255, 255)]) {
            assert_eq!(from_oklab(to_oklab(c), 255), c);
        }
    }

    #[test]
    fn shades_follow_the_palette() {
        let hex = |t: &str| Color::from_hex(t).unwrap();
        for (from, lighter, to) in [
            ("38b764", true, "a7f070"),
            ("38b764", false, "257179"),
            ("b13e53", true, "ef7d57"),
            ("b13e53", false, "5d275d"),
            ("3b5dc9", true, "41a6f6"),
            ("3b5dc9", false, "29366f"),
            ("41a6f6", true, "73eff7"),
            ("566c86", true, "94b0c2"),
            ("566c86", false, "333c57"),
            ("94b0c2", true, "f4f4f4"),
        ] {
            let got = shade(hex(from), &DEFAULT_PALETTE, lighter).unwrap();
            assert_eq!(got.to_hex(), format!("#{to}"), "{from} lighter: {lighter}");
        }
        assert_eq!(shade(hex("f4f4f4"), &DEFAULT_PALETTE, true), None);
        assert_eq!(shade(hex("1a1c2c"), &DEFAULT_PALETTE, false), None);
        let faint = Color { a: 90, ..hex("38b764") };
        assert_eq!(shade(faint, &DEFAULT_PALETTE, true).unwrap().a, 90);
    }

    #[test]
    fn gradients_reach_both_colours() {
        let two = [Color::rgb(0, 0, 0), Color::rgb(255, 255, 255)];
        let count = |x: i32, smooth| {
            let row = (0..4).map(|y| gradient(pt(x, y), pt(0, 0), pt(16, 0), two, smooth).unwrap());
            row.map(|c| c.r as u32).sum::<u32>()
        };
        for smooth in [true, false] {
            assert_eq!((count(-3, smooth), count(0, smooth), count(16, smooth)), (0, 0, 4 * 255));
        }
        let dithered: u32 = (6..10).map(|x| count(x, false)).sum();
        assert!((7 * 255..=9 * 255).contains(&dithered), "about half in the middle: {}", dithered / 255);
        let fade = |x, smooth| gradient(pt(x, 0), pt(0, 0), pt(16, 0), [two[0], Color::CLEAR], smooth);
        assert_eq!((fade(8, true).unwrap().a, fade(16, false)), (128, None));
    }
}
