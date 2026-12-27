//! Everything the app can be told to do, in one table. Shortcuts, tooltips,
//! the command search and the shortcut window all read it.

use eframe::egui::{Event, InputState, Key, KeyboardShortcut, Modifiers};
use pixel_core::{FillStyle, Paint, SelectKind, ShapeKind, Tool, Transform};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Search,
    /// Chooses a tool the way it was last used.
    Tool(Tool),
    Paint(Paint),
    Fill(FillStyle),
    Shape(ShapeKind),
    Select(SelectKind),
    Smaller,
    Bigger,
    MirrorX,
    MirrorY,
    TakeBrush,
    DropBrush,
    Undo,
    Redo,
    Copy,
    Cut,
    Paste,
    SelectAll,
    InvertSelection,
    Escape,
    Delete,
    Nudge(i32, i32),
    Transform(Transform),
    Outline,
    Crop,
    Trim,
    CanvasSize,
    ReplaceColor,
    OpenPalette,
    SavePalette,
    ArtworkPalette,
    AddLayer,
    DuplicateLayer,
    DeleteLayer,
    GroupLayer,
    Ungroup,
    /// With the layer below, or a group into one layer.
    Merge,
    Reference,
    PasteReference,
    Play,
    PreviousFrame,
    NextFrame,
    AddFrame,
    EmptyFrame,
    DeleteFrame,
    AllFrames,
    ReverseFrames,
    NewTag,
    Onion,
    New,
    Open,
    ImportSheet,
    Save,
    SaveAs,
    CloseTab,
    NextTab,
    PreviousTab,
    Export,
    ZoomIn,
    ZoomOut,
    Fit,
    Grid,
    Repeat,
    LightTheme,
    Shortcuts,
    About,
    Quit,
}

const NONE: Modifiers = Modifiers::NONE;
const CTRL: Modifiers = Modifiers::COMMAND;
const SHIFT: Modifiers = Modifiers::SHIFT;
const CTRL_SHIFT: Modifiers = Modifiers::COMMAND.plus(Modifiers::SHIFT);

pub struct Entry {
    pub action: Action,
    /// Names it in the preferences file, so it must never change.
    pub id: &'static str,
    pub name: &'static str,
    /// Other words people may search for.
    pub words: &'static str,
    pub key: Option<(Modifiers, Key)>,
}

const fn entry(
    action: Action,
    id: &'static str,
    name: &'static str,
    words: &'static str,
    key: Option<(Modifiers, Key)>,
) -> Entry {
    Entry { action, id, name, words, key }
}

