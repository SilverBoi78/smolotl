//! Windows for canvas size, replacing a colour and cutting up a sprite sheet.

use crate::app::App;
use crate::canvas::color32;
use crate::theme::Theme;
use eframe::egui::{
    self, Button, ColorImage, DragValue, Pos2, Rect, Response, RichText, Sense, Stroke, StrokeKind, TextureHandle,
    TextureOptions, Ui, Vec2, pos2, vec2,
};
use pixel_core::{Clip, Color, Command, Document, MAX_SIZE, Reference, Scope};
use pixel_io::Grid;
use std::path::Path;

fn number(ui: &mut Ui, name: &str, value: &mut usize, range: std::ops::RangeInclusive<usize>) -> Response {
    let label = ui.label(name);
    ui.add(DragValue::new(value).range(range)).labelled_by(label.id)
}

// ---- canvas size ----

pub struct CanvasSize {
    /// Stretch the artwork too, instead of adding or cutting edges.
    scale: bool,
    pub width: usize,
    pub height: usize,
    /// Where the old canvas sits in the new one: 0, 1 or 2 across and down.
    anchor: (i32, i32),
    keep_shape: bool,
}

impl CanvasSize {
    pub fn new(doc: &Document) -> Self {
        CanvasSize { scale: false, width: doc.width, height: doc.height, anchor: (1, 1), keep_shape: true }
    }

    pub fn show(&mut self, ui: &mut Ui, doc: &Document, t: &Theme) {
        ui.heading("Canvas size");
        ui.horizontal(|ui| {
            for (scale, name) in [(false, "Add or cut edges"), (true, "Scale the artwork")] {
                if ui.selectable_label(self.scale == scale, name).clicked() && self.scale != scale {
                    *self = CanvasSize { scale, ..CanvasSize::new(doc) };
                }
            }
        });
        ui.horizontal(|ui| {
            let wide = number(ui, "Width", &mut self.width, 1..=MAX_SIZE).changed();
            let high = number(ui, "Height", &mut self.height, 1..=MAX_SIZE).changed();
            ui.colored_label(t.dim, "pixels");
            if self.scale && self.keep_shape {
                let follow = |n: usize, from: usize, to: usize| ((n * to + from / 2) / from).clamp(1, MAX_SIZE);
                if wide {
                    self.height = follow(self.width, doc.width, doc.height);
                } else if high {
                    self.width = follow(self.height, doc.height, doc.width);
                }
            }
        });
        if self.scale {
            ui.horizontal(|ui| {
                let half = doc.width.is_multiple_of(2) && doc.height.is_multiple_of(2);
                let sizes = [(half, "½×", 1, 2), (true, "2×", 2, 1), (true, "3×", 3, 1), (true, "4×", 4, 1)];
                for (fits, name, up, down) in sizes {
                    let (w, h) = (doc.width * up / down, doc.height * up / down);
                    if fits
                        && w.max(h) <= MAX_SIZE
                        && ui.selectable_label((self.width, self.height) == (w, h), name).clicked()
                    {
                        (self.width, self.height) = (w, h);
                    }
                }
                ui.checkbox(&mut self.keep_shape, "Keep proportions");
            });
            ui.colored_label(t.dim, "No new colours appear. Whole multiples look best.");
        } else {
            ui.horizontal(|ui| {
                ui.label("Artwork goes");
                ui.vertical(|ui| self.anchor_picker(ui, t));
            });
            if self.width < doc.width || self.height < doc.height {
                ui.colored_label(t.accent, "Artwork outside the new size is cut off, in every frame.");
            } else {
                ui.colored_label(t.dim, "Applies to every layer and frame.");
            }
        }
    }

