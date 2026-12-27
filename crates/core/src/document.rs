use crate::animation::Tag;
use crate::color::{Color, ColorMode, DEFAULT_PALETTE};
use crate::editor::Clip;
use crate::geometry::{Point, Rect};
use crate::image::Image;
use crate::layers::Blend;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Largest canvas width or height.
pub const MAX_SIZE: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LayerId(pub u32);
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FrameId(pub u32);
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ImageId(pub u32);

#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub id: LayerId,
    pub name: String,
    pub visible: bool,
    pub opacity: u8,
    pub blend: Blend,
    /// Shows only where the nearest unclipped layer below, in the same group,
    /// is drawn.
    pub clip: bool,
    /// Holds the layers that name it as their parent, instead of drawings.
    pub group: bool,
    pub parent: Option<LayerId>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub id: FrameId,
    pub duration_ms: u32,
}

/// A picture to look at while drawing. Never part of an export.
#[derive(Clone, Debug, PartialEq)]
pub struct Reference {
    pub image: Arc<Clip>,
    /// Top left corner, in canvas pixels.
    pub x: f32,
    pub y: f32,
    /// Canvas pixels per picture pixel.
    pub scale: f32,
    pub opacity: u8,
    /// Over the artwork instead of behind it.
    pub front: bool,
    pub visible: bool,
}

impl Reference {
    /// In the middle of the canvas, as large as fits.
    pub fn new(image: Clip, width: usize, height: usize) -> Self {
        let (w, h) = (width as f32, height as f32);
        let scale = (w / image.width as f32).min(h / image.height as f32);
        let (x, y) = ((w - image.width as f32 * scale) / 2.0, (h - image.height as f32 * scale) / 2.0);
        Reference { image: Arc::new(image), x, y, scale, opacity: 128, front: false, visible: true }
    }

    /// The colour under the middle of a canvas pixel.
    pub fn color_at(&self, p: Point) -> Color {
        let (x, y) = ((p.x as f32 + 0.5 - self.x) / self.scale, (p.y as f32 + 0.5 - self.y) / self.scale);
        let inside = self.visible && x >= 0.0 && y >= 0.0;
        let (x, y) = (x as usize, y as usize);
        if inside && x < self.image.width && y < self.image.height {
            self.image.colors[y * self.image.width + x]
        } else {
            Color::CLEAR
        }
    }
}

/// A piece of artwork: a grid of layers × frames.
///
/// Each cell ("cel") names an image, and several cels may name the same one, so
/// frames can share artwork. A missing cel is empty. Cloning is cheap because
/// images are shared until changed.
#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    pub width: usize,
    pub height: usize,
    pub mode: ColorMode,
    pub palette: Vec<Color>,
    /// Bottom to top. Never empty.
    pub layers: Vec<Layer>,
    /// In playing order. Never empty.
    pub frames: Vec<Frame>,
    pub tags: Vec<Tag>,
    pub cels: BTreeMap<(LayerId, FrameId), ImageId>,
    pub images: BTreeMap<ImageId, Arc<Image>>,
    pub reference: Option<Reference>,
}

impl Document {
    pub fn new(width: usize, height: usize) -> Self {
        assert!((1..=MAX_SIZE).contains(&width) && (1..=MAX_SIZE).contains(&height));
        Document {
            width,
            height,
            mode: ColorMode::Rgba,
            palette: DEFAULT_PALETTE.to_vec(),
            layers: vec![Layer::new(LayerId(1), "Layer 1")],
            frames: vec![Frame { id: FrameId(1), duration_ms: 100 }],
            tags: vec![],
            cels: BTreeMap::new(),
            images: BTreeMap::new(),
            reference: None,
        }
    }

    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.width as i32, self.height as i32)
    }

    pub fn contains(&self, p: Point) -> bool {
        self.bounds().contains(p)
    }

    pub fn image(&self, layer: LayerId, frame: FrameId) -> Option<&Arc<Image>> {
        self.images.get(self.cels.get(&(layer, frame))?)
    }

    pub(crate) fn next_image(&self) -> ImageId {
        ImageId(self.images.last_key_value().map_or(1, |(id, _)| id.0 + 1))
    }

    /// Gives `to` its own copy of the artwork in `from`.
    pub(crate) fn copy_cel(&mut self, from: (LayerId, FrameId), to: (LayerId, FrameId)) {
        if let Some(image) = self.image(from.0, from.1).cloned() {
            let id = self.next_image();
            self.images.insert(id, image);
            self.cels.insert(to, id);
        }
    }

    /// Drops cels of removed layers and frames, then images nothing shows.
    pub(crate) fn tidy(&mut self) {
        let (layers, frames) = (&self.layers, &self.frames);
        self.cels.retain(|(l, f), _| layers.iter().any(|x| x.id == *l) && frames.iter().any(|x| x.id == *f));
        let used: std::collections::BTreeSet<_> = self.cels.values().copied().collect();
        self.images.retain(|id, _| used.contains(id));
    }

    /// The image in a cel, for editing. Creates an empty one if needed.
    pub fn image_mut(&mut self, layer: LayerId, frame: FrameId) -> &mut Image {
        let next = self.next_image();
        let id = *self.cels.entry((layer, frame)).or_insert(next);
        let (w, h) = (self.width, self.height);
        Arc::make_mut(self.images.entry(id).or_insert_with(|| Arc::new(Image::new(w, h))))
    }
}
