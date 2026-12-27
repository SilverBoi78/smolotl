use crate::adjust::{Scope, clean_palette};
use crate::animation::Tag;
use crate::color::{Color, ColorMode, DEFAULT_PALETTE, MAX_PALETTE, Pixel};
use crate::composite::flatten_pixel;
use crate::document::{Document, Frame, FrameId, Layer, LayerId, MAX_SIZE};
use crate::floating::Floating;
use crate::geometry::{Point, Rect, pt};
use crate::paint::{self, Density};
use crate::raster;
use crate::selection::Selection;
use std::collections::HashMap;
use std::sync::Arc;

const MAX_UNDO: usize = 1000;
pub const MAX_BRUSH: u32 = 64;
/// Longest side of a brush made from artwork.
pub const MAX_STAMP: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Pencil,
    Eraser,
    Fill,
    Shape,
    Select,
    Picker,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrushShape {
    Round,
    Square,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeKind {
    Line,
    Rectangle,
    Ellipse,
}

/// What the pencil does to the pixels it touches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paint {
    Solid,
    /// Paints only some pixels, in a regular pattern.
    Dither,
    /// Moves each pixel one step lighter or darker within the palette.
    Shade,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillStyle {
    Solid,
    Dither,
    /// From the colour to `Settings::second`, along the dragged line.
    Gradient,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectKind {
    Rectangle,
    /// A freely drawn line.
    Lasso,
    /// All pixels like the one clicked.
    SameColor,
}

/// What a new selection does with the one before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Combine {
    Replace,
    Add,
    Subtract,
}

/// What is held down along with the main button.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    /// Continues from the last stroke, keeps shapes regular, adds to a selection.
    pub shift: bool,
    /// Takes away from a selection.
    pub ctrl: bool,
    /// The right button instead of the left: erases, or shades the other way.
    pub right: bool,
}

impl From<bool> for Held {
    fn from(shift: bool) -> Self {
        Held { shift, ..Held::default() }
    }
}

/// How the tools behave. Not part of the document, so not undone.
#[derive(Clone, Debug)]
pub struct Settings {
    pub color: Color,
    pub size: u32,
    pub brush: BrushShape,
    /// Artwork used as a brush, in place of `size` and `brush`.
    pub stamp: Option<Arc<Clip>>,
    /// Paint the shape of `stamp` in the current colour.
    pub stamp_tinted: bool,
    /// Leave room between stamps, so they do not smear.
    pub stamp_apart: bool,
    pub paint: Paint,
    pub density: Density,
    /// Shade towards light rather than dark.
    pub lighten: bool,
    /// Repeat everything drawn on the other half of the canvas.
    pub mirror_x: bool,
    pub mirror_y: bool,
    pub fill: FillStyle,
    /// End of a gradient. May be clear.
    pub second: Color,
    /// Gradients use in-between colours instead of a dither pattern.
    pub smooth: bool,
    pub select: SelectKind,
    pub combine: Combine,
    /// Drop the extra corner pixels of freehand lines one pixel wide.
    pub pixel_perfect: bool,
    pub shape: ShapeKind,
    pub shape_filled: bool,
    /// Fill or select only the connected area, rather than that colour everywhere.
    pub fill_connected: bool,
    /// Drawing past an edge continues at the opposite one, for repeating art.
    pub wrap: bool,
}

/// Copied pixels. Holds colours, so it can go to any document or program.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub width: usize,
    pub height: usize,
    pub colors: Vec<Color>,
}

/// Everything that is not a pointer gesture.
#[derive(Clone, Debug)]
pub enum Command {
    Undo,
    Redo,
    SelectAll,
    Deselect,
    InvertSelection,
    /// Clears the selected pixels, or the whole layer without a selection.
    Delete,
    Nudge(i32, i32),
    Paste(Clip),
    /// Turns the selection, or the whole layer without one.
    Transform(Transform),
    AddColor(Color),
    RemoveColor(usize),
    SetPalette(Vec<Color>),
    /// Draws a line around what the current layer shows, or along its inner
    /// edge. Only within the selection, if there is one.
    Outline {
        color: Color,
        inside: bool,
        corners: bool,
        /// In all frames of the layer.
        everywhere: bool,
    },
    /// Swaps one exact colour for another in the artwork, and in the palette
    /// too if `palette` is set. A clear `to` erases.
    ReplaceColor {
        from: Color,
        to: Color,
        scope: Scope,
        palette: bool,
    },

    /// New canvas size, with all artwork moved by (`dx`, `dy`).
    ResizeCanvas {
        width: usize,
        height: usize,
        dx: i32,
        dy: i32,
    },
    /// Cuts the canvas down to the selection.
    Crop,
    /// Cuts off empty edges, keeping what any layer or frame shows.
    Trim,
    /// Stretches or shrinks all artwork along with the canvas.
    ScaleArtwork {
        width: usize,
        height: usize,
    },

    /// Adds an empty layer above the current one.
    AddLayer,
    DuplicateLayer,
    /// The last layer stays.
    RemoveLayer,
    /// Moves the current layer to a position, counted from the bottom.
    MoveLayer(usize),
    RenameLayer(String),
    ShowLayer(LayerId, bool),
    SetOpacity(u8),

