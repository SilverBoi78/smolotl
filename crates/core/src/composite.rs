use crate::color::{Color, Pixel};
use crate::document::{Document, FrameId};
use crate::geometry::{Point, Rect};
use crate::image::{Image, TILE};
use std::sync::Arc;

/// Keeps the visible picture of one frame up to date, redoing only the tiles
/// that changed since last time.
#[derive(Default)]
pub struct Compositor {
    last: Option<(Document, FrameId)>,
}

impl Compositor {
    /// Tiles that look different from the previous call, with their colours.
    /// After a change of canvas size or layers, that is every tile.
    pub fn update(&mut self, doc: &Document, frame: FrameId) -> Vec<(Rect, Vec<Color>)> {
        let old = self.last.replace((doc.clone(), frame));
        let old = old.filter(|(o, _)| {
            (o.width, o.height, o.mode) == (doc.width, doc.height, doc.mode)
                && o.layers == doc.layers
                && (doc.mode == crate::ColorMode::Rgba || o.palette == doc.palette)
        });
        let blank = Arc::new(Image::new(doc.width, doc.height));
        let stack = |d: &Document, f: FrameId| -> Vec<Arc<Image>> {
            d.layers.iter().map(|l| d.image(l.id, f).unwrap_or(&blank).clone()).collect()
        };
        let now = stack(doc, frame);
        let before = old.map(|(d, f)| stack(&d, f));
        let changed: Vec<usize> = (0..blank.tile_count())
            .filter(|&i| before.as_ref().is_none_or(|b| b.iter().zip(&now).any(|(b, n)| !b.shares_tile(n, i))))
            .collect();
        let blend = |tiles: &[usize]| -> Vec<_> {
            tiles.iter().map(|&i| (tile_rect(doc, i), blend_tile(doc, &now, i))).collect()
        };
        // Strokes touch a few tiles, where threads would cost more than they save.
        const WORTH_SHARING: usize = 32;
        if changed.len() < WORTH_SHARING {
            return blend(&changed);
        }
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
        std::thread::scope(|scope| {
            let parts = changed.chunks(changed.len().div_ceil(threads));
            let running: Vec<_> = parts.map(|part| scope.spawn(|| blend(part))).collect();
            running.into_iter().flat_map(|t| t.join().expect("blending does not panic")).collect()
        })
    }
}

fn tile_rect(doc: &Document, index: usize) -> Rect {
    let across = doc.width.div_ceil(TILE);
    let (x, y) = (index % across * TILE, index / across * TILE);
    Rect::new(x as i32, y as i32, TILE.min(doc.width - x) as i32, TILE.min(doc.height - y) as i32)
}

fn blend_tile(doc: &Document, stack: &[Arc<Image>], index: usize) -> Vec<Color> {
    let r = tile_rect(doc, index);
    let mut out = vec![Color::CLEAR; (r.w * r.h) as usize];
    for (layer, image) in doc.layers.iter().zip(stack) {
        let Some(tile) = image.tile(index).filter(|_| layer.visible) else { continue };
        for (row, line) in out.chunks_mut(r.w as usize).enumerate() {
            for (below, &p) in line.iter_mut().zip(&tile[row * TILE..]) {
                if p != Pixel::CLEAR {
                    *below = over(p.decode(doc.mode, &doc.palette), layer.opacity, *below);
                }
            }
        }
    }
    out
}

/// Normal blending of straight-alpha colours.
fn over(top: Color, opacity: u8, below: Color) -> Color {
    let ta = (top.a as u32 * opacity as u32 + 127) / 255;
    if ta == 255 || below.a == 0 {
        return if ta == 0 { below } else { Color { a: ta as u8, ..top } };
    }
    let ba = below.a as u32 * (255 - ta); // scaled by 255
    let total = ta * 255 + ba;
    if total == 0 {
        return Color::CLEAR;
    }
    let mix = |t: u8, b: u8| ((t as u32 * ta * 255 + b as u32 * ba + total / 2) / total) as u8;
    Color { r: mix(top.r, below.r), g: mix(top.g, below.g), b: mix(top.b, below.b), a: ((total + 127) / 255) as u8 }
}

