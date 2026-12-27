use crate::color::{Color, ColorMode, Pixel};
use crate::document::{Document, FrameId, LayerId};
use crate::geometry::{Point, Rect};
use crate::image::{Image, TILE};
use std::sync::Arc;

/// One image to blend, from bottom to top.
#[derive(Clone)]
struct Sheet {
    image: Arc<Image>,
    opacity: u8,
    /// Mixes this colour in, for onion skins.
    tint: Option<Color>,
}

const BEFORE: Color = Color::rgb(0xe8, 0x40, 0x40);
const AFTER: Color = Color::rgb(0x30, 0x70, 0xf0);
const ONION_OPACITY: u8 = 90;

/// `onion` names the layer whose neighbouring frames shine through. They sit
/// right under that layer, so a painted background does not hide them.
fn sheets(doc: &Document, frame: FrameId, onion: Option<LayerId>) -> Vec<Sheet> {
    let blank = Arc::new(Image::new(doc.width, doc.height));
    let image = |l, f| doc.image(l, f).unwrap_or(&blank).clone();
    let at = doc.frame_index(frame).unwrap_or(0);
    let mut out = vec![];
    for layer in doc.layers.iter().filter(|l| l.visible) {
        if onion == Some(layer.id) {
            let neighbours = [(at.checked_sub(1), BEFORE), (Some(at + 1), AFTER)];
            for (i, tint) in neighbours {
                if let Some(f) = i.and_then(|i| doc.frames.get(i)) {
                    out.push(Sheet { image: image(layer.id, f.id), opacity: ONION_OPACITY, tint: Some(tint) });
                }
            }
        }
        out.push(Sheet { image: image(layer.id, frame), opacity: layer.opacity, tint: None });
    }
    out
}

/// Keeps the visible picture of one frame up to date, redoing only the tiles
/// that changed since last time.
#[derive(Default)]
pub struct Compositor {
    last: Option<Last>,
}

struct Last {
    size: (usize, usize),
    mode: ColorMode,
    /// Only for indexed art, where it changes the picture.
    palette: Vec<Color>,
    sheets: Vec<Sheet>,
}

impl Compositor {
    /// Tiles that look different from the previous call, with their colours.
    pub fn update(&mut self, doc: &Document, frame: FrameId, onion: Option<LayerId>) -> Vec<(Rect, Vec<Color>)> {
        let now = Last {
            size: (doc.width, doc.height),
            mode: doc.mode,
            palette: if doc.mode == ColorMode::Indexed { doc.palette.clone() } else { vec![] },
            sheets: sheets(doc, frame, onion),
        };
        let look = |l: &Last| l.sheets.iter().map(|s| (s.opacity, s.tint)).collect::<Vec<_>>();
        let before = self
            .last
            .take()
            .filter(|l| l.size == now.size && l.mode == now.mode && l.palette == now.palette && look(l) == look(&now));
        let tiles = doc.width.div_ceil(TILE) * doc.height.div_ceil(TILE);
        let same = |b: &Last, i| b.sheets.iter().zip(&now.sheets).all(|(b, n)| b.image.shares_tile(&n.image, i));
        let changed: Vec<usize> = (0..tiles).filter(|&i| !before.as_ref().is_some_and(|b| same(b, i))).collect();
        let result = blend(doc, &now.sheets, &changed);
        self.last = Some(now);
        result
    }
}

fn blend(doc: &Document, sheets: &[Sheet], tiles: &[usize]) -> Vec<(Rect, Vec<Color>)> {
    let work = |tiles: &[usize]| -> Vec<_> {
        tiles.iter().map(|&i| (tile_rect(doc, i), blend_tile(doc, sheets, i))).collect()
    };
    // Strokes touch a few tiles, where threads would cost more than they save.
    const WORTH_SHARING: usize = 32;
    if tiles.len() < WORTH_SHARING {
        return work(tiles);
    }
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|scope| {
        let parts = tiles.chunks(tiles.len().div_ceil(threads));
        let running: Vec<_> = parts.map(|part| scope.spawn(|| work(part))).collect();
        running.into_iter().flat_map(|t| t.join().expect("blending does not panic")).collect()
    })
}

