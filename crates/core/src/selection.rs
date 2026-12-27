use crate::geometry::{Point, Rect, pt};
use crate::raster;
use std::sync::Arc;

/// Selected pixels: a rectangle, or any shape within one. May lie partly
/// outside the canvas while it is being moved.
#[derive(Clone, Debug)]
pub struct Selection {
    bounds: Rect,
    /// Row by row for the pixels in `bounds`. `None` means all of them.
    mask: Option<Arc<[bool]>>,
}

impl PartialEq for Selection {
    fn eq(&self, o: &Self) -> bool {
        self.bounds == o.bounds
            && match (&self.mask, &o.mask) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
                (a, b) => a.is_none() && b.is_none(),
            }
    }
}

impl From<Rect> for Selection {
    fn from(bounds: Rect) -> Self {
        Selection { bounds, mask: None }
    }
}

impl Selection {
    pub(crate) fn new(bounds: Rect, mask: Option<Arc<[bool]>>) -> Self {
        Selection { bounds, mask }
    }

    /// The points of `area` for which `test` holds, in as small a box as possible.
    pub fn from_fn(area: Rect, test: impl Fn(Point) -> bool) -> Option<Self> {
        let chosen: Vec<bool> = area.points().map(test).collect();
        let (mut min, mut max) = (pt(i32::MAX, i32::MAX), pt(i32::MIN, i32::MIN));
        for (p, _) in area.points().zip(&chosen).filter(|(_, c)| **c) {
            min = pt(min.x.min(p.x), min.y.min(p.y));
            max = pt(max.x.max(p.x), max.y.max(p.y));
        }
        if min.x > max.x {
            return None;
        }
        let bounds = Rect::spanning(min, max);
        let at = |p: Point| ((p.y - area.y) * area.w + p.x - area.x) as usize;
        let mask: Arc<[bool]> = bounds.points().map(|p| chosen[at(p)]).collect();
        Some(Selection { bounds, mask: mask.iter().any(|c| !c).then_some(mask) })
    }

    /// Everything inside a freely drawn line, and the line itself. The ends
    /// are joined by a straight line.
    pub fn lasso(path: &[Point], canvas: Rect) -> Option<Self> {
        let ends = path.iter().zip(path.iter().cycle().skip(1));
        let mut line: Vec<Point> = ends.flat_map(|(&a, &b)| raster::line(a, b)).collect();
        // Far outside, only the general shape matters.
        line.iter_mut().for_each(|p| {
            *p = pt(p.x.clamp(-1, canvas.w), p.y.clamp(-1, canvas.h));
        });
        // Whatever can be reached from outside without crossing the line is not inside.
        let area = Rect::new(-2, -2, canvas.w + 4, canvas.h + 4);
        let at = |p: Point| ((p.y - area.y) * area.w + p.x - area.x) as usize;
        let mut closed = vec![false; (area.w * area.h) as usize];
        line.iter().for_each(|&p| closed[at(p)] = true);
        let mut outside = vec![false; closed.len()];
        let mut todo = vec![pt(-2, -2)];
        while let Some(p) = todo.pop() {
            if !area.contains(p) || closed[at(p)] || outside[at(p)] {
                continue;
            }
            outside[at(p)] = true;
            todo.extend([pt(p.x - 1, p.y), pt(p.x + 1, p.y), pt(p.x, p.y - 1), pt(p.x, p.y + 1)]);
        }
        Selection::from_fn(canvas, |p| !outside[at(p)])
    }

    /// The smallest rectangle around it.
    pub fn bounds(&self) -> Rect {
        self.bounds
    }

    pub fn mask(&self) -> Option<&Arc<[bool]>> {
        self.mask.as_ref()
    }

    pub fn contains(&self, p: Point) -> bool {
        let b = self.bounds;
        b.contains(p) && self.mask.as_ref().is_none_or(|m| m[((p.y - b.y) * b.w + p.x - b.x) as usize])
    }

