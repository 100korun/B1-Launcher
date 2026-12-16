//! Game output of the selected instance.

use eframe::egui::{self, RichText, Ui};

use super::{theme, widgets};
use crate::app::App;
use crate::core::tasks::Command;

pub fn show(app: &mut App, ui: &mut Ui, id: &str) {
    ui.horizontal(|ui| {
        if widgets::button(ui, crate::core::i18n::t("Копировать всё", "Copy all")).clicked()
        {
            let text = app
                .states
                .get(id)
                .map(|s| s.logs.iter().cloned().collect::<Vec<_>>().join("\n"))
                .unwrap_or_default();
            ui.ctx().copy_text(text);
            app.toasts
                .success(crate::core::i18n::t("Логи скопированы", "Logs copied"));
        }
        if widgets::button(ui, crate::core::i18n::t("Копировать ошибки", "Copy errors"))
            .on_hover_text(crate::core::i18n::t(
                "Только строки с ошибками и стеки вызовов под ними",
                "Only error lines and the stack traces under them",
            ))
            .clicked()
        {
            let errors = app
                .states
                .get(id)
                .map(|s| {
                    crate::core::crash::error_lines(s.logs.iter().map(String::as_str)).join("\n")
                })
                .unwrap_or_default();
            if errors.is_empty() {
                app.toasts.info(crate::core::i18n::t(
                    "Ошибок в логе нет",
                    "No errors in the log",
                ));
            } else {
                ui.ctx().copy_text(errors);
                app.toasts
                    .success(crate::core::i18n::t("Ошибки скопированы", "Errors copied"));
            }
        }
        if widgets::button(ui, crate::core::i18n::t("Очистить", "Clear")).clicked() {
            app.state(id).logs.clear();
        }
        if widgets::button(ui, crate::core::i18n::t("Папка логов", "Logs folder")).clicked()
        {
            let dir = app.paths.instance_dir(id).join("logs");
            app.send(Command::OpenPath(dir));
        }
    });
    ui.add_space(theme::SPACE_XS);

    let state = app.state(id);
    if state.logs.is_empty() {
        widgets::empty_state(
            ui,
            crate::core::i18n::t("Логов пока нет", "No logs yet"),
            crate::core::i18n::t(
                "Здесь появится вывод игры после запуска",
                "Game output will appear here after launch",
            ),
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
                        || line.starts_with(crate::core::i18n::t(
                            "[B1 Launcher] Ошибка",
                            "[B1 Launcher] Error",
                        )) {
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