    fn anchor_picker(&mut self, ui: &mut Ui, t: &Theme) {
        ui.spacing_mut().item_spacing = Vec2::splat(3.0);
        for (y, row) in ["Top", "Middle", "Bottom"].into_iter().enumerate() {
            ui.horizontal(|ui| {
                for (x, column) in ["left", "centre", "right"].into_iter().enumerate() {
                    let place = (x as i32, y as i32);
                    let (rect, r) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                    let chosen = self.anchor == place;
                    let name = format!("{row} {column}");
                    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, chosen, &name));
                    ui.painter().rect_filled(rect, 0.0, if chosen { t.accent } else { t.back });
                    let edge = if r.hovered() || r.has_focus() { t.text } else { t.line };
                    ui.painter().rect_stroke(rect, 0.0, Stroke::new(2.0, edge), StrokeKind::Inside);
                    if r.on_hover_text(name).clicked() {
                        self.anchor = place;
                    }
                }
            });
        }
    }

    pub fn command(&self, doc: &Document) -> Command {
        let (width, height) = (self.width, self.height);
        if self.scale {
            return Command::ScaleArtwork { width, height };
        }
        let shift = |new: usize, old: usize, anchor: i32| (new as i32 - old as i32) * anchor / 2;
        let (dx, dy) = (shift(width, doc.width, self.anchor.0), shift(height, doc.height, self.anchor.1));
        Command::ResizeCanvas { width, height, dx, dy }
    }
}

// ---- replace a colour ----

pub struct Replace {
    /// The old and the new colour.
    pub colors: [Color; 2],
    /// Which of them a click on the palette sets.
    active: usize,
    /// Colours in the artwork. Counting them takes a while in large ones.
    used: Vec<Color>,
    scope: Scope,
    palette: bool,
}

impl Replace {
    pub fn new(doc: &Document, from: Color, to: Color) -> Self {
        Replace { colors: [from, to], active: 1, used: doc.used_colors(), scope: Scope::Everything, palette: true }
    }

    pub fn show(&mut self, ui: &mut Ui, app: &App, t: &Theme) {
        let doc = app.tab.editor.doc();
        ui.heading("Replace colour");
        ui.horizontal(|ui| {
            for (i, name) in ["This colour", "becomes"].into_iter().enumerate() {
                ui.label(name);
                let c = self.colors[i];
                let label = format!("{name} {}", if c.a == 0 { "nothing".into() } else { c.to_hex() });
                if app.swatch(ui, c, &label, self.active == i, vec2(56.0, 36.0)).clicked() {
                    self.active = i;
                }
            }
        });
        let which = ["Choose the colour to replace:", "Choose the new colour:"][self.active];
        ui.colored_label(t.dim, which);
        // The colours in use may not be in the palette, and the other way round.
        if self.active == 0 {
            swatches(ui, app, &self.used, &mut self.colors[0]);
        } else {
            palette_picker(ui, app, &mut self.colors[1]);
        }
        if self.active == 1 && ui.selectable_label(self.colors[1].a == 0, "Nothing (erase)").clicked() {
            self.colors[1] = Color::CLEAR;
        }
        ui.horizontal(|ui| {
            ui.label("In");
            let all = if doc.frames.len() > 1 { "Whole animation" } else { "All layers" };
            ui.selectable_value(&mut self.scope, Scope::Everything, all);
            if doc.frames.len() > 1 {
                ui.selectable_value(&mut self.scope, Scope::Frame, "This frame");
            }
            ui.selectable_value(&mut self.scope, Scope::Layer, "This layer");
        });
        ui.checkbox(&mut self.palette, "Change it in the palette too");
    }

    pub fn command(&self) -> Command {
        let [from, to] = self.colors;
        Command::ReplaceColor { from, to, scope: self.scope, palette: self.palette }
    }
}

// ---- outline ----

pub struct Outline {
    color: Color,
    inside: bool,
    corners: bool,
    everywhere: bool,
}

impl Outline {
    pub fn new(color: Color) -> Self {
        Outline { color, inside: false, corners: false, everywhere: true }
    }

    pub fn show(&mut self, ui: &mut Ui, app: &App, t: &Theme) {
        let doc = app.tab.editor.doc();
        ui.heading("Add outline");
        ui.colored_label(t.dim, format!("Around everything on {}.", app.tab.editor.current_layer().name));
        palette_picker(ui, app, &mut self.color);
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.inside, false, "Outside");
            ui.selectable_value(&mut self.inside, true, "Inside");
            ui.checkbox(&mut self.corners, "Fill corners").on_hover_text("Makes a heavier line");
        });
        if doc.frames.len() > 1 {
            ui.checkbox(&mut self.everywhere, "In every frame");
        }
    }

    pub fn command(&self) -> Command {
        let Outline { color, inside, corners, everywhere } = *self;
        Command::Outline { color, inside, corners, everywhere }
    }
}

