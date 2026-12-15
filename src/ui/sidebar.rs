//! Left column: instance list, "new instance", nickname and settings.

use eframe::egui::{self, RichText, Ui};

use super::theme;
use crate::app::App;

pub fn show(app: &mut App, ui: &mut Ui) {
    let _ = app;
    ui.label(
        RichText::new("B1 Launcher")
            .font(theme::heading(theme::FONT_HEADING))
            .color(theme::TEXT),
    );
    ui.add_space(theme::SPACE);
    super::widgets::caption(ui, "Сборки");
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.label(RichText::new("Сборок пока нет").color(theme::TEXT_FAINT));
    });
}
