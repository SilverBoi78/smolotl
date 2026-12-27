use crate::color::{Color, ColorMode, Pixel};
use crate::document::{Document, FrameId, LayerId};
use crate::geometry::{Point, Rect};
use crate::image::{Image, TILE};
use crate::layers::Blend;
use std::sync::Arc;

const BEFORE: Color = Color::rgb(0xe8, 0x40, 0x40);
const AFTER: Color = Color::rgb(0x30, 0x70, 0xf0);
const ONION_OPACITY: u8 = 90;

/// Something to blend: a drawing or a group, with what is clipped to it.
#[derive(Clone, Debug, PartialEq)]
struct Item {
    source: Source,
    clipped: Vec<Item>,
    opacity: u8,
    blend: Blend,
    /// Mixes this colour in, for onion skins.
    tint: Option<Color>,
}

#[derive(Clone, Debug, PartialEq)]
enum Source {
    /// Position in the list of images.
    Image(usize),
    Group(Vec<Item>),
}

/// Everything needed to work out what something looks like.
pub struct Picture {
    size: (usize, usize),
    mode: ColorMode,
    /// Only for indexed art, where it changes the picture.
    palette: Vec<Color>,
    /// Bottom to top.
    items: Vec<Item>,
    images: Vec<Option<Arc<Image>>>,
}

impl Picture {
    fn empty(doc: &Document) -> Self {
        Picture {
            size: (doc.width, doc.height),
            mode: doc.mode,
            palette: if doc.mode == ColorMode::Indexed { doc.palette.clone() } else { vec![] },
            items: vec![],
            images: vec![],
        }
    }

    /// All visible layers of a frame.
    pub fn of_frame(doc: &Document, frame: FrameId) -> Self {
        Picture::with_onion(doc, frame, None)
    }

    /// `onion` names the layer whose neighbouring frames shine through. They
    /// sit right under that layer, so a painted background does not hide them.
    fn with_onion(doc: &Document, frame: FrameId, onion: Option<LayerId>) -> Self {
        let mut picture = Picture::empty(doc);
        picture.items = picture.stack(doc, None, frame, onion);
        picture
    }

    /// One layer or group by itself, even if it is hidden.
    pub fn of_layer(doc: &Document, frame: FrameId, layer: LayerId) -> Self {
        let mut picture = Picture::empty(doc);
        if let Some(i) = doc.layer_index(layer) {
            let item = picture.item(doc, i, frame, None);
            picture.items = vec![Item { opacity: 255, blend: Blend::Normal, ..item }];
        }
        picture
    }

    /// What a layer looks like merged into the one `below`, or by itself.
    pub(crate) fn of_merge(doc: &Document, frame: FrameId, below: Option<usize>, index: usize) -> Self {
        let mut picture = Picture::of_layer(doc, frame, doc.layers[below.unwrap_or(index)].id);
        if let Some(below) = below {
            let top = picture.item(doc, index, frame, None);
            picture.items[0].opacity = doc.layers[below].opacity;
            let clipped = doc.layers[index].clip && !doc.layers[below].clip;
            if clipped { picture.items[0].clipped.push(top) } else { picture.items.push(top) }
        }
        picture
    }

    fn stack(&mut self, doc: &Document, parent: Option<LayerId>, frame: FrameId, onion: Option<LayerId>) -> Vec<Item> {
        let mut out: Vec<Item> = vec![];
        // Whether the layer that others are clipped to can be seen.
        let mut base = None;
        for i in doc.layers_in(parent) {
            let layer = &doc.layers[i];
            let clipped = layer.clip && base.is_some();
            if !clipped {
                base = Some(layer.visible);
            }
            if !layer.visible || base == Some(false) {
                continue;
            }
            let mut new = vec![];
            if onion == Some(layer.id) {
                let at = doc.frame_index(frame).unwrap_or(0);
                for (near, tint) in [(at.checked_sub(1), BEFORE), (Some(at + 1), AFTER)] {
                    if let Some(f) = near.and_then(|n| doc.frames.get(n)) {
                        let item = self.item(doc, i, f.id, None);
                        new.push(Item { opacity: ONION_OPACITY, blend: Blend::Normal, tint: Some(tint), ..item });
                    }
                }
            }
            new.push(self.item(doc, i, frame, onion));
            match out.last_mut().filter(|_| clipped) {
                Some(base) => base.clipped.extend(new),
                None => out.extend(new),
            }
        }
        out
    }

