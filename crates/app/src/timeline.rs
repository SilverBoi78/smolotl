//! The strip of frames at the bottom, and the list of layers.

use crate::actions::Action;
use crate::app::App;
use crate::dialogs::Dialog;
use crate::icons::Icon;
use crate::theme::Theme;
use eframe::egui::{
    self, Align, Align2, Color32, DragValue, FontId, Frame, Key, Layout, Panel, Pos2, Rect, Sense, Slider, Stroke,
    StrokeKind, TextEdit, TextureHandle, Ui, Vec2, pos2, vec2,
};
use pixel_core::{Blend, Command, Direction, Document, FrameId, Layer, LayerId, Reference, Tag};

const CELL: f32 = 48.0;
const GAP: f32 = 6.0;
const ROW: f32 = 32.0;
const TAG_ROW: f32 = 18.0;
/// How far the layers in a group are moved to the right.
const INDENT: f32 = 10.0;
/// How many layers show before the list scrolls.
const ROWS: usize = 6;

impl App {
    // ---- frames ----

    pub fn timeline_height(&self) -> f32 {
        let doc = self.tab.editor.doc();
        if doc.frames.len() == 1 {
            return 42.0;
        }
        16.0 + 26.0 + 8.0 + CELL + 18.0 + if doc.tags.is_empty() { 0.0 } else { TAG_ROW }
    }

