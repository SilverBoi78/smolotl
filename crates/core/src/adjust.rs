//! Changes to a whole document: its size and its colours.

use crate::color::{Color, ColorMode, MAX_PALETTE, Pixel};
use crate::document::{Document, FrameId, ImageId, LayerId, MAX_SIZE};
use crate::geometry::{Point, Rect, pt};
use crate::image::Image;
use std::collections::HashMap;
use std::sync::Arc;

/// Which artwork a colour replacement touches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// The current layer in the chosen frames.
    Layer,
    /// All layers of the chosen frames.
    Frame,
    /// Every layer and frame.
    Everything,
}

fn is_size(width: usize, height: usize) -> bool {
    (1..=MAX_SIZE).contains(&width) && (1..=MAX_SIZE).contains(&height)
}

impl Document {
    /// Gives the canvas a new size and moves all artwork by (`dx`, `dy`).
    /// What ends up outside is cut off.
    pub(crate) fn resize_canvas(&mut self, width: usize, height: usize, dx: i32, dy: i32) {
        if !is_size(width, height) || (width, height, dx, dy) == (self.width, self.height, 0, 0) {
            return;
        }
        (self.width, self.height) = (width, height);
        for image in self.images.values_mut() {
            let mut new = Image::new(width, height);
            image.for_each_drawn(|p, value| new.set(pt(p.x + dx, p.y + dy), value));
            *image = Arc::new(new);
        }
        if let Some(r) = &mut self.reference {
            (r.x, r.y) = (r.x + dx as f32, r.y + dy as f32);
        }
    }

    /// Stretches or shrinks the artwork by repeating or dropping pixels, so no
    /// new colours appear.
    pub(crate) fn scale(&mut self, width: usize, height: usize) {
        if !is_size(width, height) || (width, height) == (self.width, self.height) {
            return;
        }
        // The old pixel under the middle of each new one.
        let map = |new: usize, old: usize| (0..new).map(|i| ((2 * i + 1) * old / (2 * new)) as i32).collect::<Vec<_>>();
        let (columns, rows) = (map(width, self.width), map(height, self.height));
        if let Some(r) = &mut self.reference {
            let (across, down) = (width as f32 / self.width as f32, height as f32 / self.height as f32);
            (r.x, r.y, r.scale) = (r.x * across, r.y * down, r.scale * across.min(down));
        }
        (self.width, self.height) = (width, height);
        for image in self.images.values_mut() {
            let mut new = Image::new(width, height);
            for (y, &from_y) in rows.iter().enumerate() {
                for (x, &from_x) in columns.iter().enumerate() {
                    new.set(pt(x as i32, y as i32), image.get(pt(from_x, from_y)));
                }
            }
            *image = Arc::new(new);
        }
    }

    /// The smallest area holding everything drawn, in any layer and frame.
    pub fn drawn_area(&self) -> Option<Rect> {
        let mut area: Option<(Point, Point)> = None;
        for image in self.images.values() {
            image.for_each_drawn(|p, _| {
                let (a, b) = area.unwrap_or((p, p));
                area = Some((pt(a.x.min(p.x), a.y.min(p.y)), pt(b.x.max(p.x), b.y.max(p.y))));
            });
        }
        area.map(|(a, b)| Rect::spanning(a, b))
    }

    /// The colours of all artwork, darkest first. If there are more than fit
    /// in a palette, the most used ones.
    pub fn used_colors(&self) -> Vec<Color> {
        let mut counts: HashMap<Pixel, usize> = HashMap::new();
        for image in self.images.values() {
            image.for_each_drawn(|_, value| *counts.entry(value).or_default() += 1);
        }
        let mut counts: Vec<(Pixel, usize)> = counts.into_iter().collect();
        counts.sort_by_key(|&(pixel, n)| (std::cmp::Reverse(n), pixel.0));
        counts.truncate(MAX_PALETTE);
        let mut colors: Vec<Color> = counts.iter().map(|(p, _)| p.decode(self.mode, &self.palette)).collect();
        colors.sort_by_key(|c| (299 * c.r as u32 + 587 * c.g as u32 + 114 * c.b as u32, c.to_array()));
        colors
    }

    pub(crate) fn replace_color(&mut self, from: Color, to: Color, scope: Scope, places: &[(LayerId, FrameId)]) {
        if from.a == 0 || from == to {
            return;
        }
        if self.mode == ColorMode::Indexed {
            // The palette is where indexed art keeps its colours.
            self.palette.iter_mut().filter(|c| **c == from).for_each(|c| *c = to);
            return;
        }
        let chosen = |&(l, f): &(LayerId, FrameId)| match scope {
            Scope::Layer => places.contains(&(l, f)),
            Scope::Frame => places.iter().any(|p| p.1 == f),
            Scope::Everything => true,
        };
        let ids: std::collections::BTreeSet<ImageId> =
            self.cels.iter().filter(|(cel, _)| chosen(cel)).map(|(_, &id)| id).collect();
        let (old, new) = (Pixel::encode(from, self.mode, &[]), Pixel::encode(to, self.mode, &[]));
        for id in ids {
            let image = self.images.get_mut(&id).expect("cels name existing images");
            let mut places = vec![];
            image.for_each_drawn(|p, value| {
                if value == old {
                    places.push(p);
                }
            });
            if !places.is_empty() {
                let image = Arc::make_mut(image);
                places.into_iter().for_each(|p| image.set(p, new));
            }
        }
    }
}

/// A palette without repeats or clear colours, cut to the largest size.
pub(crate) fn clean_palette(colors: Vec<Color>) -> Vec<Color> {
    let mut seen = std::collections::HashSet::new();
    colors.into_iter().filter(|c| c.a != 0 && seen.insert(*c)).take(MAX_PALETTE).collect()
}
