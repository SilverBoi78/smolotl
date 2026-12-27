use crate::color::{Color, ColorMode, DEFAULT_PALETTE, MAX_PALETTE, Pixel};
use crate::composite::flatten_pixel;
use crate::document::{Document, FrameId, LayerId};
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
    AddColor(Color),
    RemoveColor(usize),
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
    pub layer: LayerId,
    pub frame: FrameId,
    state: State,
    undo: Vec<State>,
    redo: Vec<State>,
    /// The gesture in progress and the state it started from.
    gesture: Option<(Gesture, State)>,
    /// End of the last freehand stroke, for shift-click lines.
    last_point: Option<Point>,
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
            },
            layer: doc.layers[0].id,
            frame: doc.frames[0].id,
            state: State { doc, revision: 0, selection: None, floating: None },
            undo: vec![],
            redo: vec![],
            gesture: None,
            last_point: None,
            revisions: 0,
        }
    }

    pub fn doc(&self) -> &Document {
        &self.state.doc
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
                return self.commit(origin);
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
        self.commit(origin);
    }

    /// Abandons the gesture in progress.
    pub fn cancel(&mut self) {
        if let Some((_, origin)) = self.gesture.take() {
            self.state = origin;
        }
    }

    // ---- commands ----

    pub fn run(&mut self, command: Command) {
        self.release();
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
        }
        self.commit(origin);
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
        if let Some(state) = from.pop() {
            to.push(std::mem::replace(&mut self.state, state));
        }
    }

    /// Records an undo step if anything is different from `origin`.
    fn commit(&mut self, origin: State) {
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
        self.undo.push(origin);
        self.redo.clear();
    }

    // ---- drawing ----

    fn encode(&self, color: Color) -> Pixel {
        Pixel::encode(color, self.state.doc.mode, &self.state.doc.palette)
    }

    /// Changes one pixel of the current layer, if the selection allows it.
    fn plot(&mut self, p: Point, value: Pixel) {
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
            *stroke.drawn.entry(at).or_default() += 1;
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
                x += 1;
            }
        }
    }

    fn pick(&mut self, at: Point) {
        let c = flatten_pixel(&self.state.doc, self.frame, at);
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
        let floating = match self.state.floating.clone() {
            Some(f) => f,
            None => {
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
        };
        self.place(floating, to);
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
        let colors = flatten(e.doc(), e.frame);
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

    /// Any sequence of edits, fully undone, restores every earlier picture.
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
            let mut seen = vec![(e.revision(), e.selection(), show(&e))];
            for _ in 0..60 {
                let steps = e.undo.len();
                e.settings.color = Color::rgba(rnd(256) as u8, 0, 0, [0, 128, 255][rnd(3) as usize]);
                e.settings.size = 1 + rnd(5) as u32;
                e.settings.shape = [ShapeKind::Line, ShapeKind::Rectangle, ShapeKind::Ellipse][rnd(3) as usize];
                e.settings.shape_filled = rnd(2) == 0;
                let mut at = || (rnd(90) - 10, rnd(86) - 10);
                let points = [at(), at(), at()];
                match rnd(12) {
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
                    _ => stroke(&mut e, Tool::Pencil, &points),
                }
                assert!(e.undo.len() <= steps + 1, "one action is one step");
                if e.undo.len() > steps {
                    seen.push((e.revision(), e.selection(), show(&e)));
                }
            }
            for (redo, order) in
                [(false, (0..seen.len() - 1).rev().collect::<Vec<_>>()), (true, (1..seen.len()).collect())]
            {
                for i in order {
                    e.run(if redo { Command::Redo } else { Command::Undo });
                    assert!((e.revision(), e.selection(), show(&e)) == seen[i], "step {i}");
                }
            }
            assert!(!e.can_redo());
        }
    }
}
