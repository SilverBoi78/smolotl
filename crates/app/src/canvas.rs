//! Shows the artwork and turns pointer movement into edits.

use crate::theme::Theme;
use eframe::egui::{
    self, Color32, ColorImage, PointerButton, Pos2, Rect, Sense, Stroke, TextureHandle, TextureOptions, Vec2, pos2,
    vec2,
};
use pixel_core::{
    Clip, Color, Combine, Command, Compositor, Editor, FrameId, Held, Paint, Point, Reference, Selection, Tool,
};
use std::f32::consts::{PI, TAU};
use std::sync::Arc;

/// Screen pixels per canvas pixel. Whole numbers above 1, so pixels stay even.
const ZOOMS: [f32; 21] = [
    0.125, 0.25, 0.5, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0, 12.0, 16.0, 20.0, 24.0, 28.0, 32.0, 40.0, 48.0, 64.0,
    96.0,
];

/// How far the turning handle is above the others.
const TURN_GAP: f32 = 22.0;

const FULL: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1.0, 1.0) };

/// How the artwork is shown and used right now.
pub struct View<'a> {
    pub tool: Tool,
    pub grid: bool,
    pub onion: bool,
    /// Draw copies of the artwork all around it.
    pub repeat: bool,
    /// Frame of the running preview.
    pub playing: Option<FrameId>,
    /// Dragging moves the reference picture.
    pub placing: bool,
    pub theme: &'a Theme,
}

/// Why a press on the canvas did not draw.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Refused {
    Playing,
    HiddenLayer,
    Group,
}

/// What a dragged handle does to the selection.
#[derive(Clone, Copy, PartialEq)]
enum Handle {
    /// Which edges move: -1 left or top, 1 right or bottom, 0 neither.
    Stretch(i32, i32),
    Turn,
}

struct HandleDrag {
    handle: Handle,
    start: Pos2,
    frame: pixel_core::Rect,
    angle: f32,
}

/// Lines between pixel corners.
type Lines = Vec<(Point, Point)>;

pub struct Canvas {
    zoom: f32,
    pan: Vec2,
    /// Fit the picture in the window on the next frame.
    fit: bool,
    area: Rect,
    /// Canvas size last shown, to notice a change.
    size: Vec2,
    scrolled: f32,
    texture: Option<TextureHandle>,
    checker: TextureHandle,
    compositor: Compositor,
    button: Option<PointerButton>,
    handle: Option<HandleDrag>,
    /// Outline of the last selection shown that is not a rectangle.
    outline: Option<(Arc<[bool]>, Lines)>,
    reference: Option<(Arc<Clip>, TextureHandle)>,
    /// Picture of the brush made from artwork.
    stamp: Option<(Arc<Clip>, TextureHandle)>,
    /// Canvas pixel under the pointer.
    pub hover: Option<Point>,
}

impl Canvas {
    pub fn new(ctx: &egui::Context) -> Self {
        let (a, b) = (Color32::from_gray(0xd8), Color32::from_gray(0xca));
        let options = TextureOptions { wrap_mode: egui::TextureWrapMode::Repeat, ..TextureOptions::NEAREST };
        Canvas {
            zoom: 1.0,
            pan: Vec2::ZERO,
            fit: true,
            area: Rect::ZERO,
            size: Vec2::ZERO,
            scrolled: 0.0,
            texture: None,
            checker: ctx.load_texture("checker", ColorImage::new([2, 2], vec![a, b, b, a]), options),
            compositor: Compositor::default(),
            button: None,
            handle: None,
            outline: None,
            stamp: None,
            reference: None,
            hover: None,
        }
    }

    pub fn fit(&mut self) {
        self.fit = true;
    }

    pub fn zoom_text(&self) -> String {
        format!("{}%", self.zoom * 100.0)
    }

    /// Zooms one step, keeping the point `about` (relative to the middle) still.
    pub fn zoom_step(&mut self, inward: bool, about: Vec2) {
        let next =
            if inward { ZOOMS.iter().find(|&&z| z > self.zoom) } else { ZOOMS.iter().rev().find(|&&z| z < self.zoom) };
        if let Some(&zoom) = next {
            self.pan = about - (about - self.pan) * (zoom / self.zoom);
            self.zoom = zoom;
        }
    }

    /// Where the artwork is on screen, on whole screen pixels.
    fn placement(&self, size: Vec2, ppp: f32) -> Rect {
        let size = size * self.zoom / ppp;
        let min = self.area.center() + self.pan - size / 2.0;
        let snap = |v: f32| (v * ppp).round() / ppp;
        Rect::from_min_size(pos2(snap(min.x), snap(min.y)), size)
    }

