//! Right side: instance header, play button, progress and tabs.

use eframe::egui::{self, Align, Layout, RichText, Ui};

use super::{browse_tab, instance_settings, logs_tab, mods_tab, sidebar, theme, widgets};
use crate::app::{App, RunStatus, Tab};

pub fn show(app: &mut App, ui: &mut Ui) {
    let Some(instance) = app.selected_instance().cloned() else {
        widgets::empty_state(
            ui,
            "Добро пожаловать в B1 Launcher",
            "Создайте сборку кнопкой «+ Новая сборка» слева",
        );
        return;
    };
    let id = instance.id.clone();
    let (status, last_error) = {
        let state = app.state(&id);
        (state.status.clone(), state.last_error.clone())
    };

    // Header: name and badges on the left, play button on the right.
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(
                RichText::new(&instance.name)
                    .font(theme::heading(theme::FONT_TITLE))
                    .color(theme::TEXT),
            );
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::SPACE_XS;
                widgets::badge(
                    ui,
                    format!("Minecraft {}", instance.mc_version),
                    theme::TEXT_DIM,
                );
                let loader = match &instance.loader_version {
                    Some(v) => format!("{} {v}", instance.loader.label()),
                    None => instance.loader.label().to_string(),
                };
                widgets::badge(ui, loader, sidebar::loader_color(instance.loader));
            });
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            match &status {
                RunStatus::Idle => {
                    if widgets::big_button(ui, "Играть", theme::ACCENT, theme::ON_ACCENT, true)
                        .clicked()
                    {
                        app.launch(&id);
                    }
                }
                RunStatus::Preparing { .. } => {
                    widgets::big_button(ui, "Запуск…", theme::ACCENT, theme::ON_ACCENT, false);
                }
                RunStatus::Running => {
                    if widgets::big_button(ui, "Остановить", theme::DANGER, theme::TEXT, true)
                        .on_hover_text("Принудительно закрыть игру")
                        .clicked()
                    {
                        app.kill(&id);
                    }
                }
            }
            if widgets::button(ui, "Открыть папку")
                .on_hover_text("Открыть папку сборки")
                .clicked()
            {
                let dir = app.paths.instance_dir(&id);
                app.send(crate::core::tasks::Command::OpenPath(dir));
            }
        });
    });

    ui.add_space(theme::SPACE);
    let speed = app.state(&id).speed;
    progress(ui, &status, speed);
    if let Some(err) = last_error {
        ui.add_space(theme::SPACE_SM);
        widgets::error_block(ui, &err, false);
    }
    ui.add_space(theme::SPACE);

    tabs(app, ui, instance.loader.supports_mods());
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
                let mut text = format!("{stage}: {done} из {total} МБ");
                if let Some(speed) = speed.filter(|s| *s > 0.0) {
                    let left = (total.saturating_sub(*done)) as f64 / speed;
                    text.push_str(&format!(
                        " · {} МБ/с · осталось {}",
                        format!("{speed:.1}").replace('.', ","),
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
            ui.label(RichText::new("● Игра запущена").color(theme::ACCENT));
        }
        RunStatus::Idle => {}
    }
}

/// "~40 сек", "~7 мин", "~1 ч 5 мин".
fn format_eta(secs: f64) -> String {
    let secs = secs.max(1.0).round() as u64;
    match secs {
        0..=59 => format!("~{secs} сек"),
        60..=3599 => format!("~{} мин", secs.div_ceil(60)),
        _ => format!("~{} ч {} мин", secs / 3600, (secs % 3600) / 60),
    }
}

fn tabs(app: &mut App, ui: &mut Ui, mods: bool) {
    let mut items = Vec::new();
    if mods {
        items.push((Tab::Mods, "Моды"));
        items.push((Tab::Browse, "Каталог"));
    }
    items.push((Tab::Settings, "Настройки сборки"));
    items.push((Tab::Logs, "Логи"));
    if !items.iter().any(|(t, _)| *t == app.tab) {
        app.tab = Tab::Logs;
    }
    ui.horizontal(|ui| {
        for (tab, label) in items {
            let selected = app.tab == tab;
            let text = if selected {
                RichText::new(label).color(theme::TEXT).strong()
            } else {
                RichText::new(label).color(theme::TEXT_DIM)
            };
            let response = ui.add(egui::Button::new(text).frame(false));
            if selected {
                let r = response.rect;
                ui.painter().hline(
                    r.x_range(),
                    r.bottom() + theme::SPACE_XS,
                    egui::Stroke::new(theme::STROKE_THICK, theme::ACCENT),
                );
            }
            if response.clicked() {
                app.tab = tab;
            }
            ui.add_space(theme::SPACE_SM);
        }
    });
    ui.separator();
}
