//! Milestone 0 prototype: draw on the PC canvas from an Android tablet's browser.
//! Throwaway code. It answers questions; it is not the start of the real app.

mod doc;
mod server;

use doc::{Doc, H, PALETTE, Point, W};
use eframe::egui::{self, Align2, Color32, FontId, Rect, Sense, Stroke, StrokeKind, Vec2, pos2, vec2};
use server::{Pairing, Shared};
use std::sync::Arc;

const BG: Color32 = Color32::from_rgb(0x1d, 0x1e, 0x24);
const PANEL: Color32 = Color32::from_rgb(0x2a, 0x2c, 0x35);
const HOVER: Color32 = Color32::from_rgb(0x3a, 0x3d, 0x49);
const LINE: Color32 = Color32::from_rgb(0x0f, 0x10, 0x14);
const TEXT: Color32 = Color32::from_rgb(0xe8, 0xe6, 0xdf);
const DIM: Color32 = Color32::from_rgb(0x9a, 0x9c, 0xa8);
const ACCENT: Color32 = Color32::from_rgb(0xff, 0xcd, 0x75);

const PENCIL: [&str; 12] = [
    "........##..", ".......#..#.", "......#.#..#", ".....#...#.#", "....#...#.#.", "...#...#.#..",
    "..#...#.#...", ".##..#.#....", ".#.##.#.....", ".##..#......", ".####.......", ".##.........",
];
const ERASER: [&str; 12] = [
    "............", "......####..", ".....#....#.", "....#......#", "...##......#", "..####....#.",
    ".######..#..", ".#######.#..", "..#####.#...", "...###.#....", "....###.....", "############",
];
const UNDO: [&str; 12] = [
    "............", "...#........", "..##........", ".########...", "..##.....#..", "...#......#.",
    "..........#.", "..........#.", ".........#..", "...######...", "............", "............",
];
const TABLET: [&str; 12] = [
    "............", "############", "#..........#", "#.......#..#", "#......#...#", "#.....#....#",
    "#....#.....#", "#...#......#", "#..........#", "############", "............", "............",
];

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("tokio runtime");
    let shared = Shared::new();
    let ip = args.iter().position(|a| a == "--ip").and_then(|i| args.get(i + 1)).and_then(|s| s.parse().ok())
        .or_else(|| server::lan_addresses().first().copied());

    if has("--headless") {
        let pairing = server::start(rt.handle(), shared, ip.expect("no local network address")).expect("server");
        println!("{}", pairing.url);
        loop { std::thread::park(); }
    }

    let shot = args.iter().position(|a| a == "--shot").and_then(|i| args.get(i + 1)).cloned();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1100.0, 760.0]).with_min_inner_size([640.0, 480.0]),
        ..Default::default()
    };
    eframe::run_native("Tablet link prototype", options, Box::new(move |cc| {
        theme(&cc.egui_ctx);
        let _ = shared.ui.set(cc.egui_ctx.clone());
        let mut app = App {
            shared, rt, ip, pairing: None, error: None, canvas: None, seen: 0, icons: vec![], qr: None,
            erasing: false, size: 1, color: 0, zoom: 4, pan: Vec2::ZERO, last: None, shot, frames: 0,
        };
        app.icons = [PENCIL, ERASER, UNDO, TABLET].iter().enumerate().map(|(i, art)| icon(&cc.egui_ctx, i, art)).collect();
        if has("--pair") { app.pair(&cc.egui_ctx); }
        Ok(Box::new(app))
    }))
}

fn theme(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        let v = &mut s.visuals;
        v.panel_fill = PANEL;
        v.window_fill = PANEL;
        v.override_text_color = Some(TEXT);
        v.window_shadow = egui::Shadow::NONE;
        v.popup_shadow = egui::Shadow::NONE;
        for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = 0.into();
            w.expansion = 0.0;
            w.bg_stroke = Stroke::new(2.0, LINE);
            w.bg_fill = BG;
            w.weak_bg_fill = BG;
        }
        v.widgets.hovered.weak_bg_fill = HOVER;
        v.widgets.active.weak_bg_fill = LINE;
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(10.0, 6.0);
        s.animation_time = 0.0;
    });
}

