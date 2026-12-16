//! "Why did the game crash" and instance history (snapshots) dialogs.

use std::collections::HashSet;

use eframe::egui::{self, Align, Layout, RichText, Ui};

use super::dialogs::Dialog;
use super::{theme, widgets};
use crate::app::{App, LoadState, Tab};
use crate::core::crash::Cause;
use crate::core::snapshot::{Reason, SnapshotInfo};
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
        Some(code) if code != 0 => crate::tr!(
            "Игра завершилась с кодом {code}. Вот что удалось выяснить:",
            "The game exited with code {code}. Here is what we found:"
        ),
        _ => crate::core::i18n::t(
            "Игра закрылась из-за ошибки. Вот что удалось выяснить:",
            "The game closed because of an error. Here is what we found:",
        )
        .into(),
    };
    ui.horizontal(|ui| {
        ui.label(RichText::new(intro).color(theme::TEXT_DIM));
        widgets::right_row(ui, |ui| {
            if widgets::button(
                ui,
                crate::core::i18n::t("Скопировать для отправки", "Copy to send"),
            )
            .on_hover_text(crate::core::i18n::t(
                "Причина, подозреваемые моды и начало отчёта об ошибке — чтобы вставить в чат",
                "The cause, suspected mods and the start of the crash report, to paste into a chat",
            ))
            .clicked()
            {
                ui.ctx().copy_text(report_text(&diagnosis));
                app.toasts
                    .success(crate::core::i18n::t("Скопировано", "Copied"));
            }
        });
    });
    ui.add_space(theme::SPACE_SM);

    let mut close = false;
    let mut use_java = None;
    egui::ScrollArea::vertical()
        .max_height(theme::CRASH_LIST_HEIGHT)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for cause in &diagnosis.causes {
                if let Some(major) = cause_card(ui, cause) {
                    use_java = Some(major);
                }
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

    if let Some(major) = use_java {
        if let Some(inst) = app.config.instance_mut(instance_id) {
            inst.min_java = Some(major);
            // The instance's own Java is what failed; automatic Java now.
            inst.java_path = None;
        }
        app.save_config();
        app.launch(instance_id);
        return true;
    }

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

/// Returns the Java version to switch to when its button is clicked.
/// Plain text of a diagnosis for a chat message.
fn report_text(d: &crate::core::crash::Diagnosis) -> String {
    let mut out = String::from("B1 Launcher\n");
    for cause in &d.causes {
        out.push_str(&format!("- {}\n", cause.title()));
        if let Cause::IncompatibleMods { details } = cause {
            for line in details {
                out.push_str(&format!("    {line}\n"));
            }
        }
    }
    for s in &d.suspects {
        out.push_str(&crate::tr!(
            "Подозреваемый мод: {} ({})\n",
            "Suspected mod: {} ({})\n",
            s.name,
            s.file_name
        ));
    }
    if let Some(e) = &d.exception {
        out.push_str(&format!("{e}\n"));
    }
    if !d.excerpt.is_empty() {
        out.push_str("\n```\n");
        out.push_str(&d.excerpt);
        out.push_str("\n```\n");
    }
    out
}

fn cause_card(ui: &mut Ui, cause: &Cause) -> Option<u32> {
    let mut java = None;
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
        if let Cause::JavaTooOld { needed: Some(n) } = cause {
            ui.add_space(theme::SPACE_SM);
            let label = crate::tr!("Скачать Java {n} и запустить", "Download Java {n} and play");
            if widgets::primary_button(ui, &label, true)
                .on_hover_text(crate::core::i18n::t(
                    "Сборка будет запускаться на автоматической Java этой версии; своя Java сборки отключится. Вернуть можно в настройках сборки.",
                    "The instance will run on automatic Java of this version; its custom Java is turned off. Change it back in the instance settings.",
                ))
                .clicked()
            {
                java = Some(*n);
            }
        }
    });
    java
}

