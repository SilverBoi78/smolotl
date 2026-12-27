//! Uses the app the way a person does: clicks, drags and keys on the real UI.

use crate::app::{App, Ask, Next};
use crate::clipboard::Clipboard;
use crate::dialogs::Dialog;
use crate::export::{Export, Kind};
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
    flatten_pixel(e.doc(), e.frame(), Point { x, y })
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

fn answer(ui: &mut Ui, ask: Ask, choice: Option<PathBuf>) {
    let ctx = ui.ctx.clone();
    ui.state_mut().answer(&ctx, ask, choice);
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
    answer(&mut ui, Ask::Save, Some(file.clone()));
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
    answer(&mut ui, Ask::Save, None);
    let file = home.path().join("later.smolotl");
    answer(&mut ui, Ask::Save, Some(file));
    ui.run_steps(2);
    assert!(!ui.state().quitting, "a later save must not quit");
}

#[test]
fn save_reopen_and_unsaved_marker() {
    let home = home();
    let file = home.path().join("sprite.smolotl");
    let mut ui = start(home.path(), None);
    drag(&mut ui, &[(1, 1), (8, 4)]);
    assert!(ui.state().is_unsaved());
    answer(&mut ui, Ask::Save, Some(file.clone()));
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
    let junk = home.path().join("junk.smolotl");
    std::fs::write(&junk, "hello").unwrap();
    let mut ui = start(home.path(), None);
    drag(&mut ui, &[(1, 1)]);
    ui.state_mut().open(&junk);
    assert!(matches!(ui.state().dialog, Some(Dialog::Message { .. })));
    assert_eq!(color(&ui, 1, 1).a, 255, "the open artwork stays");
    // Adding the extension must not replace a file nobody was asked about.
    answer(&mut ui, Ask::Save, Some(home.path().join("junk")));
    assert_eq!(std::fs::read(&junk).unwrap(), b"hello");
    ui.state_mut().save_to(Path::new("/nowhere/at/all.smolotl"));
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
    let big = Export { kind: Kind::Picture, scale: 4, ..Default::default() };
    click(&mut ui, "4×");
    click(&mut ui, "Choose file…");
    assert_eq!(ui.state_mut().ask.take(), Some(Ask::Export(big.clone())));
    let out = home.path().join("big.png");
    answer(&mut ui, Ask::Export(big), Some(out.clone()));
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
            .filter(|e| e.path().extension().is_some_and(|x| x == "smolotl"))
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
    answer(&mut ui, Ask::Save, Some(home.path().join("dragon")));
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

/// Right-clicks something and chooses from its menu.
fn choose(ui: &mut Ui, label: &str, item: &str) {
    ui.get_by_label(label).click_secondary();
    ui.run_steps(3);
    click(ui, item);
}

fn drag_between(ui: &mut Ui, from: egui::Pos2, to: egui::Pos2) {
    ui.hover_at(from);
    ui.step();
    ui.drag_at(from);
    ui.step();
    for i in 1..=4 {
        ui.hover_at(from + (to - from) * (i as f32 / 4.0));
        ui.step();
    }
    ui.drop_at(to);
    ui.run_steps(3);
}

fn layer_names(ui: &Ui) -> Vec<String> {
    ui.state().editor.doc().layers.iter().map(|l| l.name.clone()).collect()
}

/// Three frames with a dot at x = 1, 2 and 3.
fn three_frames(home: &Path) -> Ui {
    let mut ui = start(home, None);
    click(&mut ui, "Animate");
    press(&mut ui, Modifiers::NONE, Key::N);
    for i in 1..=3 {
        click(&mut ui, &format!("Frame {i}"));
        drag(&mut ui, &[(i, 0)]);
    }
    ui
}

/// The x of the dot in each frame.
fn dots(ui: &Ui) -> Vec<i32> {
    let doc = ui.state().editor.doc();
    let dot = |f| (0..32).find(|&x| flatten_pixel(doc, f, Point { x, y: 0 }).a > 0).unwrap_or(-1);
    doc.frames.iter().map(|f| dot(f.id)).collect()
}

#[test]
fn frames_can_be_added_visited_and_reordered() {
    let home = home();
    let mut ui = three_frames(home.path());
    assert_eq!(dots(&ui), [1, 2, 3]);
    press(&mut ui, Modifiers::NONE, Key::Period);
    assert_eq!(ui.state().editor.frame_index(), 0, "goes around");
    press(&mut ui, Modifiers::NONE, Key::Comma);
    assert_eq!(ui.state().editor.frame_index(), 2);
    let (from, to) = (ui.get_by_label("Frame 1").rect().center(), ui.get_by_label("Frame 3").rect().center());
    drag_between(&mut ui, from, to);
    assert_eq!(dots(&ui), [2, 3, 1]);
    press(&mut ui, Modifiers::COMMAND, Key::Z);
    assert_eq!(dots(&ui), [1, 2, 3]);
    choose(&mut ui, "Frame 2", "Delete");
    assert_eq!(dots(&ui), [1, 3]);
    choose(&mut ui, "Frame 2", "Share drawing with previous frame");
    assert_eq!(dots(&ui), [1, 1]);
    drag(&mut ui, &[(0, 0)]);
    assert_eq!(dots(&ui), [0, 0], "a shared drawing changes everywhere");
    choose(&mut ui, "Frame 1", "Make drawing separate");
    drag_with(&mut ui, PointerButton::Secondary, Modifiers::NONE, &[(0, 0)]);
    assert_eq!(dots(&ui), [1, 0]);
    click(&mut ui, "Add frame");
    choose(&mut ui, "Frame 1", "Add empty frame");
    assert_eq!(dots(&ui), [1, -1, 1, 0]);
}

#[test]
fn playing_shows_frames_without_changing_anything() {
    let home = home();
    let mut ui = three_frames(home.path());
    click(&mut ui, "Frame 1");
    let doc = ui.state().editor.doc().clone();
    press(&mut ui, Modifiers::NONE, Key::Enter);
    let mut seen = vec![];
    for _ in 0..30 {
        ui.step();
        let shown = ui.state().playing.unwrap();
        if seen.last() != Some(&shown) {
            seen.push(shown);
        }
    }
    let ids: Vec<_> = doc.frames.iter().map(|f| f.id).collect();
    assert!(seen.starts_with(&ids) && seen.len() >= 4, "{seen:?} {ids:?}");
    // Zooming leaves it running, touching the canvas only stops it.
    press(&mut ui, Modifiers::NONE, Key::Plus);
    assert!(ui.state().playback.is_some());
    drag(&mut ui, &[(9, 9), (12, 9)]);
    assert!(ui.state().playback.is_none());
    assert_eq!((ui.state().editor.frame_index(), ui.state().editor.doc()), (0, &doc));
    click(&mut ui, "Play");
    click(&mut ui, "Stop");
    assert!(ui.state().playback.is_none());
    click(&mut ui, "Play");
    press(&mut ui, Modifiers::NONE, Key::Escape);
    assert!(ui.state().playback.is_none());
}

#[test]
fn frame_time_can_be_set() {
    let home = home();
    let mut ui = three_frames(home.path());
    let field = ui.get_by_role_and_label(egui::accesskit::Role::SpinButton, "Frame time").rect().center();
    let times = |ui: &Ui| ui.state().editor.doc().frames.iter().map(|f| f.duration_ms).collect::<Vec<_>>();
    drag_between(&mut ui, field, field + vec2(60.0, 0.0));
    let new = times(&ui)[2];
    assert!(new > 100, "{new}");
    assert_eq!(times(&ui), [100, 100, new]);
    click(&mut ui, "Use for all");
    assert_eq!(times(&ui), [new; 3]);
    press(&mut ui, Modifiers::COMMAND, Key::Z);
    press(&mut ui, Modifiers::COMMAND, Key::Z);
    assert_eq!(times(&ui), [100; 3], "a drag is one undo step");
}

#[test]
fn tags_can_be_made_changed_and_removed() {
    let home = home();
    let mut ui = three_frames(home.path());
    click(&mut ui, "Frame 2");
    click(&mut ui, "Add tag…");
    ui.event(egui::Event::Text("walk".into()));
    ui.run_steps(2);
    click(&mut ui, "Back and forth");
    click(&mut ui, "Create tag");
    let doc = ui.state().editor.doc();
    assert_eq!((doc.tags[0].name.as_str(), doc.tag_range(&doc.tags[0])), ("walk", (1, 2)));
    // Playing inside a tag stays there.
    press(&mut ui, Modifiers::NONE, Key::Enter);
    let first = ui.state().editor.doc().frames[0].id;
    for _ in 0..30 {
        ui.step();
        assert_ne!(ui.state().playing, Some(first));
    }
    click(&mut ui, "Tag walk");
    ui.event(egui::Event::Text("er".into()));
    press(&mut ui, Modifiers::NONE, Key::Enter);
    assert_eq!(ui.state().editor.doc().tags[0].name, "walker");
    assert!(ui.state().playback.is_none(), "Enter in a dialog does not play");
    click(&mut ui, "Tag walker");
    click(&mut ui, "Delete tag");
    assert!(ui.state().editor.doc().tags.is_empty());
}

#[test]
fn layers_can_be_managed() {
    let home = home();
    let mut ui = start(home.path(), None);
    let first = layer_names(&ui)[0].clone();
    drag(&mut ui, &[(1, 1)]);
    click(&mut ui, "Add layer");
    let second = layer_names(&ui)[1].clone();
    click(&mut ui, "#b13e53");
    drag(&mut ui, &[(1, 1)]);
    let (ink, red) = (Color::rgb(0x1a, 0x1c, 0x2c), Color::rgb(0xb1, 0x3e, 0x53));
    assert_eq!(color(&ui, 1, 1), red);

    click(&mut ui, &format!("Hide {second}"));
    assert_eq!(color(&ui, 1, 1), ink);
    drag(&mut ui, &[(5, 5)]);
    assert_eq!(ui.state().editor.current_layer().name, second);
    assert_eq!(color(&ui, 5, 5).a, 0);
    assert!(ui.state().notice.as_ref().unwrap().0.contains("layer is hidden"));
    click(&mut ui, &format!("Show {second}"));

    let (from, to) = (ui.get_by_label(&second).rect().center(), ui.get_by_label(&first).rect().center());
    drag_between(&mut ui, from, to);
    assert_eq!(layer_names(&ui), [second.clone(), first.clone()]);
    assert_eq!(color(&ui, 1, 1), ink);
    choose(&mut ui, &second, "Move up");
    assert_eq!(color(&ui, 1, 1), red);

    choose(&mut ui, &second, "Rename");
    press(&mut ui, Modifiers::COMMAND, Key::A);
    ui.event(egui::Event::Text("hat".into()));
    press(&mut ui, Modifiers::NONE, Key::Enter);
    assert_eq!(layer_names(&ui), [first.clone(), "hat".into()]);
    choose(&mut ui, "hat", "Rename");
    ui.event(egui::Event::Text("nope".into()));
    press(&mut ui, Modifiers::NONE, Key::Escape);
    assert_eq!(layer_names(&ui)[1], "hat", "Escape keeps the old name");

    let slider = ui.get_by_role(egui::accesskit::Role::Slider).rect();
    drag_between(&mut ui, slider.right_center() - vec2(8.0, 0.0), slider.center());
    let opacity = ui.state().editor.current_layer().opacity;
    assert!((90..170).contains(&opacity), "{opacity}");
    press(&mut ui, Modifiers::COMMAND, Key::Z);
    assert_eq!(ui.state().editor.current_layer().opacity, 255);
    choose(&mut ui, "hat", "Delete");
    assert_eq!(layer_names(&ui), [first]);
}

#[test]
fn flipping_and_turning() {
    let home = home();
    let mut ui = start(home.path(), None);
    drag(&mut ui, &[(1, 2)]);
    press(&mut ui, Modifiers::NONE, Key::H);
    assert_eq!(color(&ui, 30, 2).a, 255);
    press(&mut ui, Modifiers::NONE, Key::M);
    press(&mut ui, Modifiers::COMMAND, Key::A);
    click(&mut ui, "Flip upside down");
    assert_eq!((color(&ui, 30, 29).a, color(&ui, 30, 2).a), (255, 0));
}

#[test]
fn animations_export_as_sheet_and_gif() {
    let home = home();
    let mut ui = three_frames(home.path());
    press(&mut ui, Modifiers::COMMAND, Key::E);
    click(&mut ui, "2×");
    click(&mut ui, "Choose file…");
    let Some(Ask::Export(sheet)) = ui.state_mut().ask.take() else { panic!() };
    assert_eq!((sheet.kind, sheet.scale), (Kind::Sheet, 2));

    // Data that belongs to something else is not replaced.
    let (png, json) = (home.path().join("hero.png"), home.path().join("hero.json"));
    std::fs::write(&json, "mine").unwrap();
    answer(&mut ui, Ask::Export(sheet.clone()), Some(png.clone()));
    assert!(matches!(ui.state().dialog, Some(Dialog::Message { .. })) && !png.exists());
    assert_eq!(std::fs::read(&json).unwrap(), b"mine");
    std::fs::remove_file(&json).unwrap();
    ui.state_mut().dialog = None;
    for _ in 0..2 {
        // The second time replaces both.
        answer(&mut ui, Ask::Export(sheet.clone()), Some(png.clone()));
        assert!(ui.state().dialog.is_none());
    }
    let image = pixel_io::decode_png(&std::fs::read(&png).unwrap()).unwrap();
    assert_eq!((image.width, image.height), (3 * 64, 64));
    let data: serde_json::Value = serde_json::from_slice(&std::fs::read(&json).unwrap()).unwrap();
    assert_eq!((data["frames"].as_array().unwrap().len(), &data["meta"]["image"]), (3, &"hero.png".into()));

    press(&mut ui, Modifiers::COMMAND, Key::E);
    click(&mut ui, "Animated GIF");
    click(&mut ui, "Choose file…");
    let Some(Ask::Export(gif)) = ui.state_mut().ask.take() else { panic!() };
    answer(&mut ui, Ask::Export(gif), Some(home.path().join("hero")));
    assert!(std::fs::read(home.path().join("hero.gif")).unwrap().starts_with(b"GIF89a"));
}

fn menu(ui: &mut Ui, item: &str) {
    click(ui, "Menu");
    click(ui, item);
}

fn size(ui: &Ui) -> (usize, usize) {
    (ui.state().editor.doc().width, ui.state().editor.doc().height)
}

fn set_number(ui: &mut Ui, label: &str, value: &str) {
    ui.get_by_role_and_label(egui::accesskit::Role::SpinButton, label).click();
    ui.run_steps(2);
    press(ui, Modifiers::COMMAND, Key::A);
    ui.event(egui::Event::Text(value.into()));
    ui.run_steps(2);
}

#[test]
fn the_canvas_can_change_size() {
    let home = home();
    let mut ui = three_frames(home.path());
    menu(&mut ui, "Canvas size…");
    set_number(&mut ui, "Width", "40");
    click(&mut ui, "Top right");
    click(&mut ui, "Change size");
    assert_eq!((size(&ui), dots(&ui)), ((40, 32), vec![9, 10, 11]));
    // Drawing lands under the pointer at the new size.
    drag(&mut ui, &[(39, 31)]);
    assert_eq!(color(&ui, 39, 31).a, 255);
    press(&mut ui, Modifiers::COMMAND, Key::Z);
    press(&mut ui, Modifiers::COMMAND, Key::Z);
    assert_eq!((size(&ui), dots(&ui)), ((32, 32), vec![1, 2, 3]));

    menu(&mut ui, "Canvas size…");
    click(&mut ui, "Scale the artwork");
    set_number(&mut ui, "Width", "16");
    press(&mut ui, Modifiers::NONE, Key::Enter);
    assert_eq!(size(&ui), (16, 16), "height follows, and Enter accepts");
    press(&mut ui, Modifiers::COMMAND, Key::Z);

    menu(&mut ui, "Trim empty edges");
    assert_eq!((size(&ui), dots(&ui)), ((3, 1), vec![0, 1, 2]));
    press(&mut ui, Modifiers::COMMAND, Key::Z);
    press(&mut ui, Modifiers::NONE, Key::M);
    drag(&mut ui, &[(2, 0), (11, 4)]);
    click(&mut ui, "Crop canvas to selection");
    assert_eq!((size(&ui), dots(&ui)), ((10, 5), vec![-1, 0, 1]));
}

#[test]
fn sheets_can_be_imported() {
    let home = home();
    let mut ui = three_frames(home.path());
    let png = home.path().join("hero.png");
    ui.state_mut().export_to(&png, &Export::default());
    std::fs::remove_file(png.with_extension("json")).unwrap();
    menu(&mut ui, "Import sprite sheet…");
    click(&mut ui, "Don't save");
    assert_eq!(ui.state_mut().ask.take(), Some(Ask::Sheet));
    answer(&mut ui, Ask::Sheet, Some(png));
    ui.run_steps(3);
    set_number(&mut ui, "Frame width", "33");
    assert!(ui.query_by_label_contains("2 across, 1 down").is_some());
    set_number(&mut ui, "Frame width", "32");
    click(&mut ui, "Import");
    assert_eq!((dots(&ui), ui.state().name.as_str()), (vec![1, 2, 3], "hero"));
    answer(&mut ui, Ask::Sheet, Some(home.path().join("missing.png")));
    assert!(matches!(ui.state().dialog, Some(Dialog::Message { .. })));
}

#[test]
fn palettes_open_and_save() {
    let home = home();
    let mut ui = start(home.path(), None);
    let file = home.path().join("two.hex");
    std::fs::write(&file, "ff0000\n0000ff\n").unwrap();
    click(&mut ui, "Palette menu");
    click(&mut ui, "Open palette…");
    assert_eq!(ui.state_mut().ask.take(), Some(Ask::OpenPalette));
    answer(&mut ui, Ask::OpenPalette, Some(file.clone()));
    ui.run_steps(2);
    let two = [Color::rgb(255, 0, 0), Color::rgb(0, 0, 255)];
    assert_eq!(ui.state().editor.doc().palette, two);
    for (name, saved) in [("mine", "mine.gpl"), ("other.hex", "other.hex")] {
        answer(&mut ui, Ask::SavePalette, Some(home.path().join(name)));
        assert_eq!(pixel_io::open_palette(&std::fs::read(home.path().join(saved)).unwrap()).unwrap(), two);
    }
    click(&mut ui, "#ff0000");
    drag(&mut ui, &[(1, 1)]);
    click(&mut ui, "Palette menu");
    click(&mut ui, "Use this artwork's colours");
    assert_eq!(ui.state().editor.doc().palette, two[..1]);
    std::fs::write(&file, "not a palette").unwrap();
    answer(&mut ui, Ask::OpenPalette, Some(file));
    assert!(matches!(ui.state().dialog, Some(Dialog::Message { .. })));
    assert_eq!(ui.state().editor.doc().palette, two[..1]);
}

#[test]
fn a_colour_can_be_replaced_everywhere() {
    let home = home();
    let mut ui = three_frames(home.path());
    let (ink, red) = (Color::rgb(0x1a, 0x1c, 0x2c), Color::rgb(0xb1, 0x3e, 0x53));
    menu(&mut ui, "Replace colour…");
    press(&mut ui, Modifiers::NONE, Key::Enter);
    assert!(ui.state().dialog.is_some(), "the same colour twice does nothing");
    click(&mut ui, "Use #b13e53");
    click(&mut ui, "Replace");
    let e = &ui.state().editor;
    let shown: Vec<_> =
        (0..3).map(|i| flatten_pixel(e.doc(), e.doc().frames[i].id, Point { x: i as i32 + 1, y: 0 })).collect();
    assert_eq!(shown, [red; 3]);
    assert!(!e.doc().palette.contains(&ink) && e.doc().palette.len() == 15);
    // From the palette: that swatch, with the current colour.
    choose(&mut ui, "#5d275d", "Replace in artwork…");
    click(&mut ui, "Change it in the palette too");
    click(&mut ui, "Replace");
    assert!(ui.state().notice.as_ref().unwrap().0.contains("Nothing there"));
}

#[test]
fn repeating_artwork_wraps_drawing() {
    let home = home();
    let mut ui = start(home.path(), None);
    press(&mut ui, Modifiers::NONE, Key::T);
    drag(&mut ui, &[(30, 5), (33, 5)]);
    let drawn: Vec<_> = (0..32).filter(|&x| color(&ui, x, 5).a > 0).collect();
    assert_eq!(drawn, [0, 1, 30, 31]);
    press(&mut ui, Modifiers::NONE, Key::T);
    drag(&mut ui, &[(30, 9), (33, 9)]);
    assert_eq!(color(&ui, 0, 9).a, 0);
}

#[test]
fn everything_fits_the_smallest_window() {
    let home = home();
    let mut ui = three_frames(home.path());
    for _ in 0..8 {
        click(&mut ui, "Add layer");
    }
    ui.set_size(vec2(720.0, 480.0));
    press(&mut ui, Modifiers::NONE, Key::M);
    press(&mut ui, Modifiers::COMMAND, Key::A);
    ui.run_steps(5);
    let window = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(720.0, 480.0));
    for label in
        ["Deselect", "Turn a quarter", "Crop canvas to selection", "Add tag…", "Play", "Add layer", "Export", "Menu"]
    {
        let rect = ui.get_by_label(label).rect();
        assert!(window.contains_rect(rect), "{label} {rect}");
    }
    let (colour, layers) = (ui.get_by_label("#1a1c2c").rect(), ui.get_by_label("Add layer").rect());
    assert!(colour.bottom() < layers.top(), "{colour} {layers}");
    click(&mut ui, "Menu");
    let quit = ui.get_by_label_contains("Quit");
    quit.scroll_to_me();
    ui.run_steps(30);
    let quit = ui.get_by_label_contains("Quit").rect();
    assert!(window.contains_rect(quit), "{quit}");
    press(&mut ui, Modifiers::NONE, Key::Escape);
    ui.state_mut().dialog = Some(Dialog::Shortcuts);
    ui.run_steps(5);
    let close = ui.get_by_label("Close").rect();
    assert!(window.contains_rect(close), "{close}");
    if let Some(folder) = std::env::var_os("PIXEL_SHOTS").map(PathBuf::from) {
        ui.render().unwrap().save(folder.join("small.png")).unwrap();
    }
}

