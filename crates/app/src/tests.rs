//! Uses the app the way a person does: clicks, drags and keys on the real UI.

use crate::app::{App, Ask, Next};
use crate::clipboard::Clipboard;
use crate::dialogs::Dialog;
use crate::settings::Folders;
use eframe::egui::{self, Key, Modifiers, PointerButton, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use pixel_core::{Color, Point, Tool, flatten_pixel};
use std::path::{Path, PathBuf};

type Ui = Harness<'static, App>;

fn start(home: &Path, file: Option<PathBuf>) -> Ui {
    let folders = Folders { config: home.join("config"), data: home.join("data") };
    let mut ui = Harness::builder()
        .with_size(vec2(1100.0, 760.0))
        .with_step_dt(1.0 / 60.0)
        .build_eframe(move |cc| App::new(&cc.egui_ctx, folders, Clipboard::private(), file));
    ui.run_steps(3);
    ui
}

fn at(ui: &Ui, x: i32, y: i32) -> egui::Pos2 {
    let app = ui.state();
    app.canvas.screen_position(app.editor.doc(), Point { x, y }, ui.ctx.pixels_per_point())
}

fn color(ui: &Ui, x: i32, y: i32) -> Color {
    let e = &ui.state().editor;
    flatten_pixel(e.doc(), e.frame, Point { x, y })
}

fn drag_with(ui: &mut Ui, button: PointerButton, modifiers: Modifiers, points: &[(i32, i32)]) {
    let places: Vec<_> = points.iter().map(|p| at(ui, p.0, p.1)).collect();
    ui.event(egui::Event::PointerMoved(places[0]));
    ui.step();
    ui.event_modifiers(egui::Event::PointerButton { pos: places[0], button, pressed: true, modifiers }, modifiers);
    ui.step();
    for &p in &places[1..] {
        ui.event_modifiers(egui::Event::PointerMoved(p), modifiers);
    }
    ui.step();
    ui.event_modifiers(
        egui::Event::PointerButton { pos: *places.last().unwrap(), button, pressed: false, modifiers },
        modifiers,
    );
    ui.run_steps(2);
}

fn drag(ui: &mut Ui, points: &[(i32, i32)]) {
    drag_with(ui, PointerButton::Primary, Modifiers::NONE, points);
}

fn press(ui: &mut Ui, modifiers: Modifiers, key: Key) {
    ui.key_press_modifiers(modifiers, key);
    ui.run_steps(2);
}

fn click(ui: &mut Ui, label: &str) {
    ui.get_by_label(label).click();
    ui.run_steps(3);
}

fn home() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

#[test]
fn draw_erase_undo_with_the_mouse() {
    let home = home();
    let mut ui = start(home.path(), None);
    let ink = ui.state().editor.settings.color;
    drag(&mut ui, &[(2, 2), (9, 2)]);
    assert!((2..=9).all(|x| color(&ui, x, 2) == ink));
    assert_eq!(color(&ui, 10, 2), Color::CLEAR);
    drag_with(&mut ui, PointerButton::Secondary, Modifiers::NONE, &[(4, 2)]);
    assert_eq!(color(&ui, 4, 2), Color::CLEAR, "right button erases");
    press(&mut ui, Modifiers::COMMAND, Key::Z);
    assert_eq!(color(&ui, 4, 2), ink);
    click(&mut ui, "Undo");
    assert_eq!(color(&ui, 2, 2), Color::CLEAR);
    press(&mut ui, Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    assert_eq!(color(&ui, 2, 2), ink);
}

#[test]
fn tools_and_colours_can_be_chosen() {
    let home = home();
    let mut ui = start(home.path(), None);
    for (label, tool) in [
        ("Fill", Tool::Fill),
        ("Shape", Tool::Shape),
        ("Select", Tool::Select),
        ("Pick colour", Tool::Picker),
        ("Eraser", Tool::Eraser),
        ("Pencil", Tool::Pencil),
    ] {
        click(&mut ui, label);
        assert_eq!(ui.state().tool, tool);
    }
    click(&mut ui, "#b13e53");
    drag(&mut ui, &[(1, 1)]);
    assert_eq!(color(&ui, 1, 1), Color::rgb(0xb1, 0x3e, 0x53));
    click(&mut ui, "#3b5dc9");
    drag_with(&mut ui, PointerButton::Primary, Modifiers::ALT, &[(1, 1)]);
    assert_eq!(ui.state().editor.settings.color, Color::rgb(0xb1, 0x3e, 0x53), "Alt picks");
    assert_eq!(ui.state().tool, Tool::Pencil);
    press(&mut ui, Modifiers::NONE, Key::G);
    assert_eq!(ui.state().tool, Tool::Fill);
}

#[test]
fn typing_in_a_field_does_not_trigger_shortcuts() {
    let home = home();
    let mut ui = start(home.path(), None);
    ui.get_by_role(egui::accesskit::Role::TextInput).click();
    ui.run_steps(2);
    press(&mut ui, Modifiers::COMMAND, Key::A);
    ui.event(egui::Event::Text("#eb0".into()));
    press(&mut ui, Modifiers::NONE, Key::E);
    assert_eq!(ui.state().tool, Tool::Pencil);
    assert_eq!(ui.state().editor.settings.color, Color::rgb(0xee, 0xbb, 0));
    // Clicking the canvas leaves the field, and keys work again.
    drag(&mut ui, &[(1, 1)]);
    press(&mut ui, Modifiers::NONE, Key::E);
    assert_eq!(ui.state().tool, Tool::Eraser);
}

#[test]
fn copy_and_paste_with_keys() {
    let home = home();
    let mut ui = start(home.path(), None);
    drag(&mut ui, &[(0, 0)]);
    press(&mut ui, Modifiers::NONE, Key::M);
    drag(&mut ui, &[(0, 0), (1, 1)]);
    press(&mut ui, Modifiers::COMMAND, Key::C);
    press(&mut ui, Modifiers::NONE, Key::Escape);
    assert_eq!(ui.state().editor.selection(), None);
    press(&mut ui, Modifiers::COMMAND, Key::V);
    let s = ui.state().editor.selection().unwrap();
    assert_eq!((s.x, s.y, s.w, s.h), (15, 15, 2, 2));
    drag(&mut ui, &[(15, 15), (20, 21)]);
    assert_eq!((color(&ui, 15, 15).a, color(&ui, 20, 21).a, color(&ui, 0, 0).a), (0, 255, 255));
}

#[test]
fn escape_cancels_a_stroke() {
    let home = home();
    let mut ui = start(home.path(), None);
    let (a, b) = (at(&ui, 3, 3), at(&ui, 9, 9));
    ui.drag_at(a);
    ui.step();
    ui.hover_at(b);
    ui.step();
    assert_eq!(color(&ui, 9, 9).a, 255);
    press(&mut ui, Modifiers::NONE, Key::Escape);
    ui.drop_at(b);
    ui.run_steps(2);
    assert_eq!((color(&ui, 9, 9).a, ui.state().editor.can_undo()), (0, false));
}

#[test]
fn a_menu_click_does_not_draw() {
    let home = home();
    let mut ui = start(home.path(), None);
    click(&mut ui, "Menu");
    assert!(ui.query_by_label_contains("Save as").is_some());
    drag(&mut ui, &[(16, 16), (30, 30)]);
    assert!(!ui.state().editor.can_undo());
    assert!(ui.query_by_label_contains("Save as").is_none(), "closes even if the pointer moved");
    click(&mut ui, "Menu");
    press(&mut ui, Modifiers::NONE, Key::Escape);
    assert!(ui.query_by_label_contains("Save as").is_none(), "Escape closes it too");
    drag(&mut ui, &[(16, 16)]);
    assert!(ui.state().editor.can_undo());
}

#[test]
fn new_artwork_asks_about_unsaved_work() {
    let home = home();
    let mut ui = start(home.path(), None);
    drag(&mut ui, &[(1, 1)]);
    press(&mut ui, Modifiers::COMMAND, Key::N);
    click(&mut ui, "64×64");
    click(&mut ui, "Create");
    assert!(matches!(ui.state().dialog, Some(Dialog::Unsaved(Next::New { width: 64, height: 64 }))));
    drag(&mut ui, &[(5, 5)]);
    assert_eq!(color(&ui, 5, 5).a, 0, "nothing behind a dialog reacts");
    press(&mut ui, Modifiers::NONE, Key::Escape);
    assert!(ui.state().dialog.is_none() && color(&ui, 1, 1).a == 255);

    // Choosing to save first carries on once the file is written.
    ui.state_mut().request(Next::New { width: 16, height: 16 });
    ui.run_steps(2);
    click(&mut ui, "Save");
    assert_eq!(ui.state_mut().ask.take(), Some(Ask::Save));
    let file = home.path().join("hero");
    ui.state_mut().answer(Ask::Save, Some(file.clone()));
    ui.run_steps(2);
    assert_eq!(ui.state().editor.doc().width, 16);
    let saved = pixel_io::open(&file.with_extension(pixel_io::EXTENSION)).unwrap();
    assert_eq!(saved.width, 32);
}

#[test]
fn cancelling_the_file_window_keeps_the_work() {
    let home = home();
    let mut ui = start(home.path(), None);
    drag(&mut ui, &[(1, 1)]);
    ui.state_mut().save_then(Next::Quit);
    ui.state_mut().answer(Ask::Save, None);
    let file = home.path().join("later.pixelart");
    ui.state_mut().answer(Ask::Save, Some(file));
    ui.run_steps(2);
    assert!(!ui.state().quitting, "a later save must not quit");
}

#[test]
fn save_reopen_and_unsaved_marker() {
    let home = home();
    let file = home.path().join("sprite.pixelart");
    let mut ui = start(home.path(), None);
    drag(&mut ui, &[(1, 1), (8, 4)]);
    assert!(ui.state().is_unsaved());
    ui.state_mut().answer(Ask::Save, Some(file.clone()));
    assert!(!ui.state().is_unsaved());
    drag(&mut ui, &[(20, 20)]);
    assert!(ui.state().is_unsaved());
    press(&mut ui, Modifiers::COMMAND, Key::Z);
    assert!(!ui.state().is_unsaved(), "undo returns to the saved version");
    let doc = ui.state().editor.doc().clone();
    drop(ui);
    let again = start(home.path(), Some(file.clone()));
    assert_eq!(*again.state().editor.doc(), doc);
    assert_eq!(again.state().prefs.recent, [file]);
}

#[test]
fn problems_with_files_are_explained() {
    let home = home();
    let junk = home.path().join("junk.pixelart");
    std::fs::write(&junk, "hello").unwrap();
    let mut ui = start(home.path(), None);
    drag(&mut ui, &[(1, 1)]);
    ui.state_mut().open(&junk);
    assert!(matches!(ui.state().dialog, Some(Dialog::Message { .. })));
    assert_eq!(color(&ui, 1, 1).a, 255, "the open artwork stays");
    // Adding the extension must not replace a file nobody was asked about.
    ui.state_mut().answer(Ask::Save, Some(home.path().join("junk")));
    assert_eq!(std::fs::read(&junk).unwrap(), b"hello");
    ui.state_mut().save_to(Path::new("/nowhere/at/all.pixelart"));
    assert!(ui.state().is_unsaved());
}

#[test]
fn a_png_opens_as_new_artwork_and_exports() {
    let home = home();
    let png = home.path().join("tile.png");
    std::fs::write(&png, pixel_io::encode_png(2, 1, &[Color::rgb(1, 2, 3), Color::CLEAR]).unwrap()).unwrap();
    let mut ui = start(home.path(), Some(png.clone()));
    assert_eq!((ui.state().path.clone(), ui.state().name.as_str()), (None, "tile"));
    press(&mut ui, Modifiers::COMMAND, Key::E);
    click(&mut ui, "4×");
    click(&mut ui, "Choose file…");
    assert_eq!(ui.state_mut().ask.take(), Some(Ask::Export { scale: 4 }));
    let out = home.path().join("big.png");
    ui.state_mut().answer(Ask::Export { scale: 4 }, Some(out.clone()));
    let big = pixel_io::decode_png(&std::fs::read(out).unwrap()).unwrap();
    assert_eq!((big.width, big.height, big.colors[3], big.colors[4]), (8, 4, Color::rgb(1, 2, 3), Color::CLEAR));
}

#[test]
fn work_survives_a_crash() {
    let home = home();
    let mut ui = start(home.path(), None);
    drag(&mut ui, &[(1, 1), (6, 6)]);
    let doc = ui.state().editor.doc().clone();
    let app = ui.state_mut();
    app.recovery.write_now(&doc, app.editor.revision(), "dragon");
    let folder = home.path().join("data/recovery");
    let backups = || {
        std::fs::read_dir(&folder)
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "pixelart"))
            .count()
    };
    while backups() == 0 {
        std::thread::yield_now();
    }

    // A second window must not offer work that is still open in the first.
    let other = start(home.path(), None);
    assert!(other.state().recovery.found.is_empty());
    drop(other);

    drop(ui); // Dropped without finishing, like a crash.
    let mut found = 0;
    let mut ui = loop {
        let ui = start(home.path(), None);
        found += ui.state().recovery.found.len();
        if found > 0 {
            break ui;
        }
    };
    assert!(ui.query_by_label_contains("dragon").is_some());
    click(&mut ui, "Open it");
    assert_eq!(*ui.state().editor.doc(), doc);
    assert!(ui.state().is_unsaved() && ui.state().path.is_none());
    ui.state_mut().answer(Ask::Save, Some(home.path().join("dragon")));
    ui.run_steps(2);
    ui.state_mut().recovery.finish();
    assert_eq!(backups(), 0, "saved work needs no backup");
}

