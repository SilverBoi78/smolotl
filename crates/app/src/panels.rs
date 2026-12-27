use crate::actions::Action;
use crate::adjust::{Replace, palette_picker};
use crate::app::{App, Ask};
use crate::canvas::color32;
use crate::dialogs::Dialog;
use crate::icons::Icon;
use eframe::egui::{
    self, Align, Align2, Color32, DragValue, FontId, Frame, Layout, Panel, Popup, PopupCloseBehavior, Rect, RichText,
    Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use pixel_core::{
    BrushShape, Clip, Color, Combine, Command, DEFAULT_PALETTE, Density, FillStyle, MAX_PALETTE, Paint, Reference,
    SelectKind, Settings, ShapeKind, Tool, Transform,
};

const BUTTON: f32 = 40.0;
const SWATCH: f32 = 36.0;

impl App {
    /// `Save (Ctrl+S)`
    pub fn tip(&self, name: &str, action: Action) -> String {
        match self.keymap.text(action) {
            k if k.is_empty() => name.to_owned(),
            k => format!("{name} ({k})"),
        }
    }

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
        if !self.found.is_empty() {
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
        r.on_hover_text(action.map_or(label.to_owned(), |a| self.tip(label, a)))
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
            if self.parked.is_empty() {
                ui.strong(&self.tab.name);
                if self.tab.is_unsaved() {
                    ui.colored_label(self.theme().dim, "not saved");
                }
            } else {
                const BUTTONS: f32 = 290.0;
                self.tab_strip(ui, (ui.available_width() - BUTTONS).max(120.0));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .button("Export")
                    .on_hover_text(self.tip("Export pictures, sprite sheets and GIFs", Action::Export))
                    .clicked()
                {
                    self.act(Action::Export);
                }
                let search = Action::Search;
                if self.icon_button(ui, Icon::Search, "Find a command", Some(search), false, true, 32.0).clicked() {
                    self.act(search);
                }
                let zoom = ui.button(self.tab.canvas.zoom_text()).on_hover_text("Zoom");
                Popup::menu(&zoom).show(|ui| {
                    for (name, action) in
                        [("Fit in window", Action::Fit), ("Zoom in", Action::ZoomIn), ("Zoom out", Action::ZoomOut)]
                    {
                        self.menu_item(ui, name, action);
                    }
                });
                if self
                    .icon_button(ui, Icon::Redo, "Redo", Some(Action::Redo), false, self.tab.editor.can_redo(), 32.0)
                    .clicked()
                {
                    self.act(Action::Redo);
                }
                if self
                    .icon_button(ui, Icon::Undo, "Undo", Some(Action::Undo), false, self.tab.editor.can_undo(), 32.0)
                    .clicked()
                {
                    self.act(Action::Undo);
                }
            });
        });
    }

    fn menu_item(&mut self, ui: &mut Ui, name: &str, action: Action) {
        let button = match self.keymap.text(action) {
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
                        self.open(&path);
                    }
                }
            });
        }
        self.menu_item(ui, "Import sprite sheet…", Action::ImportSheet);
        self.menu_item(ui, "Save", Action::Save);
        self.menu_item(ui, "Save as…", Action::SaveAs);
        self.menu_item(ui, "Export…", Action::Export);
        self.menu_item(ui, "Close", Action::CloseTab);
        ui.separator();
        self.menu_item(ui, "Canvas size…", Action::CanvasSize);
        self.menu_item(ui, "Trim empty edges", Action::Trim);
        self.menu_item(ui, "Replace colour…", Action::ReplaceColor);
        self.menu_item(ui, "Add outline…", Action::Outline);
        self.menu_item(ui, "Reference picture…", Action::Reference);
        ui.separator();
        let mut repeat = self.tab.repeat;
        let hint =
            self.tip("Shows copies all around, to check that edges join. Drawing wraps around too", Action::Repeat);
        if ui.checkbox(&mut repeat, "Repeat artwork").on_hover_text(hint).changed() {
            self.act(Action::Repeat);
        }
        let (mut grid, mut light) = (self.prefs.grid, !self.prefs.dark);
        if ui.checkbox(&mut grid, "Pixel grid").on_hover_text("Shows when zoomed in").changed() {
            self.act(Action::Grid);
        }
        if ui.checkbox(&mut light, "Light theme").changed() {
            self.act(Action::LightTheme);
        }
        self.menu_item(ui, "Keyboard and mouse…", Action::Shortcuts);
        if ui.button(format!("About {}", crate::APP_NAME)).clicked() {
            self.act(Action::About);
        }
        ui.separator();
        self.menu_item(ui, "Quit", Action::Quit);
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 4.0;
        // A tool that is set to something special shows that.
        let s = &self.tab.editor.settings;
        let pencil = match s.paint {
            Paint::Solid => Icon::Pencil,
            Paint::Dither => Icon::Dither,
            Paint::Shade => Icon::Shade,
        };
        let fill = if s.fill == FillStyle::Gradient { Icon::Gradient } else { Icon::Fill };
        let select = match s.select {
            SelectKind::Rectangle => Icon::Select,
            SelectKind::Lasso => Icon::Lasso,
            SelectKind::SameColor => Icon::Wand,
        };
        for (tool, icon, name, key) in [
            (Tool::Pencil, pencil, "Pencil", Action::Paint(Paint::Solid)),
            (Tool::Eraser, Icon::Eraser, "Eraser", Action::Tool(Tool::Eraser)),
            (Tool::Fill, fill, "Fill", Action::Fill(FillStyle::Solid)),
            (Tool::Shape, Icon::Shape, "Shape", Action::Tool(Tool::Shape)),
            (Tool::Select, select, "Select", Action::Select(SelectKind::Rectangle)),
            (Tool::Picker, Icon::Picker, "Pick colour", Action::Tool(Tool::Picker)),
        ] {
            if self.icon_button(ui, icon, name, Some(key), self.tool == tool, true, BUTTON).clicked() {
                self.act(Action::Tool(tool));
            }
        }
    }

    /// Buttons of which the chosen one is marked.
    fn icon_choice<T: PartialEq + Copy>(
        &mut self,
        ui: &mut Ui,
        choices: &[(T, Icon, &str, Option<Action>)],
        value: fn(&mut Settings) -> &mut T,
    ) {
        for &(this, icon, name, action) in choices {
            let chosen = *value(&mut self.tab.editor.settings) == this;
            if self.icon_button(ui, icon, name, action, chosen, true, 26.0).clicked() {
                *value(&mut self.tab.editor.settings) = this;
            }
        }
    }

    fn icon_toggle(&mut self, ui: &mut Ui, icon: Icon, name: &str, action: Action, on: bool) {
        if self.icon_button(ui, icon, name, Some(action), on, true, 26.0).clicked() {
            self.act(action);
        }
    }

    /// Only what the current tool can use.
    fn options(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.x = 4.0;
        if self.tab.placing
            && let Some(reference) = self.tab.editor.doc().reference.clone()
        {
            return self.reference_options(ui, reference);
        }
        match self.tool {
            Tool::Pencil => {
                self.icon_choice(
                    ui,
                    &[
                        (Paint::Solid, Icon::Pencil, "Plain colour", Some(Action::Paint(Paint::Solid))),
                        (Paint::Dither, Icon::Dither, "Dither: paint a pattern", Some(Action::Paint(Paint::Dither))),
                        (
                            Paint::Shade,
                            Icon::Shade,
                            "Shade: make pixels lighter or darker, using the palette",
                            Some(Action::Paint(Paint::Shade)),
                        ),
                    ],
                    |s| &mut s.paint,
                );
                ui.separator();
                match self.tab.editor.settings.paint {
                    Paint::Solid => {}
                    Paint::Dither => self.density_option(ui),
                    Paint::Shade => {
                        let s = &mut self.tab.editor.settings;
                        let hint = "The right button does the opposite";
                        ui.selectable_value(&mut s.lighten, false, "Darker").on_hover_text(hint);
                        ui.selectable_value(&mut s.lighten, true, "Lighter").on_hover_text(hint);
                        ui.separator();
                    }
                }
                self.brush_option(ui);
                self.mirror_option(ui);
            }
            Tool::Eraser => {
                self.brush_option(ui);
                self.mirror_option(ui);
            }
            Tool::Fill => {
                self.icon_choice(
                    ui,
                    &[
                        (FillStyle::Solid, Icon::Fill, "Plain colour", Some(Action::Fill(FillStyle::Solid))),
                        (FillStyle::Dither, Icon::Dither, "Dither", Some(Action::Fill(FillStyle::Dither))),
                        (FillStyle::Gradient, Icon::Gradient, "Gradient", Some(Action::Fill(FillStyle::Gradient))),
                    ],
                    |s| &mut s.fill,
                );
                ui.separator();
                match self.tab.editor.settings.fill {
                    FillStyle::Solid => {}
                    FillStyle::Dither => self.density_option(ui),
                    FillStyle::Gradient => {
                        self.gradient_option(ui);
                        ui.separator();
                    }
                }
                ui.checkbox(&mut self.tab.editor.settings.fill_connected, "Connected area only")
                    .on_hover_text("Off: covers this colour everywhere");
                if self.tab.editor.settings.fill != FillStyle::Gradient {
                    self.mirror_option(ui);
                }
            }
            Tool::Shape => {
                let s = &mut self.tab.editor.settings;
                ui.selectable_value(&mut s.shape, ShapeKind::Line, "Line");
                ui.selectable_value(&mut s.shape, ShapeKind::Rectangle, "Rectangle");
                ui.selectable_value(&mut s.shape, ShapeKind::Ellipse, "Ellipse");
                if s.shape != ShapeKind::Line {
                    ui.checkbox(&mut s.shape_filled, "Filled");
                }
                if s.shape == ShapeKind::Line || !s.shape_filled {
                    self.size_option(ui);
                }
                self.mirror_option(ui);
            }
            Tool::Select => self.select_options(ui),
            Tool::Picker => {
                ui.colored_label(self.theme().dim, "Click the artwork to use one of its colours");
            }
        }
    }

    fn reference_options(&mut self, ui: &mut Ui, old: Reference) {
        let mut new = old.clone();
        let width = old.image.width as f32;
        let label = ui.label("Reference width");
        let mut across = old.scale * width;
        let field = DragValue::new(&mut across).range(1.0..=40_000.0).speed(0.2).max_decimals(1);
        let size = ui.add(field).labelled_by(label.id).on_hover_text("In pixels of the artwork");
        if size.changed() {
            // Grows from the middle.
            let (scale, height) = (across / width, old.image.height as f32);
            new.x += (old.scale - scale) * width / 2.0;
            new.y += (old.scale - scale) * height / 2.0;
            new.scale = scale;
        }
        self.live_change(&size, size.changed(), Command::SetReference(Some(new.clone())));
        let label = ui.label("Opacity");
        let mut percent = (old.opacity as f32 / 2.55).round();
        let field = DragValue::new(&mut percent).range(0.0..=100.0).speed(1.0).fixed_decimals(0).suffix("%");
        let opacity = ui.add(field).labelled_by(label.id);
        new.opacity = (percent * 2.55).round() as u8;
        self.live_change(&opacity, opacity.changed(), Command::SetReference(Some(new.clone())));
        if ui.checkbox(&mut new.front, "In front").on_hover_text("Shows it over the artwork, not behind it").changed() {
            self.edit(Command::SetReference(Some(new)));
        }
        let more = self.icon_button(ui, Icon::More, "More for the reference", None, false, true, 26.0);
        Popup::menu(&more).show(|ui| {
            if ui.button("Fit to canvas").clicked() {
                let doc = self.tab.editor.doc();
                let Reference { x, y, scale, .. } =
                    Reference::new(Clip { colors: vec![], ..*old.image }, doc.width, doc.height);
                self.edit(Command::SetReference(Some(Reference { x, y, scale, ..old.clone() })));
            }
            if ui.button("Another picture…").clicked() {
                self.ask = Some(Ask::Reference);
            }
            self.menu_item(ui, "Paste a picture", Action::PasteReference);
            if ui.button("Remove").clicked() {
                self.edit(Command::SetReference(None));
                self.tab.placing = false;
            }
        });
        if ui.button("Done").on_hover_text("Done (Esc)").clicked() {
            self.tab.placing = false;
        }
    }

    fn density_option(&mut self, ui: &mut Ui) {
        self.icon_choice(
            ui,
            &[
                (Density::Light, Icon::DitherLight, "A quarter of the pixels", None),
                (Density::Half, Icon::DitherHalf, "Half of the pixels", None),
                (Density::Heavy, Icon::DitherHeavy, "Three quarters of the pixels", None),
            ],
            |s| &mut s.density,
        );
        ui.separator();
    }

    fn brush_option(&mut self, ui: &mut Ui) {
        if self.tab.editor.settings.stamp.is_some() {
            let s = &mut self.tab.editor.settings;
            ui.checkbox(&mut s.stamp_tinted, "My colour")
                .on_hover_text("Paint the brush's shape in the current colour");
            ui.checkbox(&mut s.stamp_apart, "Apart").on_hover_text("Leave room between copies, so they do not smear");
            if ui.button("Normal brush").clicked() {
                self.act(Action::DropBrush);
            }
            return;
        }
        self.size_option(ui);
        if self.tab.editor.settings.size == 1 {
            let on = self.tab.editor.settings.pixel_perfect;
            let name = "Pixel-perfect: removes extra corner pixels, so thin curves look clean";
            if self.icon_button(ui, Icon::PixelPerfect, name, None, on, true, 26.0).clicked() {
                self.tab.editor.settings.pixel_perfect = !on;
            }
        } else {
            self.icon_choice(
                ui,
                &[
                    (BrushShape::Round, Icon::BrushRound, "Round", None),
                    (BrushShape::Square, Icon::BrushSquare, "Square", None),
                ],
                |s| &mut s.brush,
            );
        }
    }

    fn mirror_option(&mut self, ui: &mut Ui) {
        ui.separator();
        let (x, y) = (self.tab.editor.settings.mirror_x, self.tab.editor.settings.mirror_y);
        self.icon_toggle(ui, Icon::MirrorX, "Mirror left and right", Action::MirrorX, x);
        self.icon_toggle(ui, Icon::MirrorY, "Mirror top and bottom", Action::MirrorY, y);
    }

    fn gradient_option(&mut self, ui: &mut Ui) {
        ui.label("To");
        let mut second = self.tab.editor.settings.second;
        let label =
            if second.a == 0 { "Gradient to nothing".into() } else { format!("Gradient to {}", second.to_hex()) };
        let swatch = self.swatch(ui, second, &label, false, Vec2::splat(26.0));
        Popup::from_toggle_button_response(&swatch).show(|ui| {
            palette_picker(ui, self, &mut second);
            if ui.selectable_label(second.a == 0, "Nothing (fade out)").clicked() {
                second = Color::CLEAR;
            }
        });
        self.tab.editor.settings.second = second;
        ui.checkbox(&mut self.tab.editor.settings.smooth, "Smooth")
            .on_hover_text("Uses in-between colours instead of a dither pattern");
    }

    fn select_options(&mut self, ui: &mut Ui) {
        self.icon_choice(
            ui,
            &[
                (SelectKind::Rectangle, Icon::Select, "Rectangle", Some(Action::Select(SelectKind::Rectangle))),
                (SelectKind::Lasso, Icon::Lasso, "Free shape", Some(Action::Select(SelectKind::Lasso))),
                (SelectKind::SameColor, Icon::Wand, "Same colour", Some(Action::Select(SelectKind::SameColor))),
            ],
            |s| &mut s.select,
        );
        ui.separator();
        for (icon, name, how) in [
            (Icon::Plus, "Add to selection (Shift)", Combine::Add),
            (Icon::Minus, "Take away from selection (Ctrl)", Combine::Subtract),
        ] {
            let on = self.tab.editor.settings.combine == how;
            if self.icon_button(ui, icon, name, None, on, true, 26.0).clicked() {
                self.tab.editor.settings.combine = if on { Combine::Replace } else { how };
            }
        }
        if self.tab.editor.settings.select == SelectKind::SameColor {
            ui.checkbox(&mut self.tab.editor.settings.fill_connected, "Connected")
                .on_hover_text("Off: this colour everywhere");
        }
        ui.separator();
        let Some(area) = self.tab.editor.selection() else {
            for (name, action) in [("Select all", Action::SelectAll), ("Paste", Action::Paste)] {
                if ui.button(name).on_hover_text(self.tip(name, action)).clicked() {
                    self.act(action);
                }
            }
            return;
        };
        for (icon, name, action) in [
            (Icon::FlipHorizontal, "Flip left to right", Action::Transform(Transform::FlipHorizontal)),
            (Icon::FlipVertical, "Flip upside down", Action::Transform(Transform::FlipVertical)),
            (Icon::Rotate, "Turn a quarter", Action::Transform(Transform::Rotate)),
            (Icon::Crop, "Crop canvas to selection", Action::Crop),
        ] {
            self.icon_toggle(ui, icon, name, action, false);
        }
        let more = self.icon_button(ui, Icon::More, "More for the selection", None, false, true, 26.0);
        Popup::menu(&more).show(|ui| {
            ui.set_min_width(200.0);
            for (name, action) in [
                ("Copy", Action::Copy),
                ("Cut", Action::Cut),
                ("Paste", Action::Paste),
                ("Clear", Action::Delete),
                ("Invert", Action::InvertSelection),
                ("Make a brush", Action::TakeBrush),
                ("Add outline…", Action::Outline),
            ] {
                self.menu_item(ui, name, action);
            }
        });
        if ui.button("Deselect").on_hover_text("Deselect (Esc)").clicked() {
            self.act(Action::Escape);
        }
        ui.colored_label(self.theme().dim, format!("{} × {}", area.w, area.h));
    }

    fn size_option(&mut self, ui: &mut Ui) {
        ui.label("Size");
        if ui.button("−").on_hover_text(self.tip("Smaller", Action::Smaller)).clicked() {
            self.act(Action::Smaller);
        }
        ui.label(self.tab.editor.settings.size.to_string());
        if ui.button("+").on_hover_text(self.tip("Bigger", Action::Bigger)).clicked() {
            self.act(Action::Bigger);
        }
    }

    fn colors(&mut self, ui: &mut Ui) {
        let t = self.theme();
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        let current = self.tab.editor.settings.color;
        ui.horizontal(|ui| {
            let swatch = self.swatch(ui, current, "Current colour", false, vec2(2.0 * SWATCH + 4.0, SWATCH));
            Popup::from_toggle_button_response(&swatch).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(
                |ui| {
                    let mut c = color32(Color { a: 255, ..current });
                    ui.spacing_mut().slider_width = 200.0;
                    if egui::color_picker::color_picker_color32(ui, &mut c, egui::color_picker::Alpha::Opaque) {
                        self.tab.editor.settings.color =
                            Color::rgba(c.r(), c.g(), c.b(), if current.a == 0 { 255 } else { current.a });
                    }
                },
            );
            let room =
                self.tab.editor.doc().palette.len() < MAX_PALETTE && !self.tab.editor.doc().palette.contains(&current);
            let add = ui.add_enabled(
                room,
                egui::Button::new(RichText::new("+").size(18.0)).min_size(vec2(2.0 * SWATCH + 4.0, SWATCH)),
            );
            if add
                .on_hover_text("Add this colour to the palette")
                .on_disabled_hover_text("Already in the palette")
                .clicked()
            {
                self.tab.editor.run(Command::AddColor(current));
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
            self.tab.editor.settings.color = c;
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
        egui::ScrollArea::vertical().min_scrolled_height(0.0).show(ui, |ui| {
            for (row, colors) in self.tab.editor.doc().palette.clone().chunks(4).enumerate() {
                ui.horizontal(|ui| {
                    for (i, &c) in colors.iter().enumerate() {
                        let r = self.swatch(ui, c, &c.to_hex(), c == current, Vec2::splat(SWATCH));
                        if r.clicked() {
                            self.tab.editor.settings.color = c;
                        }
                        r.context_menu(|ui| {
                            if ui.button("Replace in artwork…").clicked() {
                                self.dialog = Some(Dialog::Replace(Replace::new(self.tab.editor.doc(), c, current)));
                            }
                            if ui.button("Remove from palette").clicked() {
                                command = Some(Command::RemoveColor(row * 4 + i));
                            }
                        });
                    }
                });
            }
            if self.tab.editor.doc().palette.is_empty() {
                ui.colored_label(t.dim, "The palette is empty. Pick a colour and press + to add it.");
            }
        });
        if let Some(c) = command {
            self.tab.editor.run(c);
        }
    }

    fn palette_menu(&mut self, ui: &mut Ui) {
        if ui
            .button("Open palette…")
            .on_hover_text("GIMP, hex, JASC, Paint.NET or PNG, as found on lospec.com")
            .clicked()
        {
            self.act(Action::OpenPalette);
        }
        if ui.button("Save palette…").clicked() {
            self.act(Action::SavePalette);
        }
        ui.separator();
        let drawn = !self.tab.editor.doc().images.is_empty();
        if ui.add_enabled(drawn, egui::Button::new("Use this artwork's colours")).clicked() {
            self.act(Action::ArtworkPalette);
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
            ui.colored_label(self.theme().accent, format!("Unsaved work was found: {}", self.found[0].name()));
            if ui.button("Open it").clicked() {
                self.recover(0);
            } else if ui.button("Delete it").clicked() {
                self.found.remove(0).remove();
            }
        });
    }

    fn status(&self, ui: &Ui, area: Rect) {
        let t = self.theme();
        let doc = self.tab.editor.doc();
        let mut text = format!("{} × {}", doc.width, doc.height);
        if let Some(p) = self.tab.canvas.hover {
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
