//! Everything that has a shortcut, in one table. The shortcut handler, the
//! tooltips and the help window all read it.

use eframe::egui::{InputState, Key, KeyboardShortcut, Modifiers};
use pixel_core::{Tool, Transform};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Tool(Tool),
    Smaller,
    Bigger,
    Undo,
    Redo,
    Copy,
    Cut,
    Paste,
    SelectAll,
    Escape,
    Delete,
    Nudge(i32, i32),
    Transform(Transform),
    Crop,
    Trim,
    CanvasSize,
    ReplaceColor,
    Play,
    PreviousFrame,
    NextFrame,
    AddFrame,
    Onion,
    New,
    Open,
    ImportSheet,
    Save,
    SaveAs,
    Export,
    ZoomIn,
    ZoomOut,
    Fit,
    Grid,
    Repeat,
    Quit,
}

const NONE: Modifiers = Modifiers::NONE;
const CTRL: Modifiers = Modifiers::COMMAND;
const SHIFT: Modifiers = Modifiers::SHIFT;
const CTRL_SHIFT: Modifiers = Modifiers::COMMAND.plus(Modifiers::SHIFT);

/// Entries without a name are alternatives and stay out of the help window.
/// A combination with Shift must come before the same one without it.
pub const SHORTCUTS: &[(Action, &str, Modifiers, Key)] = &[
    (Action::Tool(Tool::Pencil), "Pencil", NONE, Key::B),
    (Action::Tool(Tool::Eraser), "Eraser", NONE, Key::E),
    (Action::Tool(Tool::Fill), "Fill", NONE, Key::G),
    (Action::Tool(Tool::Shape), "Shape", NONE, Key::U),
    (Action::Tool(Tool::Select), "Select", NONE, Key::M),
    (Action::Tool(Tool::Picker), "Pick colour", NONE, Key::I),
    (Action::Smaller, "Smaller brush", NONE, Key::OpenBracket),
    (Action::Bigger, "Bigger brush", NONE, Key::CloseBracket),
    (Action::Redo, "", CTRL_SHIFT, Key::Z),
    (Action::Undo, "Undo", CTRL, Key::Z),
    (Action::Redo, "Redo", CTRL, Key::Y),
    (Action::Copy, "Copy", CTRL, Key::C),
    (Action::Cut, "Cut", CTRL, Key::X),
    (Action::Paste, "Paste", CTRL, Key::V),
    (Action::Copy, "", NONE, Key::Copy),
    (Action::Cut, "", NONE, Key::Cut),
    (Action::Paste, "", NONE, Key::Paste),
    (Action::SelectAll, "Select all", CTRL, Key::A),
    (Action::Escape, "Cancel or select nothing", NONE, Key::Escape),
    (Action::Delete, "Clear selected pixels", NONE, Key::Delete),
    (Action::Delete, "", NONE, Key::Backspace),
    (Action::Nudge(-8, 0), "", SHIFT, Key::ArrowLeft),
    (Action::Nudge(8, 0), "", SHIFT, Key::ArrowRight),
    (Action::Nudge(0, -8), "", SHIFT, Key::ArrowUp),
    (Action::Nudge(0, 8), "", SHIFT, Key::ArrowDown),
    (Action::Nudge(-1, 0), "", NONE, Key::ArrowLeft),
    (Action::Nudge(1, 0), "", NONE, Key::ArrowRight),
    (Action::Nudge(0, -1), "", NONE, Key::ArrowUp),
    (Action::Nudge(0, 1), "", NONE, Key::ArrowDown),
    (Action::Transform(Transform::FlipHorizontal), "Flip left to right", NONE, Key::H),
    (Action::Transform(Transform::FlipVertical), "Flip upside down", NONE, Key::V),
    (Action::Transform(Transform::Rotate), "Turn a quarter", NONE, Key::R),
    (Action::Play, "Play or stop", NONE, Key::Enter),
    (Action::PreviousFrame, "Previous frame", NONE, Key::Comma),
    (Action::NextFrame, "Next frame", NONE, Key::Period),
    (Action::AddFrame, "Add frame", NONE, Key::N),
    (Action::Onion, "Onion skin", NONE, Key::O),
    (Action::New, "New", CTRL, Key::N),
    (Action::Open, "Open", CTRL, Key::O),
    (Action::SaveAs, "Save as", CTRL_SHIFT, Key::S),
    (Action::Save, "Save", CTRL, Key::S),
    (Action::Export, "Export", CTRL, Key::E),
    (Action::ZoomIn, "Zoom in", NONE, Key::Plus),
    (Action::ZoomIn, "", NONE, Key::Equals),
    (Action::ZoomOut, "Zoom out", NONE, Key::Minus),
    (Action::Fit, "Fit canvas in window", NONE, Key::Num0),
    (Action::Grid, "Pixel grid", NONE, Key::Quote),
    (Action::Repeat, "Repeat artwork", NONE, Key::T),
    (Action::Quit, "Quit", CTRL, Key::Q),
];

pub const MOUSE_HELP: &[(&str, &str)] = &[
    ("Zoom", "Wheel"),
    ("Move the view", "Middle button, or Space + drag"),
    ("Erase", "Right button"),
    ("Pick a colour", "Alt + click"),
    ("Straight line from last point", "Shift + click"),
    ("Square, circle or straight shape", "Shift + drag"),
    ("Move selection", "Arrow keys, Shift for 8 pixels"),
];

pub fn take_pressed(input: &mut InputState) -> Vec<Action> {
    let hit = |&(action, _, mods, key): &(Action, &str, Modifiers, Key)| input.consume_key(mods, key).then_some(action);
    SHORTCUTS.iter().filter_map(hit).collect()
}

/// Such as `Ctrl+S`.
pub fn keys(action: Action) -> String {
    let entry = SHORTCUTS.iter().find(|s| s.0 == action && !s.1.is_empty());
    entry.map_or(String::new(), |s| key_text(s.2, s.3))
}

pub fn key_text(mods: Modifiers, key: Key) -> String {
    let text = KeyboardShortcut::new(mods, key).format(&eframe::egui::ModifierNames::NAMES, false);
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
    names.iter().fold(text, |t, (long, short)| t.replace(long, short))
}

#[test]
fn shortcuts_do_not_clash() {
    for (i, a) in SHORTCUTS.iter().enumerate() {
        for b in &SHORTCUTS[i + 1..] {
            assert!((a.2, a.3) != (b.2, b.3), "{} and {}", a.1, b.1);
            assert!(!(a.3 == b.3 && b.2.shift && !a.2.shift && a.2.command == b.2.command), "{} hides {}", a.1, b.1);
        }
    }
}
