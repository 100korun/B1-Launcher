//! Right side: instance header, play button, progress and tabs.

use eframe::egui::{self, Align, Layout, RichText, Ui};

use super::{browse_tab, instance_settings, logs_tab, mods_tab, theme, widgets};
use crate::app::{App, RunStatus, Tab};

pub fn show(app: &mut App, ui: &mut Ui) {
    let Some(instance) = app.selected_instance().cloned() else {
        widgets::empty_state(
            ui,
            crate::core::i18n::t("Добро пожаловать в B1 Launcher", "Welcome to B1 Launcher"),
            crate::core::i18n::t(
                "Создайте сборку кнопкой «+» слева",
                "Create an instance with the \"+\" button on the left",
            ),
        );
        return;
    };
    let id = instance.id.clone();
    let (status, last_error) = {
        let state = app.state(&id);
        (state.status.clone(), state.last_error.clone())
    };

    // Header: name, version line and last launch on the left; actions right.
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = theme::SPACE_XS;
            ui.label(
                RichText::new(&instance.name)
                    .font(theme::heading(theme::FONT_TITLE))
                    .color(theme::TEXT),
            );
            let version = match &instance.loader_version {
                Some(v) => format!(
                    "Minecraft {} · {} {v}",
                    instance.mc_version,
                    instance.loader.label()
                ),
                None => format!("Minecraft {}", instance.mc_version),
            };
            ui.label(RichText::new(version).color(theme::TEXT_DIM));
            ui.add_space(theme::SPACE_SM);
            // Status line: last launch when idle, progress while starting.
            let width = theme::STATUS_WIDTH.min(ui.available_width());
            ui.allocate_ui_with_layout(
                egui::vec2(width, theme::STATUS_HEIGHT),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_min_size(egui::vec2(width, theme::STATUS_HEIGHT));
                    if status == RunStatus::Idle {
                        let played = match instance.last_played {
                            Some(ts) => {
                                crate::tr!(
                                    "Последний запуск: {}",
                                    "Last played: {}",
                                    widgets::format_when(ts)
                                )
                            }
                            None => {
                                crate::core::i18n::t("Ещё не запускалась", "Never played").into()
                            }
                        };
                        ui.label(
                            RichText::new(played)
                                .color(theme::TEXT_FAINT)
                                .size(theme::FONT_SMALL),
                        );
                    } else {
                        progress(ui, &status, app.state(&id).speed);
                    }
                },
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            let play = Some(widgets::Icon::Play);
            match &status {
                RunStatus::Idle => {
                    if widgets::big_button(
                        ui,
                        play,
                        crate::core::i18n::t("Играть", "Play"),
                        theme::ACCENT,
                        theme::ON_ACCENT,
                        true,
                    )
                    .clicked()
                    {
                        app.launch(&id);
                    }
                }
                RunStatus::Preparing { .. } => {
                    let cancelling = app.state(&id).kill_requested;
                    let label = if cancelling {
                        crate::core::i18n::t("Отмена…", "Cancelling…")
                    } else {
                        crate::core::i18n::t("Отменить", "Cancel")
                    };
                    if widgets::big_button(
                        ui,
                        None,
                        label,
                        theme::CARD_HOVER,
                        theme::TEXT,
                        !cancelling,
                    )
                    .on_hover_text(crate::core::i18n::t(
                        "Остановить подготовку к запуску",
                        "Stop preparing the launch",
                    ))
                    .clicked()
                    {
                        app.kill(&id);
                    }
                }
                RunStatus::Running => {
                    if widgets::big_button(
                        ui,
                        None,
                        crate::core::i18n::t("Остановить", "Stop"),
                        theme::DANGER,
                        theme::TEXT,
                        true,
                    )
                    .on_hover_text(crate::core::i18n::t(
                        "Принудительно закрыть игру",
                        "Force close the game",
                    ))
                    .clicked()
                    {
                        app.kill(&id);
                    }
                }
            }
            if widgets::icon_button(ui, widgets::Icon::Folder)
                .on_hover_text(crate::core::i18n::t(
                    "Открыть папку сборки",
                    "Open the instance folder",
                ))
                .clicked()
            {
                let dir = app.paths.instance_dir(&id);
                app.send(crate::core::tasks::Command::OpenPath(dir));
            }
        });
    });

    if let Some(err) = last_error {
        widgets::error_block(ui, &err, false);
        let (diagnosing, has_crash) = {
            let state = app.state(&id);
            (state.diagnosing, state.crash.is_some())
        };
        if diagnosing {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(
                    RichText::new(crate::core::i18n::t(
                        "Разбираюсь, почему игра вылетела…",
                        "Working out why the game crashed…",
                    ))
                    .color(theme::TEXT_DIM),
                );
            });
        } else if has_crash
            && widgets::primary_button(
                ui,
                crate::core::i18n::t("Почему вылетело?", "Why did it crash?"),
                true,
            )
            .clicked()
        {
            app.dialog = Some(super::dialogs::Dialog::crash(id.clone()));
        }
        ui.add_space(theme::SPACE_SM);
    }

    let mod_count = app.state(&id).mods.list.ready().map(Vec::len);
    tabs(app, ui, instance.loader.supports_mods(), mod_count);
    ui.add_space(theme::SPACE_SM);

    match app.tab {
        Tab::Mods => mods_tab::show(app, ui, &id),
        Tab::Browse => browse_tab::show(app, ui, &id),
        Tab::Settings => instance_settings::show(app, ui, &id),
        Tab::Logs => logs_tab::show(app, ui, &id),
    }
}

