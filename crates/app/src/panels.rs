use crate::actions::{Action, keys};
use crate::adjust::Replace;
use crate::app::{App, Ask, Next};
use crate::canvas::color32;
use crate::dialogs::Dialog;
use crate::icons::Icon;
use crate::theme;
use eframe::egui::{
    self, Align, Align2, Color32, FontId, Frame, Layout, Panel, Popup, PopupCloseBehavior, Rect, RichText, Sense,
    Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use pixel_core::{BrushShape, Color, Command, DEFAULT_PALETTE, MAX_PALETTE, ShapeKind, Tool, Transform};

const TOOLS: [(Tool, Icon, &str); 6] = [
    (Tool::Pencil, Icon::Pencil, "Pencil"),
    (Tool::Eraser, Icon::Eraser, "Eraser"),
    (Tool::Fill, Icon::Fill, "Fill"),
    (Tool::Shape, Icon::Shape, "Shape"),
    (Tool::Select, Icon::Select, "Select"),
    (Tool::Picker, Icon::Picker, "Pick colour"),
];

const BUTTON: f32 = 40.0;
const SWATCH: f32 = 36.0;

/// `Save (Ctrl+S)`
pub fn tip(name: &str, action: Action) -> String {
    match keys(action) {
        k if k.is_empty() => name.to_owned(),
        k => format!("{name} ({k})"),
    }
}

impl App {
    pub fn panels(&mut self, ui: &mut Ui) {
        let t = self.theme();
        let bar = Frame::new().fill(t.panel).inner_margin(8.0);
        Panel::top("top")
            .resizable(false)
            .frame(Frame::new().fill(t.panel).inner_margin(6.0))
            .show(ui, |ui| self.top_bar(ui));
        // The bottom strip runs under everything, so long animations have room.
        let height = self.timeline_height();
        Panel::bottom("timeline").resizable(false).exact_size(height).frame(bar).show(ui, |ui| self.timeline(ui));
        Panel::left("tools").resizable(false).exact_size(BUTTON + 16.0).frame(bar).show(ui, |ui| self.toolbar(ui));
        Panel::right("colors").resizable(false).exact_size(4.0 * SWATCH + 3.0 * 4.0 + 16.0).frame(bar).show(ui, |ui| {
            let list = Frame::new().fill(t.panel).inner_margin(egui::Margin { top: 8, ..Default::default() });
            // In a low window, colours and layers share the room and both scroll.
            let height = self.layers_height().min(ui.available_height() * 0.5);
            Panel::bottom("layers").resizable(false).exact_size(height).frame(list).show(ui, |ui| self.layers(ui));
            self.colors(ui);
        });
        if !self.recovery.found.is_empty() {
            Panel::top("recovery").resizable(false).frame(bar).show(ui, |ui| self.recovery_bar(ui));
        }
        Panel::top("options").resizable(false).exact_size(42.0).frame(bar).show(ui, |ui| {
            ui.horizontal(|ui| self.options(ui));
        });
        egui::CentralPanel::default().frame(Frame::new().fill(t.back)).show(ui, |ui| {
            let area = ui.max_rect();
            self.show_canvas(ui);
            self.status(ui, area);
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn icon_button(
        &self,
        ui: &mut Ui,
        icon: Icon,
        label: &str,
        action: Option<Action>,
        selected: bool,
        enabled: bool,
        size: f32,
    ) -> egui::Response {
        let t = self.theme();
        let (rect, r) =
            ui.allocate_exact_size(Vec2::splat(size), if enabled { Sense::click() } else { Sense::hover() });
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, selected, label));
        let hot = enabled && (r.hovered() || r.has_focus());
        ui.painter().rect_filled(
            rect,
            0.0,
            if selected {
                t.back
            } else if hot {
                t.hover
            } else {
                t.panel
            },
        );
        if selected || r.has_focus() {
            ui.painter().rect_stroke(rect, 0.0, Stroke::new(2.0, t.accent), StrokeKind::Inside);
        }
        let tint = if selected {
            t.accent
        } else if enabled {
            t.text
        } else {
            t.hover
        };
        self.icon(ui, rect.center(), icon, size - 8.0, tint);
        r.on_hover_text(action.map_or(label.to_owned(), |a| tip(label, a)))
    }

    /// Draws an icon at the largest whole multiple of its 16 pixels that fits.
    pub fn icon(&self, ui: &Ui, center: egui::Pos2, icon: Icon, room: f32, tint: Color32) {
        let ppp = ui.ctx().pixels_per_point();
        let side = 16.0 * (room * ppp / 16.0).floor().max(1.0) / ppp;
        let snap = |v: f32| (v * ppp).round() / ppp;
        let min = center - Vec2::splat(side / 2.0);
        ui.painter().image(
            self.icons.get(icon),
            Rect::from_min_size(pos2(snap(min.x), snap(min.y)), Vec2::splat(side)),
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            tint,
        );
    }

    fn top_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let menu = self.icon_button(ui, Icon::Menu, "Menu", None, false, true, 32.0);
            Popup::menu(&menu).show(|ui| {
                let room = ui.ctx().content_rect().height() - 60.0;
                egui::ScrollArea::vertical().max_height(room).min_scrolled_height(room).show(ui, |ui| self.menu(ui));
            });
            ui.strong(&self.name);
            if self.is_unsaved() {
                ui.colored_label(self.theme().dim, "not saved");
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .button("Export")
                    .on_hover_text(tip("Export pictures, sprite sheets and GIFs", Action::Export))
                    .clicked()
                {
                    self.act(Action::Export);
                }
                let zoom = ui.button(self.canvas.zoom_text()).on_hover_text("Zoom");
                Popup::menu(&zoom).show(|ui| {
                    for (name, action) in
                        [("Fit in window", Action::Fit), ("Zoom in", Action::ZoomIn), ("Zoom out", Action::ZoomOut)]
                    {
                        self.menu_item(ui, name, action);
                    }
                });
                if self
                    .icon_button(ui, Icon::Redo, "Redo", Some(Action::Redo), false, self.editor.can_redo(), 32.0)
                    .clicked()
                {
                    self.act(Action::Redo);
                }
                if self
                    .icon_button(ui, Icon::Undo, "Undo", Some(Action::Undo), false, self.editor.can_undo(), 32.0)
                    .clicked()
                {
                    self.act(Action::Undo);
                }
            });
        });
    }

    fn menu_item(&mut self, ui: &mut Ui, name: &str, action: Action) {
        let button = match keys(action) {
            k if k.is_empty() => egui::Button::new(name),
            k => egui::Button::new(name).shortcut_text(k),
        };
        if ui.add(button).clicked() {
            self.act(action);
        }
    }

    fn menu(&mut self, ui: &mut Ui) {
        ui.set_min_width(200.0);
        self.menu_item(ui, "New…", Action::New);
        self.menu_item(ui, "Open…", Action::Open);
        if !self.prefs.recent.is_empty() {
            ui.menu_button("Open recent", |ui| {
                for path in self.prefs.recent.clone() {
                    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    if ui.button(name).on_hover_text(path.to_string_lossy()).clicked() {
                        self.request(Next::Open(path));
                    }
                }
            });
        }
        self.menu_item(ui, "Import sprite sheet…", Action::ImportSheet);
        self.menu_item(ui, "Save", Action::Save);
        self.menu_item(ui, "Save as…", Action::SaveAs);
        self.menu_item(ui, "Export…", Action::Export);
        ui.separator();
        self.menu_item(ui, "Canvas size…", Action::CanvasSize);
        self.menu_item(ui, "Trim empty edges", Action::Trim);
        self.menu_item(ui, "Replace colour…", Action::ReplaceColor);
        ui.separator();
        let mut repeat = self.repeat;
        let hint = tip("Shows copies all around, to check that edges join. Drawing wraps around too", Action::Repeat);
        if ui.checkbox(&mut repeat, "Repeat artwork").on_hover_text(hint).changed() {
            self.act(Action::Repeat);
        }
        let (mut grid, mut light) = (self.prefs.grid, !self.prefs.dark);
        if ui.checkbox(&mut grid, "Pixel grid").on_hover_text("Shows when zoomed in").changed() {
            self.act(Action::Grid);
        }
        if ui.checkbox(&mut light, "Light theme").changed() {
            self.change_prefs(|p| p.dark = !light);
            theme::apply(ui.ctx(), !light);
        }
        if ui.button("Keyboard and mouse").clicked() {
            self.dialog = Some(Dialog::Shortcuts);
        }
        if ui.button(format!("About {}", crate::APP_NAME)).clicked() {
            self.dialog = Some(Dialog::About);
        }
        ui.separator();
        self.menu_item(ui, "Quit", Action::Quit);
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 4.0;
        for (tool, icon, name) in TOOLS {
            let action = Action::Tool(tool);
            if self.icon_button(ui, icon, name, Some(action), self.tool == tool, true, BUTTON).clicked() {
                self.act(action);
            }
        }
    }

    /// Only what the current tool can use.
    fn options(&mut self, ui: &mut Ui) {
        let dim = self.theme().dim;
        match self.tool {
            Tool::Pencil | Tool::Eraser => {
                self.size_option(ui);
                let s = &mut self.editor.settings;
                if s.size == 1 {
                    ui.checkbox(&mut s.pixel_perfect, "Pixel-perfect")
                        .on_hover_text("Removes extra corner pixels, so thin curves look clean");
                } else {
                    ui.selectable_value(&mut s.brush, BrushShape::Round, "Round");
                    ui.selectable_value(&mut s.brush, BrushShape::Square, "Square");
                }
            }
            Tool::Fill => {
                ui.checkbox(&mut self.editor.settings.fill_connected, "Connected area only")
                    .on_hover_text("Off: replaces this colour everywhere");
            }
            Tool::Shape => {
                let s = &mut self.editor.settings;
                ui.selectable_value(&mut s.shape, ShapeKind::Line, "Line");
                ui.selectable_value(&mut s.shape, ShapeKind::Rectangle, "Rectangle");
                ui.selectable_value(&mut s.shape, ShapeKind::Ellipse, "Ellipse");
                if s.shape != ShapeKind::Line {
                    ui.checkbox(&mut s.shape_filled, "Filled");
                }
                if s.shape == ShapeKind::Line || !s.shape_filled {
                    self.size_option(ui);
                }
            }
            Tool::Select => match self.editor.selection() {
                Some(r) => {
                    ui.label(format!("{} × {}", r.w, r.h));
                    for (name, action) in [
                        ("Copy", Action::Copy),
                        ("Cut", Action::Cut),
                        ("Paste", Action::Paste),
                        ("Clear", Action::Delete),
                        ("Deselect", Action::Escape),
                    ] {
                        if ui.button(name).on_hover_text(tip(name, action)).clicked() {
                            self.act(action);
                        }
                    }
                    for (icon, name, action) in [
                        (Icon::FlipHorizontal, "Flip left to right", Action::Transform(Transform::FlipHorizontal)),
                        (Icon::FlipVertical, "Flip upside down", Action::Transform(Transform::FlipVertical)),
                        (Icon::Rotate, "Turn a quarter", Action::Transform(Transform::Rotate)),
                        (Icon::Crop, "Crop canvas to selection", Action::Crop),
                    ] {
                        if self.icon_button(ui, icon, name, Some(action), false, true, 26.0).clicked() {
                            self.act(action);
                        }
                    }
                }
                None => {
                    ui.colored_label(dim, "Drag to select, then drag the selection to move it");
                    for (name, action) in [("Select all", Action::SelectAll), ("Paste", Action::Paste)] {
                        if ui.button(name).on_hover_text(tip(name, action)).clicked() {
                            self.act(action);
                        }
                    }
                }
            },
            Tool::Picker => {
                ui.colored_label(dim, "Click the artwork to use one of its colours");
            }
        }
    }

    fn size_option(&mut self, ui: &mut Ui) {
        ui.label("Size");
        if ui.button("−").on_hover_text(tip("Smaller", Action::Smaller)).clicked() {
            self.act(Action::Smaller);
        }
        ui.label(self.editor.settings.size.to_string());
        if ui.button("+").on_hover_text(tip("Bigger", Action::Bigger)).clicked() {
            self.act(Action::Bigger);
        }
    }

    fn colors(&mut self, ui: &mut Ui) {
        let t = self.theme();
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        let current = self.editor.settings.color;
        ui.horizontal(|ui| {
            let swatch = self.swatch(ui, current, "Current colour", false, vec2(2.0 * SWATCH + 4.0, SWATCH));
            Popup::from_toggle_button_response(&swatch).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(
                |ui| {
                    let mut c = color32(Color { a: 255, ..current });
                    ui.spacing_mut().slider_width = 200.0;
                    if egui::color_picker::color_picker_color32(ui, &mut c, egui::color_picker::Alpha::Opaque) {
                        self.editor.settings.color =
                            Color::rgba(c.r(), c.g(), c.b(), if current.a == 0 { 255 } else { current.a });
                    }
                },
            );
            let room = self.editor.doc().palette.len() < MAX_PALETTE && !self.editor.doc().palette.contains(&current);
            let add = ui.add_enabled(
                room,
                egui::Button::new(RichText::new("+").size(18.0)).min_size(vec2(2.0 * SWATCH + 4.0, SWATCH)),
            );
            if add
                .on_hover_text("Add this colour to the palette")
                .on_disabled_hover_text("Already in the palette")
                .clicked()
            {
                self.editor.run(Command::AddColor(current));
            }
        });
        let field_id = ui.make_persistent_id("hex");
        if !ui.memory(|m| m.has_focus(field_id)) {
            self.hex = current.to_hex();
        }
        let field = egui::TextEdit::singleline(&mut self.hex)
            .id(field_id)
            .desired_width(f32::INFINITY)
            .font(egui::TextStyle::Monospace);
        if ui.add(field).on_hover_text("Colour code").changed()
            && let Some(c) = Color::from_hex(&self.hex)
        {
            self.editor.settings.color = c;
        }
        ui.add_space(4.0);
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Palette");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let more = self.icon_button(ui, Icon::More, "Palette menu", None, false, true, 26.0);
                Popup::menu(&more).show(|ui| self.palette_menu(ui));
            });
        });

        let mut command = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            for (row, colors) in self.editor.doc().palette.clone().chunks(4).enumerate() {
                ui.horizontal(|ui| {
                    for (i, &c) in colors.iter().enumerate() {
                        let r = self.swatch(ui, c, &c.to_hex(), c == current, Vec2::splat(SWATCH));
                        if r.clicked() {
                            self.editor.settings.color = c;
                        }
                        r.context_menu(|ui| {
                            if ui.button("Replace in artwork…").clicked() {
                                self.dialog = Some(Dialog::Replace(Replace::new(self.editor.doc(), c, current)));
                            }
                            if ui.button("Remove from palette").clicked() {
                                command = Some(Command::RemoveColor(row * 4 + i));
                            }
                        });
                    }
                });
            }
            if self.editor.doc().palette.is_empty() {
                ui.colored_label(t.dim, "The palette is empty. Pick a colour and press + to add it.");
            }
        });
        if let Some(c) = command {
            self.editor.run(c);
        }
    }

    fn palette_menu(&mut self, ui: &mut Ui) {
        if ui
            .button("Open palette…")
            .on_hover_text("GIMP, hex, JASC, Paint.NET or PNG, as found on lospec.com")
            .clicked()
        {
            self.ask = Some(Ask::OpenPalette);
        }
        if ui.button("Save palette…").clicked() {
            self.ask = Some(Ask::SavePalette);
        }
        ui.separator();
        let drawn = !self.editor.doc().images.is_empty();
        if ui.add_enabled(drawn, egui::Button::new("Use this artwork's colours")).clicked() {
            self.edit(Command::SetPalette(self.editor.doc().used_colors()));
        }
        if ui.button("Use the default palette").clicked() {
            self.edit(Command::SetPalette(DEFAULT_PALETTE.to_vec()));
        }
        ui.separator();
        self.menu_item(ui, "Replace colour…", Action::ReplaceColor);
    }

    pub fn swatch(&self, ui: &mut Ui, color: Color, label: &str, selected: bool, size: Vec2) -> egui::Response {
        let t = self.theme();
        let (rect, r) = ui.allocate_exact_size(size, Sense::click());
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, label));
        egui::color_picker::show_color_at(ui.painter(), color32(color), rect);
        let hot = r.hovered() || r.has_focus();
        ui.painter().rect_stroke(rect, 0.0, Stroke::new(2.0, if hot { t.text } else { t.line }), StrokeKind::Inside);
        if selected {
            ui.painter().rect_stroke(rect, 0.0, Stroke::new(3.0, t.text), StrokeKind::Inside);
            ui.painter().rect_stroke(rect.shrink(3.0), 0.0, Stroke::new(2.0, t.back), StrokeKind::Inside);
        }
        r.on_hover_text(label)
    }

    fn recovery_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.colored_label(self.theme().accent, format!("Unsaved work was found: {}", self.recovery.found[0].name()));
            if ui.button("Open it").clicked() {
                self.request(Next::Recover(0));
            } else if ui.button("Delete it").clicked() {
                self.recovery.found.remove(0).remove();
            }
        });
    }

    fn status(&self, ui: &Ui, area: Rect) {
        let t = self.theme();
        let doc = self.editor.doc();
        let mut text = format!("{} × {}", doc.width, doc.height);
        if let Some(p) = self.canvas.hover {
            text += &format!("    {}, {}", p.x, p.y);
        }
        let label = |text: String, at: egui::Pos2, align: Align2, color: Color32| {
            let galley = ui.painter().layout_no_wrap(text, FontId::proportional(13.0), color);
            let rect = align.anchor_size(at, galley.size());
            ui.painter().rect_filled(rect.expand2(vec2(8.0, 4.0)), 0.0, t.back);
            ui.painter().galley(rect.min, galley, color);
        };
        label(text, area.left_bottom() + vec2(12.0, -8.0), Align2::LEFT_BOTTOM, t.dim);
        if let Some((notice, _)) = &self.notice {
            label(notice.clone(), area.right_bottom() + vec2(-12.0, -8.0), Align2::RIGHT_BOTTOM, t.accent);
        }
    }
}