fn icon(ctx: &egui::Context, n: usize, art: &[&str; 12]) -> egui::TextureHandle {
    let pixels = art.iter().flat_map(|row| row.chars())
        .map(|c| if c == '#' { Color32::WHITE } else { Color32::TRANSPARENT }).collect();
    ctx.load_texture(format!("icon{n}"), egui::ColorImage::new([12, 12], pixels), egui::TextureOptions::NEAREST)
}

struct App {
    shared: Arc<Shared>,
    rt: tokio::runtime::Runtime,
    ip: Option<std::net::IpAddr>,
    pairing: Option<Pairing>,
    error: Option<String>,
    canvas: Option<egui::TextureHandle>,
    seen: u64,
    icons: Vec<egui::TextureHandle>,
    qr: Option<egui::TextureHandle>,
    erasing: bool,
    size: i32,
    color: usize,
    /// Physical screen pixels per canvas pixel, always whole.
    zoom: i32,
    pan: Vec2,
    last: Option<Point>,
    shot: Option<String>,
    frames: u32,
}

impl App {
    fn pair(&mut self, ctx: &egui::Context) {
        let Some(ip) = self.ip else {
            self.error = Some("No local network found. Connect to Wi-Fi or Ethernet first.".into());
            return;
        };
        match server::start(self.rt.handle(), self.shared.clone(), ip) {
            Ok(p) => {
                println!("{}", p.url);
                self.qr = Some(qr_texture(ctx, &p.url));
                self.pairing = Some(p);
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }

    fn icon_button(&self, ui: &mut egui::Ui, icon: usize, selected: bool, tip: &str) -> bool {
        let (rect, r) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::click());
        let fill = if selected { BG } else if r.hovered() { HOVER } else { PANEL };
        ui.painter().rect_filled(rect, 0.0, fill);
        if selected {
            ui.painter().rect_stroke(rect, 0.0, Stroke::new(2.0, ACCENT), StrokeKind::Inside);
        }
        let at = Rect::from_center_size(rect.center(), Vec2::splat(24.0));
        ui.painter().image(self.icons[icon].id(), at, UV, if selected { ACCENT } else { TEXT });
        r.on_hover_text(tip).clicked()
    }

    fn tools(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        if self.icon_button(ui, 0, !self.erasing, "Pencil (B)") { self.erasing = false; }
        if self.icon_button(ui, 1, self.erasing, "Eraser (E)") { self.erasing = true; }
        if self.icon_button(ui, 2, false, "Undo (Ctrl+Z)") { self.shared.doc.lock().unwrap().undo(); }
        if self.icon_button(ui, 3, self.pairing.is_some(), "Draw with a tablet") {
            if self.pairing.take().is_none() { self.pair(ui.ctx()); }
        }
    }

    fn side(&mut self, ui: &mut egui::Ui) {
        ui.add_space(8.0);
        egui::Grid::new("palette").spacing([4.0, 4.0]).show(ui, |ui| {
            for (i, c) in PALETTE.iter().enumerate() {
                let (rect, r) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::click());
                ui.painter().rect_filled(rect, 0.0, Color32::from_rgb(c[0], c[1], c[2]));
                if i == self.color {
                    ui.painter().rect_stroke(rect, 0.0, Stroke::new(4.0, TEXT), StrokeKind::Inside);
                    ui.painter().rect_stroke(rect.shrink(4.0), 0.0, Stroke::new(2.0, LINE), StrokeKind::Inside);
                }
                if r.clicked() { self.color = i; self.erasing = false; }
                if i % 4 == 3 { ui.end_row(); }
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label("Size");
            if ui.button("−").clicked() { self.size = (self.size - 1).max(1); }
            ui.label(self.size.to_string());
            if ui.button("+").clicked() { self.size = (self.size + 1).min(doc::MAX_BRUSH); }
        });

        if let Some(e) = &self.error { ui.add_space(8.0); ui.colored_label(ACCENT, e); }
        let Some(p) = &self.pairing else { return };
        ui.add_space(8.0);
        ui.separator();
        match self.shared.connected.lock().unwrap().clone() {
            None => {
                ui.label("Scan with your tablet");
                if let Some(qr) = &self.qr {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(172.0), Sense::hover());
                    ui.painter().rect_filled(rect, 0.0, Color32::WHITE);
                    // Whole physical pixels per module, so the code stays crisp.
                    let ppp = ui.ctx().pixels_per_point();
                    let n = qr.resolution()[0] as f32;
                    let side = ((156.0 * ppp / n).floor().max(1.0) * n) / ppp;
                    ui.painter().image(qr.id(), Rect::from_center_size(rect.center(), Vec2::splat(side)), UV, Color32::WHITE);
                }
                ui.colored_label(DIM, "Use the same Wi-Fi or network. Others on it could see the drawing, so use one you trust.");
                if ui.button("Copy link").clicked() { ui.ctx().copy_text(p.url.clone()); }
            }
            Some(s) => {
                ui.colored_label(ACCENT, "Tablet connected");
                if s.rtt_median_ms > 0.0 {
                    ui.label(format!("Delay {:.0} ms, worst {:.0} ms", s.rtt_median_ms, s.rtt_worst_ms));
                    ui.label(format!("{:.0} samples/s", s.samples_per_sec));
                    ui.label(if s.pen { format!("Pressure {:.2}–{:.2}", s.pressure_min, s.pressure_max) } else { "No pen seen yet".into() });
                }
            }
        }
    }