#[rustfmt::skip]
pub const ENTRIES: &[Entry] = &[
    entry(Action::Search, "search", "Find a command", "search palette help", Some((CTRL, Key::K))),
    entry(Action::Paint(Paint::Solid), "pencil", "Pencil", "draw brush paint pen", Some((NONE, Key::B))),
    entry(Action::Paint(Paint::Dither), "dither", "Dither with pencil", "pattern checker texture brush", Some((NONE, Key::D))),
    entry(Action::Paint(Paint::Shade), "shade", "Shade with pencil", "lighter darker light shadow ramp brush", Some((NONE, Key::S))),
    entry(Action::Tool(Tool::Eraser), "eraser", "Eraser", "rubber delete", Some((NONE, Key::E))),
    entry(Action::Fill(FillStyle::Solid), "fill", "Fill", "bucket paint", Some((NONE, Key::G))),
    entry(Action::Fill(FillStyle::Dither), "fill-dither", "Fill with dither", "bucket pattern checker", None),
    entry(Action::Fill(FillStyle::Gradient), "gradient", "Gradient", "fill blend bucket fade", Some((SHIFT, Key::G))),
    entry(Action::Tool(Tool::Shape), "shape", "Shape", "draw", Some((NONE, Key::U))),
    entry(Action::Shape(ShapeKind::Line), "line", "Line", "shape straight", None),
    entry(Action::Shape(ShapeKind::Rectangle), "rectangle", "Rectangle", "shape square box", None),
    entry(Action::Shape(ShapeKind::Ellipse), "ellipse", "Ellipse", "shape circle oval round", None),
    entry(Action::Select(SelectKind::Rectangle), "select", "Select a rectangle", "marquee box", Some((NONE, Key::M))),
    entry(Action::Select(SelectKind::Lasso), "lasso", "Select freely", "lasso shape", Some((NONE, Key::Q))),
    entry(Action::Select(SelectKind::SameColor), "wand", "Select a colour", "magic wand similar", Some((NONE, Key::W))),
    entry(Action::Tool(Tool::Picker), "picker", "Pick colour", "eyedropper pipette", Some((NONE, Key::I))),
    entry(Action::Smaller, "smaller", "Smaller brush", "size", Some((NONE, Key::OpenBracket))),
    entry(Action::Bigger, "bigger", "Bigger brush", "size", Some((NONE, Key::CloseBracket))),
    entry(Action::TakeBrush, "take-brush", "Make a brush from the selection", "custom stamp", Some((CTRL, Key::B))),
    entry(Action::DropBrush, "drop-brush", "Back to the normal brush", "custom stamp", None),
    entry(Action::MirrorX, "mirror-x", "Mirror left and right", "symmetry", Some((NONE, Key::X))),
    entry(Action::MirrorY, "mirror-y", "Mirror top and bottom", "symmetry", Some((SHIFT, Key::X))),

    entry(Action::Undo, "undo", "Undo", "back", Some((CTRL, Key::Z))),
    entry(Action::Redo, "redo", "Redo", "again", Some((CTRL, Key::Y))),
    entry(Action::Copy, "copy", "Copy", "", Some((CTRL, Key::C))),
    entry(Action::Cut, "cut", "Cut", "", Some((CTRL, Key::X))),
    entry(Action::Paste, "paste", "Paste", "insert", Some((CTRL, Key::V))),
    entry(Action::SelectAll, "select-all", "Select all", "everything", Some((CTRL, Key::A))),
    entry(Action::InvertSelection, "invert", "Invert selection", "opposite", Some((CTRL_SHIFT, Key::I))),
    entry(Action::Delete, "clear", "Clear selected pixels", "delete erase", Some((NONE, Key::Delete))),
    entry(Action::Transform(Transform::FlipHorizontal), "flip-x", "Flip left to right", "mirror horizontal", Some((NONE, Key::H))),
    entry(Action::Transform(Transform::FlipVertical), "flip-y", "Flip upside down", "mirror vertical", Some((NONE, Key::V))),
    entry(Action::Transform(Transform::Rotate), "turn", "Turn a quarter", "rotate 90", Some((NONE, Key::R))),
    entry(Action::Outline, "outline", "Add outline…", "border stroke edge", None),
    entry(Action::ReplaceColor, "replace", "Replace colour…", "swap change color", None),
    entry(Action::Crop, "crop", "Crop canvas to selection", "cut size", None),
    entry(Action::Trim, "trim", "Trim empty edges", "crop size", None),
    entry(Action::CanvasSize, "canvas-size", "Canvas size…", "resize scale enlarge", None),

    entry(Action::OpenPalette, "open-palette", "Open palette…", "load import colours lospec", None),
    entry(Action::SavePalette, "save-palette", "Save palette…", "export colours", None),
    entry(Action::ArtworkPalette, "artwork-palette", "Palette from this artwork", "colours used", None),

    entry(Action::AddLayer, "add-layer", "Add layer", "new", None),
    entry(Action::DuplicateLayer, "copy-layer", "Duplicate layer", "copy", None),
    entry(Action::DeleteLayer, "delete-layer", "Delete layer", "remove", None),
    entry(Action::GroupLayer, "group-layer", "Put layer in a new group", "folder", None),
    entry(Action::Ungroup, "ungroup", "Dissolve group", "ungroup folder", None),
    entry(Action::Merge, "merge", "Merge down or merge group", "flatten join layers", None),
    entry(Action::Reference, "reference", "Reference picture…", "photo image trace look", None),
    entry(Action::PasteReference, "paste-reference", "Paste as reference picture", "photo image clipboard", None),
    entry(Action::Play, "play", "Play or stop", "animation preview", Some((NONE, Key::Enter))),
    entry(Action::PreviousFrame, "previous-frame", "Previous frame", "back", Some((NONE, Key::Comma))),
    entry(Action::NextFrame, "next-frame", "Next frame", "forward", Some((NONE, Key::Period))),
    entry(Action::AddFrame, "add-frame", "Add frame", "new duplicate copy animate", Some((NONE, Key::N))),
    entry(Action::EmptyFrame, "empty-frame", "Add empty frame", "new blank", None),
    entry(Action::DeleteFrame, "delete-frame", "Delete frame", "remove", None),
    entry(Action::AllFrames, "all-frames", "Choose all frames", "select every edit several", Some((CTRL_SHIFT, Key::A))),
    entry(Action::ReverseFrames, "reverse-frames", "Reverse chosen frames", "order backwards", None),
    entry(Action::NewTag, "new-tag", "Add tag…", "name animation loop", None),
    entry(Action::Onion, "onion", "Onion skin", "ghost previous", Some((NONE, Key::O))),

    entry(Action::New, "new", "New…", "create file", Some((CTRL, Key::N))),
    entry(Action::Open, "open", "Open…", "load file png", Some((CTRL, Key::O))),
    entry(Action::ImportSheet, "import-sheet", "Import sprite sheet…", "cut frames load", None),
    entry(Action::Save, "save", "Save", "file", Some((CTRL, Key::S))),
    entry(Action::SaveAs, "save-as", "Save as…", "file copy", Some((CTRL_SHIFT, Key::S))),
    entry(Action::CloseTab, "close-tab", "Close artwork", "tab file", Some((CTRL, Key::W))),
    entry(Action::NextTab, "next-tab", "Next tab", "file window switch", Some((CTRL, Key::Tab))),
    entry(Action::PreviousTab, "previous-tab", "Previous tab", "file window switch", Some((CTRL_SHIFT, Key::Tab))),
    entry(Action::Export, "export", "Export…", "png gif sprite sheet json godot bevy", Some((CTRL, Key::E))),
    entry(Action::ZoomIn, "zoom-in", "Zoom in", "larger", Some((NONE, Key::Plus))),
    entry(Action::ZoomOut, "zoom-out", "Zoom out", "smaller", Some((NONE, Key::Minus))),
    entry(Action::Fit, "fit", "Fit canvas in window", "zoom centre", Some((NONE, Key::Num0))),
    entry(Action::Grid, "grid", "Pixel grid", "lines", Some((NONE, Key::Quote))),
    entry(Action::Repeat, "repeat", "Repeat artwork", "tile seamless wrap", Some((NONE, Key::T))),
    entry(Action::LightTheme, "theme", "Light or dark theme", "colours appearance", None),
    entry(Action::Shortcuts, "shortcuts", "Keyboard and mouse…", "keys shortcuts help change", None),
    entry(Action::About, "about", "About", "version licence axolotl", None),
    entry(Action::Quit, "quit", "Quit", "exit close", Some((CTRL, Key::Q))),
];

