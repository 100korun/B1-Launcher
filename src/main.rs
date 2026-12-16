// Hide the console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod core;
mod ui;

use crate::core::config::Config;
use crate::core::paths::Paths;

fn main() -> eframe::Result {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("b1-worker")
        .build()
        .expect("failed to start the tokio runtime");

    let base_paths = Paths::default_dirs().expect("failed to resolve the user data directory");
    let (config, startup_error) = match Config::load(&base_paths.config_file()) {
        Ok(config) => (config, None),
        Err(e) => (Config::default(), Some(e.to_string())),
    };
    core::i18n::set(config.settings.language);

    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title("B1 Launcher")
        .with_app_id("b1-launcher")
        .with_inner_size([1120.0, 720.0])
        .with_min_inner_size([880.0, 560.0]);
    if let Some(icon) = ui::widgets::app_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        centered: true,
        ..Default::default()
    };

    eframe::run_native(
        "B1 Launcher",
        options,
        Box::new(move |cc| {
            egui_extras::install_image_loaders(&cc.egui_ctx);
            ui::theme::install_fonts(&cc.egui_ctx);
            ui::theme::apply(&cc.egui_ctx);
            Ok(Box::new(app::App::new(
                cc,
                runtime,
                base_paths,
                config,
                startup_error,
            )))
        }),
    )
}
