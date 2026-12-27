use crate::actions::Action;
use crate::adjust::{CanvasSize, Outline, Replace, SheetImport, choice};
use crate::app::{App, Next};
use crate::export::Export;
use eframe::egui::{self, DragValue, Key, RichText};
use pixel_core::{Command, Direction, Document, MAX_SIZE};

pub enum Dialog {
    New {
        width: usize,
        height: usize,
    },
    Export(Export),
    Size(CanvasSize),
    Replace(Replace),
    Outline(Outline),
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
    /// Entry whose new keys are awaited, and what the last change did.
    Shortcuts {
        choosing: Option<&'static str>,
        note: String,
    },
    Search {
        text: String,
        /// Position in the list.
        at: usize,
    },
}

/// What a dialog asks the app to do when it closes.
enum Outcome {
    Close,
    New { width: usize, height: usize },
    Save(Next),
    Proceed(Next),
    Export(Export),
    SaveTag,
    Run(Command),
    Act(Action),
    Replace,
    Import,
    RemoveTag(usize),
}

impl App {
    pub fn show_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.dialog.take() else { return };
        let t = self.theme();
        let name = self.tab.name.clone();
        let doc = self.tab.editor.doc().clone();
        let frame = egui::Frame::popup(&ctx.global_style()).inner_margin(20.0);
        let mut modal = egui::Modal::new(egui::Id::unique("dialog")).frame(frame);
        if matches!(dialog, Dialog::Search { .. }) {
            // Near the top, so that it does not jump as the list gets shorter.
            let area = egui::Modal::default_area(egui::Id::unique("search"));
            modal = modal.area(area.anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 60.0)));
        }
        let modal = modal.show(ctx, |ui| {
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
                            return Some(Outcome::New { width: *width, height: *height });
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
                            return Some(Outcome::Save(*next));
                        }
                        if ui.button("Don't save").clicked() {
                            return Some(Outcome::Proceed(*next));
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
                Dialog::Shortcuts { choosing, note } => {
                    self.shortcut_window(ui, choosing, note).then_some(Outcome::Close)
                }
                Dialog::Search { text, at } => {
                    self.command_search(ui, text, at).map(|c| c.map_or(Outcome::Close, Outcome::Act))
                }
                Dialog::Outline(outline) => {
                    ui.set_min_width(330.0);
                    outline.show(ui, self, t);
                    choice(ui, "Add outline", true, t)
                        .map(|yes| if yes { Outcome::Run(outline.command()) } else { Outcome::Close })
                }
            }
        });
        let outcome = if modal.should_close() { Some(Outcome::Close) } else { modal.inner };
        match outcome {
            None => self.dialog = Some(dialog),
            Some(Outcome::Close) => self.stay(),
            Some(Outcome::New { width, height }) => {
                self.add_tab(Document::new(width, height), None, "Untitled".into());
                self.tab.fresh = true;
            }
            Some(Outcome::Save(next)) => self.save_then(next),
            Some(Outcome::Proceed(next)) => self.proceed(next),
            Some(Outcome::Export(export)) => self.choose_export_file(export),
            Some(Outcome::Run(command)) => self.edit(command),
            Some(Outcome::Act(action)) => self.act(action),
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
