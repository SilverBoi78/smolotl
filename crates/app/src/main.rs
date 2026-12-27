// No console window behind the app on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod actions;
mod app;
mod canvas;
mod clipboard;
mod dialogs;
mod export;
mod icons;
mod panels;
mod playback;
mod recovery;
mod settings;
#[cfg(test)]
mod tests;
mod theme;
mod thumbs;
mod timeline;

use eframe::egui;

/// Working title. The file extension in `pixel-io` and the app id go with it.
pub const APP_NAME: &str = "Pixel Art Tool";
pub const APP_ID: &str = "pixel-art-tool";

fn main() -> eframe::Result {
    let file = std::env::args_os().nth(1).map(Into::into);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id(APP_ID)
            .with_inner_size([1100.0, 760.0])
            .with_min_inner_size([720.0, 480.0]),
        // Ctrl+C and friends act on artwork, so the app handles them itself.
        clipboard_shortcuts: false,
        ..Default::default()
    };
    eframe::run_native(
        APP_NAME,
        options,
        Box::new(|cc| {
            Ok(Box::new(app::App::new(
                &cc.egui_ctx,
                settings::Folders::standard(),
                clipboard::Clipboard::system(),
                file,
            )))
        }),
    )
}