    pub fn timeline(&mut self, ui: &mut Ui) {
        if self.tab.editor.doc().frames.len() == 1 {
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
            let playing = self.tab.playback.is_some();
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
            let doc = self.tab.editor.doc();
            let old = doc.duration(self.tab.editor.frame());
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
                let chosen = self.tab.editor.chosen_frames().count();
                if chosen > 1 {
                    ui.colored_label(self.theme().accent, format!("{chosen} frames chosen")).on_hover_text(
                        "Everything you draw or change on this layer happens in all of them. Esc goes back to one.",
                    );
                } else {
                    let count = self.tab.editor.doc().frames.len();
                    let text = format!("Frame {} of {count}", self.tab.editor.frame_index() + 1);
                    ui.colored_label(self.theme().dim, text);
                }
            });
        });
    }

    /// Runs a command from a slider or number field, as one undo step per drag.
    pub fn live_change(&mut self, field: &egui::Response, changed: bool, command: Command) {
        if changed {
            self.tab.playback = None;
            if field.dragged() { self.tab.editor.run_live(command) } else { self.tab.editor.run(command) }
        }
        if field.drag_stopped() {
            self.tab.editor.end_live();
        }
    }

    pub fn new_tag(&self) -> Dialog {
        let editor = &self.tab.editor;
        let number = |id| editor.doc().frame_index(id).map_or(1, |i| i + 1);
        let (mut at, mut last) = (editor.frame_index() + 1, editor.doc().frames.len());
        if editor.chosen_frames().count() > 1 {
            at = editor.chosen_frames().next().map_or(at, number);
            last = editor.chosen_frames().last().map_or(last, number);
        }
        Dialog::Tag { index: None, name: String::new(), from: at, to: last, direction: Direction::Forward }
    }

    fn frames(&mut self, ui: &mut Ui) {
        let t = self.theme();
        let doc = self.tab.editor.doc().clone();
        let (layer, frame) = (self.tab.editor.layer(), self.tab.editor.frame());
        let playing = self.tab.playing;
        let chosen: Vec<bool> = {
            let ids: Vec<_> = self.tab.editor.chosen_frames().collect();
            doc.frames.iter().map(|f| ids.contains(&f.id)).collect()
        };
        let several = chosen.iter().filter(|c| **c).count() > 1;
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
            let picture = self.tab.thumbs.get(ui.ctx(), &doc, f.id, None);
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
            if several && chosen[i] {
                ui.painter().rect_filled(rect.expand(5.0), 0.0, t.accent.gamma_multiply(0.35));
                self.thumbnail(ui, rect, &picture);
            }
            ui.painter().rect_stroke(rect, 0.0, Stroke::new(width, color), StrokeKind::Outside);
            let number = rect.center_bottom() + vec2(0.0, 4.0);
            let color = if marked || (several && chosen[i]) { t.accent } else { t.dim };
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

            // Dragging or a menu on one of several chosen frames is about all of them.
            let keep = several && chosen[i];
            let held = ui.input(|i| i.modifiers);
            if r.clicked() && (held.shift || held.command) {
                self.tab.playback = None;
                if held.shift { self.tab.editor.choose_through(f.id) } else { self.tab.editor.choose_toggle(f.id) }
            } else if r.clicked() || ((r.secondary_clicked() || r.drag_started()) && !keep) {
                self.go_to_frame(f.id);
            }
            if let Some(pointer) = r.interact_pointer_pos().filter(|_| r.dragged() || r.drag_stopped()) {
                let to = (((pointer.x - area.left()) / pitch).floor().max(0.0) as usize).min(doc.frames.len() - 1);
                if r.drag_stopped() {
                    let last = if to > i { to + 1 } else { to };
                    command = Some(Command::MoveFrame((0..last).filter(|&n| !chosen[n]).count()));
                } else if to != i {
                    let x = if to > i { cell(to).right() + GAP / 2.0 } else { cell(to).left() - GAP / 2.0 };
                    ui.painter().vline(x, rect.y_range(), Stroke::new(3.0, t.accent));
                }
            }
            r.context_menu(|ui| {
                let items = [
                    ("Duplicate", true, Command::AddFrame { copy: true }),
                    ("Add empty frame", true, Command::AddFrame { copy: false }),
                    ("Reverse order", keep, Command::ReverseFrames),
                    ("Share one drawing", keep, Command::ShareCel),
                    (
                        "Share drawing with previous frame",
                        !keep && i > 0 && (image(i).is_none() || image(i) != image(i - 1)),
                        Command::ShareCel,
                    ),
                    ("Make drawing separate", keep || doc.is_shared(layer, f.id), Command::UnshareCel),
                    ("Delete", true, Command::RemoveFrame),
                ];
                for (name, enabled, action) in items {
                    // Only what makes sense for as many frames as there are.
                    if ["Reverse order", "Share one drawing"].contains(&name) && !keep
                        || name == "Share drawing with previous frame" && keep
                    {
                        continue;
                    }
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
        let shown = playing.unwrap_or(self.tab.editor.frame());
        if self.tab.scrolled_to != Some(shown) {
            self.tab.scrolled_to = Some(shown);
            let at = self.tab.editor.doc().frame_index(shown).unwrap_or(0);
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
        self.tab.playback = None;
        self.tab.editor.go_to_frame(frame);
    }

    /// Runs a command that changes frames or layers, which ends the preview.
    pub fn edit(&mut self, command: Command) {
        self.tab.playback = None;
        self.tab.editor.run(command);
    }

    // ---- layers ----

    pub fn layers_height(&self) -> f32 {
        let n = self.layer_rows().len();
        let settings = if self.shows_layer_settings() { 60.0 } else { 0.0 };
        let reference = if self.tab.editor.doc().reference.is_some() { ROW + 4.0 } else { 0.0 };
        12.0 + 26.0 + 6.0 + n.min(ROWS) as f32 * (ROW + 2.0) + settings + reference
    }

    /// One ordinary layer needs no opacity slider and the like.
    fn shows_layer_settings(&self) -> bool {
        let doc = self.tab.editor.doc();
        doc.layers.len() > 1 || doc.layers[0].opacity != 255 || doc.has_groups_or_effects()
    }

    /// Positions of the layers in the list on screen, from the top.
    fn layer_rows(&self) -> Vec<usize> {
        let doc = self.tab.editor.doc();
        let mut rows = vec![];
        let mut i = doc.layers.len();
        while i > 0 {
            i -= 1;
            rows.push(i);
            if self.tab.folded.contains(&doc.layers[i].id) {
                i = doc.layer_block(i).start;
            }
        }
        rows
    }

    pub fn layers(&mut self, ui: &mut Ui) {
        // The current layer is always in the list.
        let doc = self.tab.editor.doc();
        let mut around = self.tab.editor.current_layer().parent;
        while let Some(group) = around {
            self.tab.folded.remove(&group);
            around = doc.layer_index(group).and_then(|i| doc.layers[i].parent);
        }

        ui.spacing_mut().item_spacing = vec2(4.0, 2.0);
        ui.horizontal(|ui| {
            ui.label("Layers");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.icon_button(ui, Icon::Plus, "Add layer", None, false, true, 26.0).clicked() {
                    self.act(Action::AddLayer);
                }
                let hint = "Put layer in a new group";
                if self.icon_button(ui, Icon::Group, hint, Some(Action::GroupLayer), false, true, 26.0).clicked() {
                    self.act(Action::GroupLayer);
                }
            });
        });
        ui.add_space(4.0);
        if self.shows_layer_settings() {
            self.layer_settings(ui);
        }
        if self.tab.editor.doc().reference.is_some() {
            let height = ROW + 4.0;
            Panel::bottom("reference").resizable(false).exact_size(height).frame(Frame::new()).show(ui, |ui| {
                self.reference_row(ui);
            });
        }
        egui::ScrollArea::vertical().auto_shrink(false).min_scrolled_height(0.0).show(ui, |ui| {
            let doc = self.tab.editor.doc().clone();
            let (rows, top) = (self.layer_rows(), ui.cursor().top());
            for row in 0..rows.len() {
                self.layer_row(ui, &doc, &rows, row, top);
            }
        });
    }

    fn layer_settings(&mut self, ui: &mut Ui) {
        let layer = self.tab.editor.current_layer().clone();
        // A low window has room for one row of settings, not two.
        let low = ui.ctx().content_rect().height() < 600.0;
        ui.horizontal(|ui| {
            let old = (layer.opacity as f32 / 2.55).round();
            let mut percent = old;
            ui.spacing_mut().slider_width = 84.0;
            let r = if low {
                let number = DragValue::new(&mut percent).range(0.0..=100.0).fixed_decimals(0).suffix("%");
                ui.spacing_mut().button_padding.x = 4.0;
                ui.spacing_mut().item_spacing.x = 3.0;
                ui.spacing_mut().icon_spacing = 2.0;
                ui.add_sized(vec2(40.0, 26.0), number)
            } else {
                ui.add(Slider::new(&mut percent, 0.0..=100.0).step_by(1.0).fixed_decimals(0).suffix("%"))
            };
            let r = r.on_hover_text("Opacity of the selected layer");
            self.live_change(&r, percent != old, Command::SetOpacity((percent * 2.55).round() as u8));
            if low {
                self.blend_settings(ui, &layer, 80.0);
            }
        });
        ui.add_space(4.0);
        if !low {
            ui.horizontal(|ui| self.blend_settings(ui, &layer, 118.0));
            ui.add_space(4.0);
        }
    }

    fn blend_settings(&mut self, ui: &mut Ui, layer: &Layer, width: f32) {
        let mut blend = layer.blend;
        let combo = egui::ComboBox::from_id_salt("blend").selected_text(blend_name(blend).0).width(width).truncate();
        // The box would grow with its text, so it gets no more room than this.
        let space = vec2(width, 26.0);
        let list = ui
            .allocate_ui(space, |ui| {
                combo.show_ui(ui, |ui| {
                    for b in Blend::ALL {
                        let (name, hint) = blend_name(b);
                        ui.selectable_value(&mut blend, b, name).on_hover_text(hint);
                    }
                })
            })
            .inner;
        list.response.on_hover_text("How the layer mixes with what is below it");
        if blend != layer.blend {
            self.edit(Command::SetBlend(blend));
        }
        let hint = "Show only where the layer below is drawn";
        if self.icon_button(ui, Icon::Clip, hint, None, layer.clip, true, 26.0).clicked() {
            self.edit(Command::SetClip(!layer.clip));
        }
    }

    /// The picture to look at, listed like a layer.
    fn reference_row(&mut self, ui: &mut Ui) {
        let Some(old) = self.tab.editor.doc().reference.clone() else { return };
        let t = self.theme();
        ui.add_space(2.0);
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
        let placing = self.tab.placing;
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, placing, "Reference"));
        row_background(ui, rect, placing, r.hovered(), t);
        let eye = Rect::from_min_size(rect.min, Vec2::splat(ROW));
        if self.eye(ui, eye, "Reference", old.visible) {
            self.edit(Command::SetReference(Some(Reference { visible: !old.visible, ..old.clone() })));
        }
        self.icon(ui, eye.center() + vec2(ROW - 3.0, 0.0), Icon::Picture, 24.0, t.dim);
        let at = pos2(eye.right() + ROW - 3.0, rect.center().y);
        let color = if old.visible { t.text } else { t.dim };
        ui.painter().text(at, Align2::LEFT_CENTER, "Reference", FontId::proportional(13.0), color);
        if r.on_hover_text("Move or change the reference picture").clicked() {
            self.act(Action::Reference);
        }
    }

    /// Returns true if it was clicked.
    fn eye(&self, ui: &Ui, at: Rect, name: &str, open: bool) -> bool {
        let t = self.theme();
        let label = format!("{} {name}", if open { "Hide" } else { "Show" });
        let e = ui.interact(at, ui.scope_id().with(("eye", name, at.top() as i32)), Sense::click());
        e.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
        let icon = if open { Icon::Eye } else { Icon::EyeClosed };
        self.icon(ui, at.center(), icon, 24.0, if open { t.text } else { t.dim });
        e.on_hover_text(label).clicked()
    }

    fn layer_row(&mut self, ui: &mut Ui, doc: &Document, rows: &[usize], row: usize, top: f32) {
        let t = self.theme();
        let index = rows[row];
        let layer = &doc.layers[index];
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click_and_drag());
        let selected = layer.id == self.tab.editor.layer() && !self.tab.placing;
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, &layer.name));
        row_background(ui, rect, selected, r.hovered(), t);
        let shown = doc.is_layer_shown(index);
        let eye = Rect::from_min_size(rect.min, Vec2::splat(ROW));
        if self.eye(ui, eye, &layer.name, layer.visible) {
            self.edit(Command::ShowLayer(layer.id, !layer.visible));
        }

        let mut left = eye.right() - 2.0 + doc.layer_depth(index).min(4) as f32 * INDENT;
        if layer.group {
            let fold = Rect::from_min_size(pos2(left - 4.0, rect.top()), vec2(18.0, ROW));
            let folded = self.tab.folded.contains(&layer.id);
            let label = format!("{} {}", if folded { "Unfold" } else { "Fold" }, layer.name);
            let f = ui.interact(fold, ui.scope_id().with(("fold", layer.id)), Sense::click());
            f.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
            self.icon(ui, fold.center(), if folded { Icon::GroupClosed } else { Icon::GroupOpen }, 16.0, t.text);
            if f.on_hover_text(label).clicked() && !self.tab.folded.remove(&layer.id) {
                self.tab.folded.insert(layer.id);
                self.tab.editor.go_to_layer(layer.id);
            }
            left += 14.0;
        }
        if layer.clip {
            self.icon(ui, pos2(left + 7.0, rect.center().y), Icon::Clip, 16.0, t.dim);
            left += 16.0;
        }
        let picture_at = Rect::from_min_size(pos2(left, rect.center().y - 12.0), Vec2::splat(24.0));
        let picture = self.tab.thumbs.get(ui.ctx(), doc, self.tab.editor.frame(), Some(layer.id));
        self.thumbnail(ui, picture_at, &picture);

        let name_at = Rect::from_min_max(pos2(picture_at.right() + 6.0, rect.top()), rect.max - vec2(6.0, 0.0));
        if let Some((_, name)) = self.tab.renaming.as_mut().filter(|(id, _)| *id == layer.id) {
            let field = ui.put(name_at.shrink2(vec2(0.0, 3.0)), TextEdit::singleline(name));
            if !self.tab.rename_focused {
                field.request_focus();
                self.tab.rename_focused = true;
            } else if field.lost_focus() {
                self.finish_renaming(!ui.input(|i| i.key_pressed(Key::Escape)));
            }
        } else {
            let color = if shown { t.text } else { t.dim };
            let painter = ui.painter().with_clip_rect(name_at.intersect(ui.clip_rect()));
            painter.text(name_at.left_center(), Align2::LEFT_CENTER, &layer.name, FontId::proportional(13.0), color);
        }

        if r.clicked() || r.secondary_clicked() || r.drag_started() {
            (self.tab.playback, self.tab.placing) = (None, false);
            self.tab.editor.go_to_layer(layer.id);
        }
        if r.double_clicked() {
            self.start_renaming(layer);
        }
        if let Some(pointer) = r.interact_pointer_pos().filter(|_| r.dragged() || r.drag_stopped()) {
            let pitch = ROW + ui.spacing().item_spacing.y;
            let down = (pointer.y - top) / pitch;
            let target = (down.floor().max(0.0) as usize).min(rows.len() - 1);
            let part = down - target as f32;
            let onto = &doc.layers[rows[target]];
            let into = target != row && onto.group && (0.3..0.7).contains(&part);
            let depth = ((pointer.x - eye.right()) / INDENT).floor().max(0.0) as usize;
            let gap = if target > row { target + 1 } else { target };
            let (to, parent) = if into { (rows[target], Some(onto.id)) } else { drop_place(doc, rows, gap, depth) };
            let block = doc.layer_block(index);
            // Still at its own place, or somewhere inside itself.
            let stays = target == row || block.contains(&rows[target]);
            if r.drag_stopped() && !stays {
                let to = to - block.filter(|&i| i < to).count();
                self.edit(Command::MoveLayer { to, parent });
            } else if into && !stays {
                let around = rect.translate(vec2(0.0, (target as f32 - row as f32) * pitch));
                ui.painter().rect_stroke(around, 0.0, Stroke::new(3.0, t.accent), StrokeKind::Inside);
            } else if !stays {
                let inside = parent.and_then(|p| doc.layer_index(p)).map_or(0, |p| doc.layer_depth(p) + 1);
                let from = if inside == 0 { rect.left() } else { eye.right() + inside as f32 * INDENT };
                ui.painter().hline(from..=rect.right(), top + gap as f32 * pitch - 1.0, Stroke::new(3.0, t.accent));
            }
        }
        r.context_menu(|ui| self.layer_menu(ui, doc, index));
    }

    fn layer_menu(&mut self, ui: &mut Ui, doc: &Document, index: usize) {
        let layer = &doc.layers[index];
        if ui.button("Rename").clicked() {
            self.start_renaming(layer);
        }
        let block = doc.layer_block(index);
        let mut items = vec![
            ("Duplicate", true, Command::DuplicateLayer),
            ("Move up", doc.layer_sibling(index, true).is_some(), Command::StepLayer { up: true }),
            ("Move down", doc.layer_sibling(index, false).is_some(), Command::StepLayer { up: false }),
            ("Put in a new group", true, Command::GroupLayer),
        ];
        if let Some(group) = layer.parent.and_then(|p| doc.layer_index(p)) {
            let to = Command::MoveLayer { to: group + 1 - block.len(), parent: doc.layers[group].parent };
            items.push(("Take out of group", true, to));
        }
        if layer.group {
            items.push(("Dissolve group", true, Command::Ungroup));
            items.push(("Make one layer", true, Command::MergeGroup));
        }
        items.push(("Merge down", doc.merge_target(index).is_some(), Command::MergeDown));
        let others = doc.layers.iter().enumerate().any(|(i, l)| !l.group && !block.contains(&i));
        items.push(("Delete", others, Command::RemoveLayer));
        for (name, enabled, command) in items {
            if name == "Delete" {
                ui.separator();
            }
            if ui.add_enabled(enabled, egui::Button::new(name)).clicked() {
                self.edit(command);
            }
        }
    }

    fn start_renaming(&mut self, layer: &Layer) {
        self.tab.renaming = Some((layer.id, layer.name.clone()));
        self.tab.rename_focused = false;
    }

    fn finish_renaming(&mut self, keep: bool) {
        let Some((id, name)) = self.tab.renaming.take() else { return };
        let current: LayerId = self.tab.editor.layer();
        if keep && !name.trim().is_empty() {
            self.tab.editor.go_to_layer(id);
            self.edit(Command::RenameLayer(name.trim().to_owned()));
            self.tab.editor.go_to_layer(current);
        }
    }

    /// Frame numbers in the dialog count from 1.
    pub fn save_tag(&mut self, index: Option<usize>, name: &str, from: usize, to: usize, direction: Direction) {
        let frames = &self.tab.editor.doc().frames;
        let id = |n: usize| frames[n.clamp(1, frames.len()) - 1].id;
        let name = if name.trim().is_empty() { "Untitled" } else { name.trim() };
        let tag = Tag { name: name.to_owned(), from: id(from.min(to)), to: id(from.max(to)), direction };
        self.edit(Command::SetTag(index, tag));
    }
}