    pub fn points(&self) -> impl Iterator<Item = Point> + '_ {
        self.bounds.points().filter(|&p| self.contains(p))
    }

    /// The part inside `area`.
    pub fn clipped(&self, area: Rect) -> Option<Self> {
        let bounds = self.bounds.intersect(area)?;
        match self.mask {
            None => Some(bounds.into()),
            Some(_) if bounds == self.bounds => Some(self.clone()),
            Some(_) => Selection::from_fn(bounds, |p| self.contains(p)),
        }
    }

    /// Both together, or `self` without `other`.
    pub fn combined(&self, other: &Selection, add: bool) -> Option<Self> {
        let (a, b) = (self.bounds, other.bounds);
        if !add {
            return Selection::from_fn(a, |p| self.contains(p) && !other.contains(p));
        }
        let (min, max) = (pt(a.x.min(b.x), a.y.min(b.y)), pt(a.right().max(b.right()), a.bottom().max(b.bottom())));
        let both = Rect::new(min.x, min.y, max.x - min.x, max.y - min.y);
        Selection::from_fn(both, |p| self.contains(p) || other.contains(p))
    }

    /// Its outline as straight lines between pixel corners, relative to the
    /// top left of `bounds`.
    pub fn edges(&self) -> Vec<(Point, Point)> {
        let (w, h) = (self.bounds.w, self.bounds.h);
        let has = |x: i32, y: i32| self.contains(pt(self.bounds.x + x, self.bounds.y + y));
        let mut out = vec![];
        let mut run = |long: i32, across: i32, edge: &dyn Fn(i32, i32) -> bool, make: &dyn Fn(i32, i32) -> Point| {
            for a in 0..=across {
                let mut from = None;
                for l in 0..=long {
                    match (l < long && edge(l, a), from) {
                        (true, None) => from = Some(l),
                        (false, Some(start)) => {
                            out.push((make(start, a), make(l, a)));
                            from = None;
                        }
                        _ => {}
                    }
                }
            }
        };
        if self.mask.is_none() {
            let corners = [pt(0, 0), pt(w, 0), pt(w, h), pt(0, h), pt(0, 0)];
            return corners.windows(2).map(|c| (c[0], c[1])).collect();
        }
        run(w, h, &|x, y| has(x, y - 1) != has(x, y), &pt);
        run(h, w, &|y, x| has(x - 1, y) != has(x, y), &|y, x| pt(x, y));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CANVAS: Rect = Rect::new(0, 0, 6, 5);

    fn show(s: &Selection) -> String {
        let row = |y| (0..CANVAS.w).map(|x| if s.contains(pt(x, y)) { '#' } else { '.' }).collect::<String>();
        (0..CANVAS.h).map(row).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn lasso_keeps_the_inside_and_the_line() {
        let s = Selection::lasso(&[pt(1, 0), pt(4, 0), pt(4, 3), pt(1, 3)], CANVAS).unwrap();
        assert_eq!((s.bounds(), s.mask()), (Rect::new(1, 0, 4, 4), None), "a plain rectangle needs no mask");
        let s = Selection::lasso(&[pt(0, 0), pt(4, 4), pt(0, 4)], CANVAS).unwrap();
        assert_eq!(show(&s), "#.....\n##....\n###...\n####..\n#####.");
        // Around everything, from outside.
        let s = Selection::lasso(&[pt(-50, -9), pt(70, -9), pt(70, 80), pt(-50, 80)], CANVAS).unwrap();
        assert_eq!(s, CANVAS.into());
        assert!(Selection::lasso(&[pt(-9, -9), pt(-5, 3)], CANVAS).is_none());
    }

    #[test]
    fn selections_add_and_subtract() {
        let (a, b) = (Selection::from(Rect::new(0, 0, 3, 3)), Selection::from(Rect::new(2, 2, 3, 2)));
        let both = a.combined(&b, true).unwrap();
        assert_eq!(show(&both), "###...\n###...\n#####.\n..###.\n......");
        assert_eq!(both.combined(&b, false).unwrap().points().count(), 8);
        assert_eq!(both.combined(&both, false), None);
        assert_eq!(both.clipped(Rect::new(3, 0, 3, 9)).unwrap(), Rect::new(3, 2, 2, 2).into());
        let length = |e: &[(Point, Point)]| e.iter().map(|(a, b)| (a.x - b.x).abs() + (a.y - b.y).abs()).sum::<i32>();
        assert_eq!((length(&both.edges()), length(&a.edges())), (18, 12));
        assert_eq!(both.edges().len(), 8, "an L-shaped step on two corners");
    }
}