/// The whole visible picture, rows from top to bottom.
pub fn flatten(doc: &Document, frame: FrameId) -> Vec<Color> {
    let mut out = vec![Color::CLEAR; doc.width * doc.height];
    for (r, colors) in Compositor::default().update(doc, frame) {
        for (row, line) in colors.chunks(r.w as usize).enumerate() {
            let start = (r.y as usize + row) * doc.width + r.x as usize;
            out[start..start + line.len()].copy_from_slice(line);
        }
    }
    out
}

/// The visible colour at one point.
pub fn flatten_pixel(doc: &Document, frame: FrameId, p: Point) -> Color {
    doc.layers.iter().filter(|l| l.visible).fold(Color::CLEAR, |below, layer| {
        let pixel = doc.image(layer.id, frame).map_or(Pixel::CLEAR, |i| i.get(p));
        if pixel == Pixel::CLEAR { below } else { over(pixel.decode(doc.mode, &doc.palette), layer.opacity, below) }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::ColorMode;
    use crate::document::{Layer, LayerId};
    use crate::geometry::pt;

    const F: FrameId = FrameId(1);

    fn put(doc: &mut Document, layer: u32, p: Point, c: Color) {
        let pixel = Pixel::encode(c, doc.mode, &doc.palette);
        doc.image_mut(LayerId(layer), F).set(p, pixel);
    }

    #[test]
    fn layers_blend_with_opacity_and_visibility() {
        let mut doc = Document::new(4, 4);
        doc.layers.push(Layer { id: LayerId(2), name: "Top".into(), visible: true, opacity: 128 });
        put(&mut doc, 1, pt(1, 1), Color::rgb(0, 0, 0));
        put(&mut doc, 2, pt(1, 1), Color::rgb(255, 255, 255));
        put(&mut doc, 2, pt(2, 1), Color::rgb(255, 0, 0));
        assert_eq!(flatten_pixel(&doc, F, pt(1, 1)), Color::rgb(128, 128, 128));
        assert_eq!(flatten_pixel(&doc, F, pt(2, 1)), Color::rgba(255, 0, 0, 128));
        doc.layers[1].visible = false;
        assert_eq!(flatten_pixel(&doc, F, pt(1, 1)), Color::rgb(0, 0, 0));
        assert_eq!(flatten(&doc, F)[5], Color::rgb(0, 0, 0));
    }

    #[test]
    fn only_changed_tiles_are_redone() {
        let mut doc = Document::new(200, 100);
        let mut c = Compositor::default();
        assert_eq!(c.update(&doc, F).len(), 8);
        assert!(c.update(&doc, F).is_empty());
        put(&mut doc, 1, pt(199, 99), Color::rgb(1, 2, 3));
        let changed = c.update(&doc, F);
        assert_eq!(changed.len(), 1);
        assert_eq!(changed[0].0, Rect::new(192, 64, 8, 36));
        assert_eq!(changed[0].1.last(), Some(&Color::rgb(1, 2, 3)));
    }

    /// Large pictures are blended on several threads; the result must not differ.
    #[test]
    fn large_pictures_match_pixel_by_pixel() {
        let mut doc = Document::new(700, 500);
        doc.layers.push(Layer { id: LayerId(2), name: "Top".into(), visible: true, opacity: 90 });
        for i in 0..3000 {
            put(&mut doc, 1 + i % 2, pt(i as i32 * 37 % 700, i as i32 * 91 % 500), Color::rgba(i as u8, 7, 99, 200));
        }
        let all = flatten(&doc, F);
        assert!(doc.bounds().points().zip(all).all(|(p, c)| c == flatten_pixel(&doc, F, p)));
    }

    #[test]
    fn palette_change_recolours_indexed_art() {
        let mut doc = Document::new(2, 2);
        doc.mode = ColorMode::Indexed;
        let first = doc.palette[0];
        put(&mut doc, 1, pt(0, 0), first);
        let mut c = Compositor::default();
        c.update(&doc, F);
        doc.palette[0] = Color::rgb(9, 9, 9);
        assert_eq!(c.update(&doc, F)[0].1[0], Color::rgb(9, 9, 9));
    }
}