    fn canvas(&mut self, ui: &mut egui::Ui) {
        let (area, r) = ui.allocate_exact_size(ui.available_size(), Sense::drag());
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        if self.frames == 0 {
            self.zoom = ((area.width() / W as f32).min(area.height() / H as f32) * ppp * 0.95).floor().max(1.0) as i32;
        }

        let (scroll, middle) = ctx.input(|i| (i.smooth_scroll_delta().y, i.pointer.middle_down()));
        if middle { self.pan += ctx.input(|i| i.pointer.delta()); }
        if r.hovered() && scroll != 0.0 {
            let old = self.zoom;
            self.zoom = (self.zoom + if scroll > 0.0 { 1 } else { -1 }).clamp(1, 64);
            if let Some(p) = r.hover_pos() {
                let from_center = p - area.center();
                self.pan = from_center - (from_center - self.pan) * (self.zoom as f32 / old as f32);
            }
        }
        let cell = self.zoom as f32 / ppp;
        let snap = |v: f32| (v * ppp).round() / ppp;
        let size = vec2(W as f32, H as f32) * cell;
        let min = area.center() + self.pan - size / 2.0;
        let rect = Rect::from_min_size(pos2(snap(min.x), snap(min.y)), size);

        let mut doc = self.shared.doc.lock().unwrap();
        let drawing = !middle && ctx.input(|i| i.pointer.primary_down()) && r.is_pointer_button_down_on();
        if let (true, Some(p)) = (drawing, r.interact_pointer_pos()) {
            let at = [((p.x - rect.min.x) / cell).floor() as i32, ((p.y - rect.min.y) / cell).floor() as i32, self.size];
            let color = (!self.erasing).then_some(PALETTE[self.color]);
            match self.last {
                None => { doc.begin_stroke(); doc.apply_stroke(&[at], color); }
                Some(l) if l != at => doc.apply_stroke(&[l, at], color),
                _ => {}
            }
            self.last = Some(at);
        } else {
            self.last = None;
        }

        if doc.version != self.seen || self.canvas.is_none() {
            self.seen = doc.version;
            let image = render(&doc);
            match &mut self.canvas {
                Some(t) => t.set(image, egui::TextureOptions::NEAREST),
                None => self.canvas = Some(ctx.load_texture("canvas", image, egui::TextureOptions::NEAREST)),
            }
        }
        drop(doc);

        let painter = ui.painter_at(area);
        painter.rect_filled(area, 0.0, BG);
        painter.rect_filled(rect.expand(4.0), 0.0, LINE);
        if let Some(t) = &self.canvas { painter.image(t.id(), rect, UV, Color32::WHITE); }
        painter.text(area.left_bottom() + vec2(8.0, -8.0), Align2::LEFT_BOTTOM, format!("{W} × {H}   {}×", self.zoom), FontId::proportional(13.0), DIM);
    }
}

