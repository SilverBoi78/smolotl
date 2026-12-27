use crate::actions::{Action, Keymap};
use crate::adjust::{CanvasSize, Outline, Replace};
use crate::canvas::{Canvas, Refused, View};
use crate::clipboard::Clipboard;
use crate::dialogs::Dialog;
use crate::export::Export;
use crate::icons::Icons;
use crate::mascot::Mascot;
use crate::playback::Playback;
use crate::recovery::Recovery;
use crate::settings::{Folders, Preferences};
use crate::theme::{self, Theme};
use crate::thumbs::Thumbs;
use eframe::egui;
use pixel_core::{Command, Document, Editor, FrameId, LayerId, MAX_BRUSH, MAX_STAMP, Paint, Tool};
use pixel_io::EXTENSION;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

/// What to do once unsaved work is dealt with.
#[derive(Clone, Debug, PartialEq)]
pub enum Next {
    New {
        width: usize,
        height: usize,
    },
    /// Ask which file.
    ChooseFile,
    ChooseSheet,
    Open(PathBuf),
    /// Backup number in `Recovery::found`.
    Recover(usize),
    Quit,
}

/// A question for the system's file window.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Open,
    Save,
    Export(Export),
    Sheet,
    OpenPalette,
    SavePalette,
}

/// The question and the chosen file, if any.
type Answer = (Ask, Option<PathBuf>);

pub struct App {
    pub editor: Editor,
    pub tool: Tool,
    pub canvas: Canvas,
    pub icons: Icons,
    pub thumbs: Thumbs,
    /// Loaded when first shown.
    pub mascot: Option<Mascot>,
    /// Show copies of the artwork around it, and draw across its edges.
    pub repeat: bool,
    pub playback: Option<Playback>,
    /// Frame the preview shows now.
    pub playing: Option<FrameId>,
    /// Frame the timeline last scrolled to.
    pub scrolled_to: Option<FrameId>,
    /// Layer whose name is being edited, and the text so far.
    pub renaming: Option<(LayerId, String)>,
    pub rename_focused: bool,
    /// Choices of the last export.
    pub export: Export,
    pub prefs: Preferences,
    pub keymap: Keymap,
    pub dialog: Option<Dialog>,
    pub recovery: Recovery,
    pub clipboard: Clipboard,
    /// Text of the colour field while it is being edited.
    pub hex: String,
    /// The project file, once there is one.
    pub path: Option<PathBuf>,
    /// Shown in the title and suggested when saving. No extension.
    pub name: String,
    pub notice: Option<(String, Instant)>,
    /// Waiting for a frame in which the file window can open.
    pub ask: Option<Ask>,
    folders: Folders,
    /// Revision that is on disk.
    saved: Option<u64>,
    after_save: Option<Next>,
    answers: (Sender<Answer>, Receiver<Answer>),
    asking: bool,
    title: String,
    pub quitting: bool,
    /// The theme changed and has to be applied.
    pub retheme: bool,
    /// Time of the current frame, in seconds.
    now: f64,
}

impl App {
    pub fn new(ctx: &egui::Context, folders: Folders, clipboard: Clipboard, file: Option<PathBuf>) -> Self {
        let prefs = Preferences::load(&folders);
        theme::apply(ctx, prefs.dark);
        let mut app = App {
            editor: Editor::new(Document::new(32, 32)),
            tool: Tool::Pencil,
            canvas: Canvas::new(ctx),
            icons: Icons::load(ctx),
            thumbs: Thumbs::default(),
            mascot: None,
            repeat: false,
            playback: None,
            playing: None,
            scrolled_to: None,
            renaming: None,
            rename_focused: false,
            export: Export::default(),
            keymap: Keymap::new(&prefs.keys),
            prefs,
            dialog: None,
            recovery: Recovery::start(&folders.data.join("recovery")),
            clipboard,
            hex: String::new(),
            path: None,
            name: "Untitled".into(),
            notice: None,
            ask: None,
            folders,
            saved: Some(0),
            after_save: None,
            answers: channel(),
            asking: false,
            title: String::new(),
            quitting: false,
            retheme: false,
            now: 0.0,
        };
        if let Some(file) = file {
            app.open(&file);
        }
        app
    }

