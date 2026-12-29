#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod canvas;
mod copper;
mod doc;
mod gpu;
mod panels;
mod parts;
#[cfg(feature = "script")]
mod script;
mod toolbar;

use eframe::egui;

fn main() -> eframe::Result {
    // `gerber-viewer <original> [<changed>]`
    let files: Vec<std::path::PathBuf> = std::env::args_os().skip(1).map(Into::into).collect();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Gerber viewer")
            .with_icon(eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).unwrap_or_default())
            .with_inner_size([1440.0, 880.0])
            .with_min_inner_size([960.0, 600.0]),
        multisampling: gpu::SAMPLES,
        // Tests must not touch the user's settings.
        #[cfg(feature = "script")]
        persistence_path: std::env::var_os("FABVIEW_STORE").map(Into::into),
        ..Default::default()
    };
    eframe::run_native(
        "Gerber viewer",
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, files)?))),
    )
}
