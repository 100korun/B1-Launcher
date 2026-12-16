//! Right side: instance header, play button, progress and tabs.

use eframe::egui::{self, Align, Layout, RichText, Ui};

use super::{browse_tab, instance_settings, logs_tab, mods_tab, theme, widgets};
use crate::app::{App, RunStatus, Tab};

pub fn show(app: &mut App, ui: &mut Ui) {
    let Some(instance) = app.selected_instance().cloned() else {
        if app.tab == Tab::Appearance {
            ui.label(
                RichText::new("Фон и оформление")
                    .font(theme::heading(theme::FONT_TITLE))
                    .color(theme::TEXT),
            );
            ui.add_space(theme::SPACE_LG);
            super::background::page(app, ui);
            return;
        }
        widgets::empty_state(
            ui,
            "Добро пожаловать в B1 Launcher",
            "Создайте сборку кнопкой «+» слева",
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
            let played = match instance.last_played {
                Some(ts) => format!("Последний запуск: {}", widgets::format_when(ts)),
                None => "Ещё не запускалась".into(),
            };
            ui.label(
                RichText::new(played)
                    .color(theme::TEXT_FAINT)
                    .size(theme::FONT_SMALL),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            let play = Some(widgets::Icon::Play);
            match &status {
                RunStatus::Idle => {
                    if widgets::big_button(
                        ui,
                        play,
                        "Играть",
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
                    widgets::big_button(
                        ui,
                        None,
                        "Запуск…",
                        theme::ACCENT,
                        theme::ON_ACCENT,
                        false,
                    );
                }
                RunStatus::Running => {
                    if widgets::big_button(ui, None, "Остановить", theme::DANGER, theme::TEXT, true)
                        .on_hover_text("Принудительно закрыть игру")
                        .clicked()
                    {
                        app.kill(&id);
                    }
                }
            }
            if widgets::icon_button(ui, widgets::Icon::Folder)
                .on_hover_text("Открыть папку сборки")
                .clicked()
            {
                let dir = app.paths.instance_dir(&id);
                app.send(crate::core::tasks::Command::OpenPath(dir));
            }
        });
    });

    // Fixed-height status slot, so starting a game does not shift the tabs.
    let speed = app.state(&id).speed;
    let width = ui.available_width();
    ui.allocate_ui_with_layout(
        egui::vec2(width, theme::STATUS_HEIGHT),
        Layout::top_down(Align::Min),
        |ui| {
            ui.set_min_size(egui::vec2(width, theme::STATUS_HEIGHT));
            ui.add_space(theme::SPACE_SM);
            progress(ui, &status, speed);
        },
    );
    if let Some(err) = last_error {
        ui.add_space(theme::SPACE_SM);
        widgets::error_block(ui, &err, false);
    }
    ui.add_space(theme::SPACE);

    let mod_count = app.state(&id).mods.list.ready().map(Vec::len);
    tabs(app, ui, instance.loader.supports_mods(), mod_count);
    ui.add_space(theme::SPACE_SM);

    match app.tab {
        Tab::Mods => mods_tab::show(app, ui, &id),
        Tab::Browse => browse_tab::show(app, ui, &id),
        Tab::Settings => instance_settings::show(app, ui, &id),
        Tab::Logs => logs_tab::show(app, ui, &id),
        Tab::Appearance => super::background::page(app, ui),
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

fn tabs(app: &mut App, ui: &mut Ui, mods: bool, mod_count: Option<usize>) {
    let mut items = Vec::new();
    if mods {
        items.push((Tab::Mods, "Моды"));
        items.push((Tab::Browse, "Каталог"));
    }
    items.push((Tab::Settings, "Настройки сборки"));
    items.push((Tab::Logs, "Логи"));
    items.push((Tab::Appearance, "Фон и оформление"));
    if !items.iter().any(|(t, _)| *t == app.tab) {
        app.tab = Tab::Logs;
    }
    let mut underline = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::SPACE_LG;
        for (tab, label) in items {
            let selected = app.tab == tab;
            let text = if selected {
                RichText::new(label)
                    .font(theme::heading(theme::FONT_BODY))
                    .color(theme::TEXT)
            } else {
                RichText::new(label).color(theme::TEXT_DIM)
            };
            let scope = ui.scope(|ui| {
                ui.spacing_mut().item_spacing.x = theme::SPACE_XS + 2.0;
                let r = ui.add(egui::Button::new(text).frame(false));
                if tab == Tab::Mods
                    && let Some(n) = mod_count.filter(|n| *n > 0)
                {
                    widgets::count_badge(ui, n);
                }
                r
            });
            let badge_click = scope.response.interact(egui::Sense::click());
            let response = scope.inner.union(badge_click);
            if selected {
                underline = Some(response.rect.x_range());
            }
            if response.clicked() {
                app.tab = tab;
            }
        }
    });
    // Full-width rule under the tabs, with the active tab's accent on it.
    let y = ui.cursor().top() + theme::SPACE_XS;
    let margin = f32::from(theme::PANEL_MARGIN + 8);
    let rect = ui.max_rect();
    ui.painter().hline(
        (rect.left() - margin)..=(rect.right() + margin),
        y,
        egui::Stroke::new(theme::STROKE, theme::BORDER),
    );
    if let Some(x) = underline {
        ui.painter().hline(
            x,
            y - theme::STROKE_THICK / 2.0,
            egui::Stroke::new(theme::STROKE_THICK, theme::ACCENT),
        );
    }
    ui.add_space(theme::SPACE_XS + theme::STROKE);
}