    /// Middle of a canvas pixel on screen.
    #[cfg(test)]
    pub fn screen_position(&self, doc: &pixel_core::Document, p: Point, ppp: f32) -> Pos2 {
        let rect = self.placement(vec2(doc.width as f32, doc.height as f32), ppp);
        rect.min + vec2(p.x as f32 + 0.5, p.y as f32 + 0.5) * self.zoom / ppp
    }

    pub fn show(&mut self, ui: &mut egui::Ui, editor: &mut Editor, view: &View) -> Option<Refused> {
        let &View { tool, grid, theme, .. } = view;
        let (area, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, "Canvas"));
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        let size = vec2(editor.doc().width as f32, editor.doc().height as f32);
        self.area = area;
        if std::mem::replace(&mut self.size, size) != size {
            self.fit = true;
        }
        if self.fit {
            self.fit = false;
            self.pan = Vec2::ZERO;
            // Enough of the copies to see how the edges join.
            let shown = if view.repeat { size * 2.0 } else { size };
            let room = area.size() * ppp * 0.92 / shown;
            self.zoom = *ZOOMS.iter().rev().find(|&&z| z <= room.min_elem()).unwrap_or(&ZOOMS[0]);
        }

        self.navigate(&ctx, &response, if view.repeat { size * 3.0 } else { size });
        let rect = self.placement(size, ppp);
        let cell = self.zoom / ppp;
        let to_pixel = |p: Pos2| Point {
            x: ((p.x - rect.min.x) / cell).floor() as i32,
            y: ((p.y - rect.min.y) / cell).floor() as i32,
        };
        let hover = response.hover_pos().filter(|_| response.hovered());
        let (w, h) = (editor.doc().width as i32, editor.doc().height as i32);
        let wrap = |p: Point| Point { x: p.x.rem_euclid(w), y: p.y.rem_euclid(h) };
        let hover_pixel = hover.map(to_pixel).map(|p| if view.repeat { wrap(p) } else { p });
        self.hover = hover_pixel.filter(|&p| editor.doc().contains(p));
        let refused = self.draw_with_pointer(&ctx, &response, editor, view, to_pixel, (rect.min, cell));

