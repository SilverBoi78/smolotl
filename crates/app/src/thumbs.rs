use crate::canvas::color32;
use eframe::egui::{ColorImage, Context, TextureHandle, TextureOptions};
use pixel_core::{Document, FrameId, LayerId, Picture, Point};
use std::collections::HashMap;

const MOST: usize = 64;

/// Small pictures of frames and layers, remade only when what they show changes.
#[derive(Default)]
pub struct Thumbs(HashMap<(FrameId, Option<LayerId>), (Picture, TextureHandle)>);

impl Thumbs {
    /// One frame: all visible layers, or a single layer or group.
    pub fn get(&mut self, ctx: &Context, doc: &Document, frame: FrameId, layer: Option<LayerId>) -> TextureHandle {
        let picture = match layer {
            Some(layer) => Picture::of_layer(doc, frame, layer),
            None => Picture::of_frame(doc, frame),
        };
        if let Some((old, texture)) = self.0.get(&(frame, layer))
            && old.is_same(&picture)
        {
            return texture.clone();
        }
        if self.0.len() > 4 * (doc.frames.len() + doc.layers.len()) + 64 {
            self.0.clear(); // Mostly frames that no longer exist.
        }
        let shrink = doc.width.max(doc.height).div_ceil(MOST).max(1);
        let (w, h) = (doc.width.div_ceil(shrink), doc.height.div_ceil(shrink));
        let place = |i: usize| Point { x: (i % w * shrink) as i32, y: (i / w * shrink) as i32 };
        let pixels = (0..w * h).map(|i| color32(picture.at(place(i)))).collect();
        let texture = ctx.load_texture("thumbnail", ColorImage::new([w, h], pixels), TextureOptions::NEAREST);
        self.0.insert((frame, layer), (picture, texture.clone()));
        texture
    }
}
