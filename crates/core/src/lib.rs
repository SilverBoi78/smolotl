//! The part of the editor that knows about pixels and nothing about screens.
//!
//! Everything a user does goes through [`Editor`]: pointer gestures through
//! `press`, `drag` and `release`, everything else through [`Command`]. The
//! mouse, shortcuts, tests and any later input device share that one path.

mod adjust;
mod animation;
mod color;
mod composite;
mod document;
mod editor;
mod floating;
mod geometry;
mod image;
mod layers;
mod paint;
mod raster;
mod selection;

pub use adjust::Scope;
pub use animation::{Direction, Tag};
pub use color::{Color, ColorMode, DEFAULT_PALETTE, MAX_PALETTE, Pixel};
pub use composite::{Compositor, Picture, flatten, flatten_pixel};
pub use document::{Document, Frame, FrameId, ImageId, Layer, LayerId, MAX_SIZE, Reference};
pub use editor::{
    BrushShape, Clip, Combine, Command, Editor, FillStyle, Held, MAX_BRUSH, MAX_STAMP, Paint, SelectKind, Settings,
    ShapeKind, Tool, Transform,
};
pub use geometry::{Point, Rect};
pub use image::{Image, TILE};
pub use layers::Blend;
pub use paint::Density;
pub use selection::Selection;