const UV: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1.0, 1.0) };

fn render(doc: &Doc) -> egui::ColorImage {
    let pixels = doc.pixels.iter().enumerate().map(|(i, p)| {
        if p[3] != 0 { return Color32::from_rgb(p[0], p[1], p[2]); }
        let (x, y) = (i as i32 % W / 8, i as i32 / W / 8);
        if (x + y) % 2 == 0 { Color32::from_rgb(0xd8, 0xda, 0xde) } else { Color32::from_rgb(0xc4, 0xc6, 0xcc) }
    }).collect();
    egui::ColorImage::new([W as usize, H as usize], pixels)
}

fn qr_texture(ctx: &egui::Context, url: &str) -> egui::TextureHandle {
    let qr = qrcodegen::QrCode::encode_text(url, qrcodegen::QrCodeEcc::Low).expect("short URL fits in a QR code");
    let n = qr.size();
    let pixels = (0..n * n).map(|i| if qr.get_module(i % n, i / n) { Color32::BLACK } else { Color32::WHITE }).collect();
    ctx.load_texture("qr", egui::ColorImage::new([n as usize, n as usize], pixels), egui::TextureOptions::NEAREST)
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let (undo, redo, b, e) = ctx.input(|i| (
            i.modifiers.command && !i.modifiers.shift && i.key_pressed(egui::Key::Z),
            i.modifiers.command && (i.key_pressed(egui::Key::Y) || i.modifiers.shift && i.key_pressed(egui::Key::Z)),
            i.key_pressed(egui::Key::B), i.key_pressed(egui::Key::E),
        ));
        if undo { self.shared.doc.lock().unwrap().undo(); }
        if redo { self.shared.doc.lock().unwrap().redo(); }
        if b { self.erasing = false; }
        if e { self.erasing = true; }

        let panel = egui::Frame::new().fill(PANEL).inner_margin(8.0);
        egui::Panel::left("tools").resizable(false).exact_size(56.0).frame(panel).show(ui, |ui| self.tools(ui));
        egui::Panel::right("side").resizable(false).exact_size(190.0).frame(panel).show(ui, |ui| self.side(ui));
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG)).show(ui, |ui| self.canvas(ui));

        self.frames += 1;
        if let Some(path) = &self.shot { screenshot(&ctx, self.frames, path); }
    }
}

/// `--shot file.ppm`: save what the window shows after two seconds, then quit.
fn screenshot(ctx: &egui::Context, frame: u32, path: &str) {
    ctx.request_repaint_after(std::time::Duration::from_millis(20));
    if frame != 100 { return; }
    let (path, ctx2) = (path.to_owned(), ctx.clone());
    ctx.request_screenshot(move |shot| {
        let img = &shot;
        let mut out = format!("P6\n{} {}\n255\n", img.resolution()[0], img.resolution()[1]).into_bytes();
        for p in img.pixels() { out.extend([p.r(), p.g(), p.b()]); }
        std::fs::write(&path, out).expect("write screenshot");
        ctx2.send_viewport_cmd(egui::ViewportCommand::Close);
        ctx2.request_repaint();
    });
}
