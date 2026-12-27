//! The command search, and the window where shortcuts are changed.

use crate::actions::{self, Action, ENTRIES, MOUSE_HELP, change_key, key_text};
use crate::app::App;
use eframe::egui::{self, Align, FontId, Key, Layout, RichText, Sense, TextEdit, Ui, vec2};

impl App {
    /// Returns the chosen command, or `Err` to close.
    pub fn command_search(&self, ui: &mut Ui, text: &mut String, at: &mut usize) -> Option<Result<Action, ()>> {
        let t = self.theme();
        ui.set_width(420.0);
        // Before the text field sees them.
        let (up, down, enter) = ui.input_mut(|i| {
            let mut take = |key| i.consume_key(egui::Modifiers::NONE, key);
            (take(Key::ArrowUp), take(Key::ArrowDown), take(Key::Enter))
        });
        let field = ui.add(
            TextEdit::singleline(text)
                .hint_text("What do you want to do?")
                .font(FontId::proportional(18.0))
                .desired_width(f32::INFINITY),
        );
        field.request_focus();
        if field.changed() {
            *at = 0;
        }
        let found: Vec<_> = actions::search(text).into_iter().filter(|e| e.action != Action::Search).collect();
        if found.is_empty() {
            ui.colored_label(t.dim, "Nothing found. Try a simpler word.");
            return None;
        }
        *at = (*at).min(found.len() - 1);
        if down {
            *at = (*at + 1) % found.len();
        }
        if up {
            *at = (*at + found.len() - 1) % found.len();
        }
        let mut chosen = enter.then_some(found[*at].action);
        let room = (ui.ctx().content_rect().height() - 180.0).clamp(100.0, 340.0);
        egui::ScrollArea::vertical().max_height(room).min_scrolled_height(room).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, e) in found.iter().enumerate() {
                let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, i == *at, e.name));
                let moved = ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO);
                if r.hovered() && moved {
                    *at = i;
                }
                if i == *at {
                    ui.painter().rect_filled(rect, 0.0, t.hover);
                    if up || down {
                        ui.scroll_to_rect(rect, None);
                    }
                }
                let font = FontId::proportional(14.0);
                let inner = rect.shrink2(vec2(8.0, 0.0));
                ui.painter().text(inner.left_center(), egui::Align2::LEFT_CENTER, e.name, font.clone(), t.text);
                let keys = self.keymap.text(e.action);
                ui.painter().text(inner.right_center(), egui::Align2::RIGHT_CENTER, keys, font, t.dim);
                if r.clicked() {
                    chosen = Some(e.action);
                }
            }
        });
        chosen.map(Ok)
    }

    /// Returns true to close.
    pub fn shortcut_window(&mut self, ui: &mut Ui, choosing: &mut Option<&'static str>, note: &mut String) -> bool {
        let t = self.theme();
        ui.heading("Keyboard and mouse");
        match *choosing {
            Some(id) => {
                let name = ENTRIES.iter().find(|e| e.id == id).map_or("", |e| e.name);
                ui.colored_label(t.accent, format!("Press the new keys for “{name}”. Backspace removes, Esc cancels."));
                if let Some(key) = ui.input_mut(|i| {
                    let key = actions::pressed_key(i);
                    // Escape would also close the window.
                    i.events.retain(|e| !matches!(e, egui::Event::Key { .. }));
                    key
                }) {
                    *choosing = None;
                    let plain = key.modifiers == egui::Modifiers::NONE;
                    note.clear();
                    if plain && matches!(key.logical_key, Key::Escape | Key::Space) {
                        if key.logical_key == Key::Space {
                            *note = "Space moves the view, so it cannot be used here.".into();
                        }
                    } else {
                        let new = (!plain || key.logical_key != Key::Backspace).then_some(key);
                        if let Some(old) = new.and_then(|k| self.keymap.owner(k)).filter(|old| old.id != id) {
                            *note = format!("“{}” has no shortcut now. It used {}.", old.name, key_text(key));
                        }
                        self.change_prefs(|p| change_key(&mut p.keys, id, new));
                    }
                }
            }
            None if note.is_empty() => {
                ui.colored_label(t.dim, "Click a shortcut to change it.");
            }
            None => {
                ui.colored_label(t.accent, &*note);
            }
        }
        let room = ui.ctx().content_rect().height() - 180.0;
        egui::ScrollArea::vertical().max_height(room).min_scrolled_height(room).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.set_width(440.0);
            for e in ENTRIES {
                ui.horizontal(|ui| {
                    ui.label(e.name);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_space(12.0);
                        let keys = self.keymap.text(e.action);
                        let text = match keys.as_str() {
                            _ if *choosing == Some(e.id) => RichText::new("press keys…").color(t.accent),
                            "" => RichText::new("none").color(t.dim),
                            keys => RichText::new(keys),
                        };
                        let button = ui.add(egui::Button::new(text).min_size(vec2(96.0, 0.0)));
                        let name = format!("Shortcut for {}", e.name);
                        button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
                        if button.clicked() {
                            *choosing = Some(e.id);
                            note.clear();
                        }
                    });
                });
            }
            ui.separator();
            for (what, how) in MOUSE_HELP {
                ui.horizontal(|ui| {
                    ui.label(*what);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_space(12.0);
                        ui.colored_label(t.dim, *how);
                    });
                });
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let close = egui::Button::new(RichText::new("Close").color(t.panel)).fill(t.accent);
            let close = ui.add(close).clicked();
            if !self.prefs.keys.is_empty() && ui.button("Use the standard keys").clicked() {
                self.change_prefs(|p| p.keys.clear());
                note.clear();
            }
            close
        })
        .inner
    }
}
