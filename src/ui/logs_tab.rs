//! Game output of the selected instance.

use eframe::egui::{self, RichText, Ui};

use super::{theme, widgets};
use crate::app::App;
use crate::core::tasks::Command;

pub fn show(app: &mut App, ui: &mut Ui, id: &str) {
    ui.horizontal(|ui| {
        if widgets::button(ui, "Копировать всё").clicked() {
            let text = app
                .states
                .get(id)
                .map(|s| s.logs.iter().cloned().collect::<Vec<_>>().join("\n"))
                .unwrap_or_default();
            ui.ctx().copy_text(text);
            app.toasts.success("Логи скопированы");
        }
        if widgets::button(ui, "Очистить").clicked() {
            app.state(id).logs.clear();
        }
        if widgets::button(ui, "Папка логов").clicked() {
            let dir = app.paths.instance_dir(id).join("logs");
            app.send(Command::OpenPath(dir));
        }
    });
    ui.add_space(theme::SPACE_XS);

    let state = app.state(id);
    if state.logs.is_empty() {
        widgets::empty_state(
            ui,
            "Логов пока нет",
            "Здесь появится вывод игры после запуска",
        );
        return;
    }
    let row_height = ui.text_style_height(&egui::TextStyle::Monospace);
    theme::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        egui::ScrollArea::both()
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show_rows(ui, row_height, state.logs.len(), |ui, range| {
                for line in state.logs.range(range) {
                    let color = if line.contains("/ERROR]")
                        || line.contains("Exception")
                        || line.starts_with("[B1 Launcher] Ошибка")
                    {
                        theme::DANGER
                    } else if line.contains("/WARN]") {
                        theme::WARNING
                    } else if line.starts_with("[B1 Launcher]") {
                        theme::ACCENT
                    } else {
                        theme::TEXT_DIM
                    };
                    ui.add(
                        egui::Label::new(RichText::new(line).monospace().color(color))
                            .extend()
                            .selectable(true),
                    );
                }
            });
    });
}
