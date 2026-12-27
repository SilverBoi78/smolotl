//! The strip of frames at the bottom, and the list of layers.

use crate::actions::Action;
use crate::app::App;
use crate::dialogs::Dialog;
use crate::icons::Icon;
use eframe::egui::{
    self, Align, Align2, Color32, DragValue, FontId, Key, Layout, Pos2, Rect, Sense, Slider, Stroke, StrokeKind,
    TextEdit, TextureHandle, Ui, Vec2, pos2, vec2,
};
use pixel_core::{Command, Direction, FrameId, Layer, LayerId, Tag};

const CELL: f32 = 48.0;
const GAP: f32 = 6.0;
const ROW: f32 = 32.0;
const TAG_ROW: f32 = 18.0;
/// How many layers show before the list scrolls.
const ROWS: usize = 6;

impl App {
    // ---- frames ----

    pub fn timeline_height(&self) -> f32 {
        let doc = self.editor.doc();
        if doc.frames.len() == 1 {
            return 42.0;
        }
        16.0 + 26.0 + 8.0 + CELL + 18.0 + if doc.tags.is_empty() { 0.0 } else { TAG_ROW }
    }

    pub fn timeline(&mut self, ui: &mut Ui) {
        if self.editor.doc().frames.len() == 1 {
            ui.horizontal(|ui| {
                if ui.button("Animate").on_hover_text(self.tip("Add a second frame", Action::AddFrame)).clicked() {
                    self.act(Action::AddFrame);
                }
                ui.colored_label(self.theme().dim, "Add a frame to start an animation");
            });
            return;
        }
        self.timeline_controls(ui);
        egui::ScrollArea::horizontal().auto_shrink(false).show(ui, |ui| self.frames(ui));
    }

