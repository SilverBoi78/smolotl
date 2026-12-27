//! The axolotl. It is an ordinary project file, so it can be redrawn with the
//! program itself: open `assets/mascot.smolotl`, change it, save.

use crate::canvas::color32;
use eframe::egui::{
    Color32, ColorImage, Context, IconData, Pos2, Rect, Sense, TextureHandle, TextureOptions, Ui, pos2, vec2,
};
use pixel_core::{Document, flatten};
use std::time::Duration;

fn project() -> Document {
    let file = include_bytes!("../../../assets/mascot.smolotl");
    pixel_io::read_project(std::io::Cursor::new(file)).expect("a test opens this file")
}

/// The first frame, enlarged so that taskbars do not blur it.
pub fn window_icon() -> IconData {
    const SCALE: usize = 4;
    let doc = project();
    let small = flatten(&doc, doc.frames[0].id);
    let (width, height) = (doc.width * SCALE, doc.height * SCALE);
    let pixel = |i: usize| small[i / width / SCALE * doc.width + i % width / SCALE];
    let rgba = (0..width * height).flat_map(|i| pixel(i).to_array()).collect();
    IconData { rgba, width: width as u32, height: height as u32 }
}

pub struct Mascot {
    /// Pictures with their time in seconds.
    frames: Vec<(TextureHandle, f64)>,
}

impl Mascot {
    pub fn load(ctx: &Context) -> Self {
        let doc = project();
        let frame = |f: &pixel_core::Frame| {
            let pixels = flatten(&doc, f.id).into_iter().map(color32).collect();
            let image = ColorImage::new([doc.width, doc.height], pixels);
            (ctx.load_texture("mascot", image, TextureOptions::NEAREST), f.duration_ms as f64 / 1000.0)
        };
        Mascot { frames: doc.frames.iter().map(frame).collect() }
    }

    pub fn show(&self, ui: &mut Ui, scale: f32) {
        let total: f64 = self.frames.iter().map(|f| f.1).sum();
        let mut at = ui.input(|i| i.time) % total;
        for (texture, time) in &self.frames {
            if at < *time {
                let [w, h] = texture.resolution();
                let (rect, _) = ui.allocate_exact_size(vec2(w as f32, h as f32) * scale, Sense::hover());
                ui.painter().image(texture.id(), rect, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
                ui.ctx().request_repaint_after(Duration::from_secs_f64(time - at));
                return;
            }
            at -= time;
        }
    }
}

#[test]
fn the_mascot_opens() {
    let icon = window_icon();
    assert_eq!(icon.rgba.len(), (icon.width * icon.height * 4) as usize);
    assert!(project().frames.len() > 1);
}