fn rollback_hint(app: &mut App, ui: &mut Ui, instance_id: &str, close: &mut bool) {
    // The newest real snapshot taken since the game last started fine: it
    // holds the state before the latest changes. "Before a rollback" ones
    // would bring back what the user just rolled away from.
    let (candidate, restoring) = {
        let state = app.state(instance_id);
        let since = state.previous_launch.unwrap_or(0);
        (
            state.snapshots.ready().and_then(|list| {
                list.iter()
                    .find(|s| s.reason != Reason::Restore)
                    .filter(|s| s.created_at >= since)
                    .cloned()
            }),
            state.restoring,
        )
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
                let detail = match &candidate {
                    Some(s) => format!(
                        "{} · {}",
                        s.reason.describe(),
                        widgets::format_when(s.created_at)
                    ),
                    None => crate::core::i18n::t(
                        "Сборку можно вернуть к одному из снимков",
                        "The instance can be rolled back to a snapshot",
                    )
                    .into(),
                };
                ui.label(
                    RichText::new(detail)
                        .color(theme::TEXT_FAINT)
                        .size(theme::FONT_SMALL),
                );
            });
            widgets::right_row(ui, |ui| {
                if let Some(snapshot) = &candidate
                    && widgets::primary_button(
                        ui,
                        crate::core::i18n::t("Вернуть как было", "Roll back"),
                        !restoring,
                    )
                    .clicked()
                {
                    app.dialog = Some(Dialog::ConfirmRestore {
                        instance_id: instance_id.to_string(),
                        snapshot: snapshot.clone(),
                    });
                    *close = true;
                }
                if widgets::button(ui, crate::core::i18n::t("История", "History")).clicked()
                {
                    app.dialog = Some(Dialog::history(app, instance_id));
                    *close = true;
                }
            });
        });
    });
}

/// Asks before rolling back; then shows the history with the progress.
/// Returns `true` to close.
pub fn confirm_restore(
    app: &mut App,
    ui: &mut Ui,
    instance_id: &str,
    snapshot: &SnapshotInfo,
) -> bool {
    ui.add(
        egui::Label::new(
            RichText::new(crate::tr!(
                "Моды и их настройки (папки mods и config) вернутся к состоянию «{}» ({}).",
                "Mods and their settings (the mods and config folders) will go back to \"{}\" ({}).",
                snapshot.reason.describe(),
                widgets::format_when(snapshot.created_at)
            ))
            .color(theme::TEXT),
        )
        .wrap(),
    );
    ui.add_space(theme::SPACE_XS);
    ui.add(
        egui::Label::new(
            RichText::new(crate::core::i18n::t(
                "Текущее состояние тоже сохранится: откат можно отменить в «Истории». Миры и другие папки не меняются.",
                "The current state is saved too: the rollback can be undone in \"History\". Worlds and other folders are not touched.",
            ))
            .color(theme::TEXT_DIM),
        )
        .wrap(),
    );
    ui.add_space(theme::SPACE_LG);
    let mut close = false;
    widgets::right_row(ui, |ui| {
        if widgets::primary_button(ui, crate::core::i18n::t("Вернуть", "Roll back"), true).clicked()
        {
            app.restore_snapshot(instance_id, &snapshot.id);
            app.dialog = Some(Dialog::history(app, instance_id));
            close = true;
        }
        if widgets::button(ui, crate::core::i18n::t("Отмена", "Cancel")).clicked() {
            close = true;
        }
    });
    close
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
                                    let clicked = ui
                                        .add_enabled_ui(!busy, |ui| {
                                            widgets::button(
                                                ui,
                                                crate::core::i18n::t("Вернуть", "Restore"),
                                            )
                                            .clicked()
                                        })
                                        .inner;
                                    if clicked {
                                        restore = Some(snapshot.clone());
                                    }
                                });
                            });
                        });
                        ui.add_space(theme::SPACE_XS);
                    }
                });
        }
    }
    if let Some(snapshot) = restore {
        app.dialog = Some(Dialog::ConfirmRestore {
            instance_id: instance_id.to_string(),
            snapshot,
        });
        return true;
    }

    ui.add_space(theme::SPACE);
    let mut close = false;
    widgets::right_row(ui, |ui| {
        close = widgets::button(ui, crate::core::i18n::t("Закрыть", "Close")).clicked();
    });
    close
}
