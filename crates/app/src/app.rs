use crate::actions::{Action, Keymap};
use crate::adjust::{CanvasSize, Outline, Replace};
use crate::canvas::{Refused, View};
use crate::clipboard::Clipboard;
use crate::dialogs::Dialog;
use crate::export::Export;
use crate::icons::Icons;
use crate::mascot::Mascot;
use crate::playback::Playback;
use crate::recovery::{self, Slot};
use crate::settings::{Folders, Preferences};
use crate::tabs::Tab;
use crate::theme::{self, Theme};
use eframe::egui;
use pixel_core::{Command, Document, MAX_BRUSH, MAX_STAMP, Paint, Tool};
use pixel_io::EXTENSION;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

/// What to do once unsaved work is dealt with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Next {
    /// Close the current tab.
    Close,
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
    Reference,
}

/// The question, the tab it was about, and the chosen file, if any.
type Answer = (Ask, u64, Option<PathBuf>);

pub struct App {
    /// The artwork being worked on.
    pub tab: Tab,
    /// The other open ones, in order, and where the current one belongs.
    pub parked: Vec<Tab>,
    pub at: usize,
    pub next_tab: u64,
    /// Tab that the strip last scrolled to.
    pub tab_shown: u64,
    pub ctx: egui::Context,
    pub tool: Tool,
    pub icons: Icons,
    /// Loaded when first shown.
    pub mascot: Option<Mascot>,
    /// Choices of the last export.
    pub export: Export,
    pub prefs: Preferences,
    pub keymap: Keymap,
    pub dialog: Option<Dialog>,
    /// Backups left by earlier sessions.
    pub found: Vec<Slot>,
    pub clipboard: Clipboard,
    /// Text of the colour field while it is being edited.
    pub hex: String,
    pub notice: Option<(String, Instant)>,
    /// Waiting for a frame in which the file window can open.
    pub ask: Option<Ask>,
    pub folders: Folders,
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
        // Before the first tab starts a backup of its own.
        let found = recovery::leftovers(&folders.recovery());
        let mut app = App {
            tab: Tab::new(ctx, &folders, 0, Document::new(32, 32)),
            parked: vec![],
            at: 0,
            next_tab: 1,
            tab_shown: 0,
            ctx: ctx.clone(),
            tool: Tool::Pencil,
            icons: Icons::load(ctx),
            mascot: None,
            export: Export::default(),
            keymap: Keymap::new(&prefs.keys),
            prefs,
            dialog: None,
            found,
            clipboard,
            hex: String::new(),
            notice: None,
            ask: None,
            folders,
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
        let uses_tool = matches!(
            action,
            Action::Tool(_)
                | Action::Paint(_)
                | Action::Fill(_)
                | Action::Shape(_)
                | Action::Select(_)
                | Action::Paste
                | Action::SelectAll
        );
        self.tab.placing &= !uses_tool;
        let was_playing = !looking && self.tab.playback.take().is_some();
        match action {
            Action::Escape if was_playing => {}
            Action::CloseTab => self.request(Next::Close),
            Action::NextTab => self.step_tab(true),
            Action::PreviousTab => self.step_tab(false),
            Action::Play if was_playing || self.tab.editor.doc().frames.len() == 1 => {}
            Action::Play => {
                self.tab.editor.release();
                self.tab.playback = Some(Playback::start(self.tab.editor.doc(), self.tab.editor.frame(), self.now));
            }
            Action::PreviousFrame | Action::NextFrame => {
                let frames = &self.tab.editor.doc().frames;
                let step = if action == Action::NextFrame { 1 } else { frames.len() - 1 };
                let next = frames[(self.tab.editor.frame_index() + step) % frames.len()].id;
                self.tab.editor.go_to_frame(next);
            }
            Action::AddFrame => self.tab.editor.run(Command::AddFrame { copy: true }),
            Action::Onion => self.change_prefs(|p| p.onion = !p.onion),
            Action::Transform(t) => self.tab.editor.run(Command::Transform(t)),
            Action::Crop => self.tab.editor.run(Command::Crop),
            Action::Trim => self.tab.editor.run(Command::Trim),
            Action::CanvasSize => self.dialog = Some(Dialog::Size(CanvasSize::new(self.tab.editor.doc()))),
            Action::ReplaceColor => {
                let now = self.tab.editor.settings.color;
                self.dialog = Some(Dialog::Replace(Replace::new(self.tab.editor.doc(), now, now)));
            }
            Action::Repeat => {
                self.tab.repeat = !self.tab.repeat;
                self.tab.editor.release();
                self.tab.editor.settings.wrap = self.tab.repeat;
                self.tab.canvas.fit();
            }
            Action::Search => self.dialog = Some(Dialog::Search { text: String::new(), at: 0 }),
            Action::Shortcuts => self.dialog = Some(Dialog::Shortcuts { choosing: None, note: String::new() }),
            Action::About => self.dialog = Some(Dialog::About),
            Action::LightTheme => {
                self.change_prefs(|p| p.dark = !p.dark);
                self.retheme = true;
            }
            Action::Outline => self.dialog = Some(Dialog::Outline(Outline::new(self.tab.editor.settings.color))),
            Action::OpenPalette => self.ask = Some(Ask::OpenPalette),
            Action::SavePalette => self.ask = Some(Ask::SavePalette),
            Action::ArtworkPalette => {
                let used = self.tab.editor.doc().used_colors();
                if used.is_empty() { self.say("Nothing is drawn yet") } else { self.edit(Command::SetPalette(used)) }
            }
            Action::AddLayer => self.edit(Command::AddLayer),
            Action::DuplicateLayer => self.edit(Command::DuplicateLayer),
            Action::DeleteLayer => self.edit(Command::RemoveLayer),
            Action::GroupLayer => self.edit(Command::GroupLayer),
            Action::Ungroup => self.edit(Command::Ungroup),
            Action::Merge if self.tab.editor.current_layer().group => self.edit(Command::MergeGroup),
            Action::Merge => {
                let editor = &self.tab.editor;
                if editor.doc().merge_target(editor.layer_index()).is_none() {
                    self.say("There is no visible layer right below to merge with");
                }
                self.edit(Command::MergeDown)
            }
            Action::Reference if self.tab.editor.doc().reference.is_some() => self.tab.placing = !self.tab.placing,
            Action::Reference => self.ask = Some(Ask::Reference),
            Action::PasteReference => match self.clipboard.paste() {
                Some(clip) => self.set_reference(clip),
                None => self.say("Nothing to paste"),
            },
            Action::AllFrames => {
                let (first, last) = (self.tab.editor.doc().frames[0].id, self.tab.editor.doc().frames.last());
                if let Some(last) = last.map(|f| f.id) {
                    self.tab.editor.go_to_frame(first);
                    self.tab.editor.choose_through(last);
                }
            }
            Action::ReverseFrames => self.edit(Command::ReverseFrames),
            Action::EmptyFrame => self.edit(Command::AddFrame { copy: false }),
            Action::DeleteFrame => self.edit(Command::RemoveFrame),
            Action::NewTag => self.dialog = Some(self.new_tag()),
            Action::Paint(paint) => {
                self.tab.editor.settings.paint = paint;
                self.tool = Tool::Pencil;
            }
            Action::Fill(style) => {
                self.tab.editor.settings.fill = style;
                self.tool = Tool::Fill;
            }
            Action::Shape(shape) => {
                self.tab.editor.settings.shape = shape;
                self.tool = Tool::Shape;
            }
            Action::Select(kind) => {
                self.tab.editor.settings.select = kind;
                self.tool = Tool::Select;
            }
            Action::MirrorX => self.tab.editor.settings.mirror_x ^= true,
            Action::MirrorY => self.tab.editor.settings.mirror_y ^= true,
            Action::TakeBrush if self.tab.editor.take_brush() => {
                self.tab.editor.settings.stamp_tinted = false;
                self.act(Action::Escape);
                self.act(Action::Paint(Paint::Solid));
                self.say("This is your brush now");
            }
            Action::TakeBrush => self.say(format!("Select a drawing of up to {MAX_STAMP} × {MAX_STAMP} pixels first")),
            Action::DropBrush => self.tab.editor.settings.stamp = None,
            Action::InvertSelection => {
                self.tab.editor.run(Command::InvertSelection);
                self.tool = Tool::Select;
            }
            Action::Tool(tool) => self.tool = tool,
            Action::Smaller => self.tab.editor.settings.size = (self.tab.editor.settings.size - 1).max(1),
            Action::Bigger => self.tab.editor.settings.size = (self.tab.editor.settings.size + 1).min(MAX_BRUSH),
            Action::Undo => self.tab.editor.run(Command::Undo),
            Action::Redo => self.tab.editor.run(Command::Redo),
            Action::Copy => self.clipboard.copy(self.tab.editor.copy()),
            Action::Cut => {
                self.clipboard.copy(self.tab.editor.copy());
                self.tab.editor.run(Command::Delete);
            }
            Action::Paste => match self.clipboard.paste() {
                Some(clip) => {
                    self.tab.editor.run(Command::Paste(clip));
                    self.tool = Tool::Select;
                }
                None => self.say("Nothing to paste"),
            },
            Action::SelectAll => {
                self.tab.editor.run(Command::SelectAll);
                self.tool = Tool::Select;
            }
            Action::Escape if self.tab.editor.is_drawing() => self.tab.editor.cancel(),
            Action::Escape if self.tab.placing => self.tab.placing = false,
            Action::Escape if self.tab.editor.selection().is_none() => {
                self.tab.editor.go_to_frame(self.tab.editor.frame());
            }
            Action::Escape => self.tab.editor.run(Command::Deselect),
            Action::Delete => self.tab.editor.run(Command::Delete),
            Action::Nudge(dx, dy) => self.tab.editor.run(Command::Nudge(dx, dy)),
            Action::New => {
                self.dialog =
                    Some(Dialog::New { width: self.tab.editor.doc().width, height: self.tab.editor.doc().height })
            }
            Action::Open => self.ask = Some(Ask::Open),
            Action::ImportSheet => self.ask = Some(Ask::Sheet),
            Action::Save => self.save(),
            Action::SaveAs => self.ask = Some(Ask::Save),
            Action::Export => self.dialog = Some(Dialog::Export(self.export.suited_to(self.tab.editor.doc()))),
            Action::ZoomIn => self.tab.canvas.zoom_step(true, egui::Vec2::ZERO),
            Action::ZoomOut => self.tab.canvas.zoom_step(false, egui::Vec2::ZERO),
            Action::Fit => self.tab.canvas.fit(),
            Action::Grid => self.change_prefs(|p| p.grid = !p.grid),
            Action::Quit => self.request(Next::Quit),
        }
    }

