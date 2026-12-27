use crate::color::Pixel;
use crate::document::Document;
use crate::geometry::{Point, Rect};
use crate::layers::Place;
use crate::selection::Selection;
use std::sync::{Arc, OnceLock};

/// Enlarging before turning costs memory, so large pieces get less of it.
const MOST_ENLARGED: usize = 1 << 22;

/// Pixels of one area on each of several layers or frames.
pub type Sheets = Vec<Vec<Pixel>>;

/// Pixels as they were lifted or pasted.
#[derive(Debug)]
pub struct Source {
    w: i32,
    h: i32,
    sheets: Sheets,
    mask: Option<Arc<[bool]>>,
    /// Enlarged with smoothed corners, and by how much.
    large: OnceLock<(i32, Sheets)>,
}

/// How a source looks after stretching and turning, and where.
#[derive(Debug)]
pub struct Shown {
    pub sheets: Sheets,
    pub area: Selection,
}

/// Selected pixels lifted off their layers, so they can be moved, stretched and
/// turned again and again without losing anything or eating what is under them.
#[derive(Clone, Debug)]
pub struct Floating {
    pub base: Arc<Document>,
    /// Where each sheet belongs.
    pub places: Arc<[Place]>,
    source: Arc<Source>,
    /// Place of the source before turning.
    pub frame: Rect,
    /// Clockwise, in radians, about the middle of `frame`.
    pub angle: f32,
    pub shown: Arc<Shown>,
}

impl Floating {
    pub fn new(base: Arc<Document>, places: Arc<[Place]>, area: Selection, sheets: Sheets) -> Self {
        let frame = area.bounds();
        let source = Source { w: frame.w, h: frame.h, sheets, mask: area.mask().cloned(), large: OnceLock::new() };
        let shown = Arc::new(source.show(frame, 0.0));
        Floating { base, places, source: Arc::new(source), frame, angle: 0.0, shown }
    }

    pub fn placed(&self, frame: Rect, angle: f32) -> Self {
        let mut new = Floating { frame, angle, ..self.clone() };
        let (dx, dy) = (frame.x - self.frame.x, frame.y - self.frame.y);
        new.shown = if self.frame.moved(dx, dy) == frame && angle == self.angle {
            if (dx, dy) == (0, 0) {
                return new;
            }
            let b = self.shown.area.bounds().moved(dx, dy);
            let area = Selection::new(b, self.shown.area.mask().cloned());
            Arc::new(Shown { sheets: self.shown.sheets.clone(), area })
        } else {
            Arc::new(self.source.show(frame, angle))
        };
        new
    }

    /// The same, with what is shown now as the new source.
    pub fn baked(&self) -> Self {
        Floating::new(self.base.clone(), self.places.clone(), self.shown.area.clone(), self.shown.sheets.clone())
    }
}

impl Source {
    fn show(&self, frame: Rect, angle: f32) -> Shown {
        let inside = |x: i32, y: i32| self.mask.as_ref().is_none_or(|m| m[(y * self.w + x) as usize]);
        if angle == 0.0 {
            if (frame.w, frame.h) == (self.w, self.h) {
                return Shown { sheets: self.sheets.clone(), area: Selection::new(frame, self.mask.clone()) };
            }
            // The source pixel under the middle of each new one.
            let from = |i: i32, old: i32, new: i32| ((2 * i as i64 + 1) * old as i64 / (2 * new as i64)) as i32;
            let places = || {
                let size = Rect::new(0, 0, frame.w, frame.h);
                size.points().map(|p| (from(p.x, self.w, frame.w), from(p.y, self.h, frame.h)))
            };
            let stretch =
                |pixels: &Vec<Pixel>| places().map(|(x, y)| pixels[(y * self.w + x) as usize]).collect::<Vec<_>>();
            let sheets = self.sheets.iter().map(stretch).collect();
            let mask = self.mask.is_some().then(|| places().map(|(x, y)| inside(x, y)).collect());
            return Shown { sheets, area: Selection::new(frame, mask) };
        }

        let (sin, cos) = angle.sin_cos();
        // Quarter turns should be exact.
        let clean = |v: f32| if (v - v.round()).abs() < 1e-5 { v.round() } else { v };
        let (sin, cos) = (clean(sin), clean(cos));
        let (w, h) = (frame.w as f32, frame.h as f32);
        let (cx, cy) = (frame.x as f32 + w / 2.0, frame.y as f32 + h / 2.0);
        let (across, down) = ((w * cos).abs() + (h * sin).abs(), (w * sin).abs() + (h * cos).abs());
        // Rounding a hair inward keeps exact sizes from growing by a pixel.
        let (x0, y0) = ((cx - across / 2.0 + 0.01).floor() as i32, (cy - down / 2.0 + 0.01).floor() as i32);
        let (x1, y1) = ((cx + across / 2.0 - 0.01).ceil() as i32, (cy + down / 2.0 - 0.01).ceil() as i32);
        let bounds = Rect::new(x0, y0, (x1 - x0).max(1), (y1 - y0).max(1));
        let (k, large) = self.large.get_or_init(|| self.enlarge());
        // Where in the enlarged sheets each pixel comes from.
        let mut from = Vec::with_capacity((bounds.w * bounds.h) as usize);
        for p in bounds.points() {
            let (dx, dy) = (p.x as f32 + 0.5 - cx, p.y as f32 + 0.5 - cy);
            // Turned back, as a part of the frame from 0 to 1.
            let (u, v) = ((dx * cos + dy * sin) / w + 0.5, (dy * cos - dx * sin) / h + 0.5);
            let (x, y) = (u * self.w as f32, v * self.h as f32);
            let hit = x >= 0.0 && y >= 0.0 && x < self.w as f32 && y < self.h as f32 && inside(x as i32, y as i32);
            from.push(hit.then(|| {
                let (lx, ly) = ((x * *k as f32) as i32, (y * *k as f32) as i32);
                (ly.min(self.h * k - 1) * self.w * k + lx.min(self.w * k - 1)) as usize
            }));
        }
        let turn = |sheet: &Vec<Pixel>| from.iter().map(|i| i.map_or(Pixel::CLEAR, |i| sheet[i])).collect();
        let sheets = large.iter().map(turn).collect();
        let mask = from.iter().any(|i| i.is_none()).then(|| from.iter().map(|i| i.is_some()).collect());
        Shown { sheets, area: Selection::new(bounds, mask) }
    }