/// `PIXEL_SHOTS=folder cargo test -p smolotl shots` saves pictures of the app.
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
    press(&mut ui, Modifiers::NONE, Key::Escape);

    // The slime hops.
    ui.state_mut().prefs.dark = true;
    crate::theme::apply(&ui.ctx.clone(), true);
    press(&mut ui, Modifiers::NONE, Key::Quote);
    press(&mut ui, Modifiers::NONE, Key::Escape);
    let names = ["Slime", "Shadow"];
    choose(&mut ui, "Layer 1", "Rename");
    press(&mut ui, Modifiers::COMMAND, Key::A);
    ui.event(egui::Event::Text(names[0].into()));
    press(&mut ui, Modifiers::NONE, Key::Enter);
    for steps in [2, 3, 0, -2, -3] {
        press(&mut ui, Modifiers::NONE, Key::N);
        press(&mut ui, Modifiers::COMMAND, Key::A);
        for _ in 0..i32::abs(steps) {
            press(&mut ui, Modifiers::NONE, if steps > 0 { Key::ArrowUp } else { Key::ArrowDown });
        }
        press(&mut ui, Modifiers::NONE, Key::Escape);
    }
    click(&mut ui, "Add layer");
    choose(&mut ui, "Frame 2", "New tag from here…");
    ui.event(egui::Event::Text("hop".into()));
    ui.run_steps(2);
    press(&mut ui, Modifiers::NONE, Key::Enter);
    click(&mut ui, "Frame 3");
    click(&mut ui, "Slime");
    click(&mut ui, "Pencil");
    ui.run_steps(5);
    shoot(&mut ui, "animation.png");
    press(&mut ui, Modifiers::COMMAND, Key::E);
    shoot(&mut ui, "export-animation.png");
    let sheet = Export { block: true, ..Default::default() };
    ui.state_mut().export_to(&folder.join("slime.png"), &sheet);
    press(&mut ui, Modifiers::NONE, Key::Escape);
    menu(&mut ui, "Canvas size…");
    shoot(&mut ui, "size.png");
    press(&mut ui, Modifiers::NONE, Key::Escape);
    menu(&mut ui, "Replace colour…");
    shoot(&mut ui, "replace.png");
    press(&mut ui, Modifiers::NONE, Key::Escape);
    menu(&mut ui, "About Smolotl");
    shoot(&mut ui, "about.png");
    press(&mut ui, Modifiers::NONE, Key::Escape);
    press(&mut ui, Modifiers::NONE, Key::T);
    shoot(&mut ui, "repeat.png");
    press(&mut ui, Modifiers::NONE, Key::T);
    click(&mut ui, "Palette menu");
    shoot(&mut ui, "palette.png");
    press(&mut ui, Modifiers::NONE, Key::Escape);
    click(&mut ui, "Menu");
    shoot(&mut ui, "menu.png");
    press(&mut ui, Modifiers::NONE, Key::Escape);
    answer(&mut ui, Ask::Sheet, Some(folder.join("slime.png")));
    ui.run_steps(3);
    shoot(&mut ui, "sheet.png");
    ui.state_mut().export_to(&folder.join("slime.gif"), &Export { kind: Kind::Gif, scale: 8, ..sheet });
}
