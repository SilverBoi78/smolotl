//! Turns shapes into pixels. Nothing here is anti-aliased.

use crate::editor::BrushShape;
use crate::geometry::{Point, Rect, pt};

/// Every pixel from `a` to `b`, both included.
pub fn line(a: Point, b: Point) -> Vec<Point> {
    let (dx, dy) = ((b.x - a.x).abs(), -(b.y - a.y).abs());
    let (sx, sy) = ((b.x - a.x).signum(), (b.y - a.y).signum());
    let (mut p, mut err) = (a, dx + dy);
    let mut out = vec![p];
    while p != b {
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            p.x += sx;
        }
        if e2 <= dx {
            err += dx;
            p.y += sy;
        }
        out.push(p);
    }
    out
}

pub fn rect_outline(r: Rect) -> Vec<Point> {
    r.points().filter(|p| p.x == r.x || p.y == r.y || p.x == r.right() - 1 || p.y == r.bottom() - 1).collect()
}

/// The ellipse that exactly fills `r`. Always symmetric. (Zingl's algorithm.)
pub fn ellipse_outline(r: Rect) -> Vec<Point> {
    let (a, b) = ((r.w - 1) as i64, (r.h - 1) as i64);
    let mut b1 = b & 1;
    let (mut dx, mut dy) = (4 * (1 - a) * b * b, 4 * (b1 + 1) * a * a);
    let mut err = dx + dy + b1 * a * a;
    let (mut x0, mut x1) = (r.x as i64, r.right() as i64 - 1);
    let mut y0 = r.y as i64 + (b + 1) / 2;
    let mut y1 = y0 - b1;
    let step_a = 8 * a * a;
    b1 = 8 * b * b;
    let mut out = Vec::new();
    let mut put = |x: i64, y: i64| out.push(pt(x as i32, y as i32));
    loop {
        put(x1, y0);
        put(x0, y0);
        put(x0, y1);
        put(x1, y1);
        let e2 = 2 * err;
        if e2 <= dy {
            y0 += 1;
            y1 -= 1;
            dy += step_a;
            err += dy;
        }
        if e2 >= dx || 2 * err > dy {
            x0 += 1;
            x1 -= 1;
            dx += b1;
            err += dx;
        }
        if x0 > x1 {
            break;
        }
    }
    // Very flat ellipses stop early; finish the tips.
    while y0 - y1 <= b {
        put(x0 - 1, y0);
        put(x1 + 1, y0);
        put(x0 - 1, y1);
        put(x1 + 1, y1);
        y0 += 1;
        y1 -= 1;
    }
    out
}

/// Fills an outline that has no gaps or dents, row by row.
pub fn fill_outline(outline: &[Point]) -> Vec<Point> {
    let mut rows = std::collections::BTreeMap::<i32, (i32, i32)>::new();
    for p in outline {
        let row = rows.entry(p.y).or_insert((p.x, p.x));
        *row = (row.0.min(p.x), row.1.max(p.x));
    }
    rows.into_iter().flat_map(|(y, (a, b))| (a..=b).map(move |x| pt(x, y))).collect()
}

/// Pixels a brush covers, relative to the pointer.
pub fn brush(size: u32, shape: BrushShape) -> Vec<Point> {
    let s = size.max(1) as i32;
    let half = (s - 1) / 2;
    Rect::new(-half, -half, s, s)
        .points()
        .filter(|p| {
            // Distance from the centre in half pixels, so even sizes stay symmetric.
            let (dx, dy) = (2 * (p.x + half) + 1 - s, 2 * (p.y + half) + 1 - s);
            shape == BrushShape::Square || dx * dx + dy * dy <= s * s
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn draw(points: &[Point], w: i32, h: i32) -> String {
        let set: HashSet<_> = points.iter().copied().collect();
        assert!(set.iter().all(|p| Rect::new(0, 0, w, h).contains(*p)), "outside its box");
        (0..h)
            .map(|y| (0..w).map(|x| if set.contains(&pt(x, y)) { '#' } else { '.' }).collect::<String>() + "\n")
            .collect()
    }

    #[test]
    fn lines_are_connected_and_hit_both_ends() {
        for b in [pt(9, 3), pt(-3, 9), pt(0, 0), pt(-7, -7), pt(0, -5)] {
            let l = line(pt(0, 0), b);
            assert_eq!((l[0], *l.last().unwrap()), (pt(0, 0), b));
            assert_eq!(l.len() as i32, b.x.abs().max(b.y.abs()) + 1);
            assert!(l.windows(2).all(|w| (w[0].x - w[1].x).abs() <= 1 && (w[0].y - w[1].y).abs() <= 1));
        }
    }

    #[test]
    fn ellipses_look_right() {
        assert_eq!(
            draw(&ellipse_outline(Rect::new(0, 0, 8, 8)), 8, 8),
            "..####..\n.#....#.\n#......#\n#......#\n#......#\n#......#\n.#....#.\n..####..\n"
        );
    }

    #[test]
    fn ellipses_are_symmetric_closed_and_fill_their_box() {
        for w in 1..=24 {
            for h in 1..=24 {
                let outline = ellipse_outline(Rect::new(0, 0, w, h));
                draw(&outline, w, h);
                let set: HashSet<_> = outline.iter().copied().collect();
                for p in &set {
                    assert!(set.contains(&pt(w - 1 - p.x, p.y)) && set.contains(&pt(p.x, h - 1 - p.y)), "{w}×{h}");
                }
                let rows: HashSet<_> = set.iter().map(|p| p.y).collect();
                let cols: HashSet<_> = set.iter().map(|p| p.x).collect();
                assert_eq!((cols.len() as i32, rows.len() as i32), (w, h), "{w}×{h}");
            }
        }
    }

    #[test]
    fn round_brushes() {
        let at = |s: u32| {
            let half = (s as i32 - 1) / 2;
            let pts: Vec<_> = brush(s, BrushShape::Round).iter().map(|p| pt(p.x + half, p.y + half)).collect();
            draw(&pts, s as i32, s as i32)
        };
        assert_eq!(at(1), "#\n");
        assert_eq!(at(4), ".##.\n####\n####\n.##.\n");
        assert_eq!(at(5), ".###.\n#####\n#####\n#####\n.###.\n");
        assert_eq!(brush(7, BrushShape::Square).len(), 49);
    }
}