    pub fn theme(&self) -> &'static Theme {
        theme::theme(self.prefs.dark)
    }

    pub fn is_unsaved(&self) -> bool {
        self.saved != Some(self.editor.revision())
    }

    pub fn change_prefs(&mut self, change: impl FnOnce(&mut Preferences)) {
        let old = self.prefs.clone();
        change(&mut self.prefs);
        if self.prefs != old {
            self.keymap = Keymap::new(&self.prefs.keys);
            self.prefs.save(&self.folders);
        }
    }

    pub fn say(&mut self, text: impl Into<String>) {
        self.notice = Some((text.into(), Instant::now()));
    }

    pub fn fail(&mut self, title: &str, text: impl ToString) {
        self.dialog = Some(Dialog::Message { title: title.into(), text: text.to_string() });
    }

    // ---- doing things ----

    pub fn act(&mut self, action: Action) {
        // Only looking around leaves the preview running.
        let looking = matches!(
            action,
            Action::ZoomIn
                | Action::ZoomOut
                | Action::Fit
                | Action::Grid
                | Action::Repeat
                | Action::Search
                | Action::LightTheme
                | Action::Shortcuts
                | Action::About
        );
        let was_playing = !looking && self.playback.take().is_some();
        match action {
            Action::Escape if was_playing => {}
            Action::Play if was_playing || self.editor.doc().frames.len() == 1 => {}
            Action::Play => {
                self.editor.release();
                self.playback = Some(Playback::start(self.editor.doc(), self.editor.frame(), self.now));
            }
            Action::PreviousFrame | Action::NextFrame => {
                let frames = &self.editor.doc().frames;
                let step = if action == Action::NextFrame { 1 } else { frames.len() - 1 };
                let next = frames[(self.editor.frame_index() + step) % frames.len()].id;
                self.editor.go_to_frame(next);
            }
            Action::AddFrame => self.editor.run(Command::AddFrame { copy: true }),
            Action::Onion => self.change_prefs(|p| p.onion = !p.onion),
            Action::Transform(t) => self.editor.run(Command::Transform(t)),
            Action::Crop => self.editor.run(Command::Crop),
            Action::Trim => self.editor.run(Command::Trim),
            Action::CanvasSize => self.dialog = Some(Dialog::Size(CanvasSize::new(self.editor.doc()))),
            Action::ReplaceColor => {
                let now = self.editor.settings.color;
                self.dialog = Some(Dialog::Replace(Replace::new(self.editor.doc(), now, now)));
            }
            Action::Repeat => {
                self.repeat = !self.repeat;
                self.editor.release();
                self.editor.settings.wrap = self.repeat;
                self.canvas.fit();
            }
            Action::Search => self.dialog = Some(Dialog::Search { text: String::new(), at: 0 }),
            Action::Shortcuts => self.dialog = Some(Dialog::Shortcuts { choosing: None, note: String::new() }),
            Action::About => self.dialog = Some(Dialog::About),
            Action::LightTheme => {
                self.change_prefs(|p| p.dark = !p.dark);
                self.retheme = true;
            }
            Action::Outline => self.dialog = Some(Dialog::Outline(Outline::new(self.editor.settings.color))),
            Action::OpenPalette => self.ask = Some(Ask::OpenPalette),
            Action::SavePalette => self.ask = Some(Ask::SavePalette),
            Action::ArtworkPalette => {
                let used = self.editor.doc().used_colors();
                if used.is_empty() { self.say("Nothing is drawn yet") } else { self.edit(Command::SetPalette(used)) }
            }
            Action::AddLayer => self.edit(Command::AddLayer),
            Action::DuplicateLayer => self.edit(Command::DuplicateLayer),
            Action::DeleteLayer => self.edit(Command::RemoveLayer),
            Action::EmptyFrame => self.edit(Command::AddFrame { copy: false }),
            Action::DeleteFrame => self.edit(Command::RemoveFrame),
            Action::NewTag => self.dialog = Some(self.new_tag()),
            Action::Paint(paint) => {
                self.editor.settings.paint = paint;
                self.tool = Tool::Pencil;
            }
            Action::Fill(style) => {
                self.editor.settings.fill = style;
                self.tool = Tool::Fill;
            }
            Action::Shape(shape) => {
                self.editor.settings.shape = shape;
                self.tool = Tool::Shape;
            }
            Action::Select(kind) => {
                self.editor.settings.select = kind;
                self.tool = Tool::Select;
            }
            Action::MirrorX => self.editor.settings.mirror_x ^= true,
            Action::MirrorY => self.editor.settings.mirror_y ^= true,
            Action::TakeBrush if self.editor.take_brush() => {
                self.editor.settings.stamp_tinted = false;
                self.act(Action::Escape);
                self.act(Action::Paint(Paint::Solid));
                self.say("This is your brush now");
            }
            Action::TakeBrush => self.say(format!("Select a drawing of up to {MAX_STAMP} × {MAX_STAMP} pixels first")),
            Action::DropBrush => self.editor.settings.stamp = None,
            Action::InvertSelection => {
                self.editor.run(Command::InvertSelection);
                self.tool = Tool::Select;
            }
            Action::Tool(tool) => self.tool = tool,
            Action::Smaller => self.editor.settings.size = (self.editor.settings.size - 1).max(1),
            Action::Bigger => self.editor.settings.size = (self.editor.settings.size + 1).min(MAX_BRUSH),
            Action::Undo => self.editor.run(Command::Undo),
            Action::Redo => self.editor.run(Command::Redo),
            Action::Copy => self.clipboard.copy(self.editor.copy()),
            Action::Cut => {
                self.clipboard.copy(self.editor.copy());
                self.editor.run(Command::Delete);
            }
            Action::Paste => match self.clipboard.paste() {
                Some(clip) => {
                    self.editor.run(Command::Paste(clip));
                    self.tool = Tool::Select;
                }
                None => self.say("Nothing to paste"),
            },
            Action::SelectAll => {
                self.editor.run(Command::SelectAll);
                self.tool = Tool::Select;
            }
            Action::Escape if self.editor.is_drawing() => self.editor.cancel(),
            Action::Escape => self.editor.run(Command::Deselect),
            Action::Delete => self.editor.run(Command::Delete),
            Action::Nudge(dx, dy) => self.editor.run(Command::Nudge(dx, dy)),
            Action::New => {
                self.dialog = Some(Dialog::New { width: self.editor.doc().width, height: self.editor.doc().height })
            }
            Action::Open => self.request(Next::ChooseFile),
            Action::ImportSheet => self.request(Next::ChooseSheet),
            Action::Save => self.save(),
            Action::SaveAs => self.ask = Some(Ask::Save),
            Action::Export => self.dialog = Some(Dialog::Export(self.export.suited_to(self.editor.doc()))),
            Action::ZoomIn => self.canvas.zoom_step(true, egui::Vec2::ZERO),
            Action::ZoomOut => self.canvas.zoom_step(false, egui::Vec2::ZERO),
            Action::Fit => self.canvas.fit(),
            Action::Grid => self.change_prefs(|p| p.grid = !p.grid),
            Action::Quit => self.request(Next::Quit),
        }
    }

    /// Does something that would lose unsaved work, asking about that first.
    pub fn request(&mut self, next: Next) {
        self.editor.release();
        if self.is_unsaved() { self.dialog = Some(Dialog::Unsaved(next)) } else { self.proceed(next) }
    }

    pub fn save_then(&mut self, next: Next) {
        self.after_save = Some(next);
        self.save();
    }

    pub fn proceed(&mut self, next: Next) {
        match next {
            Next::New { width, height } => self.replace(Document::new(width, height), None, "Untitled".into()),
            Next::ChooseFile => self.ask = Some(Ask::Open),
            Next::ChooseSheet => self.ask = Some(Ask::Sheet),
            Next::Open(path) => self.open(&path),
            Next::Recover(i) => self.recover(i),
            Next::Quit => self.quitting = true,
        }
    }

    pub fn replace(&mut self, doc: Document, path: Option<PathBuf>, name: String) {
        self.recovery.clear();
        self.thumbs.clear();
        (self.playback, self.renaming, self.scrolled_to) = (None, None, None);
        let settings = self.editor.settings.clone();
        self.editor = Editor::new(doc);
        // Tools stay as they were, but the colour comes from the new palette.
        self.editor.settings =
            pixel_core::Settings { color: self.editor.settings.color, second: self.editor.settings.second, ..settings };
        self.saved = Some(self.editor.revision());
        (self.path, self.name) = (path, name);
        self.canvas.fit();
    }

    // ---- files ----

    pub fn open(&mut self, path: &Path) {
        // Shortcuts and recent files should keep working from any folder.
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        match pixel_io::open(&path) {
            Ok(doc) => {
                let is_project = has_extension(&path, EXTENSION);
                self.replace(doc, is_project.then(|| path.clone()), stem(&path));
                self.change_prefs(|p| p.add_recent(&path));
            }
            Err(e) => {
                self.change_prefs(|p| p.recent.retain(|r| *r != path));
                self.fail(&format!("Could not open {}", file_name(&path)), e);
            }
        }
    }

    fn recover(&mut self, i: usize) {
        if i >= self.recovery.found.len() {
            return;
        }
        let slot = &self.recovery.found[i];
        match pixel_io::open(&slot.artwork()) {
            Ok(doc) => {
                let name = slot.name();
                self.replace(doc, None, name);
                self.saved = None;
                let slot = self.recovery.found.remove(i);
                self.recovery.adopt(slot, self.editor.revision());
            }
            Err(e) => self.fail("Could not open the backup", e),
        }
    }

    pub fn save(&mut self) {
        self.editor.release();
        match self.path.clone() {
            Some(path) => self.save_to(&path),
            None => self.ask = Some(Ask::Save),
        }
    }

    pub fn save_to(&mut self, path: &Path) {
        match pixel_io::save_project(self.editor.doc(), path) {
            Ok(()) => {
                self.saved = Some(self.editor.revision());
                self.recovery.clear();
                (self.path, self.name) = (Some(path.to_owned()), stem(path));
                self.change_prefs(|p| p.add_recent(path));
                self.say(format!("Saved {}", file_name(path)));
                if let Some(next) = self.after_save.take() {
                    self.proceed(next);
                }
            }
            Err(e) => {
                self.after_save = None;
                self.fail(&format!("Could not save {}", file_name(path)), e);
            }
        }
    }

    /// The file window was closed, with or without a choice.
    pub fn answer(&mut self, ctx: &egui::Context, ask: Ask, choice: Option<PathBuf>) {
        let Some(path) = choice else {
            self.after_save = None;
            return;
        };
        let extension = match &ask {
            Ask::Open => return self.open(&path),
            Ask::Sheet => return self.open_sheet(ctx, &path),
            Ask::OpenPalette => return self.open_palette(&path),
            Ask::SavePalette if has_extension(&path, "hex") => "hex",
            Ask::SavePalette => "gpl",
            Ask::Save => EXTENSION,
            Ask::Export(export) => export.extension(),
        };
        let mut full = path.clone();
        if !has_extension(&path, extension) {
            full = path.with_file_name(format!("{}.{extension}", file_name(&path)));
            // The system only asked about replacing the name without extension.
            if full.exists() {
                self.after_save = None;
                return self.fail(
                    "Nothing was saved",
                    format!("{} already exists. To replace it, type its full name.", file_name(&full)),
                );
            }
        }
        match ask {
            Ask::Export(export) => self.export_to(&full, &export),
            Ask::SavePalette => self.save_palette(&full),
            _ => self.save_to(&full),
        }
    }

    /// Opens the system's file window on its own thread, so ours keeps running.
    fn show_file_window(&mut self, ask: Ask, ctx: &egui::Context, frame: &eframe::Frame) {
        let mut window = rfd::FileDialog::new().set_parent(frame);
        if let Some(folder) = self.path.as_ref().or(self.prefs.recent.first()).and_then(|p| p.parent()) {
            window = window.set_directory(folder);
        }
        window = match &ask {
            Ask::Open => window.add_filter("Artwork", &[EXTENSION, "png"]),
            Ask::Sheet => window.add_filter("Sprite sheet", &["png"]),
            Ask::OpenPalette => window.add_filter("Palette", &pixel_io::PALETTE_EXTENSIONS),
            Ask::SavePalette => window
                .add_filter("GIMP palette", &["gpl"])
                .add_filter("Hex list", &["hex"])
                .set_file_name(format!("{}.gpl", self.name)),
            Ask::Save => window
                .add_filter(format!("{} project", crate::APP_NAME), &[EXTENSION])
                .set_file_name(format!("{}.{EXTENSION}", self.name)),
            Ask::Export(e) => {
                window.add_filter("Image", &[e.extension()]).set_file_name(format!("{}.{}", self.name, e.extension()))
            }
        };
        self.asking = true;
        let (tx, ctx) = (self.answers.0.clone(), ctx.clone());
        std::thread::spawn(move || {
            let opening = matches!(ask, Ask::Open | Ask::Sheet | Ask::OpenPalette);
            let choice = if opening { window.pick_file() } else { window.save_file() };
            let _ = tx.send((ask, choice));
            ctx.request_repaint();
        });
    }

    // ---- every frame ----

    fn keyboard(&mut self, ctx: &egui::Context) {
        // An open menu uses Escape and the arrow keys itself.
        // So does a name being typed, which has already lost focus when Escape gets here.
        if self.dialog.is_some() || self.renaming.is_some() || ctx.text_edit_focused() || egui::Popup::is_any_open(ctx)
        {
            return;
        }
        for action in ctx.input_mut(|i| self.keymap.take_pressed(i)) {
            // Mid-stroke, only cancelling makes sense.
            if !self.editor.is_drawing() || action == Action::Escape {
                self.act(action);
            }
        }
    }

    /// What the canvas should show.
    pub fn show_canvas(&mut self, ui: &mut egui::Ui) {
        let view = View {
            tool: self.tool,
            grid: self.prefs.grid,
            onion: self.prefs.onion,
            repeat: self.repeat,
            playing: self.playing,
            theme: self.theme(),
        };
        match self.canvas.show(ui, &mut self.editor, &view) {
            Some(Refused::Playing) => self.playback = None,
            Some(Refused::HiddenLayer) => self.say("This layer is hidden. Click its eye to show it."),
            None => {}
        }
    }

    fn housekeeping(&mut self, ctx: &egui::Context) {
        while let Ok((ask, choice)) = self.answers.1.try_recv() {
            self.asking = false;
            self.answer(ctx, ask, choice);
        }
        if self.dialog.is_none()
            && let Some(file) = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned()))
        {
            self.request(Next::Open(file));
        }
        if !self.is_unsaved() {
            self.recovery.clear();
        } else if !self.editor.is_drawing()
            && let Some(wait) = self.recovery.keep(self.editor.doc(), self.editor.revision(), &self.name)
        {
            ctx.request_repaint_after(wait);
        }
        if let Some(problem) = self.recovery.problem() {
            self.say(format!("Automatic backup is not working: {problem}"));
        }
        if let Some((_, since)) = &self.notice {
            const SHOWN: Duration = Duration::from_secs(6);
            match SHOWN.checked_sub(since.elapsed()) {
                Some(left) => ctx.request_repaint_after(left),
                None => self.notice = None,
            }
        }
        let title = format!("{}{} – {}", self.name, if self.is_unsaved() { "*" } else { "" }, crate::APP_NAME);
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.request(Next::Quit);
        }
        self.now = ctx.input(|i| i.time);
        if std::mem::take(&mut self.retheme) {
            theme::apply(&ctx, self.prefs.dark);
        }
        self.housekeeping(&ctx);
        self.keyboard(&ctx);
        self.playing = self.playback.as_mut().map(|p| {
            let (frame, wait) = p.advance(self.editor.doc(), self.now);
            ctx.request_repaint_after(Duration::from_secs_f64(wait));
            frame
        });
        self.panels(ui);
        self.show_dialog(&ctx);
        if let Some(ask) = self.ask.take_if(|_| !self.asking && !cfg!(test)) {
            self.show_file_window(ask, &ctx, frame);
        }
        if self.quitting {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// Text fields still need the usual clipboard keys, which are switched off
    /// in `main` so that they can act on artwork.
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        if !ctx.text_edit_focused() {
            return;
        }
        for i in 0..input.events.len() {
            let egui::Event::Key { key, pressed: true, modifiers, .. } = input.events[i] else { continue };
            let event = match key {
                egui::Key::C if modifiers.command => Some(egui::Event::Copy),
                egui::Key::X if modifiers.command => Some(egui::Event::Cut),
                egui::Key::V if modifiers.command => self.clipboard.text().map(egui::Event::Paste),
                _ => None,
            };
            input.events.extend(event);
        }
    }

    fn on_exit(&mut self) {
        // Without a decision about unsaved work, such as at logout, keep the backup.
        if self.quitting || !self.is_unsaved() {
            self.recovery.finish();
        }
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

fn stem(path: &Path) -> String {
    path.file_stem().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(extension))
}
