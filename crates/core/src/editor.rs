use crate::adjust::{Scope, clean_palette};
use crate::animation::Tag;
use crate::color::{Color, ColorMode, DEFAULT_PALETTE, MAX_PALETTE, Pixel};
use crate::composite::flatten_pixel;
use crate::document::{Document, Frame, FrameId, Layer, LayerId};
use crate::geometry::{Point, Rect, pt};
use crate::image::Image;
use crate::raster;
use std::collections::HashMap;
use std::sync::Arc;

const MAX_UNDO: usize = 1000;
pub const MAX_BRUSH: u32 = 64;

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

/// How the tools behave. Not part of the document, so not undone.
#[derive(Clone, Debug)]
pub struct Settings {
    pub color: Color,
    pub size: u32,
    pub brush: BrushShape,
    /// Drop the extra corner pixels of freehand lines one pixel wide.
    pub pixel_perfect: bool,
    pub shape: ShapeKind,
    pub shape_filled: bool,
    /// Fill only the connected area, rather than that colour everywhere.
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
    /// Clears the selected pixels, or the whole layer without a selection.
    Delete,
    Nudge(i32, i32),
    Paste(Clip),
    /// Turns the selection, or the whole layer without one.
    Transform(Transform),
    AddColor(Color),
    RemoveColor(usize),
    SetPalette(Vec<Color>),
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

/// Selected pixels lifted off the layer, so they can be moved again and again
/// without eating what is under them.
#[derive(Debug)]
struct Floating {
    base: Document,
    width: i32,
    pixels: Vec<Pixel>,
}

/// What undo restores.
#[derive(Clone)]
struct State {
    doc: Document,
    /// Names this version of the artwork, for "has it been saved?".
    revision: u64,
    selection: Option<Rect>,
    floating: Option<Arc<Floating>>,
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
    NewSelection { start: Point, moved: bool },
    Move { start: Point, from: Rect },
    Pick,
}

struct Freehand {
    pixel: Pixel,
    brush: Vec<Point>,
    last: Point,
    /// Set when drawing pixel-perfect lines: the last two pixels kept.
    trail: Option<(Option<Point>, Point)>,
    /// How often each pixel was drawn, to know when it is safe to take it back.
    drawn: HashMap<Point, u32>,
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

