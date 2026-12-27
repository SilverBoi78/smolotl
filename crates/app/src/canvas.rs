//! Shows the artwork and turns pointer movement into edits.

use crate::theme::Theme;
use eframe::egui::{
    self, Color32, ColorImage, PointerButton, Pos2, Rect, Sense, Stroke, TextureHandle, TextureOptions, Vec2, pos2,
    vec2,
};
use pixel_core::{Color, Compositor, Editor, FrameId, Point, Tool};

/// Screen pixels per canvas pixel. Whole numbers above 1, so pixels stay even.
const ZOOMS: [f32; 21] = [
    0.125, 0.25, 0.5, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0, 12.0, 16.0, 20.0, 24.0, 28.0, 32.0, 40.0, 48.0, 64.0,
    96.0,
];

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
    pub theme: &'a Theme,
}

/// Why a press on the canvas did not draw.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Refused {
    Playing,
    HiddenLayer,
}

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
        let refused = self.draw_with_pointer(&ctx, &response, editor, view, to_pixel);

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
        if let Some(t) = &self.texture {
            let around = if view.repeat { -1..=1 } else { 0..=0 };
            for (x, y) in around.clone().flat_map(|y| around.clone().map(move |x| (x, y))) {
                let copy = rect.translate(rect.size() * vec2(x as f32, y as f32));
                painter.image(t.id(), copy, FULL, Color32::WHITE);
            }
        }
        if grid && self.zoom >= 8.0 {
            draw_grid(&painter, everything.intersect(area), rect.min, cell, ppp);
        }
        if view.repeat {
            dashes(&painter, rect);
        }
        if let Some(s) = editor.selection().filter(|_| view.playing.is_none()) {
            let at = |x: i32, y: i32| rect.min + vec2(x as f32, y as f32) * cell;
            dashes(&painter, Rect::from_min_max(at(s.x, s.y), at(s.right(), s.bottom())));
        }
        self.cursor(&ctx, &painter, &response, editor, tool, hover.map(to_pixel), rect.min, cell);
        refused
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
    ) -> Option<Refused> {
        let tool = view.tool;
        let mut refused = None;
        let space = ctx.input(|i| i.key_down(egui::Key::Space));
        let menu_open = egui::Popup::is_any_open(ctx);
        // Every event, not just the latest position, so fast strokes stay smooth.
        for event in ctx.input(|i| i.events.clone()) {
            match event {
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
                        PointerButton::Secondary if matches!(tool, Tool::Pencil | Tool::Eraser) => Tool::Eraser,
                        _ => continue,
                    };
                    if view.playing.is_some() {
                        refused = Some(Refused::Playing);
                        continue;
                    }
                    if used != Tool::Picker && !editor.current_layer().visible {
                        refused = Some(Refused::HiddenLayer);
                        continue;
                    }
                    ctx.memory_mut(|m| m.focused().into_iter().for_each(|id| m.surrender_focus(id)));
                    self.button = Some(button);
                    editor.press(used, to_pixel(pos), modifiers.shift);
                }
                egui::Event::PointerMoved(pos) if self.button.is_some() => {
                    editor.drag(to_pixel(pos), ctx.input(|i| i.modifiers.shift));
                }
                egui::Event::PointerButton { button, pressed: false, .. } if self.button == Some(button) => {
                    self.button = None;
                    editor.release();
                }
                _ => {}
            }
        }
        // The release can get lost, for example when a system dialog takes over.
        if self.button.is_some_and(|b| !ctx.input(|i| i.pointer.button_down(b))) {
            self.button = None;
            editor.release();
        }
        refused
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
        &self,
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
        ctx.set_cursor_icon(match tool {
            _ if middle => egui::CursorIcon::Grabbing,
            _ if space => egui::CursorIcon::Grab,
            Tool::Select if editor.selection().is_some_and(|s| s.contains(at)) => egui::CursorIcon::Move,
            _ => egui::CursorIcon::Crosshair,
        });
        // Outline of the pixels the brush will touch.
        if matches!(tool, Tool::Pencil | Tool::Eraser | Tool::Shape) && !space && !middle {
            let s = editor.settings.size as i32;
            let half = (s - 1) / 2;
            let min = origin + vec2((at.x - half) as f32, (at.y - half) as f32) * cell;
            let r = Rect::from_min_size(min, Vec2::splat(s as f32 * cell));
            painter.rect_stroke(r, 0.0, Stroke::new(1.0, Color32::WHITE), egui::StrokeKind::Inside);
            painter.rect_stroke(r, 0.0, Stroke::new(1.0, Color32::BLACK), egui::StrokeKind::Outside);
        }
    }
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