#[test]
fn zoom_keeps_drawing_under_the_pointer() {
    let home = home();
    let mut ui = start(home.path(), None);
    let spot = at(&ui, 7, 9);
    ui.hover_at(spot);
    for _ in 0..3 {
        ui.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, 120.0),
            phase: egui::TouchPhase::Move,
            modifiers: Modifiers::NONE,
            source: egui::MouseWheelSource::Wheel,
        });
        ui.run_steps(20);
    }
    let after = at(&ui, 7, 9);
    assert!(spot.distance(after) < 40.0, "{spot} {after}");
    drag(&mut ui, &[(7, 9)]);
    assert_eq!(color(&ui, 7, 9).a, 255);
}

/// `PIXEL_SHOTS=folder cargo test -p pixel-art-tool shots` saves pictures of the app.
#[test]
fn shots() {
    let Some(folder) = std::env::var_os("PIXEL_SHOTS").map(PathBuf::from) else { return };
    let home = home();
    let mut ui = start(home.path(), None);
    let shoot = |ui: &mut Ui, name: &str| ui.render().unwrap().save(folder.join(name)).unwrap();
    click(&mut ui, "Shape");
    ui.state_mut().editor.settings.shape = pixel_core::ShapeKind::Ellipse;
    ui.state_mut().editor.settings.shape_filled = true;
    click(&mut ui, "#38b764");
    drag(&mut ui, &[(5, 8), (26, 27)]);
    click(&mut ui, "#a7f070");
    drag(&mut ui, &[(9, 10), (16, 15)]);
    click(&mut ui, "Pencil");
    click(&mut ui, "#1a1c2c");
    for x in [11, 19] {
        drag(&mut ui, &[(x, 16), (x, 19)]);
    }
    drag(&mut ui, &[(13, 22), (14, 23), (17, 23), (18, 22)]);
    shoot(&mut ui, "main.png");
    click(&mut ui, "Menu");
    shoot(&mut ui, "menu.png");
    press(&mut ui, Modifiers::NONE, Key::Escape);
    press(&mut ui, Modifiers::NONE, Key::M);
    drag(&mut ui, &[(8, 9), (22, 20)]);
    press(&mut ui, Modifiers::NONE, Key::Quote);
    ui.state_mut().prefs.dark = false;
    crate::theme::apply(&ui.ctx.clone(), false);
    ui.run_steps(3);
    shoot(&mut ui, "light.png");
    press(&mut ui, Modifiers::COMMAND, Key::E);
    shoot(&mut ui, "export.png");
    press(&mut ui, Modifiers::NONE, Key::Escape);
    ui.state_mut().dialog = Some(Dialog::Shortcuts);
    ui.run_steps(3);
    shoot(&mut ui, "keys.png");
}
