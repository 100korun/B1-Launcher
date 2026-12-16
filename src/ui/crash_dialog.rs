//! "Why did the game crash" and instance history (snapshots) dialogs.

use std::collections::HashSet;

use eframe::egui::{self, Align, Layout, RichText, Ui};

use super::{theme, widgets};
use crate::app::{App, LoadState, Tab};
use crate::core::crash::Cause;
use crate::core::tasks::Command;

/// Shows the crash diagnosis of an instance. Returns `true` to close.
/// `disabled` remembers suspects the user switched off here.
pub fn crash(
    app: &mut App,
    ui: &mut Ui,
    instance_id: &str,
    disabled: &mut HashSet<String>,
) -> bool {
    let Some(diagnosis) = app.state(instance_id).crash.clone() else {
        return true;
    };
    let supports_mods = app
        .config
        .instance(instance_id)
        .is_some_and(|i| i.loader.supports_mods());

    let intro = match diagnosis.exit_code {
        Some(code) => crate::tr!(
            "Игра завершилась с кодом {code}. Вот что удалось выяснить:",
            "The game exited with code {code}. Here is what we found:"
        ),
        None => crate::core::i18n::t(
            "Игра завершилась с ошибкой. Вот что удалось выяснить:",
            "The game exited with an error. Here is what we found:",
        )
        .into(),
    };
    ui.label(RichText::new(intro).color(theme::TEXT_DIM));
    ui.add_space(theme::SPACE_SM);

    let mut close = false;
    egui::ScrollArea::vertical()
        .max_height(theme::CRASH_LIST_HEIGHT)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for cause in &diagnosis.causes {
                cause_card(ui, cause);
                ui.add_space(theme::SPACE_XS);
            }

            if !diagnosis.suspects.is_empty() {
                ui.add_space(theme::SPACE_SM);
                widgets::caption(
                    ui,
                    if diagnosis.suspects.len() == 1 {
                        crate::core::i18n::t("Вероятный виновник", "Likely culprit")
                    } else {
                        crate::core::i18n::t(
                            "Под подозрением (самый вероятный первым)",
                            "Suspects (most likely first)",
                        )
                    },
                );
                ui.add_space(theme::SPACE_XS);
                for suspect in &diagnosis.suspects {
                    theme::card_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(RichText::new(&suspect.name).color(theme::TEXT).strong());
                                ui.label(
                                    RichText::new(&suspect.file_name)
                                        .color(theme::TEXT_FAINT)
                                        .size(theme::FONT_SMALL),
                                );
                            });
                            widgets::right_row(ui, |ui| {
                                if disabled.contains(&suspect.file_name) {
                                    widgets::done_pill(
                                        ui,
                                        crate::core::i18n::t("Выключен", "Disabled"),
                                    );
                                } else if widgets::button(
                                    ui,
                                    crate::core::i18n::t("Выключить", "Disable"),
                                )
                                .on_hover_text(crate::core::i18n::t(
                                    "Мод останется в папке, его можно включить обратно во вкладке «Моды»",
                                    "The mod stays in the folder; turn it back on in the \"Mods\" tab",
                                ))
                                .clicked()
                                {
                                    let path = app
                                        .paths
                                        .instance_dir(instance_id)
                                        .join("mods")
                                        .join(&suspect.file_name);
                                    app.set_mod_enabled(instance_id, path, false);
                                    disabled.insert(suspect.file_name.clone());
                                }
                            });
                        });
                    });
                    ui.add_space(theme::SPACE_XS);
                }
            }

            if let Some(exception) = &diagnosis.exception {
                ui.add_space(theme::SPACE_SM);
                egui::CollapsingHeader::new(
                    RichText::new(crate::core::i18n::t("Текст ошибки", "Error text"))
                        .color(theme::TEXT_DIM),
                )
                .id_salt("crash_exception")
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(exception)
                                .monospace()
                                .color(theme::TEXT_FAINT)
                                .size(theme::FONT_SMALL),
                        )
                        .wrap()
                        .selectable(true),
                    );
                });
            }
        });

    // Roll back: the newest snapshot is the state before the last change.
    if supports_mods {
        ui.add_space(theme::SPACE_SM);
        rollback_hint(app, ui, instance_id, &mut close);
    }

    ui.add_space(theme::SPACE);
    let report = diagnosis
        .crash_report
        .clone()
        .or_else(|| diagnosis.jvm_report.clone());
    let needs_settings = diagnosis.causes.iter().any(Cause::needs_settings);
    widgets::right_row(ui, |ui| {
        if widgets::button(ui, crate::core::i18n::t("Закрыть", "Close")).clicked() {
            close = true;
        }
        if let Some(path) = report
            && widgets::button(ui, crate::core::i18n::t("Открыть отчёт", "Open report"))
                .on_hover_text(path.display().to_string())
                .clicked()
        {
            app.send(Command::OpenFile(path));
        }
        if needs_settings
            && widgets::button(ui, crate::core::i18n::t("Настройки", "Settings")).clicked()
        {
            app.select_instance(instance_id);
            app.tab = Tab::Settings;
            close = true;
        }
        if supports_mods
            && widgets::button(
                ui,
                crate::core::i18n::t("Проверить обновления", "Check for updates"),
            )
            .clicked()
        {
            app.select_instance(instance_id);
            app.tab = Tab::Mods;
            app.check_updates(instance_id);
            close = true;
        }
    });
    close
}