        self.upload(&ctx, editor, view);
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 0.0, theme.back);
        let everything = if view.repeat { rect.expand2(rect.size()) } else { rect };
        painter.rect_filled(everything.expand(2.0), 0.0, theme.line);
        // Checks line up with the artwork's pixels, and stay large enough to be calm.
        let mut check = cell;
        while check < 24.0 {
            check *= 2.0;
        }
        let checks = Rect::from_min_size(Pos2::ZERO, everything.size() / check / 2.0);
        painter.image(self.checker.id(), everything, checks, Color32::WHITE);
        let reference = editor.doc().reference.clone().filter(|r| r.visible || view.placing);
        if let Some(r) = reference.as_ref().filter(|r| !r.front) {
            self.show_reference(&painter, r, (rect.min, cell), view.placing);
        }
        if let Some(t) = &self.texture {
            let around = if view.repeat { -1..=1 } else { 0..=0 };
            for (x, y) in around.clone().flat_map(|y| around.clone().map(move |x| (x, y))) {
                let copy = rect.translate(rect.size() * vec2(x as f32, y as f32));
                painter.image(t.id(), copy, FULL, Color32::WHITE);
            }
        }
        if let Some(r) = reference.as_ref().filter(|r| r.front) {
            self.show_reference(&painter, r, (rect.min, cell), view.placing);
        }
        if grid && self.zoom >= 8.0 {
            draw_grid(&painter, everything.intersect(area), rect.min, cell, ppp);
        }
        if view.repeat {
            dashes(&painter, rect);
        }
        self.mirror_lines(&painter, editor, tool, rect, theme);
        if let Some(s) = editor.selected().filter(|_| view.playing.is_none()) {
            self.selection_outline(&painter, s, rect.min, cell);
            if tool == Tool::Select && editor.settings.combine == Combine::Replace {
                let busy = editor.is_drawing();
                for (handle, at) in handles(on_screen(s.bounds(), rect.min, cell)).into_iter().filter(|_| !busy) {
                    if handle == Handle::Turn {
                        painter.vline(at.x, at.y..=at.y + TURN_GAP, Stroke::new(1.0, theme.text));
                        painter.circle(at, 5.0, theme.accent, Stroke::new(1.0, Color32::BLACK));
                        continue;
                    }
                    let r = Rect::from_center_size(at, Vec2::splat(7.0));
                    painter.rect_filled(r, 0.0, Color32::WHITE);
                    painter.rect_stroke(r, 0.0, Stroke::new(1.0, Color32::BLACK), egui::StrokeKind::Outside);
                }
            }
        }
        if let Some(path) = editor.lasso_path() {
            let points: Vec<Pos2> =
                path.iter().map(|p| rect.min + vec2(p.x as f32 + 0.5, p.y as f32 + 0.5) * cell).collect();
            painter.line(points.clone(), Stroke::new(3.0, Color32::BLACK));
            painter.line(points, Stroke::new(1.0, Color32::WHITE));
        }
        if view.placing {
            ctx.set_cursor_icon(if hover.is_some() { egui::CursorIcon::Move } else { egui::CursorIcon::Default });
        } else {
            self.cursor(&ctx, &painter, &response, editor, tool, hover.map(to_pixel), rect.min, cell);
        }
        refused
    }

    fn show_reference(&mut self, painter: &egui::Painter, r: &Reference, (origin, cell): (Pos2, f32), marked: bool) {
        if !self.reference.as_ref().is_some_and(|(old, _)| Arc::ptr_eq(old, &r.image)) {
            let pixels = r.image.colors.iter().map(|&c| color32(c)).collect();
            let image = ColorImage::new([r.image.width, r.image.height], pixels);
            let texture = painter.ctx().load_texture("reference", image, TextureOptions::LINEAR);
            self.reference = Some((r.image.clone(), texture));
        }
        let size = vec2(r.image.width as f32, r.image.height as f32) * r.scale * cell;
        let place = Rect::from_min_size(origin + vec2(r.x, r.y) * cell, size);
        let texture = self.reference.as_ref().unwrap().1.id();
        painter.image(texture, place, FULL, Color32::from_white_alpha(r.opacity));
        if marked {
            dashes(painter, place);
        }
    }

    fn navigate(&mut self, ctx: &egui::Context, response: &egui::Response, size: Vec2) {
        let (scroll, pinch, delta, panning) = ctx.input(|i| {
            let panning = i.pointer.middle_down() || (i.key_down(egui::Key::Space) && i.pointer.primary_down());
            (i.smooth_scroll_delta().y, i.zoom_delta(), i.pointer.delta(), panning)
        });
        if panning && self.button.is_none() && response.is_pointer_button_down_on() {
            self.pan += delta;
        }
        if let Some(pointer) = response.hover_pos().filter(|_| response.hovered()) {
            self.scrolled += scroll + (pinch.ln() * 120.0);
            while self.scrolled.abs() >= 40.0 {
                self.zoom_step(self.scrolled > 0.0, pointer - self.area.center());
                self.scrolled -= 40.0 * self.scrolled.signum();
            }
        } else {
            self.scrolled = 0.0;
        }
        // Always keep some of the artwork in view.
        let ppp = ctx.pixels_per_point();
        let limit = (self.area.size() + size * self.zoom / ppp) / 2.0 - Vec2::splat(32.0);
        self.pan = self.pan.clamp(-limit.max(Vec2::ZERO), limit.max(Vec2::ZERO));
    }

    fn draw_with_pointer(
        &mut self,
        ctx: &egui::Context,
        response: &egui::Response,
        editor: &mut Editor,
        view: &View,
        to_pixel: impl Fn(Pos2) -> Point,
        (origin, cell): (Pos2, f32),
    ) -> Option<Refused> {
        let tool = view.tool;
        let mut refused = None;
        if view.placing {
            let menu_open = egui::Popup::is_any_open(ctx);
            let still = ctx.input(|i| i.key_down(egui::Key::Space)) || self.button.is_some() || menu_open;
            if response.dragged_by(PointerButton::Primary) && !still {
                let mut new = editor.doc().reference.clone();
                if let Some(r) = &mut new {
                    let by = response.drag_delta() / cell;
                    (r.x, r.y) = (r.x + by.x, r.y + by.y);
                }
                editor.run_live(Command::SetReference(new));
            }
            if response.drag_stopped() {
                editor.end_live();
            }
            return None;
        }
        let space = ctx.input(|i| i.key_down(egui::Key::Space));
        let menu_open = egui::Popup::is_any_open(ctx);
        // Every event, not just the latest position, so fast strokes stay smooth.
        let events = ctx.input(|i| i.events.clone());
        for (i, event) in events.iter().enumerate() {
            match *event {
                egui::Event::PointerButton { pos, button, pressed: true, modifiers } => {
                    if self.button.is_some() || !response.hovered() || !self.area.contains(pos) {
                        continue;
                    }
                    // Pressing the canvas closes a menu, and does not also draw.
                    if menu_open {
                        egui::Popup::close_all(ctx);
                        continue;
                    }
                    if space {
                        continue;
                    }
                    let used = match button {
                        PointerButton::Primary if modifiers.alt => Tool::Picker,
                        PointerButton::Primary => tool,
                        PointerButton::Secondary if matches!(tool, Tool::Pencil | Tool::Eraser) => tool,
                        _ => continue,
                    };
                    if view.playing.is_some() {
                        refused = Some(Refused::Playing);
                        continue;
                    }
                    if used != Tool::Picker && !editor.doc().is_layer_shown(editor.layer_index()) {
                        refused = Some(Refused::HiddenLayer);
                        continue;
                    }
                    if !matches!(used, Tool::Picker | Tool::Select) && editor.current_layer().group {
                        refused = Some(Refused::Group);
                        continue;
                    }
                    ctx.memory_mut(|m| m.focused().into_iter().for_each(|id| m.surrender_focus(id)));
                    self.button = Some(button);
                    let held = Held {
                        shift: modifiers.shift,
                        ctrl: modifiers.command,
                        right: button == PointerButton::Secondary,
                    };
                    let plain = used == Tool::Select && held == Held::default();
                    if let Some(handle) = self.handle_at(pos, editor, origin, cell).filter(|_| plain)
                        && let Some((frame, angle)) = editor.begin_transform(handle == Handle::Turn)
                    {
                        self.handle = Some(HandleDrag { handle, start: pos, frame, angle });
                        continue;
                    }
                    editor.press(used, to_pixel(pos), held);
                }
                egui::Event::PointerMoved(pos) if self.handle.is_some() => {
                    // Turning a large selection takes a while, and only its last position shows.
                    if matches!(events.get(i + 1), Some(egui::Event::PointerMoved(_))) {
                        continue;
                    }
                    let drag = self.handle.as_ref().unwrap();
                    let (frame, angle) = drag.to(pos, origin, cell, ctx.input(|i| i.modifiers.shift));
                    editor.set_transform(frame, angle);
                }
                egui::Event::PointerMoved(pos) if self.button.is_some() => {
                    editor.drag(to_pixel(pos), ctx.input(|i| i.modifiers.shift));
                }
                egui::Event::PointerButton { button, pressed: false, .. } if self.button == Some(button) => {
                    (self.button, self.handle) = (None, None);
                    editor.release();
                }
                _ => {}
            }
        }
        // The release can get lost, for example when a system dialog takes over.
        if self.button.is_some_and(|b| !ctx.input(|i| i.pointer.button_down(b))) {
            (self.button, self.handle) = (None, None);
            editor.release();
        }
        refused
    }

    fn handle_at(&self, pos: Pos2, editor: &Editor, origin: Pos2, cell: f32) -> Option<Handle> {
        let area = editor.selection().filter(|_| editor.settings.combine == Combine::Replace)?;
        let all = handles(on_screen(area, origin, cell)).into_iter();
        let near = all.map(|(h, at)| (h, at.distance(pos))).filter(|(_, d)| *d <= 9.0);
        near.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(h, _)| h)
    }

    fn selection_outline(&mut self, painter: &egui::Painter, s: &Selection, origin: Pos2, cell: f32) {
        let area = on_screen(s.bounds(), origin, cell);
        let Some(mask) = s.mask() else { return dashes(painter, area) };
        if !self.outline.as_ref().is_some_and(|(old, _)| Arc::ptr_eq(old, mask)) {
            self.outline = Some((mask.clone(), s.edges()));
        }
        let lines = &self.outline.as_ref().unwrap().1;
        // Thousands of tiny lines are drawn plainly, to stay quick.
        let detailed = lines.len() < 2000;
        for (a, b) in lines {
            let at = |p: &Point| area.min + vec2(p.x as f32, p.y as f32) * cell;
            let ends = [at(a), at(b)];
            if !painter.clip_rect().intersects(Rect::from_two_pos(ends[0], ends[1]).expand(1.0)) {
                continue;
            }
            painter.line_segment(ends, Stroke::new(1.0, Color32::BLACK));
            if detailed {
                painter.extend(egui::Shape::dashed_line(&ends, Stroke::new(1.0, Color32::WHITE), 4.0, 4.0));
            }
        }
    }

    /// Shows where drawing is mirrored.
    fn mirror_lines(&self, painter: &egui::Painter, editor: &Editor, tool: Tool, rect: Rect, theme: &Theme) {
        let s = &editor.settings;
        let draws = matches!(tool, Tool::Pencil | Tool::Eraser | Tool::Fill | Tool::Shape);
        let c = rect.center();
        for (on, ends) in [
            (s.mirror_x, [pos2(c.x, rect.top() - 12.0), pos2(c.x, rect.bottom() + 12.0)]),
            (s.mirror_y, [pos2(rect.left() - 12.0, c.y), pos2(rect.right() + 12.0, c.y)]),
        ] {
            if on && draws {
                painter.line_segment(ends, Stroke::new(1.0, theme.line));
                painter.extend(egui::Shape::dashed_line(&ends, Stroke::new(1.0, theme.accent), 6.0, 4.0));
            }
        }
    }

    /// Sends changed parts of the picture to the graphics card.
    fn upload(&mut self, ctx: &egui::Context, editor: &Editor, view: &View) {
        let size = [editor.doc().width, editor.doc().height];
        let options = TextureOptions { minification: egui::TextureFilter::Linear, ..TextureOptions::NEAREST };
        if self.texture.as_ref().is_none_or(|t| t.resolution() != size) {
            self.texture = Some(ctx.load_texture("canvas", ColorImage::filled(size, Color32::TRANSPARENT), options));
            self.compositor = Compositor::default();
        }
        let texture = self.texture.as_mut().unwrap();
        let frame = view.playing.unwrap_or(editor.frame());
        let onion = (view.onion && view.playing.is_none()).then_some(editor.layer());
        for (r, colors) in self.compositor.update(editor.doc(), frame, onion) {
            let pixels = colors.iter().map(|&c| color32(c)).collect();
            texture.set_partial(
                [r.x as usize, r.y as usize],
                ColorImage::new([r.w as usize, r.h as usize], pixels),
                options,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn cursor(
        &mut self,
        ctx: &egui::Context,
        painter: &egui::Painter,
        response: &egui::Response,
        editor: &Editor,
        tool: Tool,
        at: Option<Point>,
        origin: Pos2,
        cell: f32,
    ) {
        let Some(at) = at else { return };
        if !response.hovered() {
            return;
        }
        let (space, middle) = ctx.input(|i| (i.key_down(egui::Key::Space), i.pointer.middle_down()));
        let pointer = response.hover_pos().unwrap_or(origin);
        let handle = self.handle.as_ref().map(|h| h.handle).or_else(|| self.handle_at(pointer, editor, origin, cell));
        ctx.set_cursor_icon(match tool {
            _ if middle => egui::CursorIcon::Grabbing,
            _ if space => egui::CursorIcon::Grab,
            Tool::Select if handle.is_some() => match handle.unwrap() {
                Handle::Turn => egui::CursorIcon::AllScroll,
                Handle::Stretch(0, _) => egui::CursorIcon::ResizeVertical,
                Handle::Stretch(_, 0) => egui::CursorIcon::ResizeHorizontal,
                Handle::Stretch(x, y) if x == y => egui::CursorIcon::ResizeNwSe,
                Handle::Stretch(..) => egui::CursorIcon::ResizeNeSw,
            },
            Tool::Select
                if editor.settings.combine == Combine::Replace && editor.selected().is_some_and(|s| s.contains(at)) =>
            {
                egui::CursorIcon::Move
            }
            _ => egui::CursorIcon::Crosshair,
        });
        // Outline of the pixels the brush will touch.
        if matches!(tool, Tool::Pencil | Tool::Eraser | Tool::Shape) && !space && !middle {
            let stamp = editor.settings.stamp.as_ref().filter(|_| tool != Tool::Shape);
            let size = editor.settings.size as i32;
            let (w, h) = stamp.map_or((size, size), |c| (c.width as i32, c.height as i32));
            let min = origin + vec2((at.x - (w - 1) / 2) as f32, (at.y - (h - 1) / 2) as f32) * cell;
            let r = Rect::from_min_size(min, vec2(w as f32, h as f32) * cell);
            if let Some(clip) = stamp.filter(|_| tool == Tool::Pencil && editor.settings.paint != Paint::Shade) {
                if !self.stamp.as_ref().is_some_and(|(old, _)| Arc::ptr_eq(old, clip)) {
                    let pixels = clip.colors.iter().map(|&c| color32(c)).collect();
                    let image = ColorImage::new([clip.width, clip.height], pixels);
                    self.stamp = Some((clip.clone(), ctx.load_texture("brush", image, TextureOptions::NEAREST)));
                }
                painter.image(self.stamp.as_ref().unwrap().1.id(), r, FULL, Color32::from_white_alpha(150));
            }
            painter.rect_stroke(r, 0.0, Stroke::new(1.0, Color32::WHITE), egui::StrokeKind::Inside);
            painter.rect_stroke(r, 0.0, Stroke::new(1.0, Color32::BLACK), egui::StrokeKind::Outside);
        }
    }
}

impl HandleDrag {
    /// The new frame and angle with the pointer at `now`.
    fn to(&self, now: Pos2, origin: Pos2, cell: f32, regular: bool) -> (pixel_core::Rect, f32) {
        let f = self.frame;
        match self.handle {
            Handle::Turn => {
                let middle = origin + vec2(f.x as f32 + f.w as f32 / 2.0, f.y as f32 + f.h as f32 / 2.0) * cell;
                let turned = self.angle + (now - middle).angle() - (self.start - middle).angle();
                let step = PI / 12.0;
                (f, if regular { (turned / step).round() * step } else { turned }.rem_euclid(TAU))
            }
            Handle::Stretch(x, y) => {
                let by = (now - self.start) / cell;
                let mut w = (f.w + by.x.round() as i32 * x).max(1);
                let mut h = (f.h + by.y.round() as i32 * y).max(1);
                if regular && x != 0 && y != 0 {
                    let scale = (w as f32 / f.w as f32).max(h as f32 / f.h as f32);
                    w = ((f.w as f32 * scale).round() as i32).max(1);
                    h = ((f.h as f32 * scale).round() as i32).max(1);
                }
                // The opposite edge stays.
                let left = if x < 0 { f.right() - w } else { f.x };
                let top = if y < 0 { f.bottom() - h } else { f.y };
                (pixel_core::Rect::new(left, top, w, h), 0.0)
            }
        }
    }
}

fn on_screen(r: pixel_core::Rect, origin: Pos2, cell: f32) -> Rect {
    Rect::from_min_size(origin + vec2(r.x as f32, r.y as f32) * cell, vec2(r.w as f32, r.h as f32) * cell)
}

/// Where the handles of a selection are: just outside, so that small ones can
/// still be moved.
fn handles(area: Rect) -> Vec<(Handle, Pos2)> {
    let r = area.expand(6.0);
    let c = r.center();
    let mut out = vec![(Handle::Turn, pos2(c.x, r.top() - TURN_GAP))];
    for (x, px) in [(-1, r.left()), (0, c.x), (1, r.right())] {
        for (y, py) in [(-1, r.top()), (0, c.y), (1, r.bottom())] {
            let room = (x != 0 || area.width() >= 24.0) && (y != 0 || area.height() >= 24.0);
            if (x, y) != (0, 0) && room {
                out.push((Handle::Stretch(x, y), pos2(px, py)));
            }
        }
    }
    out
}

pub fn color32(c: Color) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r, c.g, c.b, c.a)
}

fn draw_grid(painter: &egui::Painter, visible: Rect, origin: Pos2, cell: f32, ppp: f32) {
    let stroke = Stroke::new(1.0 / ppp, Color32::from_black_alpha(70));
    let steps = |from: f32, to: f32, zero: f32| {
        let first = ((from - zero) / cell).ceil() as i32;
        (first..).map(move |i| zero + i as f32 * cell).take_while(move |&v| v <= to)
    };
    for x in steps(visible.min.x, visible.max.x, origin.x) {
        painter.vline(x, visible.y_range(), stroke);
    }
    for y in steps(visible.min.y, visible.max.y, origin.y) {
        painter.hline(visible.x_range(), y, stroke);
    }
}

/// Black and white dashes, visible on any artwork.
fn dashes(painter: &egui::Painter, r: Rect) {
    let corners = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    painter.rect_stroke(r, 0.0, Stroke::new(1.0, Color32::BLACK), egui::StrokeKind::Middle);
    painter.extend(egui::Shape::dashed_line(&corners, Stroke::new(1.0, Color32::WHITE), 4.0, 4.0));
}
