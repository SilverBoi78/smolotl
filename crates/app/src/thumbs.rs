use crate::canvas::color32;
use eframe::egui::{Context, TextureHandle, TextureOptions};
use pixel_core::{Color, ColorMode, Document, FrameId, Image, LayerId, Point, flatten_pixel};
use std::collections::HashMap;
use std::sync::Arc;

const MOST: usize = 64;

/// Small pictures of frames and layers, remade only when what they show changes.
#[derive(Default)]
pub struct Thumbs(HashMap<(FrameId, Option<LayerId>), (Key, TextureHandle)>);

/// Everything a picture depends on.
struct Key {
    size: (usize, usize),
    images: Vec<(u8, Option<Arc<Image>>)>,
    palette: Vec<Color>,
}

impl PartialEq for Key {
    fn eq(&self, o: &Self) -> bool {
        // Comparing addresses is enough, because changed images get new ones.
        let same = |a: &Option<Arc<Image>>, b: &Option<Arc<Image>>| match (a, b) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        self.size == o.size
            && self.images.len() == o.images.len()
            && self.images.iter().zip(&o.images).all(|(a, b)| a.0 == b.0 && same(&a.1, &b.1))
            && self.palette == o.palette
    }
}

impl Thumbs {
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// One frame: all visible layers, or a single one.
    pub fn get(&mut self, ctx: &Context, doc: &Document, frame: FrameId, layer: Option<LayerId>) -> TextureHandle {
        let key = Key {
            size: (doc.width, doc.height),
            images: match layer {
                Some(l) => vec![(255, doc.image(l, frame).cloned())],
                None => {
                    let shown = doc.layers.iter().filter(|l| l.visible);
                    shown.map(|l| (l.opacity, doc.image(l.id, frame).cloned())).collect()
                }
            },
            palette: if doc.mode == ColorMode::Indexed { doc.palette.clone() } else { vec![] },
        };
        if let Some((old, texture)) = self.0.get(&(frame, layer))
            && *old == key
        {
            return texture.clone();
        }
        if self.0.len() > 4 * (doc.frames.len() + doc.layers.len()) + 64 {
            self.0.clear(); // Mostly frames that no longer exist.
        }
        let shrink = doc.width.max(doc.height).div_ceil(MOST).max(1);
        let (w, h) = (doc.width.div_ceil(shrink), doc.height.div_ceil(shrink));
        let pixels = (0..w * h).map(|i| {
            let p = Point { x: (i % w * shrink) as i32, y: (i / w * shrink) as i32 };
            color32(match layer {
                Some(_) => key.images[0].1.as_ref().map_or(Color::CLEAR, |i| i.get(p).decode(doc.mode, &doc.palette)),
                None => flatten_pixel(doc, frame, p),
            })
        });
        let image = eframe::egui::ColorImage::new([w, h], pixels.collect());
        let texture = ctx.load_texture("thumbnail", image, TextureOptions::NEAREST);
        self.0.insert((frame, layer), (key, texture.clone()));
        texture
    }
}