    fn item(&mut self, doc: &Document, index: usize, frame: FrameId, onion: Option<LayerId>) -> Item {
        let layer = &doc.layers[index];
        let source = if layer.group {
            Source::Group(self.stack(doc, Some(layer.id), frame, onion))
        } else {
            self.images.push(doc.image(layer.id, frame).cloned());
            Source::Image(self.images.len() - 1)
        };
        Item { source, clipped: vec![], opacity: layer.opacity, blend: layer.blend, tint: None }
    }

    /// Same layers, order and settings, though perhaps other drawings.
    fn is_like(&self, o: &Picture) -> bool {
        (self.size, self.mode) == (o.size, o.mode) && self.palette == o.palette && self.items == o.items
    }

    /// True only if nothing was drawn in between. Quick, because it does not
    /// look at pixels; it may be false for pictures that look the same.
    pub fn is_same(&self, o: &Picture) -> bool {
        let same = |a: &Option<Arc<Image>>, b: &Option<Arc<Image>>| match (a, b) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        self.is_like(o) && self.images.iter().zip(&o.images).all(|(a, b)| same(a, b))
    }

    /// The colour at one point.
    pub fn at(&self, p: Point) -> Color {
        self.stack_at(&self.items, p)
    }

    fn stack_at(&self, items: &[Item], p: Point) -> Color {
        items.iter().fold(Color::CLEAR, |below, item| item.over(self.look_at(item, p), below))
    }

    /// An item with what is clipped to it, before its own opacity.
    fn look_at(&self, item: &Item, p: Point) -> Color {
        let own = match &item.source {
            Source::Image(i) => self.decode(self.images[*i].as_ref().map_or(Pixel::CLEAR, |i| i.get(p))),
            Source::Group(items) => self.stack_at(items, p),
        };
        item.clipped
            .iter()
            .fold(own, |below, top| if below.a == 0 { below } else { top.onto(self.look_at(top, p), below) })
    }

    fn decode(&self, p: Pixel) -> Color {
        p.decode(self.mode, &self.palette)
    }

    /// The whole picture, rows from top to bottom.
    pub fn colors(&self) -> Vec<Color> {
        let (w, h) = self.size;
        let mut out = vec![Color::CLEAR; w * h];
        for (r, colors) in self.tiles(&(0..self.tile_count()).collect::<Vec<_>>()) {
            for (row, line) in colors.chunks(r.w as usize).enumerate() {
                let start = (r.y as usize + row) * w + r.x as usize;
                out[start..start + line.len()].copy_from_slice(line);
            }
        }
        out
    }

    fn tile_count(&self) -> usize {
        self.size.0.div_ceil(TILE) * self.size.1.div_ceil(TILE)
    }