/// Keys that always work, unless one of them was given to something else.
const FIXED: &[(Action, Modifiers, Key)] = &[
    (Action::Redo, CTRL_SHIFT, Key::Z),
    (Action::Copy, NONE, Key::Copy),
    (Action::Cut, NONE, Key::Cut),
    (Action::Paste, NONE, Key::Paste),
    (Action::Escape, NONE, Key::Escape),
    (Action::Delete, NONE, Key::Backspace),
    (Action::ZoomIn, NONE, Key::Equals),
    (Action::Nudge(-8, 0), SHIFT, Key::ArrowLeft),
    (Action::Nudge(8, 0), SHIFT, Key::ArrowRight),
    (Action::Nudge(0, -8), SHIFT, Key::ArrowUp),
    (Action::Nudge(0, 8), SHIFT, Key::ArrowDown),
    (Action::Nudge(-1, 0), NONE, Key::ArrowLeft),
    (Action::Nudge(1, 0), NONE, Key::ArrowRight),
    (Action::Nudge(0, -1), NONE, Key::ArrowUp),
    (Action::Nudge(0, 1), NONE, Key::ArrowDown),
];

pub const MOUSE_HELP: &[(&str, &str)] = &[
    ("Zoom", "Wheel"),
    ("Move the view", "Middle button, or Space + drag"),
    ("Erase, or shade the other way", "Right button"),
    ("Pick a colour", "Alt + click"),
    ("Straight line from last point", "Shift + click"),
    ("Square, circle or straight shape", "Shift + drag"),
    ("Add to a selection", "Shift + drag"),
    ("Take away from a selection", "Ctrl + drag"),
    ("Choose several frames", "Shift or Ctrl + click a frame"),
    ("Move selection", "Arrow keys, Shift for 8 pixels"),
];