/// The palette, to choose one colour from.
pub fn palette_picker(ui: &mut Ui, app: &App, color: &mut Color) {
    let mut colors = app.tab.editor.doc().palette.clone();
    if color.a != 0 && !colors.contains(color) {
        colors.push(*color);
    }
    swatches(ui, app, &colors, color);
}

fn swatches(ui: &mut Ui, app: &App, colors: &[Color], chosen: &mut Color) {
    egui::ScrollArea::vertical().max_height(150.0).show(ui, |ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(4.0);
        for row in colors.chunks(10) {
            ui.horizontal(|ui| {
                for &c in row.iter().filter(|c| c.a != 0) {
                    let name = format!("Use {}", c.to_hex());
                    if app.swatch(ui, c, &name, c == *chosen, Vec2::splat(28.0)).clicked() {
                        *chosen = c;
                    }
                }
            });
        }
    });
}

// ---- sprite sheets ----

pub struct SheetImport {
    pub name: String,
    pub clip: Clip,
    pub grid: Grid,
    pub skip_empty: bool,
    preview: TextureHandle,
}

impl SheetImport {
    pub fn new(ctx: &egui::Context, name: String, clip: Clip) -> Self {
        // Sheets can be larger than a graphics card allows.
        let shrink = clip.width.max(clip.height).div_ceil(1024).max(1);
        let (w, h) = (clip.width.div_ceil(shrink), clip.height.div_ceil(shrink));
        let pixels = (0..w * h).map(|i| color32(clip.colors[i / w * shrink * clip.width + i % w * shrink]));
        let image = ColorImage::new([w, h], pixels.collect());
        let options = TextureOptions { minification: egui::TextureFilter::Linear, ..TextureOptions::NEAREST };
        let grid = Grid::guess(clip.width, clip.height);
        SheetImport { name, grid, skip_empty: true, preview: ctx.load_texture("sheet", image, options), clip }
    }

    /// Returns whether at least one frame fits.
    pub fn show(&mut self, ui: &mut Ui, t: &Theme) -> bool {
        ui.heading("Import sprite sheet");
        let (w, h) = (self.clip.width, self.clip.height);
        let room = vec2(440.0, (ui.ctx().content_rect().height() - 290.0).clamp(80.0, 260.0));
        let sheet = vec2(w as f32, h as f32);
        let (area, _) = ui.allocate_exact_size(room, Sense::hover());
        let place = Rect::from_center_size(area.center(), sheet * (room / sheet).min_elem().min(8.0));
        let painter = ui.painter_at(area);
        painter.rect_filled(place, 0.0, egui::Color32::from_gray(0xcf));
        let full = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        painter.image(self.preview.id(), place, full, egui::Color32::WHITE);
        let scale = place.width() / sheet.x;
        // Tiny frames would turn the preview into a solid block of lines.
        if self.grid.width.min(self.grid.height) as f32 * scale >= 4.0 {
            for c in self.grid.cells(w, h) {
                let min = place.min + vec2(c.x as f32, c.y as f32) * scale;
                let cell = Rect::from_min_size(min, vec2(c.w as f32, c.h as f32) * scale);
                painter.rect_stroke(cell, 0.0, Stroke::new(3.0, t.line), StrokeKind::Inside);
                painter.rect_stroke(cell.shrink(1.0), 0.0, Stroke::new(1.0, t.accent), StrokeKind::Inside);
            }
        }
        ui.horizontal(|ui| {
            number(ui, "Frame width", &mut self.grid.width, 1..=w.min(MAX_SIZE));
            number(ui, "Frame height", &mut self.grid.height, 1..=h.min(MAX_SIZE));
        });
        ui.horizontal(|ui| {
            number(ui, "Border", &mut self.grid.border, 0..=w.min(h) / 2)
                .on_hover_text("Unused pixels around the whole sheet");
            number(ui, "Gap", &mut self.grid.gap, 0..=w.max(h)).on_hover_text("Unused pixels between frames");
            ui.checkbox(&mut self.skip_empty, "Leave out empty frames");
        });
        let (across, down) = self.grid.counts(w, h);
        let text = match across * down {
            0 => "No frame of this size fits.".to_owned(),
            n => format!("{w} × {h} pixels: {across} across, {down} down, {n} frames at most."),
        };
        ui.colored_label(if across * down == 0 { t.accent } else { t.dim }, text);
        across * down > 0
    }
}

