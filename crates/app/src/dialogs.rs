use crate::actions::{MOUSE_HELP, SHORTCUTS, key_text};
use crate::app::{App, Ask, Next};
use eframe::egui::{self, DragValue, Key, RichText};
use pixel_core::{Document, MAX_SIZE};
use pixel_io::MAX_EXPORT_SIZE;

pub enum Dialog {
    New { width: usize, height: usize },
    Export { scale: usize, most: usize },
    Unsaved(Next),
    Message { title: String, text: String },
    Shortcuts,
}

impl Dialog {
    pub fn export(doc: &Document) -> Self {
        Dialog::Export { scale: 1, most: (MAX_EXPORT_SIZE / doc.width.max(doc.height)).min(64) }
    }
}

/// What a dialog asks the app to do when it closes.
enum Outcome {
    Close,
    Request(Next),
    Save(Next),
    Proceed(Next),
    Ask(Ask),
}

impl App {
    pub fn show_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.dialog.take() else { return };
        let t = self.theme();
        let name = self.name.clone();
        let (w, h) = (self.editor.doc().width, self.editor.doc().height);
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
                Dialog::Export { scale, most } => {
                    ui.heading("Export as PNG");
                    ui.horizontal(|ui| {
                        for s in [1, 2, 4, 8, 16].into_iter().filter(|s| s <= most) {
                            if ui.selectable_label(*scale == s, format!("{s}×")).clicked() {
                                *scale = s;
                            }
                        }
                        let label = ui.label("Scale");
                        ui.add(DragValue::new(scale).range(1..=*most).suffix("×")).labelled_by(label.id);
                    });
                    ui.colored_label(t.dim, format!("The image will be {} × {} pixels.", w * *scale, h * *scale));
                    ui.colored_label(t.dim, "Use 1× for games. Larger sizes are for sharing.");
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if main(ui, "Choose file…") {
                            return Some(Outcome::Ask(Ask::Export { scale: *scale }));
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
                    ui.horizontal_top(|ui| {
                        let named: Vec<_> =
                            SHORTCUTS.iter().filter(|s| !s.1.is_empty()).map(|s| (s.1, key_text(s.2, s.3))).collect();
                        for (i, part) in named.chunks(named.len().div_ceil(2)).enumerate() {
                            egui::Grid::new(i).spacing([16.0, 4.0]).show(ui, |ui| {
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
                    egui::Grid::new("mouse").spacing([16.0, 4.0]).show(ui, |ui| {
                        for (what, how) in MOUSE_HELP {
                            ui.colored_label(t.accent, *how);
                            ui.label(*what);
                            ui.end_row();
                        }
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
            Some(Outcome::Ask(ask)) => self.ask = Some(ask),
        }
    }
}