    /// Does something that would lose unsaved work, asking about that first.
    pub fn request(&mut self, next: Next) {
        self.tab.editor.release();
        match next {
            Next::Quit => self.quit(),
            Next::Close if self.tab.is_unsaved() => self.dialog = Some(Dialog::Unsaved(next)),
            Next::Close => self.close_tab(),
        }
    }

    pub fn save_then(&mut self, next: Next) {
        self.after_save = Some(next);
        self.save();
    }

    /// The unsaved work of the current tab is dealt with.
    pub fn proceed(&mut self, next: Next) {
        match next {
            Next::Close => self.close_tab(),
            Next::Quit => {
                self.tab.given_up = true;
                self.quit();
            }
        }
    }

    // ---- files ----

    pub fn open(&mut self, path: &Path) {
        // Shortcuts and recent files should keep working from any folder.
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        if let Some(i) = self.find_tab(|t| t.path.as_ref() == Some(&path)) {
            return self.switch_tab(i);
        }
        match pixel_io::open(&path) {
            Ok(doc) => {
                let is_project = has_extension(&path, EXTENSION);
                self.add_tab(doc, is_project.then(|| path.clone()), stem(&path));
                self.change_prefs(|p| p.add_recent(&path));
            }
            Err(e) => {
                self.change_prefs(|p| p.recent.retain(|r| *r != path));
                self.fail(&format!("Could not open {}", file_name(&path)), e);
            }
        }
    }