impl App {
    pub fn open_sheet(&mut self, ctx: &egui::Context, path: &Path) {
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let clip = std::fs::read(path).map_err(Into::into).and_then(|bytes| pixel_io::decode_sheet(&bytes));
        match clip {
            Ok(clip) => self.dialog = Some(crate::dialogs::Dialog::Sheet(SheetImport::new(ctx, name, clip))),
            Err(e) => self.fail(&format!("Could not open {name}"), e),
        }
    }

    pub fn import_sheet(&mut self, sheet: SheetImport) {
        match pixel_io::cut_sheet(&sheet.clip, sheet.grid, sheet.skip_empty) {
            Ok(doc) => {
                let n = doc.frames.len();
                self.add_tab(doc, None, sheet.name);
                self.say(format!("Imported {n} frame{}", if n == 1 { "" } else { "s" }));
            }
            Err(e) => {
                self.fail("Could not import the sheet", e);
            }
        }
    }

    pub fn open_palette(&mut self, path: &Path) {
        let colors = std::fs::read(path).map_err(Into::into).and_then(|bytes| pixel_io::open_palette(&bytes));
        match colors {
            Ok(colors) => {
                self.say(format!("{} colours. Undo brings the old palette back.", colors.len()));
                self.edit(Command::SetPalette(colors));
            }
            Err(e) => self.fail("Could not open the palette", e),
        }
    }

    pub fn open_reference(&mut self, path: &Path) {
        match std::fs::read(path).map_err(Into::into).and_then(|bytes| pixel_io::open_picture(&bytes)) {
            Ok(clip) => self.set_reference(clip),
            Err(e) => self.fail("Could not open the picture", e),
        }
    }

    pub fn set_reference(&mut self, clip: Clip) {
        if clip.colors.is_empty() {
            return;
        }
        let doc = self.tab.editor.doc();
        let new = Reference::new(pixel_io::shrink_picture(clip), doc.width, doc.height);
        self.edit(Command::SetReference(Some(new)));
        self.tab.placing = true;
        self.say("Drag the picture to where you want it");
    }

    pub fn save_palette(&mut self, path: &Path) {
        let bytes = pixel_io::write_palette(&self.tab.editor.doc().palette, path);
        match pixel_io::write_atomically(path, &bytes) {
            Ok(()) => self.say("Palette saved"),
            Err(e) => self.fail("Could not save the palette", e),
        }
    }

    pub fn replace_color(&mut self, replace: &Replace) {
        let before = self.tab.editor.revision();
        self.edit(replace.command());
        if self.tab.editor.revision() == before {
            self.say("Nothing there uses that colour");
        }
    }

    pub fn about(&mut self, ui: &mut Ui) {
        let mascot = self.mascot.get_or_insert_with(|| crate::mascot::Mascot::load(ui.ctx()));
        ui.horizontal(|ui| {
            mascot.show(ui, 6.0);
            ui.vertical(|ui| {
                ui.add_space(16.0);
                ui.label(RichText::new(crate::APP_NAME).size(26.0).strong());
                ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
                ui.add_space(6.0);
                ui.label("Pixel art and animation for games.");
                ui.label("Free software under the GPL, version 3 or later.");
                ui.add_space(6.0);
                ui.label("Default palette: Sweetie 16 by GrafxKid");
            });
        });
    }
}

/// The main button of a window and Cancel. `Some(true)` is the main one.
pub fn choice(ui: &mut Ui, name: &str, possible: bool, t: &Theme) -> Option<bool> {
    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let button = Button::new(RichText::new(name).color(t.panel)).fill(t.accent);
        if ui.add_enabled(possible, button).clicked() || (enter && possible) {
            return Some(true);
        }
        ui.button("Cancel").clicked().then_some(false)
    })
    .inner
}