    /// Adds a frame after the current one, empty or with the same artwork.
    AddFrame {
        copy: bool,
    },
    /// The last frame stays.
    RemoveFrame,
    MoveFrame(usize),
    SetDuration(u32),
    SetAllDurations(u32),
    /// Shows the previous frame's artwork of this layer; edits then change both.
    ShareCel,
    UnshareCel,
    /// Replaces a tag, or adds one.
    SetTag(Option<usize>, Tag),
    RemoveTag(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transform {
    FlipHorizontal,
    FlipVertical,
    /// A quarter turn clockwise.
    Rotate,
}

/// What undo restores.
#[derive(Clone)]
struct State {
    doc: Document,
    /// Names this version of the artwork, for "has it been saved?".
    revision: u64,
    selection: Option<Selection>,
    floating: Option<Floating>,
}

/// Layer and frame being edited.
type Place = (LayerId, FrameId);

/// One entry of the undo or redo list.
struct Step {
    state: State,
    /// Where the change was made, and where it led. Undo and redo go there, so
    /// that the change they make can be seen.
    before: Place,
    after: Place,
}

enum Gesture {
    Freehand(Freehand),
    Shape { start: Point },
    Gradient { start: Point, area: Selection },
    NewSelection { start: Point, moved: bool, old: Option<Selection>, combine: Combine },
    Lasso { path: Vec<Point>, old: Option<Selection>, combine: Combine },
    Move { start: Point, moved: bool, floating: Floating },
    Transform,
    Pick,
}

struct Freehand {
    /// Pixels to set, relative to the pointer.
    brush: Vec<(Point, Pixel)>,
    ink: Ink,
    last: Point,
    /// Where the brush last touched, and how far it must go to touch again.
    touched: Point,
    apart: Option<(i32, i32)>,
    /// Set when drawing pixel-perfect lines: the last two pixels kept.
    trail: Option<(Option<Point>, Point)>,
    /// How often each pixel was drawn, to know when it is safe to take it back.
    drawn: HashMap<Point, u32>,
}

enum Ink {
    Solid,
    Dither(Density),
    /// Shades found so far.
    Shade {
        lighter: bool,
        known: HashMap<Pixel, Pixel>,
    },
}

pub struct Editor {
    pub settings: Settings,
    layer: LayerId,
    frame: FrameId,
    state: State,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// The gesture in progress and the state it started from.
    gesture: Option<(Gesture, State)>,
    /// End of the last freehand stroke, for shift-click lines.
    last_point: Option<Point>,
    /// A slider is being dragged: its changes join the latest undo step.
    live: bool,
    revisions: u64,
}

impl Editor {
    pub fn new(doc: Document) -> Self {
        let color = doc.palette.first().copied().unwrap_or(DEFAULT_PALETTE[0]);
        Editor {
            settings: Settings {
                color,
                size: 1,
                brush: BrushShape::Round,
                pixel_perfect: true,
                shape: ShapeKind::Rectangle,
                shape_filled: false,
                fill_connected: true,
                stamp: None,
                stamp_tinted: false,
                stamp_apart: true,
                paint: Paint::Solid,
                density: Density::Half,
                lighten: false,
                mirror_x: false,
                mirror_y: false,
                fill: FillStyle::Solid,
                second: doc.palette.get(1).copied().unwrap_or(Color::CLEAR),
                smooth: false,
                select: SelectKind::Rectangle,
                combine: Combine::Replace,
                wrap: false,
            },
            layer: doc.layers[0].id,
            frame: doc.frames[0].id,
            state: State { doc, revision: 0, selection: None, floating: None },
            undo: vec![],
            redo: vec![],
            gesture: None,
            last_point: None,
            live: false,
            revisions: 0,
        }
    }

    pub fn doc(&self) -> &Document {
        &self.state.doc
    }

    pub fn layer(&self) -> LayerId {
        self.layer
    }

    pub fn frame(&self) -> FrameId {
        self.frame
    }

    pub fn current_layer(&self) -> &Layer {
        &self.state.doc.layers[self.layer_index()]
    }

    /// Position of the current layer, counted from the bottom.
    pub fn layer_index(&self) -> usize {
        self.state.doc.layers.iter().position(|l| l.id == self.layer).expect("the current layer exists")
    }

    pub fn frame_index(&self) -> usize {
        self.state.doc.frame_index(self.frame).expect("the current frame exists")
    }

    pub fn go_to_layer(&mut self, layer: LayerId) {
        if self.state.doc.layers.iter().any(|l| l.id == layer) {
            self.go_to((layer, self.frame));
        }
    }

    pub fn go_to_frame(&mut self, frame: FrameId) {
        if self.state.doc.frame_index(frame).is_some() {
            self.go_to((self.layer, frame));
        }
    }

    fn go_to(&mut self, place: Place) {
        if place != (self.layer, self.frame) {
            self.release();
            self.drop_floating();
            self.last_point = None;
            (self.layer, self.frame) = place;
        }
    }

    /// The smallest rectangle around the selection.
    pub fn selection(&self) -> Option<Rect> {
        self.state.selection.as_ref().map(|s| s.bounds())
    }

    pub fn selected(&self) -> Option<&Selection> {
        self.state.selection.as_ref()
    }

    /// The line of a lasso being drawn.
    pub fn lasso_path(&self) -> Option<&[Point]> {
        match &self.gesture {
            Some((Gesture::Lasso { path, .. }, _)) => Some(path),
            _ => None,
        }
    }

    /// Changes whenever the artwork does, and returns to its old value on undo.
    pub fn revision(&self) -> u64 {
        self.state.revision
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn is_drawing(&self) -> bool {
        self.gesture.is_some()
    }

    // ---- pointer gestures ----

    pub fn press(&mut self, tool: Tool, at: Point, held: impl Into<Held>) {
        self.release();
        self.live = false;
        let held = held.into();
        let origin = self.state.clone();
        let gesture = match tool {
            Tool::Pencil | Tool::Eraser => {
                self.drop_floating();
                let mut stroke = self.new_stroke(tool, at, held);
                let from = self.last_point.filter(|_| held.shift).unwrap_or(at);
                (stroke.last, stroke.touched) = (from, from);
                self.stamp(&mut stroke, from, &origin);
                stroke.trail = stroke.trail.map(|_| (None, from));
                self.stroke_to(&mut stroke, at, &origin);
                Gesture::Freehand(stroke)
            }
            Tool::Fill => {
                self.drop_floating();
                if self.settings.fill != FillStyle::Gradient {
                    self.fill(at);
                    return self.commit(origin, (self.layer, self.frame));
                }
                let Some(area) = self.fill_area(&[at]) else { return self.commit(origin, (self.layer, self.frame)) };
                self.draw_gradient(at, at, &area, &origin);
                Gesture::Gradient { start: at, area }
            }
            Tool::Shape => {
                self.drop_floating();
                self.draw_shape(at, at, &origin);
                Gesture::Shape { start: at }
            }
            Tool::Select => {
                let combine = match held {
                    Held { ctrl: true, .. } => Combine::Subtract,
                    Held { shift: true, .. } => Combine::Add,
                    _ => self.settings.combine,
                };
                if combine == Combine::Replace && self.state.selection.as_ref().is_some_and(|s| s.contains(at)) {
                    Gesture::Move { start: at, moved: false, floating: self.lift() }
                } else {
                    self.drop_floating();
                    let old = self.state.selection.take().filter(|_| combine != Combine::Replace);
                    match self.settings.select {
                        SelectKind::Rectangle => {
                            self.state.selection = old.clone();
                            Gesture::NewSelection { start: at, moved: false, old, combine }
                        }
                        SelectKind::Lasso => {
                            self.state.selection = old.clone();
                            Gesture::Lasso { path: vec![at], old, combine }
                        }
                        SelectKind::SameColor => {
                            let new = self.same_color(at);
                            self.state.selection = joined(old, new, combine);
                            return self.commit(origin, (self.layer, self.frame));
                        }
                    }
                }
            }
            Tool::Picker => {
                self.pick(at);
                Gesture::Pick
            }
        };
        self.gesture = Some((gesture, origin));
    }

    pub fn drag(&mut self, at: Point, constrain: bool) {
        let Some((mut gesture, origin)) = self.gesture.take() else { return };
        match &mut gesture {
            Gesture::Freehand(stroke) => self.stroke_to(stroke, at, &origin),
            Gesture::Shape { start } => {
                let end = if constrain { self.regular(*start, at) } else { at };
                self.draw_shape(*start, end, &origin);
            }
            Gesture::Gradient { start, area } => self.draw_gradient(*start, at, area, &origin),
            Gesture::NewSelection { start, moved, old, combine } => {
                *moved |= at != *start;
                let new = moved.then(|| Rect::spanning(*start, at)).and_then(|r| r.intersect(self.state.doc.bounds()));
                self.state.selection = joined(old.clone(), new.map(Selection::from), *combine);
            }
            Gesture::Lasso { path, .. } => {
                if path.last() != Some(&at) {
                    path.push(at);
                }
            }
            Gesture::Move { start, moved, floating } => {
                *moved |= at != *start;
                if *moved {
                    let frame = floating.frame.moved(at.x - start.x, at.y - start.y);
                    self.place(floating.placed(frame, floating.angle));
                }
            }
            Gesture::Transform => {}
            Gesture::Pick => self.pick(at),
        }
        self.gesture = Some((gesture, origin));
    }

    pub fn release(&mut self) {
        let Some((gesture, origin)) = self.gesture.take() else { return };
        match gesture {
            Gesture::Freehand(stroke) => self.last_point = Some(stroke.last),
            Gesture::Lasso { path, old, combine } => {
                let new = Selection::lasso(&path, self.state.doc.bounds()).filter(|_| path.len() > 1);
                self.state.selection = joined(old, new, combine);
            }
            // A click inside a selection by colour asks for another colour.
            Gesture::Move { start, moved: false, .. } if self.settings.select == SelectKind::SameColor => {
                self.drop_floating();
                self.state.selection = self.same_color(start);
            }
            _ => {}
        }
        self.commit(origin, (self.layer, self.frame));
    }

    /// Starts stretching or turning the selection. `set_transform` follows,
    /// then `release`. Returns where it is now, and its angle in radians.
    pub fn begin_transform(&mut self, turning: bool) -> Option<(Rect, f32)> {
        self.release();
        self.live = false;
        self.state.selection.as_ref()?;
        let origin = self.state.clone();
        let mut floating = self.lift();
        // Stretching something that was turned would slant it.
        if !turning && floating.angle != 0.0 {
            floating = floating.baked();
        }
        let start = (floating.frame, floating.angle);
        self.state.floating = Some(floating);
        self.gesture = Some((Gesture::Transform, origin));
        Some(start)
    }

    /// `frame` is where the selection would be without the turn, which is
    /// about the middle.
    pub fn set_transform(&mut self, frame: Rect, angle: f32) {
        let size = 1..=MAX_SIZE as i32;
        if let (Some((Gesture::Transform, _)), Some(f)) = (&self.gesture, &self.state.floating)
            && size.contains(&frame.w)
            && size.contains(&frame.h)
        {
            let full_turn = std::f32::consts::TAU;
            self.place(f.placed(frame, angle.rem_euclid(full_turn)));
        }
    }

    /// Makes the selected pixels the brush. False if nothing is drawn there,
    /// or it is too large.
    pub fn take_brush(&mut self) -> bool {
        if self.state.selection.is_none() {
            return false;
        }
        let clip = self.copy();
        let fits = clip.width.max(clip.height) <= MAX_STAMP && clip.colors.iter().any(|c| c.a != 0);
        if fits {
            self.settings.stamp = Some(Arc::new(clip));
        }
        fits
    }

    /// Abandons the gesture in progress.
    pub fn cancel(&mut self) {
        if let Some((_, origin)) = self.gesture.take() {
            self.state = origin;
        }
    }

    // ---- commands ----

    /// Like `run`, for a slider that is being dragged: all calls until
    /// `end_live` are undone together.
    pub fn run_live(&mut self, command: Command) {
        let steps = self.undo.len();
        let joined = std::mem::take(&mut self.live);
        self.run(command);
        if joined && self.undo.len() > steps {
            self.undo.pop();
        }
        self.live = joined || self.undo.len() > steps;
    }

    pub fn end_live(&mut self) {
        self.live = false;
    }

    pub fn run(&mut self, command: Command) {
        self.release();
        self.live = false;
        let place = (self.layer, self.frame);
        let origin = self.state.clone();
        match command {
            Command::Undo => return self.step_history(true),
            Command::Redo => return self.step_history(false),
            Command::SelectAll => {
                self.drop_floating();
                self.state.selection = Some(self.state.doc.bounds().into());
            }
            Command::Deselect => {
                self.drop_floating();
                self.state.selection = None;
            }
            Command::InvertSelection => {
                self.drop_floating();
                let old = self.state.selection.take();
                let canvas = self.state.doc.bounds();
                self.state.selection = Selection::from_fn(canvas, |p| !old.as_ref().is_some_and(|s| s.contains(p)));
            }
            Command::Outline { color, inside, corners, everywhere } => {
                self.drop_floating();
                self.outline(color, inside, corners, everywhere);
            }
            Command::Delete => match self.state.floating.take() {
                Some(f) => {
                    self.state.doc = (*f.base).clone();
                    self.state.selection = None;
                }
                None => {
                    for p in self.selected_area().points() {
                        self.plot(p, Pixel::CLEAR);
                    }
                }
            },
            Command::Nudge(dx, dy) => {
                if self.state.selection.is_some() {
                    let floating = self.lift();
                    self.place(floating.placed(floating.frame.moved(dx, dy), floating.angle));
                }
            }
            Command::Paste(clip) => self.paste(&clip),
            Command::AddColor(c) => {
                let palette = &mut self.state.doc.palette;
                if palette.len() < MAX_PALETTE && !palette.contains(&c) {
                    palette.push(c);
                }
            }
            Command::RemoveColor(i) => {
                // In indexed art this would renumber pixels, which nothing needs yet.
                let doc = &mut self.state.doc;
                if doc.mode == ColorMode::Rgba && i < doc.palette.len() {
                    doc.palette.remove(i);
                }
            }
            Command::SetPalette(colors) => self.state.doc.palette = clean_palette(colors),
            Command::Transform(t) => self.transform(t),
            Command::ReplaceColor { from, to, scope, palette } => {
                self.drop_floating();
                let doc = &mut self.state.doc;
                doc.replace_color(from, to, scope, place);
                if palette && doc.mode == ColorMode::Rgba {
                    let new = doc.palette.iter().map(|&c| if c == from { to } else { c });
                    doc.palette = clean_palette(new.collect());
                }
            }
            Command::ResizeCanvas { width, height, dx, dy } => {
                self.drop_floating();
                self.state.doc.resize_canvas(width, height, dx, dy);
                self.after_resize(&origin);
            }
            Command::Crop | Command::Trim => {
                self.drop_floating();
                let trim = matches!(command, Command::Trim);
                let area = if trim { self.state.doc.drawn_area() } else { self.selection() };
                if let Some(r) = area {
                    self.state.doc.resize_canvas(r.w as usize, r.h as usize, -r.x, -r.y);
                    self.after_resize(&origin);
                }
            }
            Command::ScaleArtwork { width, height } => {
                self.drop_floating();
                self.state.doc.scale(width, height);
                self.after_resize(&origin);
            }
            other => {
                self.drop_floating();
                self.arrange(other);
            }
        }
        self.commit(origin, place);
    }

    /// Points remembered from before a size change no longer mean the same place.
    fn after_resize(&mut self, origin: &State) {
        if self.state.doc != origin.doc {
            self.state.selection = None;
            self.last_point = None;
        }
    }

    /// Commands that change layers, frames and tags rather than pixels.
    fn arrange(&mut self, command: Command) {
        let (l, f) = (self.layer_index(), self.frame_index());
        let (layer, frame) = (self.layer, self.frame);
        let doc = &mut self.state.doc;
        match command {
            Command::AddLayer | Command::DuplicateLayer => {
                let id = LayerId(doc.layers.iter().map(|l| l.id.0).max().unwrap_or(0) + 1);
                let new = if matches!(command, Command::DuplicateLayer) {
                    for f in doc.frames.clone() {
                        doc.copy_cel((layer, f.id), (id, f.id));
                    }
                    Layer { id, name: format!("{} copy", doc.layers[l].name), ..doc.layers[l].clone() }
                } else {
                    Layer { id, name: format!("Layer {}", id.0), visible: true, opacity: 255 }
                };
                doc.layers.insert(l + 1, new);
                self.layer = id;
            }
            Command::RemoveLayer if doc.layers.len() > 1 => {
                doc.layers.remove(l);
                self.layer = doc.layers[l.saturating_sub(1)].id;
                doc.tidy();
            }
            Command::MoveLayer(to) => {
                let moved = doc.layers.remove(l);
                doc.layers.insert(to.min(doc.layers.len()), moved);
            }
            Command::RenameLayer(name) => doc.layers[l].name = name,
            Command::ShowLayer(id, visible) => {
                doc.layers.iter_mut().filter(|l| l.id == id).for_each(|l| l.visible = visible);
            }
            Command::SetOpacity(opacity) => doc.layers[l].opacity = opacity,

            Command::AddFrame { copy } => {
                let id = FrameId(doc.frames.iter().map(|f| f.id.0).max().unwrap_or(0) + 1);
                if copy {
                    for l in doc.layers.clone() {
                        doc.copy_cel((l.id, frame), (l.id, id));
                    }
                }
                // A tag that ends here grows, so drawing on in `walk` stays in `walk`.
                for i in 0..doc.tags.len() {
                    let (a, b) = doc.tag_range(&doc.tags[i]);
                    if b == f && a < b {
                        (doc.tags[i].from, doc.tags[i].to) = (doc.frames[a].id, id);
                    }
                }
                doc.frames.insert(f + 1, Frame { id, ..doc.frames[f].clone() });
                self.frame = id;
            }
            Command::RemoveFrame if doc.frames.len() > 1 => {
                let ranges: Vec<_> = doc.tags.iter().map(|t| doc.tag_range(t)).collect();
                let old = doc.frames.clone();
                doc.frames.remove(f);
                let mut kept = vec![];
                for (mut tag, (mut a, mut b)) in std::mem::take(&mut doc.tags).into_iter().zip(ranges) {
                    if a == f && b == f {
                        continue;
                    }
                    if a == f {
                        a += 1;
                    } else if b == f {
                        b -= 1;
                    }
                    (tag.from, tag.to) = (old[a].id, old[b].id);
                    kept.push(tag);
                }
                doc.tags = kept;
                self.frame = doc.frames[f.min(doc.frames.len() - 1)].id;
                doc.tidy();
            }
            Command::MoveFrame(to) => {
                let moved = doc.frames.remove(f);
                doc.frames.insert(to.min(doc.frames.len()), moved);
            }
            Command::SetDuration(ms) => doc.frames[f].duration_ms = ms.max(1),
            Command::SetAllDurations(ms) => doc.frames.iter_mut().for_each(|f| f.duration_ms = ms.max(1)),
            Command::ShareCel if f > 0 => {
                match doc.cels.get(&(layer, doc.frames[f - 1].id)).copied() {
                    Some(image) => doc.cels.insert((layer, frame), image),
                    // Nothing to show there, but later drawings should appear in both.
                    None => {
                        let previous = doc.frames[f - 1].id;
                        doc.image_mut(layer, previous);
                        doc.cels.insert((layer, frame), doc.cels[&(layer, previous)])
                    }
                };
                doc.tidy();
            }
            Command::UnshareCel if doc.is_shared(layer, frame) => doc.copy_cel((layer, frame), (layer, frame)),
            Command::SetTag(i, tag) => match i.and_then(|i| doc.tags.get_mut(i)) {
                Some(old) => *old = tag,
                None => doc.tags.push(tag),
            },
            Command::RemoveTag(i) if i < doc.tags.len() => {
                doc.tags.remove(i);
            }
            _ => {}
        }
    }

    /// The selected pixels, or the whole layer without a selection.
    pub fn copy(&self) -> Clip {
        let doc = &self.state.doc;
        let decode = |p: Pixel| p.decode(doc.mode, &doc.palette);
        let area = self.selected_area();
        let colors = match &self.state.floating {
            Some(f) => f.shown.pixels.iter().map(|&p| decode(p)).collect(),
            None => {
                let image = doc.image(self.layer, self.frame);
                let chosen = |p: &Point| self.state.selection.as_ref().is_none_or(|s| s.contains(*p));
                let decode = |p: Point| image.map_or(Color::CLEAR, |i| decode(i.get(p)));
                area.points().map(|p| if chosen(&p) { decode(p) } else { Color::CLEAR }).collect()
            }
        };
        Clip { width: area.w as usize, height: area.h as usize, colors }
    }

    fn step_history(&mut self, back: bool) {
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        if let Some(mut step) = from.pop() {
            std::mem::swap(&mut self.state, &mut step.state);
            (self.layer, self.frame) = if back { step.before } else { step.after };
            to.push(step);
            self.last_point = None;
        }
    }

    /// Records an undo step if anything is different from `origin`.
    fn commit(&mut self, origin: State, before: Place) {
        let changed = self.state.doc != origin.doc;
        if !changed && self.state.selection == origin.selection {
            return;
        }
        if changed {
            self.revisions += 1;
            self.state.revision = self.revisions;
        }
        if self.undo.len() == MAX_UNDO {
            self.undo.remove(0);
        }
        self.undo.push(Step { state: origin, before, after: (self.layer, self.frame) });
        self.redo.clear();
    }

    // ---- drawing ----

    fn encode(&self, color: Color) -> Pixel {
        Pixel::encode(color, self.state.doc.mode, &self.state.doc.palette)
    }

    /// Brings a point past the edge back in at the opposite one, if that is on.
    fn wrapped(&self, p: Point) -> Point {
        let doc = &self.state.doc;
        if self.settings.wrap { pt(p.x.rem_euclid(doc.width as i32), p.y.rem_euclid(doc.height as i32)) } else { p }
    }

    /// The point and its mirror images, as far as mirroring is on.
    fn mirrored(&self, p: Point) -> impl Iterator<Item = Point> + use<> {
        let (doc, s) = (&self.state.doc, &self.settings);
        let (x, y) = (doc.width as i32 - 1 - p.x, doc.height as i32 - 1 - p.y);
        let all = [
            Some(p),
            s.mirror_x.then_some(pt(x, p.y)),
            s.mirror_y.then_some(pt(p.x, y)),
            (s.mirror_x && s.mirror_y).then_some(pt(x, y)),
        ];
        all.into_iter().flatten()
    }

    /// Changes one pixel of the current layer, if the selection allows it.
    fn plot(&mut self, p: Point, value: Pixel) {
        let p = self.wrapped(p);
        let doc = &self.state.doc;
        // Clearing an empty cel must not create an image, or it would count as a change.
        let pointless = value == Pixel::CLEAR && doc.image(self.layer, self.frame).is_none();
        if !pointless && doc.contains(p) && self.state.selection.as_ref().is_none_or(|s| s.contains(p)) {
            self.state.doc.image_mut(self.layer, self.frame).set(p, value);
        }
    }

    fn plot_mirrored(&mut self, p: Point, value: Pixel) {
        self.mirrored(p).for_each(|p| self.plot(p, value));
    }

    fn new_stroke(&self, tool: Tool, at: Point, held: Held) -> Freehand {
        let s = &self.settings;
        let shading = tool == Tool::Pencil && s.paint == Paint::Shade;
        let erasing = tool == Tool::Eraser || (held.right && !shading);
        let ink = match s.paint {
            _ if erasing => Ink::Solid,
            Paint::Solid => Ink::Solid,
            Paint::Dither => Ink::Dither(s.density),
            Paint::Shade => Ink::Shade { lighter: s.lighten != held.right, known: HashMap::new() },
        };
        let own = self.encode(s.color);
        let pixel = |c: Color| {
            if erasing {
                Pixel::CLEAR
            } else if s.stamp_tinted {
                own
            } else {
                self.encode(c)
            }
        };
        let mut apart = None;
        let brush = match &s.stamp {
            Some(clip) => {
                let (w, h) = (clip.width as i32, clip.height as i32);
                apart = (s.stamp_apart && !erasing && !shading).then_some((w, h));
                let area = Rect::new(-((w - 1) / 2), -((h - 1) / 2), w, h);
                area.points().zip(&clip.colors).filter(|(_, c)| c.a != 0).map(|(p, &c)| (p, pixel(c))).collect()
            }
            None => {
                let value = if erasing { Pixel::CLEAR } else { own };
                raster::brush(s.size, s.brush).into_iter().map(|p| (p, value)).collect()
            }
        };
        let fine = s.stamp.is_none() && s.size == 1 && s.pixel_perfect;
        Freehand { brush, ink, last: at, touched: at, apart, trail: fine.then_some((None, at)), drawn: HashMap::new() }
    }

    fn stamp(&mut self, stroke: &mut Freehand, at: Point, origin: &State) {
        for i in 0..stroke.brush.len() {
            let (offset, value) = stroke.brush[i];
            for p in self.mirrored(pt(at.x + offset.x, at.y + offset.y)) {
                let p = self.wrapped(p);
                let value = match &mut stroke.ink {
                    Ink::Solid => value,
                    Ink::Dither(density) if density.paints(p) => value,
                    Ink::Dither(_) => continue,
                    Ink::Shade { lighter, known } => {
                        // From the picture before the stroke, so crossing a place twice counts once.
                        let doc = &origin.doc;
                        let old = doc.image(self.layer, self.frame).map_or(Pixel::CLEAR, |i| i.get(p));
                        if old == Pixel::CLEAR {
                            continue;
                        }
                        *known.entry(old).or_insert_with(|| {
                            let color = old.decode(doc.mode, &doc.palette);
                            let new = paint::shade(color, &doc.palette, *lighter);
                            new.map_or(old, |c| Pixel::encode(c, doc.mode, &doc.palette))
                        })
                    }
                };
                self.plot(p, value);
            }
        }
        if stroke.trail.is_some() {
            for p in self.mirrored(at) {
                *stroke.drawn.entry(self.wrapped(p)).or_default() += 1;
            }
        }
    }

    fn stroke_to(&mut self, stroke: &mut Freehand, to: Point, origin: &State) {
        for p in raster::line(stroke.last, to).into_iter().skip(1) {
            if let Some((w, h)) = stroke.apart {
                if (p.x - stroke.touched.x).abs() < w && (p.y - stroke.touched.y).abs() < h {
                    continue;
                }
                stroke.touched = p;
            }
            self.stamp(stroke, p, origin);
            let Some((before, middle)) = stroke.trail else { continue };
            let corner = before.is_some_and(|b| {
                (b.x == middle.x || b.y == middle.y) && (p.x == middle.x || p.y == middle.y) && b.x != p.x && b.y != p.y
            });
            if corner {
                for middle in self.mirrored(middle) {
                    let middle = self.wrapped(middle);
                    let count = stroke.drawn.entry(middle).or_default();
                    *count = count.saturating_sub(1);
                    if *count == 0 {
                        let old = origin.doc.image(self.layer, self.frame).map_or(Pixel::CLEAR, |i| i.get(middle));
                        self.plot(middle, old);
                    }
                }
                stroke.trail = Some((before, p));
            } else {
                stroke.trail = Some((Some(middle), p));
            }
        }
        stroke.last = to;
    }

    /// Redraws from the state before the gesture, so the preview never piles up.
    fn draw_shape(&mut self, a: Point, b: Point, origin: &State) {
        self.state.doc = origin.doc.clone();
        let pixel = self.encode(self.settings.color);
        let area = Rect::spanning(a, b);
        let outline = match self.settings.shape {
            ShapeKind::Line => raster::line(a, b),
            ShapeKind::Rectangle => raster::rect_outline(area),
            ShapeKind::Ellipse => raster::ellipse_outline(area),
        };
        if self.settings.shape_filled && self.settings.shape != ShapeKind::Line {
            for p in raster::fill_outline(&outline) {
                self.plot_mirrored(p, pixel);
            }
        } else {
            let brush = raster::brush(self.settings.size, self.settings.brush);
            for p in outline {
                for o in &brush {
                    self.plot_mirrored(pt(p.x + o.x, p.y + o.y), pixel);
                }
            }
        }
    }

    /// Bends `to` so that lines run at 45° steps, and boxes are square.
    fn regular(&self, from: Point, to: Point) -> Point {
        let (dx, dy) = (to.x - from.x, to.y - from.y);
        let long = dx.abs().max(dy.abs());
        if self.settings.shape == ShapeKind::Line {
            if dx.abs() > 2 * dy.abs() {
                return pt(to.x, from.y);
            }
            if dy.abs() > 2 * dx.abs() {
                return pt(from.x, to.y);
            }
        }
        let sign = |v: i32| if v < 0 { -1 } else { 1 };
        pt(from.x + long * sign(dx), from.y + long * sign(dy))
    }

    /// What a fill at any of these points covers.
    fn fill_area(&self, starts: &[Point]) -> Option<Selection> {
        let doc = &self.state.doc;
        let canvas = doc.bounds();
        let allowed = |p: Point| self.state.selection.as_ref().is_none_or(|s| s.contains(p));
        let image = doc.image(self.layer, self.frame).map(|i| &**i);
        let mut found: Vec<Vec<bool>> = vec![];
        for start in starts {
            let start = self.wrapped(*start);
            let index = (start.y * canvas.w + start.x) as usize;
            if canvas.contains(start) && allowed(start) && !found.iter().any(|f| f[index]) {
                let (connected, wrap) = (self.settings.fill_connected, self.settings.wrap);
                found.push(paint::same_value(image, canvas, allowed, start, connected, wrap));
            }
        }
        Selection::from_fn(canvas, |p| found.iter().any(|f| f[(p.y * canvas.w + p.x) as usize]))
    }

    fn fill(&mut self, at: Point) {
        let starts: Vec<Point> = self.mirrored(at).collect();
        let Some(area) = self.fill_area(&starts) else { return };
        let new = self.encode(self.settings.color);
        let dither = (self.settings.fill == FillStyle::Dither).then_some(self.settings.density);
        let image = self.state.doc.image_mut(self.layer, self.frame);
        area.points().filter(|&p| dither.is_none_or(|d| d.paints(p))).for_each(|p| image.set(p, new));
    }

    fn draw_gradient(&mut self, start: Point, end: Point, area: &Selection, origin: &State) {
        self.state.doc = origin.doc.clone();
        let doc = &mut self.state.doc;
        let (mode, palette) = (doc.mode, doc.palette.clone());
        let colors = [self.settings.color, self.settings.second];
        let image = doc.image_mut(self.layer, self.frame);
        for p in area.points() {
            if let Some(c) = paint::gradient(p, start, end, colors, self.settings.smooth) {
                image.set(p, Pixel::encode(c, mode, &palette));
            }
        }
    }

    fn same_color(&self, at: Point) -> Option<Selection> {
        let doc = &self.state.doc;
        let at = self.wrapped(at);
        if !doc.contains(at) {
            return None;
        }
        let image = doc.image(self.layer, self.frame).map(|i| &**i);
        let found = paint::same_value(image, doc.bounds(), |_| true, at, self.settings.fill_connected, false);
        Selection::from_fn(doc.bounds(), |p| found[(p.y * doc.width as i32 + p.x) as usize])
    }

    fn outline(&mut self, color: Color, inside: bool, corners: bool, everywhere: bool) {
        let pixel = self.encode(color);
        let doc = &mut self.state.doc;
        let near: Vec<(i32, i32)> = (-1..=1)
            .flat_map(|y| (-1..=1).map(move |x| (x, y)))
            .filter(|&(x, y)| (x, y) != (0, 0) && (corners || x == 0 || y == 0))
            .collect();
        // Frames that share a drawing get one outline, not several.
        let cels = doc.cels.iter().filter(|((l, f), _)| *l == self.layer && (everywhere || *f == self.frame));
        let images: std::collections::BTreeSet<_> = cels.map(|(_, &id)| id).collect();
        for id in images {
            let image = doc.images.get_mut(&id).expect("cels name existing images");
            let mut line = vec![];
            image.for_each_drawn(|p, _| {
                let around = near.iter().map(|(x, y)| pt(p.x + x, p.y + y)).filter(|&n| image.get(n) == Pixel::CLEAR);
                if !inside {
                    line.extend(around);
                } else if around.count() > 0 {
                    line.push(p);
                }
            });
            line.retain(|&p| self.state.selection.as_ref().is_none_or(|s| s.contains(p)));
            if !line.is_empty() {
                let image = Arc::make_mut(image);
                line.into_iter().for_each(|p| image.set(p, pixel));
            }
        }
    }

    fn pick(&mut self, at: Point) {
        let c = flatten_pixel(&self.state.doc, self.frame, self.wrapped(at));
        if c.a != 0 {
            self.settings.color = c;
        }
    }

    // ---- selection ----

    /// The box around the selection, or the whole canvas without one.
    fn selected_area(&self) -> Rect {
        self.selection().unwrap_or(self.state.doc.bounds())
    }

    /// The part of the selection that is on the canvas.
    fn canvas_selection(&self) -> Option<Rect> {
        self.selected_area().intersect(self.state.doc.bounds())
    }

    /// Leaves moved pixels where they are.
    fn drop_floating(&mut self) {
        if self.state.floating.take().is_some() {
            let canvas = self.state.doc.bounds();
            self.state.selection = self.state.selection.take().and_then(|s| s.clipped(canvas));
        }
    }

    /// Takes the selected pixels off the layer, unless they already are.
    fn lift(&self) -> Floating {
        if let Some(floating) = &self.state.floating {
            return floating.clone();
        }
        let doc = &self.state.doc;
        let area = self.state.selection.clone().unwrap_or(doc.bounds().into());
        let image = doc.image(self.layer, self.frame);
        let value = |p: Point| image.filter(|_| area.contains(p)).map_or(Pixel::CLEAR, |i| i.get(p));
        let pixels = area.bounds().points().map(value).collect();
        let mut base = doc.clone();
        if image.is_some() {
            let under = base.image_mut(self.layer, self.frame);
            area.points().for_each(|p| under.set(p, Pixel::CLEAR));
        }
        Floating::new(Arc::new(base), area, pixels)
    }

    fn transform(&mut self, transform: Transform) {
        let whole_layer = self.state.selection.is_none();
        let old = self.lift();
        let shown = &old.shown;
        let area = shown.area.bounds();
        let (w, h) = (area.w, area.h);
        let (new_w, new_h) = if transform == Transform::Rotate { (h, w) } else { (w, h) };
        let source = |p: Point| {
            let (x, y) = match transform {
                Transform::FlipHorizontal => (w - 1 - p.x, p.y),
                Transform::FlipVertical => (p.x, h - 1 - p.y),
                Transform::Rotate => (p.y, h - 1 - p.x),
            };
            (y * w + x) as usize
        };
        let places = || Rect::new(0, 0, new_w, new_h).points().map(source);
        let pixels = places().map(|i| shown.pixels[i]).collect();
        let mask = shown.area.mask().map(|m| places().map(|i| m[i]).collect());
        // Turns about the middle. Rounding the same way for both shapes brings
        // four quarter turns back to where they started.
        let to = Rect::new(
            area.x + w.div_euclid(2) - new_w.div_euclid(2),
            area.y + h.div_euclid(2) - new_h.div_euclid(2),
            new_w,
            new_h,
        );
        self.place(Floating::new(old.base.clone(), Selection::new(to, mask), pixels));
        if whole_layer {
            (self.state.floating, self.state.selection) = (None, None);
        }
    }

    fn place(&mut self, floating: Floating) {
        self.state.doc = (*floating.base).clone();
        let shown = &floating.shown;
        for (to, &p) in shown.area.bounds().points().zip(&shown.pixels).filter(|(_, p)| **p != Pixel::CLEAR) {
            if self.state.doc.contains(to) {
                self.state.doc.image_mut(self.layer, self.frame).set(to, p);
            }
        }
        self.state.selection = Some(shown.area.clone());
        self.state.floating = Some(floating);
    }

    /// Pastes over the selection if there is one, otherwise in the middle.
    fn paste(&mut self, clip: &Clip) {
        if clip.colors.is_empty() || clip.colors.len() != clip.width * clip.height {
            return;
        }
        let (w, h) = (clip.width as i32, clip.height as i32);
        let area = self.canvas_selection().unwrap_or(self.selected_area());
        self.drop_floating();
        // Big clips start at the corner, so nothing is cut off on both sides.
        let at = Rect::new(area.x + ((area.w - w) / 2).max(0), area.y + ((area.h - h) / 2).max(0), w, h);
        let pixels = clip.colors.iter().map(|&c| self.encode(c)).collect();
        self.place(Floating::new(Arc::new(self.state.doc.clone()), at.into(), pixels));
    }
}

fn joined(old: Option<Selection>, new: Option<Selection>, combine: Combine) -> Option<Selection> {
    match (combine, old, new) {
        (Combine::Replace, _, new) => new,
        (Combine::Add, Some(old), Some(new)) => old.combined(&new, true),
        (Combine::Add, old, new) => old.or(new),
        (Combine::Subtract, Some(old), Some(new)) => old.combined(&new, false),
        (Combine::Subtract, old, _) => old,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::composite::flatten;

    const RED: Color = Color::rgb(255, 0, 0);
    const BLUE: Color = Color::rgb(0, 0, 255);

    fn editor(w: usize, h: usize) -> Editor {
        let mut e = Editor::new(Document::new(w, h));
        e.settings.color = RED;
        e
    }

    fn stroke(e: &mut Editor, tool: Tool, points: &[(i32, i32)]) {
        e.press(tool, pt(points[0].0, points[0].1), false);
        points[1..].iter().for_each(|p| e.drag(pt(p.0, p.1), false));
        e.release();
    }

    /// `R` red, `B` blue, `?` other, `.` clear.
    fn show(e: &Editor) -> String {
        let colors = flatten(e.doc(), e.frame());
        let rows = colors.chunks(e.doc().width).map(|row| {
            row.iter()
                .map(|&c| {
                    if c == RED {
                        'R'
                    } else if c == BLUE {
                        'B'
                    } else if c.a == 0 {
                        '.'
                    } else {
                        '?'
                    }
                })
                .collect::<String>()
        });
        rows.collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn pixel_perfect_removes_corners() {
        let steps = [(0, 0), (1, 0), (1, 1), (2, 1), (2, 2)];
        let mut e = editor(3, 3);
        stroke(&mut e, Tool::Pencil, &steps);
        assert_eq!(show(&e), "R..\n.R.\n..R");
        e.run(Command::Undo);
        e.settings.pixel_perfect = false;
        stroke(&mut e, Tool::Pencil, &steps);
        assert_eq!(show(&e), "RR.\n.RR\n..R");
    }

    #[test]
    fn pixel_perfect_restores_what_was_underneath() {
        let mut e = editor(3, 2);
        stroke(&mut e, Tool::Pencil, &[(1, 0)]);
        e.settings.color = BLUE;
        stroke(&mut e, Tool::Pencil, &[(0, 0), (1, 0), (1, 1)]);
        assert_eq!(show(&e), "BR.\n.B.");
    }

    #[test]
    fn shift_click_continues_the_line() {
        let mut e = editor(5, 1);
        stroke(&mut e, Tool::Pencil, &[(0, 0)]);
        e.press(Tool::Pencil, pt(4, 0), true);
        e.release();
        assert_eq!(show(&e), "RRRRR");
    }

    #[test]
    fn fill_stops_at_walls_and_selection() {
        let mut e = editor(5, 5);
        e.settings.shape = ShapeKind::Rectangle;
        stroke(&mut e, Tool::Shape, &[(1, 1), (3, 3)]);
        e.settings.color = BLUE;
        stroke(&mut e, Tool::Fill, &[(2, 2)]);
        assert_eq!(show(&e), ".....\n.RRR.\n.RBR.\n.RRR.\n.....");
        stroke(&mut e, Tool::Select, &[(0, 0), (4, 0)]);
        stroke(&mut e, Tool::Fill, &[(0, 0)]);
        assert_eq!(show(&e), "BBBBB\n.RRR.\n.RBR.\n.RRR.\n.....");
        e.run(Command::Deselect);
        e.settings.fill_connected = false;
        stroke(&mut e, Tool::Fill, &[(1, 1)]);
        assert_eq!(show(&e), "BBBBB\n.BBB.\n.BBB.\n.BBB.\n.....");
        let before = e.revision();
        stroke(&mut e, Tool::Fill, &[(9, 9)]);
        stroke(&mut e, Tool::Fill, &[(1, 1)]);
        assert_eq!(e.revision(), before, "filling outside or with the same colour is not a change");
    }

    #[test]
    fn shapes_preview_without_piling_up() {
        let mut e = editor(6, 5);
        e.settings.shape = ShapeKind::Rectangle;
        e.press(Tool::Shape, pt(0, 0), false);
        e.drag(pt(5, 4), false);
        e.drag(pt(3, 1), true);
        e.release();
        assert_eq!(show(&e), "RRRR..\nR..R..\nR..R..\nRRRR..\n......");
        e.run(Command::Undo);
        e.settings.shape_filled = true;
        e.settings.shape = ShapeKind::Ellipse;
        stroke(&mut e, Tool::Shape, &[(1, 0), (4, 3)]);
        assert_eq!(show(&e), "..RR..\n.RRRR.\n.RRRR.\n..RR..\n......");
    }

    #[test]
    fn moving_a_selection_keeps_what_is_under_it() {
        let mut e = editor(5, 1);
        stroke(&mut e, Tool::Pencil, &[(0, 0)]);
        e.settings.color = BLUE;
        stroke(&mut e, Tool::Pencil, &[(2, 0)]);
        stroke(&mut e, Tool::Select, &[(0, 0), (-1, 0), (0, 0)]);
        stroke(&mut e, Tool::Select, &[(0, 0), (2, 0)]);
        assert_eq!(show(&e), "..R..");
        stroke(&mut e, Tool::Select, &[(2, 0), (4, 0)]);
        assert_eq!(show(&e), "..B.R");
        e.run(Command::Undo);
        assert_eq!(show(&e), "..R..");
        e.run(Command::Nudge(1, 0));
        assert_eq!(show(&e), "..BR.", "still floating after undo");
        e.run(Command::Delete);
        assert_eq!(show(&e), "..B..");
        assert_eq!(e.selection(), None);
    }

    #[test]
    fn selection_can_leave_the_canvas_and_return() {
        let mut e = editor(4, 1);
        stroke(&mut e, Tool::Pencil, &[(0, 0), (1, 0)]);
        stroke(&mut e, Tool::Select, &[(0, 0), (1, 0)]);
        e.run(Command::Nudge(-1, 0));
        assert_eq!(show(&e), "R...");
        e.run(Command::Nudge(-5, 0));
        assert_eq!(show(&e), "....");
        e.run(Command::Nudge(8, 0));
        assert_eq!(show(&e), "..RR");
        e.run(Command::Nudge(9, 0));
        e.run(Command::Deselect);
        assert_eq!((show(&e).as_str(), e.selection()), ("....", None));
    }

    #[test]
    fn copy_paste_between_documents() {
        let mut e = editor(3, 1);
        stroke(&mut e, Tool::Pencil, &[(0, 0)]);
        stroke(&mut e, Tool::Select, &[(0, 0), (1, 0)]);
        let clip = e.copy();
        assert_eq!(clip.colors, [RED, Color::CLEAR]);
        let mut other = editor(6, 1);
        other.run(Command::Paste(clip.clone()));
        assert_eq!(show(&other), "..R...");
        other.run(Command::Nudge(1, 0));
        assert_eq!(show(&other), "...R..");
        // A clip larger than the canvas survives being moved around.
        let mut tiny = editor(1, 1);
        tiny.run(Command::Paste(clip));
        assert_eq!(show(&tiny), "R");
        tiny.run(Command::Paste(Clip { width: 9, height: 9, colors: vec![] }));
        assert_eq!(show(&tiny), "R");
    }

    #[test]
    fn click_without_dragging_deselects() {
        let mut e = editor(4, 4);
        e.run(Command::SelectAll);
        stroke(&mut e, Tool::Select, &[(0, 0), (1, 1)]);
        stroke(&mut e, Tool::Select, &[(0, 0)]);
        assert_eq!(e.selection(), None);
    }

    #[test]
    fn cancel_leaves_no_trace() {
        let mut e = editor(4, 4);
        e.press(Tool::Pencil, pt(0, 0), false);
        e.drag(pt(3, 3), false);
        e.cancel();
        assert_eq!((show(&e), e.can_undo(), e.revision()), (show(&editor(4, 4)), false, 0));
    }

    #[test]
    fn edits_that_change_nothing_leave_the_file_unchanged() {
        let mut e = editor(4, 4);
        stroke(&mut e, Tool::Eraser, &[(0, 0), (3, 3)]);
        stroke(&mut e, Tool::Pencil, &[(9, 9)]);
        e.run(Command::Delete);
        assert!(!e.can_undo());
        e.run(Command::SelectAll);
        e.run(Command::Nudge(1, 0));
        assert_eq!(e.revision(), 0);
    }

    #[test]
    fn indexed_documents_draw_with_every_tool() {
        let mut doc = Document::new(4, 4);
        doc.mode = ColorMode::Indexed;
        doc.palette = vec![RED, BLUE];
        let mut e = Editor::new(doc);
        stroke(&mut e, Tool::Fill, &[(0, 0)]);
        e.settings.color = BLUE;
        stroke(&mut e, Tool::Pencil, &[(0, 0), (3, 0)]);
        assert_eq!(show(&e), "BBBB\nRRRR\nRRRR\nRRRR");
        stroke(&mut e, Tool::Picker, &[(0, 3)]);
        assert_eq!(e.settings.color, RED);
    }

    #[test]
    fn flips_and_turns() {
        let mut e = editor(4, 3);
        stroke(&mut e, Tool::Pencil, &[(0, 0), (1, 0)]);
        stroke(&mut e, Tool::Pencil, &[(0, 1)]);
        e.run(Command::Transform(Transform::FlipHorizontal));
        assert_eq!(show(&e), "..RR\n...R\n....");
        assert_eq!(e.selection(), None);
        e.run(Command::Transform(Transform::FlipVertical));
        assert_eq!(show(&e), "....\n...R\n..RR");
        stroke(&mut e, Tool::Select, &[(2, 1), (3, 2)]);
        let before = show(&e);
        e.run(Command::Transform(Transform::Rotate));
        assert_eq!(show(&e), "....\n..R.\n..RR");
        (0..3).for_each(|_| e.run(Command::Transform(Transform::Rotate)));
        assert_eq!(show(&e), before, "four quarter turns change nothing");
        // Also for uneven selections, even where they leave the canvas.
        stroke(&mut e, Tool::Select, &[(1, 1), (3, 2)]);
        let at = e.selection();
        (0..4).for_each(|_| e.run(Command::Transform(Transform::Rotate)));
        assert_eq!((show(&e), e.selection()), (before, at));
    }

    #[test]
    fn frames_are_separate_until_shared() {
        let mut e = editor(3, 1);
        stroke(&mut e, Tool::Pencil, &[(0, 0)]);
        let first = e.frame();
        e.run(Command::AddFrame { copy: true });
        let second = e.frame();
        assert_ne!(first, second);
        stroke(&mut e, Tool::Pencil, &[(1, 0)]);
        assert_eq!(show(&e), "RR.");
        e.go_to_frame(first);
        assert_eq!(show(&e), "R..");
        e.go_to_frame(second);
        e.run(Command::ShareCel);
        assert_eq!(show(&e), "R..");
        assert_eq!(e.doc().images.len(), 1, "the replaced drawing is gone");
        stroke(&mut e, Tool::Pencil, &[(2, 0)]);
        e.go_to_frame(first);
        assert_eq!(show(&e), "R.R");
        e.run(Command::UnshareCel);
        stroke(&mut e, Tool::Eraser, &[(0, 0)]);
        e.go_to_frame(second);
        assert_eq!(show(&e), "R.R");
        e.run(Command::AddFrame { copy: false });
        assert_eq!(show(&e), "...");
    }

    #[test]
    fn undo_and_redo_go_to_the_change() {
        let mut e = editor(2, 1);
        let first = e.frame();
        stroke(&mut e, Tool::Pencil, &[(0, 0)]);
        e.run(Command::AddFrame { copy: false });
        let second = e.frame();
        stroke(&mut e, Tool::Pencil, &[(1, 0)]);
        e.go_to_frame(first);
        e.run(Command::Undo);
        assert_eq!((e.frame(), show(&e).as_str()), (second, ".."));
        e.run(Command::Undo);
        assert_eq!((e.frame(), e.doc().frames.len()), (first, 1));
        e.run(Command::Undo);
        e.run(Command::Redo);
        assert_eq!((e.frame(), show(&e).as_str()), (first, "R."));
        e.run(Command::Redo);
        e.run(Command::Redo);
        assert_eq!((e.frame(), show(&e).as_str()), (second, ".R"));
    }

    #[test]
    fn changing_frames_puts_down_moved_pixels() {
        let mut e = editor(3, 1);
        stroke(&mut e, Tool::Pencil, &[(0, 0)]);
        stroke(&mut e, Tool::Select, &[(0, 0), (1, 0)]);
        e.run(Command::Nudge(1, 0));
        e.run(Command::AddFrame { copy: false });
        e.run(Command::Nudge(1, 0));
        assert_eq!(show(&e), "...", "the pixels stay on their own frame");
        e.go_to_frame(FrameId(1));
        assert_eq!(show(&e), ".R.");
    }

    #[test]
    fn tags_follow_their_frames() {
        use crate::animation::Direction;
        let mut e = editor(1, 1);
        (0..3).for_each(|_| e.run(Command::AddFrame { copy: false }));
        let ids: Vec<_> = e.doc().frames.iter().map(|f| f.id).collect();
        let tag =
            |a: usize, b: usize| Tag { name: "t".into(), from: ids[a], to: ids[b], direction: Direction::Forward };
        e.run(Command::SetTag(None, tag(1, 2)));
        e.run(Command::SetTag(None, tag(3, 3)));
        let ranges = |e: &Editor| e.doc().tags.iter().map(|t| e.doc().tag_range(t)).collect::<Vec<_>>();
        e.go_to_frame(ids[2]);
        e.run(Command::AddFrame { copy: false });
        assert_eq!(ranges(&e), [(1, 3), (4, 4)], "grows at its end");
        e.go_to_frame(ids[1]);
        e.run(Command::RemoveFrame);
        assert_eq!(ranges(&e), [(1, 2), (3, 3)]);
        e.go_to_frame(ids[3]);
        e.run(Command::RemoveFrame);
        assert_eq!(ranges(&e), [(1, 2)], "a tag without frames goes away");
        e.go_to_frame(ids[0]);
        e.run(Command::MoveFrame(9));
        assert_eq!(ranges(&e), [(0, 1)]);
    }

    #[test]
    fn layers_can_be_arranged() {
        let mut e = editor(1, 1);
        let names = |e: &Editor| e.doc().layers.iter().map(|l| l.name.clone()).collect::<Vec<_>>().join(",");
        stroke(&mut e, Tool::Pencil, &[(0, 0)]);
        e.run(Command::RemoveLayer);
        assert_eq!(names(&e), "Layer 1", "the last layer stays");
        e.run(Command::DuplicateLayer);
        assert_eq!((names(&e).as_str(), show(&e).as_str()), ("Layer 1,Layer 1 copy", "R"));
        stroke(&mut e, Tool::Eraser, &[(0, 0)]);
        assert_eq!(show(&e), "R", "the copy is separate");
        e.run(Command::RenameLayer("Top".into()));
        e.run(Command::MoveLayer(0));
        assert_eq!((names(&e).as_str(), e.layer_index()), ("Top,Layer 1", 0));
        e.run(Command::AddLayer);
        assert_eq!(names(&e), "Top,Layer 3,Layer 1");
        e.run(Command::RemoveLayer);
        assert_eq!((names(&e).as_str(), e.current_layer().name.as_str()), ("Top,Layer 1", "Top"));
    }

    #[test]
    fn dragging_a_slider_is_one_undo_step() {
        let mut e = editor(1, 1);
        for o in [200, 150, 150, 90] {
            e.run_live(Command::SetOpacity(o));
        }
        e.end_live();
        e.run_live(Command::SetOpacity(10));
        e.end_live();
        e.run(Command::Undo);
        assert_eq!(e.current_layer().opacity, 90);
        e.run(Command::Undo);
        assert_eq!((e.current_layer().opacity, e.can_undo()), (255, false));
    }

    /// Any sequence of edits, fully undone, restores every earlier picture.
    #[test]
    fn canvas_can_grow_shrink_and_be_cropped() {
        let mut e = editor(4, 3);
        stroke(&mut e, Tool::Pencil, &[(1, 1), (2, 1)]);
        e.run(Command::AddFrame { copy: false });
        stroke(&mut e, Tool::Pencil, &[(3, 2)]);
        let first = e.doc().frames[0].id;
        e.run(Command::ResizeCanvas { width: 5, height: 4, dx: 1, dy: 1 });
        assert_eq!(show(&e), ".....\n.....\n.....\n....R");
        e.go_to_frame(first);
        assert_eq!(show(&e), ".....\n.....\n..RR.\n.....");
        e.run(Command::Trim);
        assert_eq!(show(&e), "RR.\n...", "room for both frames stays");
        e.run(Command::Undo);
        stroke(&mut e, Tool::Select, &[(3, 1), (4, 3)]);
        e.run(Command::Crop);
        assert_eq!((show(&e).as_str(), e.selection()), ("..\nR.\n..", None));
        let steps = e.undo.len();
        for useless in [
            Command::Crop,
            Command::ResizeCanvas { width: 0, height: 3, dx: 0, dy: 0 },
            Command::ResizeCanvas { width: 2, height: 3, dx: 0, dy: 0 },
            Command::ScaleArtwork { width: 2, height: 99999 },
        ] {
            e.run(useless);
        }
        assert_eq!(e.undo.len(), steps);
        let mut empty = editor(3, 3);
        empty.run(Command::Trim);
        assert_eq!((empty.doc().width, empty.can_undo()), (3, false), "nothing drawn, nothing to trim to");
    }

    #[test]
    fn scaling_repeats_pixels_and_comes_back() {
        let mut e = editor(3, 2);
        stroke(&mut e, Tool::Pencil, &[(0, 0)]);
        stroke(&mut e, Tool::Pencil, &[(2, 1)]);
        let before = show(&e);
        e.run(Command::ScaleArtwork { width: 6, height: 4 });
        assert_eq!(show(&e), "RR....\nRR....\n....RR\n....RR");
        e.run(Command::ScaleArtwork { width: 3, height: 2 });
        assert_eq!(show(&e), before);
    }

    #[test]
    fn colours_are_replaced_where_asked() {
        let mut e = editor(2, 1);
        e.run(Command::SetPalette(vec![RED, BLUE, RED, Color::CLEAR]));
        assert_eq!(e.doc().palette, [RED, BLUE]);
        stroke(&mut e, Tool::Pencil, &[(0, 0)]);
        e.run(Command::AddFrame { copy: true });
        e.run(Command::AddLayer);
        stroke(&mut e, Tool::Pencil, &[(1, 0)]);
        let first = e.doc().frames[0].id;
        let shown = |e: &mut Editor, scope| {
            e.run(Command::ReplaceColor { from: RED, to: BLUE, scope, palette: false });
            let here = show(e);
            let back = e.frame();
            e.go_to_frame(first);
            let there = show(e);
            e.go_to_frame(back);
            e.run(Command::Undo);
            (here, there)
        };
        assert_eq!(shown(&mut e, Scope::Layer), ("RB".into(), "R.".into()));
        assert_eq!(shown(&mut e, Scope::Frame), ("BB".into(), "R.".into()));
        assert_eq!(shown(&mut e, Scope::Everything), ("BB".into(), "B.".into()));
        e.run(Command::ReplaceColor { from: RED, to: BLUE, scope: Scope::Frame, palette: true });
        assert_eq!(e.doc().palette, [BLUE], "no repeats");
        assert_eq!(e.doc().used_colors(), [BLUE, RED]);
    }

    #[test]
    fn drawing_can_continue_at_the_opposite_edge() {
        let mut e = editor(4, 4);
        e.settings.wrap = true;
        stroke(&mut e, Tool::Pencil, &[(3, 0), (5, 0)]);
        stroke(&mut e, Tool::Pencil, &[(-1, -2)]);
        assert_eq!(show(&e), "RR.R\n....\n...R\n....");
        // Filling the background goes around the corner too.
        let mut e = editor(4, 3);
        stroke(&mut e, Tool::Pencil, &[(1, 0), (1, 2)]);
        stroke(&mut e, Tool::Pencil, &[(3, 0), (3, 2)]);
        e.settings.color = BLUE;
        e.settings.wrap = true;
        stroke(&mut e, Tool::Eraser, &[(3, 1)]);
        stroke(&mut e, Tool::Fill, &[(6, 1)]);
        assert_eq!(show(&e), "BRBR\nBRBB\nBRBR");
    }

    #[test]
    fn mirrored_strokes_stay_symmetric() {
        let mut e = editor(6, 4);
        e.settings.mirror_x = true;
        // The corner pixel is taken back on both sides.
        stroke(&mut e, Tool::Pencil, &[(0, 0), (1, 0), (1, 1), (2, 1)]);
        assert_eq!(show(&e), "R....R\n.RRRR.\n......\n......");
        let mut e = editor(6, 4);
        (e.settings.mirror_x, e.settings.mirror_y) = (true, true);
        stroke(&mut e, Tool::Pencil, &[(0, 0), (1, 0), (1, 1)]);
        assert_eq!(show(&e), "R....R\n.R..R.\n.R..R.\nR....R");
        stroke(&mut e, Tool::Eraser, &[(5, 3)]);
        assert_eq!(show(&e), "......\n.R..R.\n.R..R.\n......");
        e.settings.mirror_y = false;
        e.settings.shape = ShapeKind::Line;
        stroke(&mut e, Tool::Shape, &[(0, 0), (0, 1)]);
        assert_eq!(show(&e), "R....R\nRR..RR\n.R..R.\n......");
        // One click fills both sides.
        let mut e = editor(5, 1);
        stroke(&mut e, Tool::Pencil, &[(2, 0)]);
        e.settings.mirror_x = true;
        e.settings.color = BLUE;
        stroke(&mut e, Tool::Fill, &[(0, 0)]);
        assert_eq!(show(&e), "BBRBB");
    }

    #[test]
    fn dither_strokes_fit_together() {
        let mut e = editor(4, 4);
        (e.settings.paint, e.settings.size, e.settings.brush) = (Paint::Dither, 4, BrushShape::Square);
        stroke(&mut e, Tool::Pencil, &[(1, 1)]);
        assert_eq!(show(&e), "R.R.\n.R.R\nR.R.\n.R.R");
        stroke(&mut e, Tool::Pencil, &[(2, 1), (0, 3)]);
        assert_eq!(show(&e), "R.R.\n.R.R\nR.R.\n.R.R");
        e.run(Command::Delete);
        (e.settings.fill, e.settings.density) = (FillStyle::Dither, Density::Light);
        stroke(&mut e, Tool::Fill, &[(3, 3)]);
        assert_eq!(show(&e), "R.R.\n....\nR.R.\n....");
    }

    #[test]
    fn shading_moves_one_step_per_stroke() {
        let hex = |t: &str| Color::from_hex(t).unwrap();
        let mut e = editor(3, 1);
        e.settings.color = hex("38b764");
        stroke(&mut e, Tool::Pencil, &[(0, 0), (1, 0)]);
        (e.settings.paint, e.settings.lighten) = (Paint::Shade, true);
        stroke(&mut e, Tool::Pencil, &[(0, 0), (2, 0), (0, 0)]);
        let color = |e: &Editor, x| flatten_pixel(e.doc(), e.frame(), pt(x, 0)).to_hex();
        assert_eq!((color(&e, 0).as_str(), color(&e, 2).as_str()), ("#a7f070", "#00000000"));
        e.press(Tool::Pencil, pt(0, 0), Held { right: true, ..Held::default() });
        e.release();
        assert_eq!((color(&e, 0).as_str(), color(&e, 1).as_str()), ("#38b764", "#a7f070"));
    }

    #[test]
    fn artwork_becomes_a_brush() {
        let mut e = editor(6, 2);
        assert!(!e.take_brush(), "nothing drawn yet");
        stroke(&mut e, Tool::Pencil, &[(0, 0)]);
        e.settings.color = BLUE;
        stroke(&mut e, Tool::Pencil, &[(1, 1)]);
        stroke(&mut e, Tool::Select, &[(0, 0), (1, 1)]);
        assert!(e.take_brush());
        e.run(Command::Deselect);
        e.run(Command::Delete);
        stroke(&mut e, Tool::Pencil, &[(0, 0), (5, 0)]);
        assert_eq!(show(&e), "R.R.R.\n.B.B.B");
        e.settings.stamp_tinted = true;
        stroke(&mut e, Tool::Pencil, &[(0, 0)]);
        assert_eq!(show(&e), "B.R.R.\n.B.B.B");
        stroke(&mut e, Tool::Eraser, &[(0, 0), (4, 0)]);
        assert_eq!(show(&e), "......\n......");
    }

    #[test]
    fn gradients_follow_the_dragged_line() {
        let mut e = editor(8, 2);
        (e.settings.fill, e.settings.second) = (FillStyle::Gradient, BLUE);
        stroke(&mut e, Tool::Fill, &[(0, 0), (3, 1), (7, 0)]);
        let picture = show(&e);
        assert!(picture.starts_with('R') && picture.ends_with('B') && !picture.contains(['.', '?']), "{picture}");
        assert_eq!(e.undo.len(), 1);
        e.settings.smooth = true;
        stroke(&mut e, Tool::Select, &[(0, 0), (3, 0)]);
        e.settings.fill_connected = false;
        stroke(&mut e, Tool::Fill, &[(0, 0), (3, 0)]);
        assert!(show(&e).contains('?'), "in-between colours");
    }

    #[test]
    fn selections_by_shape_and_colour() {
        let mut e = editor(5, 4);
        stroke(&mut e, Tool::Pencil, &[(0, 0), (1, 0)]);
        stroke(&mut e, Tool::Pencil, &[(4, 0)]);
        e.settings.select = SelectKind::SameColor;
        stroke(&mut e, Tool::Select, &[(0, 0)]);
        assert_eq!(e.selection(), Some(Rect::new(0, 0, 2, 1)));
        e.press(Tool::Select, pt(4, 0), true);
        e.release();
        assert_eq!(e.selected().unwrap().points().count(), 3);
        e.run(Command::InvertSelection);
        assert_eq!(e.selected().unwrap().points().count(), 17);
        e.settings.color = BLUE;
        e.settings.fill_connected = false;
        stroke(&mut e, Tool::Fill, &[(0, 3)]);
        assert_eq!(show(&e), "RRBBR\nBBBBB\nBBBBB\nBBBBB");
        // Clicking another colour inside the selection takes that one.
        e.run(Command::SelectAll);
        stroke(&mut e, Tool::Select, &[(0, 0)]);
        assert_eq!(e.selected().unwrap().points().count(), 3);
        // Moving takes only what is selected.
        stroke(&mut e, Tool::Select, &[(0, 0), (0, 2)]);
        assert_eq!(show(&e), "..BB.\nBBBBB\nRRBBR\nBBBBB");
        assert_eq!(e.copy().colors.iter().filter(|c| c.a > 0).count(), 3);
        e.run(Command::Deselect);
        e.settings.select = SelectKind::Lasso;
        stroke(&mut e, Tool::Select, &[(0, 1), (3, 1), (0, 3)]);
        let n = e.selected().unwrap().points().count();
        e.press(Tool::Select, pt(0, 1), Held { ctrl: true, ..Held::default() });
        e.drag(pt(3, 1), false);
        e.release();
        assert_eq!(e.selected().unwrap().points().count(), n - 4);
        stroke(&mut e, Tool::Select, &[(4, 3)]);
        assert_eq!(e.selection(), None, "a click outside selects nothing");
    }

    #[test]
    fn selections_stretch_and_turn_without_loss() {
        let mut e = editor(8, 8);
        stroke(&mut e, Tool::Pencil, &[(2, 2), (3, 2)]);
        assert_eq!(e.begin_transform(false), None);
        stroke(&mut e, Tool::Select, &[(2, 2), (3, 3)]);
        let before = show(&e);
        let steps = e.undo.len();
        let (frame, _) = e.begin_transform(false).unwrap();
        e.set_transform(Rect { w: 4, h: 4, ..frame }, 0.0);
        e.set_transform(Rect { w: 0, h: 4, ..frame }, 0.0);
        e.release();
        assert_eq!(e.doc().used_colors().len(), 1);
        assert_eq!(show(&e).matches('R').count(), 8);
        let (big, _) = e.begin_transform(true).unwrap();
        e.set_transform(big, std::f32::consts::PI);
        e.release();
        assert_eq!(show(&e).lines().nth(4), Some("..RRRR.."));
        assert_eq!(e.undo.len(), steps + 2);
        e.run(Command::Undo);
        let (now, _) = e.begin_transform(false).unwrap();
        assert_eq!(now, big);
        e.set_transform(frame, 0.0);
        e.release();
        assert_eq!(show(&e), before);
    }

    #[test]
    fn outlines_go_around_or_inside() {
        let mut e = editor(5, 5);
        e.settings.shape_filled = true;
        stroke(&mut e, Tool::Shape, &[(1, 1), (3, 3)]);
        let line = |inside, corners| Command::Outline { color: BLUE, inside, corners, everywhere: false };
        e.run(line(false, false));
        assert_eq!(show(&e), ".BBB.\nBRRRB\nBRRRB\nBRRRB\n.BBB.");
        e.run(Command::Undo);
        e.run(line(false, true));
        assert_eq!(show(&e), "BBBBB\nBRRRB\nBRRRB\nBRRRB\nBBBBB");
        e.run(Command::Undo);
        e.run(Command::AddFrame { copy: true });
        e.run(Command::Outline { color: BLUE, inside: true, corners: false, everywhere: true });
        e.go_to_frame(e.doc().frames[0].id);
        assert_eq!(show(&e), ".....\n.BBB.\n.BRB.\n.BBB.\n.....");
    }

    #[test]
    fn random_edits_undo_and_redo_exactly() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut rnd = move |n: i32| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as i32
        };
        for _ in 0..40 {
            let mut e = editor(70, 66);
            let mut seen = vec![(e.revision(), e.selection(), e.doc().clone())];
            for _ in 0..60 {
                let steps = e.undo.len();
                e.settings.color = Color::rgba(rnd(256) as u8, 0, 0, [0, 128, 255][rnd(3) as usize]);
                e.settings.size = 1 + rnd(5) as u32;
                e.settings.shape = [ShapeKind::Line, ShapeKind::Rectangle, ShapeKind::Ellipse][rnd(3) as usize];
                e.settings.shape_filled = rnd(2) == 0;
                let mut at = || (rnd(90) - 10, rnd(86) - 10);
                let points = [at(), at(), at()];
                e.settings.wrap = rnd(3) == 0;
                e.settings.mirror_x = rnd(4) == 0;
                e.settings.mirror_y = rnd(4) == 0;
                e.settings.paint = [Paint::Solid, Paint::Dither, Paint::Shade][rnd(3) as usize];
                e.settings.fill = [FillStyle::Solid, FillStyle::Dither, FillStyle::Gradient][rnd(3) as usize];
                e.settings.smooth = rnd(2) == 0;
                e.settings.fill_connected = rnd(2) == 0;
                e.settings.select = [SelectKind::Rectangle, SelectKind::Lasso, SelectKind::SameColor][rnd(3) as usize];
                e.settings.combine = [Combine::Replace, Combine::Add, Combine::Subtract][rnd(3) as usize];
                if rnd(20) == 0 {
                    e.take_brush();
                } else if rnd(10) == 0 {
                    e.settings.stamp = None;
                }
                match rnd(42) {
                    0 => e.run(Command::Delete),
                    1 => e.run(Command::Deselect),
                    2 => e.run(Command::Nudge(rnd(20) - 10, rnd(20) - 10)),
                    3 => {
                        let c = e.copy();
                        e.run(Command::Paste(c))
                    }
                    4 => e.run(Command::RemoveColor(rnd(16) as usize)),
                    5 => stroke(&mut e, Tool::Fill, &points),
                    6 | 7 => stroke(&mut e, Tool::Select, &points),
                    8 => stroke(&mut e, Tool::Eraser, &points),
                    9 => stroke(&mut e, Tool::Shape, &points),
                    10 => e.run(Command::Transform(
                        [Transform::FlipHorizontal, Transform::FlipVertical, Transform::Rotate][rnd(3) as usize],
                    )),
                    11 | 12 => e.run(Command::AddFrame { copy: rnd(2) == 0 }),
                    13 => e.run(Command::RemoveFrame),
                    14 => e.run(Command::MoveFrame(rnd(6) as usize)),
                    15 => e.run(Command::ShareCel),
                    16 => e.run(Command::UnshareCel),
                    17 => e.run(Command::AddLayer),
                    18 => e.run(Command::DuplicateLayer),
                    19 => e.run(Command::RemoveLayer),
                    20 => e.run(Command::MoveLayer(rnd(4) as usize)),
                    21 => {
                        e.run_live(Command::SetOpacity(rnd(256) as u8));
                        e.end_live();
                    }
                    22 => e.run(Command::ShowLayer(e.layer(), rnd(2) == 0)),
                    23 => {
                        let pick = |n: i32| e.doc().frames[n as usize % e.doc().frames.len()].id;
                        let (from, to) = (pick(rnd(9)), pick(rnd(9)));
                        let direction = crate::animation::Direction::PingPong;
                        e.run(Command::SetTag(None, Tag { name: "x".into(), from, to, direction }));
                    }
                    24 => e.go_to_frame(e.doc().frames[rnd(9) as usize % e.doc().frames.len()].id),
                    25 => e.go_to_layer(e.doc().layers[rnd(9) as usize % e.doc().layers.len()].id),
                    26 => {
                        let (width, height) = (1 + rnd(140) as usize, 1 + rnd(140) as usize);
                        e.run(Command::ResizeCanvas { width, height, dx: rnd(40) - 20, dy: rnd(40) - 20 })
                    }
                    27 => e.run(Command::Crop),
                    28 => e.run(Command::Trim),
                    29 => e.run(Command::ScaleArtwork { width: 1 + rnd(140) as usize, height: 1 + rnd(140) as usize }),
                    30 => {
                        let scope = [Scope::Layer, Scope::Frame, Scope::Everything][rnd(3) as usize];
                        let from = *e.doc().used_colors().first().unwrap_or(&RED);
                        e.run(Command::ReplaceColor { from, to: BLUE, scope, palette: rnd(2) == 0 })
                    }
                    36 => e.run(Command::InvertSelection),
                    37 => e.run(Command::Outline {
                        color: RED,
                        inside: rnd(2) == 0,
                        corners: rnd(2) == 0,
                        everywhere: rnd(2) == 0,
                    }),
                    38..=41 => {
                        if let Some((frame, angle)) = e.begin_transform(rnd(2) == 0) {
                            for _ in 0..3 {
                                let (w, h) = (frame.w + rnd(20) - 10, frame.h + rnd(20) - 10);
                                e.set_transform(Rect { w, h, ..frame }, angle + rnd(700) as f32 / 100.0);
                            }
                            e.release();
                        }
                    }
                    31 => e.run(Command::SetPalette(e.doc().used_colors())),
                    _ => stroke(&mut e, Tool::Pencil, &points),
                }
                assert!(e.undo.len() <= steps + 1, "one action is one step");
                // Going elsewhere puts moved pixels down, which cuts the selection to the canvas.
                seen.last_mut().unwrap().1 = if e.undo.len() == steps { e.selection() } else { seen.last().unwrap().1 };
                if e.undo.len() > steps {
                    seen.push((e.revision(), e.selection(), e.doc().clone()));
                }
            }
            for (redo, order) in
                [(false, (0..seen.len() - 1).rev().collect::<Vec<_>>()), (true, (1..seen.len()).collect())]
            {
                for i in order {
                    e.run(if redo { Command::Redo } else { Command::Undo });
                    assert_eq!(e.revision(), seen[i].0, "step {i}");
                    assert_eq!(e.selection(), seen[i].1, "step {i}");
                    assert!(*e.doc() == seen[i].2, "step {i}");
                    assert!(
                        e.doc().tags.iter().all(|t| e
                            .doc()
                            .frame_index(t.from)
                            .and(e.doc().frame_index(t.to))
                            .is_some())
                    );
                    let _ = (e.layer_index(), e.frame_index()); // panics if they are gone
                }
            }
            assert!(!e.can_redo());
        }
    }
}