fn tile_rect(doc: &Document, index: usize) -> Rect {
    let across = doc.width.div_ceil(TILE);
    let (x, y) = (index % across * TILE, index / across * TILE);
    Rect::new(x as i32, y as i32, TILE.min(doc.width - x) as i32, TILE.min(doc.height - y) as i32)
}

fn blend_tile(doc: &Document, sheets: &[Sheet], index: usize) -> Vec<Color> {
    let r = tile_rect(doc, index);
    let mut out = vec![Color::CLEAR; (r.w * r.h) as usize];
    for sheet in sheets {
        let Some(tile) = sheet.image.tile(index) else { continue };
        for (row, line) in out.chunks_mut(r.w as usize).enumerate() {
            for (below, &p) in line.iter_mut().zip(&tile[row * TILE..]) {
                if p != Pixel::CLEAR {
                    let c = p.decode(doc.mode, &doc.palette);
                    *below = over(sheet.tint.map_or(c, |t| tinted(c, t)), sheet.opacity, *below);
                }
            }
        }
    }
    out
}

fn tinted(c: Color, tint: Color) -> Color {
    let mix = |c: u8, t: u8| ((c as u32 + 2 * t as u32) / 3) as u8;
    Color { r: mix(c.r, tint.r), g: mix(c.g, tint.g), b: mix(c.b, tint.b), a: c.a }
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
    for (r, colors) in Compositor::default().update(doc, frame, None) {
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
    use crate::document::{Frame, Layer};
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
        assert_eq!(c.update(&doc, F, None).len(), 8);
        assert!(c.update(&doc, F, None).is_empty());
        put(&mut doc, 1, pt(199, 99), Color::rgb(1, 2, 3));
        let changed = c.update(&doc, F, None);
        assert_eq!(changed.len(), 1);
        assert_eq!(changed[0].0, Rect::new(192, 64, 8, 36));
        assert_eq!(changed[0].1.last(), Some(&Color::rgb(1, 2, 3)));
    }

    #[test]
    fn onion_skin_shows_neighbours_of_one_layer_above_the_background() {
        let mut doc = Document::new(4, 1);
        doc.layers.push(Layer { id: LayerId(2), name: "Ink".into(), visible: true, opacity: 255 });
        doc.frames.extend([2, 3].map(|i| Frame { id: FrameId(i), duration_ms: 100 }));
        let white = Color::rgb(255, 255, 255);
        let black = Pixel::encode(Color::rgb(0, 0, 0), doc.mode, &[]);
        let paper = Pixel::encode(white, doc.mode, &[]);
        for x in 0..4 {
            doc.image_mut(LayerId(1), FrameId(2)).set(pt(x, 0), paper);
        }
        for (f, x) in [(1, 0), (2, 1), (3, 2)] {
            doc.image_mut(LayerId(2), FrameId(f)).set(pt(x, 0), black);
        }
        let mut c = Compositor::default();
        let see = c.update(&doc, FrameId(2), Some(LayerId(2))).remove(0).1;
        assert!(see[0].r > see[0].b && see[0] != white, "earlier frame is reddish");
        assert_eq!(see[1], Color::rgb(0, 0, 0));
        assert!(see[2].b > see[2].r, "later frame is bluish");
        assert_eq!(see[3], white);
        assert_eq!(flatten(&doc, FrameId(2))[0], white, "never exported");
        assert_eq!(c.update(&doc, FrameId(2), None).remove(0).1[0], white);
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
        c.update(&doc, F, None);
        doc.palette[0] = Color::rgb(9, 9, 9);
        assert_eq!(c.update(&doc, F, None)[0].1[0], Color::rgb(9, 9, 9));
    }
}