    /// Doubles up to three times with the Scale2x rule. Picking pixels from
    /// the result turns with much cleaner edges, and adds no colours. This is
    /// the idea behind RotSprite.
    fn enlarge(&self) -> (i32, Sheets) {
        let (mut k, mut w, mut h, mut now) = (1, self.w, self.h, self.sheets.clone());
        while k < 8 && (w * h * 4) as usize * now.len() <= MOST_ENLARGED {
            now.iter_mut().for_each(|sheet| *sheet = doubled(sheet, w, h));
            (k, w, h) = (k * 2, w * 2, h * 2);
        }
        (k, now)
    }
}

fn doubled(now: &[Pixel], w: i32, h: i32) -> Vec<Pixel> {
    let at = |x: i32, y: i32| now[(y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) as usize];
    let mut next = vec![Pixel::CLEAR; now.len() * 4];
    for (i, Point { x, y }) in Rect::new(0, 0, w, h).points().enumerate() {
        let (e, up, left, right, down) = (now[i], at(x, y - 1), at(x - 1, y), at(x + 1, y), at(x, y + 1));
        let mut corners = [e; 4];
        if up != down && left != right {
            corners = [
                if left == up { left } else { e },
                if up == right { right } else { e },
                if left == down { left } else { e },
                if down == right { right } else { e },
            ];
        }
        let start = (2 * y * 2 * w + 2 * x) as usize;
        next[start..start + 2].copy_from_slice(&corners[..2]);
        let below = start + 2 * w as usize;
        next[below..below + 2].copy_from_slice(&corners[2..]);
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::pt;

    fn floating(w: i32, h: i32, pixels: &[u32]) -> Floating {
        let pixels = pixels.iter().map(|&p| Pixel(p)).collect();
        Floating::new(Arc::new(Document::new(9, 9)), Arc::new([]), Rect::new(0, 0, w, h).into(), vec![pixels])
    }

    #[test]
    fn stretching_and_turning_start_from_the_original() {
        let f = floating(2, 1, &[1, 2]);
        let wide = f.placed(Rect::new(0, 0, 4, 1), 0.0);
        assert_eq!(wide.shown.sheets[0], [1, 1, 2, 2].map(Pixel));
        let tiny = wide.placed(Rect::new(0, 0, 1, 1), 0.0).placed(Rect::new(3, 0, 2, 1), 0.0);
        assert_eq!(tiny.shown.sheets[0], f.shown.sheets[0], "nothing is lost on the way");
        let quarter = f.placed(f.frame, std::f32::consts::FRAC_PI_2);
        assert_eq!(quarter.shown.sheets[0].iter().filter(|p| **p == Pixel(1)).count(), 1);
        assert!(quarter.shown.area.bounds().h >= 2);
    }

    #[test]
    fn turning_keeps_size_and_colours() {
        let art: Vec<u32> = (0..256).map(|i| if i % 16 < 8 { 1 } else { 2 }).collect();
        let f = floating(16, 16, &art);
        let half = f.placed(f.frame, std::f32::consts::PI);
        assert_eq!(half.shown.area, f.shown.area);
        assert!(half.shown.sheets[0].iter().zip(&f.shown.sheets[0]).all(|(a, b)| a != b), "left and right swapped");
        for degrees in [10.0f32, 33.0, 45.0, 200.0] {
            let t = f.placed(f.frame, degrees.to_radians());
            let inside = t.shown.area.points().count() as i32;
            assert!((inside - 256).abs() <= 14, "{degrees}: {inside}");
            assert!(t.shown.sheets[0].iter().all(|p| p.0 <= 2));
            assert!(t.shown.sheets[0].iter().filter(|p| p.0 == 0).count() == t.shown.sheets[0].len() - inside as usize);
        }
        assert_eq!(pt(0, 0), f.placed(f.frame, 0.0).shown.area.points().next().unwrap());
    }
}