/// Which keys do what, after the user's changes.
#[derive(Clone, Debug, PartialEq)]
pub struct Keymap(Vec<(Action, Option<KeyboardShortcut>)>);

/// Changed shortcuts by entry id. `None` means no key at all.
pub type Changes = BTreeMap<String, Option<String>>;

impl Keymap {
    pub fn new(changes: &Changes) -> Self {
        let key = |e: &Entry| match changes.get(e.id) {
            Some(changed) => changed.as_deref().and_then(parse),
            None => e.key.map(|(m, k)| KeyboardShortcut::new(m, k)),
        };
        Keymap(ENTRIES.iter().map(|e| (e.action, key(e))).collect())
    }

    /// Such as `Ctrl+S`, or nothing.
    pub fn text(&self, action: Action) -> String {
        let key = self.0.iter().find(|(a, _)| *a == action).and_then(|(_, k)| *k);
        key.map_or(String::new(), key_text)
    }

    pub fn owner(&self, key: KeyboardShortcut) -> Option<&'static Entry> {
        let action = self.0.iter().find(|(_, k)| *k == Some(key))?.0;
        ENTRIES.iter().find(|e| e.action == action)
    }

    pub fn take_pressed(&self, input: &mut InputState) -> Vec<Action> {
        let chosen = self.0.iter().filter_map(|&(a, k)| Some((a, k?)));
        let fixed = FIXED.iter().map(|&(a, m, k)| (a, KeyboardShortcut::new(m, k)));
        let mut all: Vec<_> = chosen.chain(fixed).collect();
        // Without this, `G` would also answer to `Shift+G`.
        all.sort_by_key(|(_, k)| !(k.modifiers.shift || k.modifiers.alt));
        all.into_iter().filter_map(|(a, k)| input.consume_shortcut(&k).then_some(a)).collect()
    }
}

/// Gives `id` a key, or none. Whatever had that key loses it.
pub fn change_key(changes: &mut Changes, id: &str, key: Option<KeyboardShortcut>) {
    if let Some(owner) = key.and_then(|k| Keymap::new(changes).owner(k)) {
        changes.insert(owner.id.to_owned(), None);
    }
    changes.insert(id.to_owned(), key.map(write));
    // What is standard need not be remembered.
    let standard = |e: &Entry| e.key.map(|(m, k)| write(KeyboardShortcut::new(m, k)));
    changes.retain(|id, key| ENTRIES.iter().any(|e| e.id == id && standard(e) != *key));
}

/// The next key pressed, for choosing a shortcut.
pub fn pressed_key(input: &InputState) -> Option<KeyboardShortcut> {
    input.events.iter().find_map(|e| match e {
        // Holding Ctrl or Shift is only the start of a shortcut.
        Event::Key { key, pressed: true, modifiers, .. } if !is_modifier(*key) => {
            let m = Modifiers { command: modifiers.command, shift: modifiers.shift, alt: modifiers.alt, ..NONE };
            Some(KeyboardShortcut::new(m, *key))
        }
        _ => None,
    })
}

fn is_modifier(key: Key) -> bool {
    ["Shift", "Control", "Alt", "Super"].iter().any(|m| key.name().starts_with(m))
}

fn write(k: KeyboardShortcut) -> String {
    let mut out = String::new();
    for (held, name) in [(k.modifiers.command, "ctrl+"), (k.modifiers.shift, "shift+"), (k.modifiers.alt, "alt+")] {
        out += if held { name } else { "" };
    }
    out + k.logical_key.name()
}