    fn tiles(&self, tiles: &[usize]) -> Vec<(Rect, Vec<Color>)> {
        let work = |tiles: &[usize]| -> Vec<_> {
            tiles
                .iter()
                .map(|&i| {
                    let r = self.tile_rect(i);
                    (r, self.tile_stack(&self.items, i, r).unwrap_or(vec![Color::CLEAR; (r.w * r.h) as usize]))
                })
                .collect()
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

    fn tile_rect(&self, index: usize) -> Rect {
        let (w, h) = self.size;
        let across = w.div_ceil(TILE);
        let (x, y) = (index % across * TILE, index / across * TILE);
        Rect::new(x as i32, y as i32, TILE.min(w - x) as i32, TILE.min(h - y) as i32)
    }

    /// One tile of some layers, or nothing if it is empty.
    fn tile_stack(&self, items: &[Item], tile: usize, r: Rect) -> Option<Vec<Color>> {
        let mut out = None;
        for item in items {
            let blank = || vec![Color::CLEAR; (r.w * r.h) as usize];
            // Most layers are plain drawings, which need no copy of their own.
            if let (Source::Image(i), true) = (&item.source, item.clipped.is_empty()) {
                let Some(pixels) = self.images[*i].as_ref().and_then(|i| i.tile(tile)) else { continue };
                for (row, line) in out.get_or_insert_with(blank).chunks_mut(r.w as usize).enumerate() {
                    for (below, &p) in line.iter_mut().zip(&pixels[row * TILE..]) {
                        if p != Pixel::CLEAR {
                            *below = item.over(self.decode(p), *below);
                        }
                    }
                }
            } else if let Some(look) = self.tile_look(item, tile, r) {
                let out = out.get_or_insert_with(blank);
                out.iter_mut().zip(look).for_each(|(below, c)| *below = item.over(c, *below));
            }
        }
        out
    }

    fn tile_look(&self, item: &Item, tile: usize, r: Rect) -> Option<Vec<Color>> {
        let mut own = match &item.source {
            Source::Image(i) => {
                let pixels = self.images[*i].as_ref()?.tile(tile)?;
                let rows = pixels.chunks(TILE).take(r.h as usize);
                rows.flat_map(|row| &row[..r.w as usize]).map(|&p| self.decode(p)).collect()
            }
            Source::Group(items) => self.tile_stack(items, tile, r)?,
        };
        for top in &item.clipped {
            if let Some(look) = self.tile_look(top, tile, r) {
                own.iter_mut().zip(look).filter(|(b, _)| b.a > 0).for_each(|(below, c)| *below = top.onto(c, *below));
            }
        }
        Some(own)
    }
}

impl Item {
    /// The colour this item puts on `below`: tinted, and mixed by its blend mode.
    fn mixed(&self, c: Color, below: Color) -> Color {
        let c = self.tint.map_or(c, |t| tinted(c, t));
        if self.blend == Blend::Normal {
            return c;
        }
        // Only as far as there is something below to mix with.
        let ba = below.a as u32;
        let mix = |t: u8, b: u8| ((t as u32 * (255 - ba) + self.blend.channel(t, b) as u32 * ba + 127) / 255) as u8;
        Color { r: mix(c.r, below.r), g: mix(c.g, below.g), b: mix(c.b, below.b), a: c.a }
    }

    fn over(&self, c: Color, below: Color) -> Color {
        if c.a == 0 { below } else { over(self.mixed(c, below), self.opacity, below) }
    }

    /// Like `over`, but only where `below` is, however transparent that may be.
    fn onto(&self, c: Color, below: Color) -> Color {
        if c.a == 0 {
            return below;
        }
        let solid = Color { a: 255, ..below };
        Color { a: below.a, ..over(self.mixed(c, solid), self.opacity, solid) }
    }
}

/// Keeps the visible picture of one frame up to date, redoing only the tiles
/// that changed since last time.
#[derive(Default)]
pub struct Compositor {
    last: Option<Picture>,
}

impl Compositor {
    /// Tiles that look different from the previous call, with their colours.
    pub fn update(&mut self, doc: &Document, frame: FrameId, onion: Option<LayerId>) -> Vec<(Rect, Vec<Color>)> {
        let now = Picture::with_onion(doc, frame, onion);
        let before = self.last.take().filter(|l| l.is_like(&now));
        let shares = |b: &Option<Arc<Image>>, n: &Option<Arc<Image>>, i| match (b, n) {
            (Some(b), Some(n)) => b.shares_tile(n, i),
            (Some(one), None) | (None, Some(one)) => one.tile(i).is_none(),
            (None, None) => true,
        };
        let same = |b: &Picture, i| b.images.iter().zip(&now.images).all(|(b, n)| shares(b, n, i));
        let changed: Vec<usize> =
            (0..now.tile_count()).filter(|&i| !before.as_ref().is_some_and(|b| same(b, i))).collect();
        let result = now.tiles(&changed);
        self.last = Some(now);
        result
    }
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
    Picture::of_frame(doc, frame).colors()
}

/// The visible colour at one point.
pub fn flatten_pixel(doc: &Document, frame: FrameId, p: Point) -> Color {
    Picture::of_frame(doc, frame).at(p)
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
        doc.layers.push(Layer { opacity: 128, ..Layer::new(LayerId(2), "Top") });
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
        doc.layers.push(Layer::new(LayerId(2), "Ink"));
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
        doc.layers[1].clip = true;
        doc.image_mut(LayerId(1), FrameId(2)).set(pt(0, 0), Pixel::CLEAR);
        let see = c.update(&doc, FrameId(2), Some(LayerId(2))).remove(0).1;
        assert_eq!(see[0], Color::CLEAR, "clipped layers have clipped ghosts");
        assert!(see[2].b > see[2].r);
    }

    /// Bottom to top: a red base, green clipped to it, and a multiplied grey
    /// over the lot. The base covers x = 0 and 1, the others 1 and 2.
    #[test]
    fn clipping_and_blending() {
        let mut doc = Document::new(4, 1);
        doc.layers.push(Layer { clip: true, ..Layer::new(LayerId(2), "Clipped") });
        doc.layers.push(Layer { blend: Blend::Multiply, ..Layer::new(LayerId(3), "Shadow") });
        let (red, green, grey) = (Color::rgb(200, 0, 0), Color::rgb(0, 200, 0), Color::rgb(128, 128, 128));
        for (layer, c, xs) in [(1, red, [0, 1]), (2, green, [1, 2]), (3, grey, [1, 2])] {
            xs.iter().for_each(|&x| put(&mut doc, layer, pt(x, 0), c));
        }
        let see = |doc: &Document| flatten(doc, F);
        assert_eq!(see(&doc), [red, Color::rgb(0, 100, 0), grey, Color::CLEAR]);
        doc.layers[0].opacity = 128;
        assert_eq!(see(&doc)[0].a, 128);
        assert_eq!(see(&doc)[1].a, 255);
        doc.layers[2].visible = false;
        assert_eq!(see(&doc)[1], Color::rgba(0, 200, 0, 128), "the base's opacity counts for both");
        doc.layers[0].visible = false;
        assert_eq!(see(&doc), [Color::CLEAR; 4], "nothing to clip to");
        doc.layers[0].clip = true;
        doc.layers[0].visible = true;
        assert_eq!(see(&doc)[0].a, 128, "the lowest layer has nothing to be clipped by");
    }

    #[test]
    fn groups_blend_as_one_picture() {
        let mut doc = Document::new(3, 1);
        let group = LayerId(3);
        doc.layers.push(Layer { parent: Some(group), ..Layer::new(LayerId(2), "In") });
        doc.layers[0].parent = Some(group);
        doc.layers.push(Layer { group: true, opacity: 128, ..Layer::new(group, "Group") });
        let (red, blue) = (Color::rgb(200, 0, 0), Color::rgb(0, 0, 200));
        put(&mut doc, 1, pt(0, 0), red);
        put(&mut doc, 1, pt(1, 0), red);
        put(&mut doc, 2, pt(1, 0), blue);
        let half = |c: Color| Color { a: 128, ..c };
        assert_eq!(flatten(&doc, F), [half(red), half(blue), Color::CLEAR], "red does not shine through blue");
        assert_eq!(Picture::of_layer(&doc, F, group).colors(), [red, blue, Color::CLEAR]);
        doc.layers[2].visible = false;
        assert_eq!(flatten(&doc, F), [Color::CLEAR; 3]);
        assert_eq!(Picture::of_layer(&doc, F, group).at(pt(1, 0)), blue);
    }

    /// Large pictures are blended on several threads; the result must not differ.
    #[test]
    fn large_pictures_match_pixel_by_pixel() {
        let mut doc = Document::new(700, 500);
        doc.layers.push(Layer { opacity: 90, ..Layer::new(LayerId(2), "Top") });
        doc.layers.push(Layer { clip: true, blend: Blend::Overlay, ..Layer::new(LayerId(3), "Clipped") });
        doc.layers.push(Layer { parent: Some(LayerId(5)), ..Layer::new(LayerId(4), "In") });
        doc.layers.push(Layer { group: true, blend: Blend::Screen, opacity: 99, ..Layer::new(LayerId(5), "Group") });
        for i in 0..9000 {
            put(&mut doc, 1 + i % 4, pt(i as i32 * 37 % 700, i as i32 * 91 % 500), Color::rgba(i as u8, 7, 99, 200));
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