fn row_background(ui: &Ui, rect: Rect, selected: bool, hovered: bool, t: &Theme) {
    let fill = match () {
        _ if selected => t.back,
        _ if hovered => t.hover,
        _ => t.panel,
    };
    ui.painter().rect_filled(rect, 0.0, fill);
    if selected {
        ui.painter().rect_stroke(rect, 0.0, Stroke::new(2.0, t.accent), StrokeKind::Inside);
    }
}

fn blend_name(blend: Blend) -> (&'static str, &'static str) {
    match blend {
        Blend::Normal => ("Normal", "Covers what is below"),
        Blend::Darken => ("Darken", "Keeps the darker colour"),
        Blend::Multiply => ("Multiply", "Darkens. Good for shadows"),
        Blend::Subtract => ("Subtract", "Takes the colour away"),
        Blend::Lighten => ("Lighten", "Keeps the lighter colour"),
        Blend::Screen => ("Screen", "Lightens softly. Good for fog"),
        Blend::Add => ("Add", "Lightens strongly. Good for glow and fire"),
        Blend::Overlay => ("Overlay", "Makes darks darker and lights lighter"),
        Blend::Difference => ("Difference", "Shows how much colours differ"),
    }
}

/// Where a layer dropped above row `gap` goes: its position from the bottom,
/// and its group. Below the last layer of a group several depths are possible,
/// and `depth` is the wished one.
fn drop_place(doc: &Document, rows: &[usize], gap: usize, depth: usize) -> (usize, Option<LayerId>) {
    let Some(mut above) = gap.checked_sub(1).map(|i| rows[i]) else { return (doc.layers.len(), None) };
    let below = rows.get(gap).map(|&i| doc.layers[i].parent);
    let layer = &doc.layers[above];
    // Right below an open group's own row is the top of that group.
    let open = layer.group && (below == Some(Some(layer.id)) || depth > doc.layer_depth(above));
    if open {
        return (above, Some(layer.id));
    }
    let least = rows.get(gap).map_or(0, |&i| doc.layer_depth(i));
    while doc.layer_depth(above) > depth.max(least) {
        above = doc.layers[above].parent.and_then(|p| doc.layer_index(p)).expect("something this deep is in a group");
    }
    (doc.layer_block(above).start, doc.layers[above].parent)
}

