//! Right side: instance header, play button, progress and tabs.

use eframe::egui::Ui;

use super::widgets;
use crate::app::App;

pub fn show(app: &mut App, ui: &mut Ui) {
    let _ = app;
    widgets::empty_state(
        ui,
        "Добро пожаловать в B1 Launcher",
        "Создайте сборку, чтобы начать играть",
    );
}