    fn timeline_controls(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let playing = self.playback.is_some();
            let (icon, name) = if playing { (Icon::Stop, "Stop") } else { (Icon::Play, "Play") };
            if self.icon_button(ui, icon, name, Some(Action::Play), playing, true, 26.0).clicked() {
                self.act(Action::Play);
            }
            let mut onion = self.prefs.onion;
            let hint =
                self.tip("Shows the frames before (red) and after (blue) through the current layer", Action::Onion);
            if ui.checkbox(&mut onion, "Onion skin").on_hover_text(hint).changed() {
                self.act(Action::Onion);
            }
            let doc = self.editor.doc();
            let old = doc.duration(self.editor.frame());
            let even = doc.frames.iter().all(|f| f.duration_ms == old);
            let mut ms = old;
            let label = ui.label("Frame time");
            let field =
                ui.add(DragValue::new(&mut ms).range(10..=60_000).speed(5.0).suffix(" ms")).labelled_by(label.id);
            let field = field.on_hover_text(format!("About {:.0} frames per second", 1000.0 / old as f32));
            self.live_change(&field, ms != old, Command::SetDuration(ms));
            if !even && ui.button("Use for all").on_hover_text("Give every frame this time").clicked() {
                self.edit(Command::SetAllDurations(old));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Add tag…").on_hover_text("Name a run of frames, such as walk or jump").clicked() {
                    self.dialog = Some(self.new_tag());
                }
                let text = format!("Frame {} of {}", self.editor.frame_index() + 1, self.editor.doc().frames.len());
                ui.colored_label(self.theme().dim, text);
            });
        });
    }

    /// Runs a command from a slider or number field, as one undo step per drag.
    fn live_change(&mut self, field: &egui::Response, changed: bool, command: Command) {
        if changed {
            self.playback = None;
            if field.dragged() { self.editor.run_live(command) } else { self.editor.run(command) }
        }
        if field.drag_stopped() {
            self.editor.end_live();
        }
    }

    pub fn new_tag(&self) -> Dialog {
        let (at, last) = (self.editor.frame_index() + 1, self.editor.doc().frames.len());
        Dialog::Tag { index: None, name: String::new(), from: at, to: last, direction: Direction::Forward }
    }

    fn frames(&mut self, ui: &mut Ui) {
        let t = self.theme();
        let doc = self.editor.doc().clone();
        let (layer, frame) = (self.editor.layer(), self.editor.frame());
        let playing = self.playing;
        let pitch = CELL + GAP;
        let tags_height = if doc.tags.is_empty() { 0.0 } else { TAG_ROW };
        let size = vec2((doc.frames.len() + 1) as f32 * pitch, tags_height + CELL + 14.0);
        let (area, _) = ui.allocate_exact_size(size, Sense::hover());
        let top = area.top() + tags_height;
        let cell = |i: usize| Rect::from_min_size(pos2(area.left() + i as f32 * pitch, top), Vec2::splat(CELL));

        // Tags further down the list cover earlier ones, so short ones go last.
        let mut order: Vec<usize> = (0..doc.tags.len()).collect();
        let length = |i: &usize| {
            let (a, b) = doc.tag_range(&doc.tags[*i]);
            std::cmp::Reverse(b - a)
        };
        order.sort_by_key(length);
        for i in order {
            let tag = &doc.tags[i];
            let (a, b) = doc.tag_range(tag);
            let bar = Rect::from_min_max(pos2(cell(a).left(), area.top()), pos2(cell(b).right(), area.top() + 15.0));
            let r = ui.interact(bar, ui.scope_id().with(("tag", i)), Sense::click());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Tag {}", tag.name)));
            let painter = ui.painter().with_clip_rect(bar.intersect(ui.clip_rect()));
            painter.rect_filled(bar, 0.0, if r.hovered() { t.hover } else { t.back });
            painter.rect_stroke(bar, 0.0, Stroke::new(1.0, t.accent), StrokeKind::Inside);
            painter.text(
                bar.left_center() + vec2(5.0, 0.0),
                Align2::LEFT_CENTER,
                &tag.name,
                FontId::proportional(11.0),
                t.text,
            );
            if r.on_hover_text("Click to change this tag").clicked() {
                self.dialog = Some(Dialog::Tag {
                    index: Some(i),
                    name: tag.name.clone(),
                    from: a + 1,
                    to: b + 1,
                    direction: tag.direction,
                });
            }
        }

        let mut command = None;
        for (i, f) in doc.frames.iter().enumerate() {
            let rect = cell(i);
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let r = ui.interact(rect, ui.scope_id().with(("frame", f.id)), Sense::click_and_drag());
            let label = format!("Frame {}", i + 1);
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, f.id == frame, &label));
            let picture = self.thumbs.get(ui.ctx(), &doc, f.id, None);
            self.thumbnail(ui, rect, &picture);
            // While playing, the frame on screen is marked instead of the edited one.
            let marked = playing.unwrap_or(frame) == f.id;
            let (width, color) = if marked {
                (3.0, t.accent)
            } else if r.hovered() {
                (2.0, t.text)
            } else {
                (2.0, t.line)
            };
            ui.painter().rect_stroke(rect, 0.0, Stroke::new(width, color), StrokeKind::Outside);
            let number = rect.center_bottom() + vec2(0.0, 4.0);
            let color = if marked { t.accent } else { t.dim };
            ui.painter().text(number, Align2::CENTER_TOP, (i + 1).to_string(), FontId::proportional(11.0), color);
            // A link between neighbours that share this layer's drawing.
            let image = |i: usize| doc.cels.get(&(layer, doc.frames[i].id));
            if i > 0 && image(i).is_some() && image(i) == image(i - 1) {
                let link = Rect::from_min_max(
                    pos2(rect.left() - GAP - 8.0, rect.bottom() - 7.0),
                    pos2(rect.left() + 8.0, rect.bottom() - 3.0),
                );
                ui.painter().rect_filled(link.expand(1.0), 0.0, t.line);
                ui.painter().rect_filled(link, 0.0, t.text);
            }

            if r.clicked() || r.secondary_clicked() || r.drag_started() {
                self.go_to_frame(f.id);
            }
            if let Some(pointer) = r.interact_pointer_pos().filter(|_| r.dragged() || r.drag_stopped()) {
                let to = (((pointer.x - area.left()) / pitch).floor().max(0.0) as usize).min(doc.frames.len() - 1);
                if r.drag_stopped() {
                    command = Some(Command::MoveFrame(to));
                } else if to != i {
                    let x = if to > i { cell(to).right() + GAP / 2.0 } else { cell(to).left() - GAP / 2.0 };
                    ui.painter().vline(x, rect.y_range(), Stroke::new(3.0, t.accent));
                }
            }
            r.context_menu(|ui| {
                let items = [
                    ("Duplicate", true, Command::AddFrame { copy: true }),
                    ("Add empty frame", true, Command::AddFrame { copy: false }),
                    (
                        "Share drawing with previous frame",
                        i > 0 && (image(i).is_none() || image(i) != image(i - 1)),
                        Command::ShareCel,
                    ),
                    ("Make drawing separate", doc.is_shared(layer, f.id), Command::UnshareCel),
                    ("Delete", true, Command::RemoveFrame),
                ];
                for (name, enabled, action) in items {
                    if name == "Delete" {
                        if ui.button("New tag from here…").clicked() {
                            self.dialog = Some(self.new_tag());
                        }
                        ui.separator();
                    }
                    if ui.add_enabled(enabled, egui::Button::new(name)).clicked() {
                        command = Some(action);
                    }
                }
            });
        }
        let plus = cell(doc.frames.len());
        let r = ui.interact(plus, ui.scope_id().with("add frame"), Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Add frame"));
        ui.painter().rect_filled(plus, 0.0, if r.hovered() { t.hover } else { t.panel });
        ui.painter().rect_stroke(plus, 0.0, Stroke::new(2.0, t.line), StrokeKind::Outside);
        ui.painter().text(plus.center(), Align2::CENTER_CENTER, "+", FontId::proportional(22.0), t.text);
        if r.on_hover_text(self.tip("Add a copy of the current frame", Action::AddFrame)).clicked() {
            self.act(Action::AddFrame);
        }
        if let Some(c) = command {
            self.edit(c);
        }

        // Follow the current frame when it changes, but let the user scroll away.
        let shown = playing.unwrap_or(self.editor.frame());
        if self.scrolled_to != Some(shown) {
            self.scrolled_to = Some(shown);
            let at = self.editor.doc().frame_index(shown).unwrap_or(0);
            ui.scroll_to_rect(cell(at).expand2(vec2(pitch, 0.0)), None);
        }
    }

    fn thumbnail(&self, ui: &Ui, rect: Rect, picture: &TextureHandle) {
        ui.painter().rect_filled(rect, 0.0, Color32::from_gray(0xcf));
        let size = picture.resolution_vec2();
        let place = Rect::from_center_size(rect.center(), size * (rect.size() / size).min_elem());
        ui.painter().image(picture.id(), place, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
    }

    pub fn go_to_frame(&mut self, frame: FrameId) {
        self.playback = None;
        self.editor.go_to_frame(frame);
    }

    /// Runs a command that changes frames or layers, which ends the preview.
    pub fn edit(&mut self, command: Command) {
        self.playback = None;
        self.editor.run(command);
    }

    // ---- layers ----

    pub fn layers_height(&self) -> f32 {
        let n = self.editor.doc().layers.len();
        let opacity = if self.shows_opacity() { 30.0 } else { 0.0 };
        12.0 + 26.0 + 6.0 + n.min(ROWS) as f32 * (ROW + 2.0) + opacity
    }

    /// One solid layer needs no opacity slider.
    fn shows_opacity(&self) -> bool {
        self.editor.doc().layers.len() > 1 || self.editor.current_layer().opacity != 255
    }

    pub fn layers(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing = vec2(4.0, 2.0);
        ui.horizontal(|ui| {
            ui.label("Layers");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.icon_button(ui, Icon::Plus, "Add layer", None, false, true, 26.0).clicked() {
                    self.edit(Command::AddLayer);
                }
            });
        });
        ui.add_space(4.0);
        if self.shows_opacity() {
            ui.horizontal(|ui| {
                let old = (self.editor.current_layer().opacity as f32 / 2.55).round();
                let mut percent = old;
                ui.spacing_mut().slider_width = 84.0;
                let slider = Slider::new(&mut percent, 0.0..=100.0).step_by(1.0).fixed_decimals(0).suffix("%");
                let r = ui.add(slider).on_hover_text("Opacity of the selected layer");
                self.live_change(&r, percent != old, Command::SetOpacity((percent * 2.55).round() as u8));
            });
            ui.add_space(4.0);
        }
        egui::ScrollArea::vertical().auto_shrink(false).min_scrolled_height(0.0).show(ui, |ui| {
            let layers = self.editor.doc().layers.clone();
            let top = ui.cursor().top();
            // The list shows the top layer first; the document stores it last.
            for (i, layer) in layers.iter().enumerate().rev() {
                self.layer_row(ui, layer, i, layers.len(), top);
            }
        });
    }

    fn layer_row(&mut self, ui: &mut Ui, layer: &Layer, index: usize, count: usize, top: f32) {
        let t = self.theme();
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click_and_drag());
        let selected = layer.id == self.editor.layer();
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, &layer.name));
        ui.painter().rect_filled(
            rect,
            0.0,
            if selected {
                t.back
            } else if r.hovered() {
                t.hover
            } else {
                t.panel
            },
        );
        if selected {
            ui.painter().rect_stroke(rect, 0.0, Stroke::new(2.0, t.accent), StrokeKind::Inside);
        }

        let eye = Rect::from_min_size(rect.min, Vec2::splat(ROW));
        let eye_name = format!("{} {}", if layer.visible { "Hide" } else { "Show" }, layer.name);
        let e = ui.interact(eye, ui.scope_id().with(("eye", layer.id)), Sense::click());
        e.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &eye_name));
        self.icon(
            ui,
            eye.center(),
            if layer.visible { Icon::Eye } else { Icon::EyeClosed },
            24.0,
            if layer.visible { t.text } else { t.dim },
        );
        if e.on_hover_text(eye_name).clicked() {
            self.edit(Command::ShowLayer(layer.id, !layer.visible));
        }

        let picture_at = Rect::from_center_size(eye.center() + vec2(ROW - 3.0, 0.0), Vec2::splat(24.0));
        let picture = self.thumbs.get(ui.ctx(), self.editor.doc(), self.editor.frame(), Some(layer.id));
        self.thumbnail(ui, picture_at, &picture);

        let name_at = Rect::from_min_max(pos2(picture_at.right() + 6.0, rect.top()), rect.max - vec2(6.0, 0.0));
        if let Some((_, name)) = self.renaming.as_mut().filter(|(id, _)| *id == layer.id) {
            let field = ui.put(name_at.shrink2(vec2(0.0, 3.0)), TextEdit::singleline(name));
            if !self.rename_focused {
                field.request_focus();
                self.rename_focused = true;
            } else if field.lost_focus() {
                self.finish_renaming(!ui.input(|i| i.key_pressed(Key::Escape)));
            }
        } else {
            let color = if layer.visible { t.text } else { t.dim };
            let painter = ui.painter().with_clip_rect(name_at.intersect(ui.clip_rect()));
            painter.text(name_at.left_center(), Align2::LEFT_CENTER, &layer.name, FontId::proportional(13.0), color);
        }

        if r.clicked() || r.secondary_clicked() || r.drag_started() {
            self.playback = None;
            self.editor.go_to_layer(layer.id);
        }
        if r.double_clicked() {
            self.start_renaming(layer);
        }
        if let Some(pointer) = r.interact_pointer_pos().filter(|_| r.dragged() || r.drag_stopped()) {
            let pitch = ROW + ui.spacing().item_spacing.y;
            let row = (((pointer.y - top) / pitch).floor().max(0.0) as usize).min(count - 1);
            let to = count - 1 - row;
            if r.drag_stopped() {
                self.edit(Command::MoveLayer(to));
            } else if to != index {
                let y = top + (row + usize::from(to < index)) as f32 * pitch - 1.0;
                ui.painter().hline(rect.x_range(), y, Stroke::new(3.0, t.accent));
            }
        }
        r.context_menu(|ui| {
            if ui.button("Rename").clicked() {
                self.start_renaming(layer);
            }
            let items = [
                ("Duplicate", true, Command::DuplicateLayer),
                ("Move up", index + 1 < count, Command::MoveLayer(index + 1)),
                ("Move down", index > 0, Command::MoveLayer(index.saturating_sub(1))),
                ("Delete", count > 1, Command::RemoveLayer),
            ];
            for (name, enabled, command) in items {
                if ui.add_enabled(enabled, egui::Button::new(name)).clicked() {
                    self.edit(command);
                }
            }
        });
    }

    fn start_renaming(&mut self, layer: &Layer) {
        self.renaming = Some((layer.id, layer.name.clone()));
        self.rename_focused = false;
    }

    fn finish_renaming(&mut self, keep: bool) {
        let Some((id, name)) = self.renaming.take() else { return };
        let current: LayerId = self.editor.layer();
        if keep && !name.trim().is_empty() {
            self.editor.go_to_layer(id);
            self.edit(Command::RenameLayer(name.trim().to_owned()));
            self.editor.go_to_layer(current);
        }
    }

    /// Frame numbers in the dialog count from 1.
    pub fn save_tag(&mut self, index: Option<usize>, name: &str, from: usize, to: usize, direction: Direction) {
        let frames = &self.editor.doc().frames;
        let id = |n: usize| frames[n.clamp(1, frames.len()) - 1].id;
        let name = if name.trim().is_empty() { "Untitled" } else { name.trim() };
        let tag = Tag { name: name.to_owned(), from: id(from.min(to)), to: id(from.max(to)), direction };
        self.edit(Command::SetTag(index, tag));
    }
}
