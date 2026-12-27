use crate::app::{App, Ask};
use crate::theme::Theme;
use eframe::egui::{DragValue, Ui};
use pixel_core::{Document, FrameId};
use pixel_io::MAX_EXPORT_SIZE;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// The current frame.
    Picture,
    Gif,
    Sheet,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Export {
    pub kind: Kind,
    pub scale: usize,
    /// Only this tag's frames, or all of them.
    pub tag: Option<usize>,
    /// Sprite sheet as a block of rows, instead of one long row.
    pub block: bool,
}

impl Default for Export {
    fn default() -> Self {
        Export { kind: Kind::Sheet, scale: 1, tag: None, block: false }
    }
}

impl Export {
    /// The same choices, as far as they make sense for this artwork.
    pub fn suited_to(&self, doc: &Document) -> Self {
        let mut new = self.clone();
        if doc.frames.len() == 1 {
            new.kind = Kind::Picture;
        }
        new.tag = new.tag.filter(|&t| t < doc.tags.len());
        new.scale = new.scale.min(new.most(doc));
        new
    }

    /// Neighbouring frames in timeline order, as sprite sheets need them.
    fn run(&self, doc: &Document) -> Vec<FrameId> {
        let all = (0, doc.frames.len() - 1);
        let (a, b) = self.tag.and_then(|t| doc.tags.get(t)).map_or(all, |t| doc.tag_range(t));
        doc.frames[a..=b].iter().map(|f| f.id).collect()
    }

    fn columns(&self, doc: &Document) -> usize {
        let n = self.run(doc).len();
        if self.block { (n as f64).sqrt().ceil() as usize } else { n }
    }

    /// Size in pixels at 1×.
    fn size(&self, doc: &Document) -> (usize, usize) {
        match self.kind {
            Kind::Sheet => {
                let columns = self.columns(doc);
                (doc.width * columns, doc.height * self.run(doc).len().div_ceil(columns))
            }
            _ => (doc.width, doc.height),
        }
    }

    /// Largest scale that still fits. Zero if nothing does.
    fn most(&self, doc: &Document) -> usize {
        let (w, h) = self.size(doc);
        (MAX_EXPORT_SIZE / w.max(h)).min(64)
    }

    pub fn extension(&self) -> &'static str {
        if self.kind == Kind::Gif { "gif" } else { "png" }
    }

    /// The choices. Returns whether an export with them is possible.
    pub fn show(&mut self, ui: &mut Ui, doc: &Document, t: &Theme) -> bool {
        ui.heading("Export");
        if doc.frames.len() > 1 {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.kind, Kind::Sheet, "Sprite sheet");
                ui.selectable_value(&mut self.kind, Kind::Gif, "Animated GIF");
                ui.selectable_value(&mut self.kind, Kind::Picture, "This frame");
            });
        }
        if self.kind != Kind::Picture && !doc.tags.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label("Frames");
                ui.selectable_value(&mut self.tag, None, "All");
                for (i, tag) in doc.tags.iter().enumerate() {
                    ui.selectable_value(&mut self.tag, Some(i), &tag.name);
                }
            });
        }
        if self.kind == Kind::Sheet {
            ui.horizontal(|ui| {
                ui.label("Layout");
                ui.selectable_value(&mut self.block, false, "One row");
                ui.selectable_value(&mut self.block, true, "Block");
            });
        }
        let most = self.most(doc);
        if most == 0 {
            ui.colored_label(
                t.accent,
                format!("This is wider than {MAX_EXPORT_SIZE} pixels. Try a block, or fewer frames."),
            );
            return false;
        }
        self.scale = self.scale.min(most);
        ui.horizontal(|ui| {
            let label = ui.label("Scale");
            for s in [1, 2, 4, 8, 16].into_iter().filter(|&s| s <= most) {
                if ui.selectable_label(self.scale == s, format!("{s}×")).clicked() {
                    self.scale = s;
                }
            }
            ui.add(DragValue::new(&mut self.scale).range(1..=most).suffix("×")).labelled_by(label.id);
        });
        let (w, h) = self.size(doc);
        ui.colored_label(t.dim, format!("The image will be {} × {} pixels.", w * self.scale, h * self.scale));
        ui.colored_label(
            t.dim,
            match self.kind {
                Kind::Sheet => "Also saves a .json file with frame positions, timing and tags for game engines.",
                Kind::Gif => "For sharing. Partly transparent pixels become solid or clear.",
                Kind::Picture => "Use 1× for games. Larger sizes are for sharing.",
            },
        );
        true
    }

    /// Writes the files. Returns the name of a file that is in the way, if any.
    fn write(&self, doc: &Document, frame: FrameId, path: &Path) -> pixel_io::Result<Option<String>> {
        match self.kind {
            Kind::Picture => pixel_io::write_atomically(path, &pixel_io::export_png(doc, frame, self.scale)?)?,
            Kind::Gif => {
                let bytes = pixel_io::export_gif(doc, &doc.play_order(self.tag), self.scale)?;
                pixel_io::write_atomically(path, &bytes)?;
            }
            Kind::Sheet => {
                let data = path.with_extension("json");
                let name = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                // Replacing the image was agreed to, and its data goes with it. A
                // .json without the image belongs to something else.
                if data.exists() && !path.exists() {
                    return Ok(Some(name(&data)));
                }
                let sheet = pixel_io::export_sheet(doc, &self.run(doc), self.columns(doc), self.scale, &name(path))?;
                pixel_io::write_atomically(path, &sheet.png)?;
                pixel_io::write_atomically(&data, &sheet.json)?;
            }
        }
        Ok(None)
    }
}

impl App {
    pub fn export_to(&mut self, path: &Path, export: &Export) {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        match export.write(self.tab.editor.doc(), self.tab.editor.frame(), path) {
            Ok(None) => self.say(format!("Exported {name}")),
            Ok(Some(other)) => self.fail(
                "Nothing was exported",
                format!("{other} already exists and would be replaced. Choose another name."),
            ),
            Err(e) => self.fail(&format!("Could not export {name}"), e),
        }
    }

    pub fn choose_export_file(&mut self, export: Export) {
        self.export = export.clone();
        self.ask = Some(Ask::Export(export));
    }
}