    pub fn selection(&self) -> Option<Rect> {
        self.state.selection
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

    /// `constrain` (Shift) draws a line from the last stroke, or keeps shapes regular.
    pub fn press(&mut self, tool: Tool, at: Point, constrain: bool) {
        self.release();
        self.live = false;
        let origin = self.state.clone();
        let gesture = match tool {
            Tool::Pencil | Tool::Eraser => {
                self.drop_floating();
                let s = &self.settings;
                let fine = s.size == 1 && s.pixel_perfect;
                let pixel = if tool == Tool::Eraser { Pixel::CLEAR } else { self.encode(s.color) };
                let from = self.last_point.filter(|_| constrain).unwrap_or(at);
                let mut stroke = Freehand {
                    pixel,
                    brush: raster::brush(s.size, s.brush),
                    last: from,
                    trail: None,
                    drawn: HashMap::new(),
                };
                self.stamp(&mut stroke, from);
                stroke.trail = fine.then_some((None, from));
                self.stroke_to(&mut stroke, at, &origin);
                Gesture::Freehand(stroke)
            }
            Tool::Fill => {
                self.drop_floating();
                self.fill(at);
                return self.commit(origin, (self.layer, self.frame));
            }
            Tool::Shape => {
                self.drop_floating();
                self.draw_shape(at, at, &origin);
                Gesture::Shape { start: at }
            }
            Tool::Select => match self.state.selection {
                Some(from) if from.contains(at) => Gesture::Move { start: at, from },
                _ => {
                    self.state.selection = None;
                    self.drop_floating();
                    Gesture::NewSelection { start: at, moved: false }
                }
            },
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
            Gesture::NewSelection { start, moved } => {
                *moved |= at != *start;
                let canvas = self.state.doc.bounds();
                self.state.selection = moved.then(|| Rect::spanning(*start, at)).and_then(|r| r.intersect(canvas));
            }
            Gesture::Move { start, from } => self.move_selection(from.moved(at.x - start.x, at.y - start.y)),
            Gesture::Pick => self.pick(at),
        }
        self.gesture = Some((gesture, origin));
    }

    pub fn release(&mut self) {
        let Some((gesture, origin)) = self.gesture.take() else { return };
        if let Gesture::Freehand(stroke) = gesture {
            self.last_point = Some(stroke.last);
        }
        self.commit(origin, (self.layer, self.frame));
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
                self.state.selection = Some(self.state.doc.bounds());
            }
            Command::Deselect => {
                self.drop_floating();
                self.state.selection = None;
            }
            Command::Delete => match self.state.floating.take() {
                Some(f) => {
                    self.state.doc = f.base.clone();
                    self.state.selection = None;
                }
                None => {
                    for p in self.selected_area().points() {
                        self.plot(p, Pixel::CLEAR);
                    }
                }
            },
            Command::Nudge(dx, dy) => {
                if let Some(r) = self.state.selection {
                    self.move_selection(r.moved(dx, dy));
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
                let area = if trim { self.state.doc.drawn_area() } else { self.state.selection };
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
            Some(f) => f.pixels.iter().map(|&p| decode(p)).collect(),
            None => {
                let image = doc.image(self.layer, self.frame);
                area.points().map(|p| image.map_or(Color::CLEAR, |i| decode(i.get(p)))).collect()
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

    /// Changes one pixel of the current layer, if the selection allows it.
    fn plot(&mut self, p: Point, value: Pixel) {
        let p = self.wrapped(p);
        let doc = &self.state.doc;
        // Clearing an empty cel must not create an image, or it would count as a change.
        let pointless = value == Pixel::CLEAR && doc.image(self.layer, self.frame).is_none();
        if !pointless && doc.contains(p) && self.state.selection.is_none_or(|s| s.contains(p)) {
            self.state.doc.image_mut(self.layer, self.frame).set(p, value);
        }
    }

    fn stamp(&mut self, stroke: &mut Freehand, at: Point) {
        for i in 0..stroke.brush.len() {
            let p = pt(at.x + stroke.brush[i].x, at.y + stroke.brush[i].y);
            self.plot(p, stroke.pixel);
        }
        if stroke.brush.len() == 1 {
            *stroke.drawn.entry(self.wrapped(at)).or_default() += 1;
        }
    }

    fn stroke_to(&mut self, stroke: &mut Freehand, to: Point, origin: &State) {
        for p in raster::line(stroke.last, to).into_iter().skip(1) {
            self.stamp(stroke, p);
            let Some((before, middle)) = stroke.trail else { continue };
            let corner = before.is_some_and(|b| {
                (b.x == middle.x || b.y == middle.y) && (p.x == middle.x || p.y == middle.y) && b.x != p.x && b.y != p.y
            });
            if corner {
                let middle = self.wrapped(middle);
                let count = stroke.drawn.entry(middle).or_default();
                *count -= 1;
                if *count == 0 {
                    let old = origin.doc.image(self.layer, self.frame).map_or(Pixel::CLEAR, |i| i.get(middle));
                    self.plot(middle, old);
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
                self.plot(p, pixel);
            }
        } else {
            let brush = raster::brush(self.settings.size, self.settings.brush);
            for p in outline {
                for o in &brush {
                    self.plot(pt(p.x + o.x, p.y + o.y), pixel);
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

    fn fill(&mut self, at: Point) {
        let at = self.wrapped(at);
        let wrap = self.settings.wrap;
        let canvas = self.state.doc.bounds();
        let area = self.canvas_selection();
        if !area.is_some_and(|a| a.contains(at)) {
            return;
        }
        let area = area.unwrap();
        let new = self.encode(self.settings.color);
        let connected = self.settings.fill_connected;
        let image: &mut Image = self.state.doc.image_mut(self.layer, self.frame);
        let old = image.get(at);
        if old == new {
            return;
        }
        if !connected {
            for p in area.points().filter(|&p| image.get(p) == old).collect::<Vec<_>>() {
                image.set(p, new);
            }
            return;
        }
        let mut todo = vec![at];
        while let Some(p) = todo.pop() {
            if image.get(p) != old {
                continue;
            }
            // Fill this row both ways, noting where rows above and below continue.
            let open = |image: &Image, p: Point| area.contains(p) && image.get(p) == old;
            let mut x = p.x;
            while open(image, pt(x - 1, p.y)) {
                x -= 1;
            }
            let (mut above, mut below) = (false, false);
            while open(image, pt(x, p.y)) {
                image.set(pt(x, p.y), new);
                for (y, was) in [(p.y - 1, &mut above), (p.y + 1, &mut below)] {
                    let is = open(image, pt(x, y));
                    if is && !*was {
                        todo.push(pt(x, y));
                    }
                    *was = is;
                }
                if wrap {
                    let across = [
                        (x == 0, pt(canvas.w - 1, p.y)),
                        (x == canvas.w - 1, pt(0, p.y)),
                        (p.y == 0, pt(x, canvas.h - 1)),
                        (p.y == canvas.h - 1, pt(x, 0)),
                    ];
                    todo.extend(across.into_iter().filter(|a| a.0 && area.contains(a.1)).map(|a| a.1));
                }
                x += 1;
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

    /// The selection, or the whole canvas without one.
    fn selected_area(&self) -> Rect {
        self.state.selection.unwrap_or(self.state.doc.bounds())
    }

    /// The part of the selection that is on the canvas.
    fn canvas_selection(&self) -> Option<Rect> {
        self.selected_area().intersect(self.state.doc.bounds())
    }

    /// Leaves moved pixels where they are.
    fn drop_floating(&mut self) {
        if self.state.floating.take().is_some() {
            self.state.selection = self.state.selection.and(self.canvas_selection());
        }
    }

    fn move_selection(&mut self, to: Rect) {
        let floating = self.lift();
        self.place(floating, to);
    }

    /// Takes the selected pixels off the layer, unless they already are.
    fn lift(&self) -> Arc<Floating> {
        if let Some(floating) = &self.state.floating {
            return floating.clone();
        }
        let area = self.selected_area();
        let doc = &self.state.doc;
        let image = doc.image(self.layer, self.frame);
        let pixels = area.points().map(|p| image.map_or(Pixel::CLEAR, |i| i.get(p))).collect();
        let mut base = doc.clone();
        if image.is_some() {
            let under = base.image_mut(self.layer, self.frame);
            area.points().for_each(|p| under.set(p, Pixel::CLEAR));
        }
        Arc::new(Floating { base, width: area.w, pixels })
    }

    fn transform(&mut self, transform: Transform) {
        let whole_layer = self.state.selection.is_none();
        let area = self.selected_area();
        let old = self.lift();
        let (w, h) = (area.w, area.h);
        let (new_w, new_h) = if transform == Transform::Rotate { (h, w) } else { (w, h) };
        let source = |x: i32, y: i32| match transform {
            Transform::FlipHorizontal => (w - 1 - x, y),
            Transform::FlipVertical => (x, h - 1 - y),
            Transform::Rotate => (y, h - 1 - x),
        };
        let pixels = Rect::new(0, 0, new_w, new_h).points().map(|p| {
            let (x, y) = source(p.x, p.y);
            old.pixels[(y * w + x) as usize]
        });
        let new = Floating { base: old.base.clone(), width: new_w, pixels: pixels.collect() };
        // Turns about the middle. Rounding the same way for both shapes brings
        // four quarter turns back to where they started.
        let to = Rect::new(
            area.x + w.div_euclid(2) - new_w.div_euclid(2),
            area.y + h.div_euclid(2) - new_h.div_euclid(2),
            new_w,
            new_h,
        );
        self.place(Arc::new(new), to);
        if whole_layer {
            (self.state.floating, self.state.selection) = (None, None);
        }
    }

    fn place(&mut self, floating: Arc<Floating>, at: Rect) {
        self.state.doc = floating.base.clone();
        for (i, &p) in floating.pixels.iter().enumerate().filter(|(_, p)| **p != Pixel::CLEAR) {
            let i = i as i32;
            let to = pt(at.x + i % floating.width, at.y + i / floating.width);
            if self.state.doc.contains(to) {
                self.state.doc.image_mut(self.layer, self.frame).set(to, p);
            }
        }
        self.state.selection = Some(at);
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
        self.place(Arc::new(Floating { base: self.state.doc.clone(), width: w, pixels }), at);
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
                match rnd(36) {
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
