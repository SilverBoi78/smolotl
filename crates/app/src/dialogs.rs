use crate::actions::{MOUSE_HELP, SHORTCUTS, key_text};
use crate::adjust::{CanvasSize, Replace, SheetImport, choice};
use crate::app::{App, Next};
use crate::export::Export;
use eframe::egui::{self, DragValue, Key, RichText};
use pixel_core::{Command, Direction, MAX_SIZE};

pub enum Dialog {
    New {
        width: usize,
        height: usize,
    },
    Export(Export),
    Size(CanvasSize),
    Replace(Replace),
    Sheet(SheetImport),
    About,
    /// Frame numbers count from 1.
    Tag {
        index: Option<usize>,
        name: String,
        from: usize,
        to: usize,
        direction: Direction,
    },
    Unsaved(Next),
    Message {
        title: String,
        text: String,
    },
    Shortcuts,
}

/// What a dialog asks the app to do when it closes.
enum Outcome {
    Close,
    Request(Next),
    Save(Next),
    Proceed(Next),
    Export(Export),
    SaveTag,
    Run(Command),
    Replace,
    Import,
    RemoveTag(usize),
}

impl App {
    pub fn show_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.dialog.take() else { return };
        let t = self.theme();
        let name = self.name.clone();
        let doc = self.editor.doc().clone();
        let frame = egui::Frame::popup(&ctx.global_style()).inner_margin(20.0);
        let modal = egui::Modal::new(egui::Id::unique("dialog")).frame(frame).show(ctx, |ui| {
            let enter = ui.input(|i| i.key_pressed(Key::Enter));
            // The main button is first, and Enter presses it.
            let main = |ui: &mut egui::Ui, text: &str| {
                let button = egui::Button::new(RichText::new(text).color(t.panel)).fill(t.accent);
                ui.add(button).clicked() || enter
            };
            match &mut dialog {
                Dialog::New { width, height } => {
                    ui.heading("New artwork");
                    ui.horizontal(|ui| {
                        for size in [16, 32, 64, 128, 256] {
                            if ui
                                .selectable_label((*width, *height) == (size, size), format!("{size}×{size}"))
                                .clicked()
                            {
                                (*width, *height) = (size, size);
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        let label = ui.label("Width");
                        ui.add(DragValue::new(width).range(1..=MAX_SIZE)).labelled_by(label.id);
                        let label = ui.label("Height");
                        ui.add(DragValue::new(height).range(1..=MAX_SIZE)).labelled_by(label.id);
                        ui.colored_label(t.dim, "pixels");
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if main(ui, "Create") {
                            return Some(Outcome::Request(Next::New { width: *width, height: *height }));
                        }
                        ui.button("Cancel").clicked().then_some(Outcome::Close)
                    })
                    .inner
                }
                Dialog::Export(export) => {
                    ui.set_min_width(360.0);
                    let possible = export.show(ui, &doc, t);
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.add_enabled_ui(possible, |ui| main(ui, "Choose file…")).inner && possible {
                            return Some(Outcome::Export(export.clone()));
                        }
                        ui.button("Cancel").clicked().then_some(Outcome::Close)
                    })
                    .inner
                }
                Dialog::Size(size) => {
                    ui.set_min_width(330.0);
                    size.show(ui, &doc, t);
                    choice(ui, "Change size", true, t)
                        .map(|yes| if yes { Outcome::Run(size.command(&doc)) } else { Outcome::Close })
                }
                Dialog::Replace(replace) => {
                    ui.set_min_width(330.0);
                    replace.show(ui, self, t);
                    let different = replace.colors[0] != replace.colors[1] && replace.colors[0].a != 0;
                    choice(ui, "Replace", different, t).map(|yes| if yes { Outcome::Replace } else { Outcome::Close })
                }
                Dialog::Sheet(sheet) => {
                    let possible = sheet.show(ui, t);
                    choice(ui, "Import", possible, t).map(|yes| if yes { Outcome::Import } else { Outcome::Close })
                }
                Dialog::About => {
                    self.about(ui);
                    ui.add_space(8.0);
                    main(ui, "Close").then_some(Outcome::Close)
                }
                Dialog::Tag { index, name, from, to, direction } => {
                    ui.heading(if index.is_some() { "Change tag" } else { "New tag" });
                    let frames = doc.frames.len();
                    ui.horizontal(|ui| {
                        let label = ui.label("Name");
                        let field = ui.add(egui::TextEdit::singleline(name).hint_text("walk").desired_width(180.0));
                        if ui.memory(|m| m.focused().is_none()) && !enter {
                            field.request_focus();
                        }
                        field.labelled_by(label.id);
                    });
                    ui.horizontal(|ui| {
                        let label = ui.label("From frame");
                        ui.add(DragValue::new(from).range(1..=frames)).labelled_by(label.id);
                        let label = ui.label("to");
                        ui.add(DragValue::new(to).range(1..=frames)).labelled_by(label.id);
                    });
                    ui.horizontal(|ui| {
                        ui.label("Plays");
                        ui.selectable_value(direction, Direction::Forward, "Forward");
                        ui.selectable_value(direction, Direction::Reverse, "Backward");
                        ui.selectable_value(direction, Direction::PingPong, "Back and forth");
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if main(ui, if index.is_some() { "Save tag" } else { "Create tag" }) {
                            return Some(Outcome::SaveTag);
                        }
                        if let Some(i) = *index
                            && ui.button("Delete tag").clicked()
                        {
                            return Some(Outcome::RemoveTag(i));
                        }
                        ui.button("Cancel").clicked().then_some(Outcome::Close)
                    })
                    .inner
                }
                Dialog::Unsaved(next) => {
                    ui.heading(format!("Save changes to {name}?"));
                    ui.label("If you don't save, your latest changes will be lost.");
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if main(ui, "Save") {
                            return Some(Outcome::Save(next.clone()));
                        }
                        if ui.button("Don't save").clicked() {
                            return Some(Outcome::Proceed(next.clone()));
                        }
                        ui.button("Cancel").clicked().then_some(Outcome::Close)
                    })
                    .inner
                }
                Dialog::Message { title, text } => {
                    ui.set_max_width(420.0);
                    ui.heading(title.as_str());
                    ui.label(text.as_str());
                    ui.add_space(8.0);
                    main(ui, "OK").then_some(Outcome::Close)
                }
                Dialog::Shortcuts => {
                    ui.heading("Keyboard and mouse");
                    let room = ui.ctx().content_rect().height() - 140.0;
                    egui::ScrollArea::vertical().max_height(room).min_scrolled_height(room).show(ui, |ui| {
                        ui.horizontal_top(|ui| {
                            let named: Vec<_> = SHORTCUTS
                                .iter()
                                .filter(|s| !s.1.is_empty())
                                .map(|s| (s.1, key_text(s.2, s.3)))
                                .collect();
                            for (i, part) in named.chunks(named.len().div_ceil(2)).enumerate() {
                                egui::Grid::new(i).min_row_height(0.0).spacing([16.0, 5.0]).show(ui, |ui| {
                                    for (what, keys) in part {
                                        ui.colored_label(t.accent, keys);
                                        ui.label(*what);
                                        ui.end_row();
                                    }
                                });
                                ui.add_space(16.0);
                            }
                        });
                        ui.separator();
                        egui::Grid::new("mouse").min_row_height(0.0).spacing([16.0, 5.0]).show(ui, |ui| {
                            for (what, how) in MOUSE_HELP {
                                ui.colored_label(t.accent, *how);
                                ui.label(*what);
                                ui.end_row();
                            }
                        });
                    });
                    ui.add_space(8.0);
                    main(ui, "Close").then_some(Outcome::Close)
                }
            }
        });
        let outcome = if modal.should_close() { Some(Outcome::Close) } else { modal.inner };
        match outcome {
            None => self.dialog = Some(dialog),
            Some(Outcome::Close) => {}
            Some(Outcome::Request(next)) => self.request(next),
            Some(Outcome::Save(next)) => self.save_then(next),
            Some(Outcome::Proceed(next)) => self.proceed(next),
            Some(Outcome::Export(export)) => self.choose_export_file(export),
            Some(Outcome::Run(command)) => self.edit(command),
            Some(Outcome::Replace) => {
                if let Dialog::Replace(replace) = dialog {
                    self.replace_color(&replace);
                }
            }
            Some(Outcome::Import) => {
                if let Dialog::Sheet(sheet) = dialog {
                    self.import_sheet(sheet);
                }
            }
            Some(Outcome::RemoveTag(i)) => self.edit(Command::RemoveTag(i)),
            Some(Outcome::SaveTag) => {
                if let Dialog::Tag { index, name, from, to, direction } = dialog {
                    self.save_tag(index, &name, from, to, direction);
                }
            }
        }
    }
}