    /// Opens a backup from an earlier session.
    pub fn recover(&mut self, i: usize) {
        let slot = &self.found[i];
        match pixel_io::open(&slot.artwork()) {
            Ok(doc) => {
                let name = slot.name();
                self.add_tab(doc, None, name);
                self.tab.saved = None;
                let slot = self.found.remove(i);
                self.tab.recovery.adopt(slot, self.tab.editor.revision());
            }
            Err(e) => self.fail("Could not open the backup", e),
        }
    }

    pub fn save(&mut self) {
        self.tab.editor.release();
        match self.tab.path.clone() {
            Some(path) => self.save_to(&path),
            None => self.ask = Some(Ask::Save),
        }
    }

    pub fn save_to(&mut self, path: &Path) {
        match pixel_io::save_project(self.tab.editor.doc(), path) {
            Ok(()) => {
                self.tab.saved = Some(self.tab.editor.revision());
                self.tab.recovery.clear();
                (self.tab.path, self.tab.name) = (Some(path.to_owned()), stem(path));
                self.change_prefs(|p| p.add_recent(path));
                self.say(format!("Saved {}", file_name(path)));
                if let Some(next) = self.after_save.take() {
                    self.proceed(next);
                }
            }
            Err(e) => {
                self.after_save = None;
                self.stay();
                self.fail(&format!("Could not save {}", file_name(path)), e);
            }
        }
    }