fn parse(text: &str) -> Option<KeyboardShortcut> {
    let mut parts: Vec<&str> = text.split('+').collect();
    let key = Key::from_name(parts.pop()?)?;
    let mut m = NONE;
    for part in parts {
        match part {
            "ctrl" => m.command = true,
            "shift" => m.shift = true,
            "alt" => m.alt = true,
            _ => return None,
        }
    }
    Some(KeyboardShortcut::new(m, key))
}

pub fn key_text(key: KeyboardShortcut) -> String {
    let names = [
        ("OpenBracket", "["),
        ("CloseBracket", "]"),
        ("Plus", "+"),
        ("Comma", ","),
        ("Period", "."),
        ("Minus", "−"),
        ("Quote", "'"),
        ("Escape", "Esc"),
    ];
    let text = key.format(&eframe::egui::ModifierNames::NAMES, false);
    names.iter().fold(text, |t, (long, short)| t.replace(long, short))
}

/// Entries that contain every typed word, best first.
pub fn search(text: &str) -> Vec<&'static Entry> {
    let text = text.to_lowercase().replace("color", "colour");
    let typed: Vec<&str> = text.split_whitespace().collect();
    let score = |e: &Entry| {
        let name = e.name.to_lowercase();
        let starts = |all: &str, word: &str| all.split([' ', '-']).any(|w| w.starts_with(word));
        let one = |word: &&str| match () {
            _ if name.starts_with(word) => Some(0),
            _ if starts(&name, word) => Some(1),
            _ if starts(e.words, word) => Some(2),
            _ if name.contains(word) => Some(3),
            _ => None,
        };
        typed.iter().map(one).sum::<Option<u32>>()
    };
    let mut found: Vec<_> = ENTRIES.iter().filter_map(|e| Some((score(e)?, e))).collect();
    found.sort_by_key(|(s, _)| *s);
    found.into_iter().map(|(_, e)| e).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_shortcuts_do_not_clash() {
        let keys = ENTRIES.iter().filter_map(|e| Some((e.name, e.key?.0, e.key?.1)));
        let all: Vec<_> = keys.chain(FIXED.iter().map(|&(_, m, k)| ("fixed", m, k))).collect();
        for (i, a) in all.iter().enumerate() {
            assert!(!all[i + 1..].iter().any(|b| (a.1, a.2) == (b.1, b.2)), "{} {:?}", a.0, a.2);
            let k = KeyboardShortcut::new(a.1, a.2);
            assert_eq!(parse(&write(k)), Some(k));
        }
        for (i, a) in ENTRIES.iter().enumerate() {
            assert!(!ENTRIES[i + 1..].iter().any(|b| a.id == b.id || a.action == b.action), "{}", a.id);
        }
    }

    #[test]
    fn keys_can_be_changed_and_changed_back() {
        let mut changes = Changes::new();
        let g = KeyboardShortcut::new(NONE, Key::G);
        change_key(&mut changes, "outline", Some(g));
        let map = Keymap::new(&changes);
        assert_eq!((map.text(Action::Outline), map.text(Action::Fill(FillStyle::Solid))), ("G".into(), "".into()));
        change_key(&mut changes, "fill", Some(g));
        assert_eq!(Keymap::new(&changes), Keymap::new(&Changes::new()));
        assert!(changes.is_empty(), "{changes:?}");
        changes.insert("fill".into(), Some("nonsense+?".into()));
        assert_eq!(Keymap::new(&changes).text(Action::Fill(FillStyle::Solid)), "");
    }

    #[test]
    fn search_finds_by_name_and_meaning() {
        let first = |t| search(t).first().map(|e| e.id);
        assert_eq!(first("wand"), Some("wand"));
        assert_eq!(first("rotate"), Some("turn"));
        assert_eq!(first("replace color"), Some("replace"));
        assert_eq!(first("frame add"), Some("add-frame"));
        assert_eq!(first("symmetry"), Some("mirror-x"));
        assert_eq!(first("zzz"), None);
        assert_eq!(search("").len(), ENTRIES.len());
    }
}
