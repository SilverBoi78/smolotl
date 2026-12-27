use crate::animation::Tag;
use crate::color::{Color, ColorMode, DEFAULT_PALETTE};
use crate::geometry::{Point, Rect};
use crate::image::Image;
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
}

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub id: FrameId,
    pub duration_ms: u32,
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
}

impl Document {
    pub fn new(width: usize, height: usize) -> Self {
        assert!((1..=MAX_SIZE).contains(&width) && (1..=MAX_SIZE).contains(&height));
        Document {
            width,
            height,
            mode: ColorMode::Rgba,
            palette: DEFAULT_PALETTE.to_vec(),
            layers: vec![Layer { id: LayerId(1), name: "Layer 1".into(), visible: true, opacity: 255 }],
            frames: vec![Frame { id: FrameId(1), duration_ms: 100 }],
            tags: vec![],
            cels: BTreeMap::new(),
            images: BTreeMap::new(),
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

    fn next_image(&self) -> ImageId {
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
