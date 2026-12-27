use crate::color::Pixel;
use crate::geometry::{Point, Rect};
use std::sync::Arc;

/// Side of a storage tile in pixels.
pub const TILE: usize = 64;

type Tile = [Pixel; TILE * TILE];

/// Pixels stored in tiles that copies share until one of them is changed.
///
/// Cloning costs almost nothing, so an undo step is simply an older copy, and
/// two copies can be compared quickly to find out which parts changed.
/// `None` is a fully transparent tile.
#[derive(Clone, Debug)]
pub struct Image {
    width: usize,
    height: usize,
    tiles: Vec<Option<Arc<Tile>>>,
}

impl Image {
    pub fn new(width: usize, height: usize) -> Self {
        let count = width.div_ceil(TILE) * height.div_ceil(TILE);
        Image { width, height, tiles: vec![None; count] }
    }

    /// `pixels` holds rows from top to bottom.
    pub fn from_pixels(width: usize, height: usize, pixels: &[Pixel]) -> Self {
        assert_eq!(pixels.len(), width * height);
        let mut image = Image::new(width, height);
        for (i, &p) in pixels.iter().enumerate() {
            image.set(Point { x: (i % width) as i32, y: (i / width) as i32 }, p);
        }
        image
    }

    pub fn to_pixels(&self) -> Vec<Pixel> {
        self.bounds().points().map(|p| self.get(p)).collect()
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.width as i32, self.height as i32)
    }

    fn locate(&self, p: Point) -> Option<(usize, usize)> {
        if !self.bounds().contains(p) {
            return None;
        }
        let (x, y) = (p.x as usize, p.y as usize);
        Some((y / TILE * self.width.div_ceil(TILE) + x / TILE, y % TILE * TILE + x % TILE))
    }

    /// Transparent outside the image.
    pub fn get(&self, p: Point) -> Pixel {
        let Some((tile, i)) = self.locate(p) else { return Pixel::CLEAR };
        self.tiles[tile].as_ref().map_or(Pixel::CLEAR, |t| t[i])
    }

    /// Ignored outside the image. Writing the value already there copies nothing.
    pub fn set(&mut self, p: Point, value: Pixel) {
        let Some((tile, i)) = self.locate(p) else { return };
        let slot = &mut self.tiles[tile];
        if slot.as_ref().map_or(Pixel::CLEAR, |t| t[i]) != value {
            Arc::make_mut(slot.get_or_insert_with(|| Arc::new([Pixel::CLEAR; TILE * TILE])))[i] = value;
        }
    }

    /// Visits every pixel that is not clear, skipping empty tiles.
    pub fn for_each_drawn(&self, mut visit: impl FnMut(Point, Pixel)) {
        let across = self.width.div_ceil(TILE).max(1);
        for (t, tile) in self.tiles.iter().enumerate() {
            let Some(tile) = tile else { continue };
            for (i, &value) in tile.iter().enumerate().filter(|(_, v)| **v != Pixel::CLEAR) {
                let (x, y) = (t % across * TILE + i % TILE, t / across * TILE + i / TILE);
                visit(Point { x: x as i32, y: y as i32 }, value);
            }
        }
    }

    pub(crate) fn tile(&self, index: usize) -> Option<&Arc<Tile>> {
        self.tiles[index].as_ref()
    }

    /// True only if both share the same tile. May be false for equal content.
    pub(crate) fn shares_tile(&self, other: &Image, index: usize) -> bool {
        match (&self.tiles[index], &other.tiles[index]) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        }
    }
}

impl PartialEq for Image {
    fn eq(&self, o: &Self) -> bool {
        let clear = |t: &Arc<Tile>| t.iter().all(|&p| p == Pixel::CLEAR);
        (self.width, self.height) == (o.width, o.height)
            && self.tiles.iter().zip(&o.tiles).all(|pair| match pair {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
                (Some(t), None) | (None, Some(t)) => clear(t),
                (None, None) => true,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::pt;

    #[test]
    fn copies_share_tiles_until_changed() {
        let mut a = Image::new(130, 70);
        a.set(pt(0, 0), Pixel(1));
        a.set(pt(129, 69), Pixel(2));
        let b = a.clone();
        a.set(pt(129, 69), Pixel(3));
        assert!(a.shares_tile(&b, 0) && !a.shares_tile(&b, 5));
        assert_eq!((a.get(pt(129, 69)), b.get(pt(129, 69))), (Pixel(3), Pixel(2)));
        a.set(pt(130, 0), Pixel(9));
        a.set(pt(-1, 0), Pixel(9));
        assert_eq!(a.get(pt(130, 0)), Pixel::CLEAR);
    }

    #[test]
    fn erased_equals_never_drawn() {
        let mut a = Image::new(5, 5);
        a.set(pt(1, 1), Pixel(1));
        a.set(pt(1, 1), Pixel::CLEAR);
        assert_eq!(a, Image::new(5, 5));
        assert_eq!(Image::from_pixels(5, 5, &a.to_pixels()), a);
    }
}
