//! How long one step of a brush stroke takes on large, layered artwork.
//! `cargo run --release -p pixel-core --example speed`

use pixel_core::{Color, Command, Compositor, Document, Editor, Layer, LayerId, Point, Settings, Tool};
use std::time::Instant;

fn main() {
    for (side, layers) in [(64, 1), (1024, 20), (4096, 4)] {
        let mut doc = Document::new(side, side);
        for id in 2..=layers {
            doc.layers.push(Layer { id: LayerId(id), name: String::new(), visible: true, opacity: 200 });
        }
        let mut editor = Editor::new(doc);
        for id in 1..=layers {
            editor.go_to_layer(LayerId(id));
            editor.settings.color = Color::rgb(id as u8 * 9, 80, 160);
            editor.press(Tool::Fill, Point { x: 0, y: 0 }, false);
        }
        editor.settings = Settings { size: 8, color: Color::rgb(255, 0, 0), ..editor.settings.clone() };
        let mut view = Compositor::default();
        let start = Instant::now();
        view.update(editor.doc(), editor.frame(), None);
        let whole = start.elapsed();

        let mut times = vec![];
        let end = side as i32 - 1;
        for i in 0..200 {
            let at = Point { x: end * i / 200, y: end * (i * 7 % 200) / 200 };
            let start = Instant::now();
            if i == 0 {
                editor.press(Tool::Pencil, at, false)
            } else {
                editor.drag(at, false)
            }
            view.update(editor.doc(), editor.frame(), None);
            times.push(start.elapsed());
        }
        let start = Instant::now();
        editor.release();
        let release = start.elapsed();
        times.sort();
        println!(
            "{side}×{side}, {layers} layers: whole picture {whole:.1?}, stroke step median {:.2?}, slowest {:.2?}, release {release:.2?}",
            times[100], times[199]
        );
        turn(editor);
    }
}

/// One step of turning everything on a layer, by dragging the handle.
fn turn(mut editor: Editor) {
    editor.run(Command::SelectAll);
    let (area, _) = editor.begin_transform(true).unwrap();
    let mut times: Vec<_> = (1..=9)
        .map(|i| {
            let start = Instant::now();
            editor.set_transform(area, i as f32 * 0.1);
            start.elapsed()
        })
        .collect();
    let first = times[0];
    times.sort();
    println!("    turning it all: first step {first:.1?}, median {:.1?}", times[4]);
}