fn cause_card(ui: &mut Ui, cause: &Cause) {
    theme::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(RichText::new(cause.title()).color(theme::TEXT).strong()).wrap());
        ui.add_space(theme::SPACE_XS);
        ui.add(egui::Label::new(RichText::new(cause.hint()).color(theme::TEXT_DIM)).wrap());
        if let Cause::IncompatibleMods { details } = cause {
            ui.add_space(theme::SPACE_XS);
            for line in details {
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("• {line}"))
                            .color(theme::TEXT_FAINT)
                            .size(theme::FONT_SMALL),
                    )
                    .wrap(),
                );
            }
        }
    });
}

fn rollback_hint(app: &mut App, ui: &mut Ui, instance_id: &str, close: &mut bool) {
    let (latest, restoring) = {
        let state = app.state(instance_id);
        (
            state
                .snapshots
                .ready()
                .and_then(|list| list.first().cloned()),
            state.restoring,
        )
    };
    let Some(snapshot) = latest else {
        return;
    };
    theme::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(crate::core::i18n::t(
                        "Вылеты начались после изменения модов?",
                        "Crashes started after changing mods?",
                    ))
                    .color(theme::TEXT),
                );
                ui.label(
                    RichText::new(format!(
                        "{} · {}",
                        snapshot.reason.describe(),
                        widgets::format_when(snapshot.created_at)
                    ))
                    .color(theme::TEXT_FAINT)
                    .size(theme::FONT_SMALL),
                );
            });
            widgets::right_row(ui, |ui| {
                if widgets::primary_button(
                    ui,
                    crate::core::i18n::t("Вернуть как было", "Roll back"),
                    !restoring,
                )
                .on_hover_text(crate::core::i18n::t(
                    "Вернуть моды и их настройки к этому снимку. Текущее состояние тоже сохранится, откат можно отменить.",
                    "Put mods and their settings back to this snapshot. The current state is saved too, so the rollback can be undone.",
                ))
                .clicked()
                {
                    app.restore_snapshot(instance_id, &snapshot.id);
                    *close = true;
                }
            });
        });
    });
}

/// Snapshots of an instance with a "restore" button each. Returns `true` to
/// close.
pub fn history(app: &mut App, ui: &mut Ui, instance_id: &str) -> bool {
    ui.label(
        RichText::new(crate::tr!(
            "Перед каждой установкой и обновлением модов лаунчер сохраняет папки mods и config. Хранятся последние {}.",
            "Before every mod install and update the launcher saves the mods and config folders. The last {} are kept.",
            crate::core::snapshot::KEEP
        ))
        .color(theme::TEXT_DIM),
    );
    ui.add_space(theme::SPACE_SM);

    let (snapshots, restoring) = {
        let state = app.state(instance_id);
        (state.snapshots.clone(), state.restoring)
    };
    let mut restore = None;
    match snapshots {
        LoadState::Idle | LoadState::Loading => {
            ui.horizontal(|ui| {
                ui.spinner();
                if restoring {
                    ui.label(
                        RichText::new(crate::core::i18n::t("Возвращаю…", "Rolling back…"))
                            .color(theme::TEXT_DIM),
                    );
                }
            });
        }
        LoadState::Failed(e) => {
            ui.label(RichText::new(e).color(theme::DANGER));
        }
        LoadState::Ready(list) if list.is_empty() => {
            ui.label(
                RichText::new(crate::core::i18n::t(
                    "Снимков пока нет. Они появятся при установке или обновлении модов.",
                    "No snapshots yet. They appear when mods are installed or updated.",
                ))
                .color(theme::TEXT_FAINT),
            );
        }
        LoadState::Ready(list) => {
            let busy = {
                let state = app.state(instance_id);
                state.is_busy() || state.mods_busy()
            };
            egui::ScrollArea::vertical()
                .max_height(theme::COMBO_LIST_HEIGHT)
                .show(ui, |ui| {
                    for snapshot in &list {
                        theme::card_frame().show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(snapshot.reason.describe())
                                            .color(theme::TEXT),
                                    );
                                    ui.label(
                                        RichText::new(crate::tr!(
                                            "{} · модов: {}",
                                            "{} · mods: {}",
                                            widgets::format_when(snapshot.created_at),
                                            snapshot.mods
                                        ))
                                        .color(theme::TEXT_FAINT)
                                        .size(theme::FONT_SMALL),
                                    );
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui
                                        .add_enabled(
                                            !busy,
                                            egui::Button::new(crate::core::i18n::t(
                                                "Вернуть",
                                                "Restore",
                                            ))
                                            .min_size(egui::vec2(0.0, theme::BUTTON_HEIGHT)),
                                        )
                                        .clicked()
                                    {
                                        restore = Some(snapshot.id.clone());
                                    }
                                });
                            });
                        });
                        ui.add_space(theme::SPACE_XS);
                    }
                });
        }
    }
    if let Some(id) = restore {
        app.restore_snapshot(instance_id, &id);
    }

    ui.add_space(theme::SPACE);
    let mut close = false;
    widgets::right_row(ui, |ui| {
        close = widgets::button(ui, crate::core::i18n::t("Закрыть", "Close")).clicked();
    });
    close
}
