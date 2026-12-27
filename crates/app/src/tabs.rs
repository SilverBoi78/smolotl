//! Several pieces of artwork open at once.

use crate::actions::Action;
use crate::app::{App, Next};
use crate::canvas::Canvas;
use crate::dialogs::Dialog;
use crate::playback::Playback;
use crate::recovery::Recovery;
use crate::settings::Folders;
use crate::thumbs::Thumbs;
use eframe::egui::{self, Align2, FontId, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use pixel_core::{Document, Editor, FrameId, LayerId, Settings};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// One open piece of artwork, and how it is being looked at.
pub struct Tab {
    /// Tells tabs apart while a file window is open.
    pub id: u64,
    pub editor: Editor,
    pub canvas: Canvas,
    pub thumbs: Thumbs,
    /// Show copies of the artwork all around it.
    pub repeat: bool,
    pub playback: Option<Playback>,
    /// Frame the preview shows now.
    pub playing: Option<FrameId>,
    /// Frame the timeline last scrolled to.
    pub scrolled_to: Option<FrameId>,
    /// Layer whose name is being edited, and the text so far.
    pub renaming: Option<(LayerId, String)>,
    pub rename_focused: bool,
    /// Groups whose layers are not listed.
    pub folded: BTreeSet<LayerId>,
    /// The reference picture is being placed.
    pub placing: bool,
    pub recovery: Recovery,
    /// The project file, once there is one.
    pub path: Option<PathBuf>,
    /// Shown in the title and suggested when saving. No extension.
    pub name: String,
    /// Revision that is on disk.
    pub saved: Option<u64>,
    /// Unsaved work here was given up, while quitting.
    pub given_up: bool,
    /// Made by the app rather than opened, so it can go if nothing was drawn.
    pub fresh: bool,
}

impl Tab {
    pub fn new(ctx: &egui::Context, folders: &Folders, id: u64, doc: Document) -> Self {
        let editor = Editor::new(doc);
        Tab {
            id,
            saved: Some(editor.revision()),
            editor,
            canvas: Canvas::new(ctx),
            thumbs: Thumbs::default(),
            repeat: false,
            playback: None,
            playing: None,
            scrolled_to: None,
            renaming: None,
            rename_focused: false,
            folded: BTreeSet::new(),
            placing: false,
            recovery: Recovery::start(&folders.recovery()),
            path: None,
            name: "Untitled".into(),
            given_up: false,
            fresh: true,
        }
    }

    pub fn is_unsaved(&self) -> bool {
        self.saved != Some(self.editor.revision())
    }

    /// Nothing was done here, so nobody would miss it.
    fn is_blank(&self) -> bool {
        self.fresh && self.path.is_none() && !self.is_unsaved() && !self.editor.can_undo() && !self.editor.can_redo()
    }

    /// Ends normally: the backup is no longer needed.
    pub fn finish(&mut self) {
        self.recovery.finish();
    }
}

impl App {
    /// All tabs in the order shown, with the current one among them.
    pub fn tabs(&self) -> impl Iterator<Item = &Tab> {
        let (before, after) = self.parked.split_at(self.at);
        before.iter().chain(std::iter::once(&self.tab)).chain(after)
    }

    pub fn find_tab(&self, test: impl Fn(&Tab) -> bool) -> Option<usize> {
        self.tabs().position(test)
    }

    pub fn switch_tab(&mut self, to: usize) {
        if to == self.at || to > self.parked.len() {
            return;
        }
        let new = self.parked.remove(if to < self.at { to } else { to - 1 });
        let old = self.show_tab(new);
        // Without the new one, everything after it is one place further left.
        self.parked.insert(if self.at < to { self.at } else { self.at - 1 }, old);
        self.at = to;
    }

    /// Puts a tab in front and returns the one that was there.
    fn show_tab(&mut self, new: Tab) -> Tab {
        self.tab.editor.release();
        (self.tab.playback, self.tab.playing, self.tab.placing) = (None, None, false);
        self.notice = None; // It was about the other artwork.
        let old = std::mem::replace(&mut self.tab, new);
        // Tools stay as they were, whichever artwork they are used on.
        self.tab.editor.settings = Settings { wrap: self.tab.repeat, ..old.editor.settings.clone() };
        old
    }

    pub fn step_tab(&mut self, forward: bool) {
        let count = self.parked.len() + 1;
        self.switch_tab((self.at + if forward { 1 } else { count - 1 }) % count);
    }

    /// Shows new artwork in a tab of its own, or in place of a blank one.
    pub fn add_tab(&mut self, doc: Document, path: Option<PathBuf>, name: String) {
        let mut new = Tab::new(&self.ctx, &self.folders, self.next_tab, doc);
        self.next_tab += 1;
        (new.path, new.name, new.fresh) = (path, name, false);
        let colors = (new.editor.settings.color, new.editor.settings.second);
        let mut old = self.show_tab(new);
        // The colours come from the new palette.
        (self.tab.editor.settings.color, self.tab.editor.settings.second) = colors;
        if old.is_blank() {
            old.finish();
        } else {
            self.parked.insert(self.at, old);
            self.at += 1;
        }
    }

    /// Closes the current tab, whether or not its work is saved.
    pub fn close_tab(&mut self) {
        if self.parked.is_empty() {
            let blank = Tab::new(&self.ctx, &self.folders, self.next_tab, Document::new(32, 32));
            self.next_tab += 1;
            self.show_tab(blank).finish();
            return;
        }
        let next = self.at.min(self.parked.len() - 1);
        let new = self.parked.remove(next);
        self.show_tab(new).finish();
        self.at = next;
    }

    /// Leaves, unless a tab has unsaved work. Then that is shown and asked about.
    pub fn quit(&mut self) {
        let ask = |t: &Tab| t.is_unsaved() && !t.given_up;
        let waiting = if ask(&self.tab) { Some(self.at) } else { self.find_tab(ask) };
        match waiting {
            Some(i) => {
                self.switch_tab(i);
                self.dialog = Some(Dialog::Unsaved(Next::Quit));
            }
            None => self.quitting = true,
        }
    }

    pub fn stay(&mut self) {
        self.tab.given_up = false;
        self.parked.iter_mut().for_each(|t| t.given_up = false);
    }

    /// The names of all tabs, in a strip that scrolls if it has to.
    pub fn tab_strip(&mut self, ui: &mut Ui, room: f32) {
        const SIDE: f32 = 24.0;
        let t = self.theme();
        let titles: Vec<_> = self.tabs().map(|t| (t.id, t.name.clone(), t.is_unsaved(), t.path.clone())).collect();
        let width = (room / titles.len() as f32 - 4.0).clamp(96.0, 180.0);
        let mut chosen = None;
        let mut closed = None;
        egui::ScrollArea::horizontal().max_width(room).id_salt("tabs").show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (i, (id, name, unsaved, path)) in titles.iter().enumerate() {
                let current = i == self.at;
                let (rect, r) = ui.allocate_exact_size(vec2(width, 32.0), Sense::click());
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, current, format!("Tab {name}")));
                if current && self.tab_shown != *id {
                    self.tab_shown = *id;
                    ui.scroll_to_rect(rect, None);
                }
                let fill = if current { t.back } else { t.panel };
                ui.painter().rect_filled(rect, 0.0, if r.hovered() && !current { t.hover } else { fill });
                let line = if current { Stroke::new(2.0, t.accent) } else { Stroke::new(1.0, t.line) };
                ui.painter().rect_stroke(rect, 0.0, line, StrokeKind::Inside);
                let middle = rect.center().y;
                let mut left = rect.left() + 10.0;
                if *unsaved {
                    let dot = Rect::from_center_size(pos2(left + 2.0, middle), vec2(6.0, 6.0));
                    ui.painter().rect_filled(dot, 0.0, t.accent);
                    left += 12.0;
                }
                let text = Rect::from_min_max(pos2(left, rect.top()), pos2(rect.right() - SIDE, rect.bottom()));
                let painter = ui.painter().with_clip_rect(text.intersect(ui.clip_rect()));
                let color = if current { t.text } else { t.dim };
                painter.text(pos2(left, middle), Align2::LEFT_CENTER, name, FontId::proportional(13.0), color);

                let close = Rect::from_min_size(pos2(rect.right() - SIDE, rect.top()), vec2(SIDE, rect.height()));
                let c = ui.interact(close, ui.scope_id().with(("close", *id)), Sense::click());
                c.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Close {name}")));
                let color = if c.hovered() { t.text } else { t.dim };
                ui.painter().text(close.center(), Align2::CENTER_CENTER, "×", FontId::proportional(16.0), color);
                if c.on_hover_text(self.tip("Close", Action::CloseTab)).clicked() || r.middle_clicked() {
                    closed = Some(i);
                } else if r.clicked() {
                    chosen = Some(i);
                }
                let place = path.as_ref().map_or("Not saved yet".into(), |p| p.to_string_lossy().into_owned());
                r.on_hover_text(if *unsaved { format!("{place}\nThe latest changes are not saved") } else { place });
            }
        });
        if let Some(i) = chosen.or(closed) {
            self.switch_tab(i);
        }
        if closed.is_some() {
            self.act(Action::CloseTab);
        }
    }
}