#[test]
fn layers_drop_in_and_beside_groups() {
    // From the top: a, a group with b and c, and d.
    let layer =
        |id, parent: Option<u32>, group| Layer { group, parent: parent.map(LayerId), ..Layer::new(LayerId(id), "") };
    let mut doc = Document::new(1, 1);
    doc.layers = vec![
        layer(1, None, false),
        layer(2, Some(4), false),
        layer(3, Some(4), false),
        layer(4, None, true),
        layer(5, None, false),
    ];
    let rows = [4, 3, 2, 1, 0];
    let group = Some(LayerId(4));
    let place = |gap, depth| drop_place(&doc, &rows, gap, depth);
    assert_eq!(place(0, 3), (5, None));
    assert_eq!(place(1, 0), (4, None));
    assert_eq!((place(2, 0), place(2, 1)), ((3, group), (3, group)), "top of the group");
    assert_eq!(place(3, 0), (2, group), "between its members");
    assert_eq!((place(4, 0), place(4, 1)), ((1, None), (1, group)), "below or at its bottom");
    assert_eq!(place(5, 2), (0, None));
    let folded = [4, 3, 0];
    assert_eq!(drop_place(&doc, &folded, 2, 0), (1, None));
    assert_eq!(drop_place(&doc, &folded, 2, 1), (3, group), "pushed in to the right");
}