    /// The file window was closed, with or without a choice.
    pub fn answer(&mut self, ctx: &egui::Context, ask: Ask, choice: Option<PathBuf>) {
        let Some(path) = choice else {
            self.after_save = None;
            return self.stay();
        };
        let extension = match &ask {
            Ask::Open => return self.open(&path),
            Ask::Sheet => return self.open_sheet(ctx, &path),
            Ask::OpenPalette => return self.open_palette(&path),
            Ask::Reference => return self.open_reference(&path),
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
                self.stay();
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
        if let Some(folder) = self.tab.path.as_ref().or(self.prefs.recent.first()).and_then(|p| p.parent()) {
            window = window.set_directory(folder);
        }
        window = match &ask {
            Ask::Open => window.add_filter("Artwork", &[EXTENSION, "png"]),
            Ask::Sheet => window.add_filter("Sprite sheet", &["png"]),
            Ask::OpenPalette => window.add_filter("Palette", &pixel_io::PALETTE_EXTENSIONS),
            Ask::Reference => window.add_filter("Picture", &pixel_io::PICTURE_EXTENSIONS),
            Ask::SavePalette => window
                .add_filter("GIMP palette", &["gpl"])
                .add_filter("Hex list", &["hex"])
                .set_file_name(format!("{}.gpl", self.tab.name)),
            Ask::Save => window
                .add_filter(format!("{} project", crate::APP_NAME), &[EXTENSION])
                .set_file_name(format!("{}.{EXTENSION}", self.tab.name)),
            Ask::Export(e) => window.add_filter("Image", &[e.extension()]).set_file_name(format!(
                "{}.{}",
                self.tab.name,
                e.extension()
            )),
        };
        self.asking = true;
        let (tx, ctx, tab) = (self.answers.0.clone(), ctx.clone(), self.tab.id);
        std::thread::spawn(move || {
            let opening = matches!(ask, Ask::Open | Ask::Sheet | Ask::OpenPalette | Ask::Reference);
            let choice = if opening { window.pick_file() } else { window.save_file() };
            let _ = tx.send((ask, tab, choice));
            ctx.request_repaint();
        });
    }

    // ---- every frame ----

    fn keyboard(&mut self, ctx: &egui::Context) {
        // An open menu uses Escape and the arrow keys itself.
        // So does a name being typed, which has already lost focus when Escape gets here.
        if self.dialog.is_some()
            || self.tab.renaming.is_some()
            || ctx.text_edit_focused()
            || egui::Popup::is_any_open(ctx)
        {
            return;
        }
        for action in ctx.input_mut(|i| self.keymap.take_pressed(i)) {
            // Mid-stroke, only cancelling makes sense.
            if !self.tab.editor.is_drawing() || action == Action::Escape {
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
            repeat: self.tab.repeat,
            playing: self.tab.playing,
            placing: self.tab.placing,
            theme: self.theme(),
        };
        match self.tab.canvas.show(ui, &mut self.tab.editor, &view) {
            Some(Refused::Playing) => self.tab.playback = None,
            Some(Refused::Group) => self.say("This is a group. Choose a layer in it to draw on."),
            Some(Refused::HiddenLayer) => self.say("This layer is hidden. Click its eye to show it."),
            None => {}
        }
    }

    fn housekeeping(&mut self, ctx: &egui::Context) {
        while let Ok((ask, tab, choice)) = self.answers.1.try_recv() {
            self.asking = false;
            // Another tab may have come to the front in the meantime.
            if let Some(i) = self.find_tab(|t| t.id == tab) {
                self.switch_tab(i);
            }
            self.answer(ctx, ask, choice);
        }
        if self.dialog.is_none()
            && let Some(file) = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned()))
        {
            if has_extension(&file, "jpg") || has_extension(&file, "jpeg") {
                self.open_reference(&file); // A photo is something to look at, not artwork.
            } else {
                self.open(&file);
            }
        }
        let mut problem = None;
        for tab in std::iter::once(&mut self.tab).chain(&mut self.parked) {
            if !tab.is_unsaved() {
                tab.recovery.clear();
            } else if !tab.editor.is_drawing()
                && let Some(wait) = tab.recovery.keep(tab.editor.doc(), tab.editor.revision(), &tab.name)
            {
                ctx.request_repaint_after(wait);
            }
            problem = problem.or(tab.recovery.problem());
        }
        if let Some(problem) = problem {
            self.say(format!("Automatic backup is not working: {problem}"));
        }
        if let Some((_, since)) = &self.notice {
            const SHOWN: Duration = Duration::from_secs(6);
            match SHOWN.checked_sub(since.elapsed()) {
                Some(left) => ctx.request_repaint_after(left),
                None => self.notice = None,
            }
        }
        let title = format!("{}{} – {}", self.tab.name, if self.tab.is_unsaved() { "*" } else { "" }, crate::APP_NAME);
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
        self.tab.playing = self.tab.playback.as_mut().map(|p| {
            let (frame, wait) = p.advance(self.tab.editor.doc(), self.now);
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
        for tab in std::iter::once(&mut self.tab).chain(&mut self.parked) {
            if self.quitting || !tab.is_unsaved() {
                tab.finish();
            }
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