fn progress(ui: &mut Ui, status: &RunStatus, speed: Option<f64>) {
    match status {
        RunStatus::Preparing { stage, done, total } => {
            let fraction = if *total > 0 {
                *done as f32 / *total as f32
            } else {
                0.0
            };
            let text = if *total > 1 {
                let mut text = crate::tr!(
                    "{stage}: {done} из {total} МБ",
                    "{stage}: {done} of {total} MB"
                );
                if let Some(speed) = speed.filter(|s| *s > 0.0) {
                    let left = (total.saturating_sub(*done)) as f64 / speed;
                    text.push_str(&crate::tr!(
                        " · {} МБ/с · осталось {}",
                        " · {} MB/s · {} left",
                        format!("{speed:.1}").replace('.', crate::core::i18n::t(",", ".")),
                        format_eta(left)
                    ));
                }
                text
            } else {
                format!("{stage}…")
            };
            ui.add(
                egui::ProgressBar::new(fraction)
                    .desired_height(theme::PROGRESS_HEIGHT)
                    .fill(theme::ACCENT)
                    .animate(*total <= 1),
            );
            ui.label(
                RichText::new(text)
                    .color(theme::TEXT_DIM)
                    .size(theme::FONT_SMALL),
            );
        }
        RunStatus::Running => {
            ui.label(
                RichText::new(crate::core::i18n::t("● Игра запущена", "● Game running"))
                    .color(theme::ACCENT),
            );
        }
        RunStatus::Idle => {}
    }
}

/// "~40 сек", "~7 мин", "~1 ч 5 мин".
fn format_eta(secs: f64) -> String {
    let secs = secs.max(1.0).round() as u64;
    match secs {
        0..=59 => crate::tr!("~{secs} сек", "~{secs} s"),
        60..=3599 => crate::tr!("~{} мин", "~{} min", secs.div_ceil(60)),
        _ => crate::tr!(
            "~{} ч {} мин",
            "~{} h {} min",
            secs / 3600,
            (secs % 3600) / 60
        ),
    }
}

fn tabs(app: &mut App, ui: &mut Ui, mods: bool, mod_count: Option<usize>) {
    let mut items = Vec::new();
    if mods {
        items.push((
            Tab::Mods,
            crate::core::i18n::t("Моды", "Mods"),
            mod_count.filter(|n| *n > 0),
        ));
        items.push((Tab::Browse, crate::core::i18n::t("Каталог", "Browse"), None));
    }
    items.push((
        Tab::Settings,
        crate::core::i18n::t("Настройки сборки", "Instance settings"),
        None,
    ));
    items.push((Tab::Logs, crate::core::i18n::t("Логи", "Logs"), None));
    if !items.iter().any(|(t, _, _)| *t == app.tab) {
        app.tab = Tab::Logs;
    }
    widgets::tab_bar(ui, &items, &mut app.tab, f32::from(theme::PANEL_MARGIN + 8));
}
