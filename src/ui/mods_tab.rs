//! Installed mods: list, enable/disable, delete, updates.

use eframe::egui::{self, Align, Layout, RichText, Ui};

use super::dialogs::Dialog;
use super::{theme, widgets};
use crate::app::{App, LoadState, RunStatus, Tab};
use crate::core::mods::manage::InstalledMod;
use crate::core::mods::updates::ModUpdate;
use crate::core::tasks::Command;

pub fn show(app: &mut App, ui: &mut Ui, id: &str) {
    app.ensure_mods(id);
    let locked = app.state(id).status != RunStatus::Idle;

    toolbar(app, ui, id, locked);
    ui.add_space(theme::SPACE_SM);

    if locked {
        ui.label(
            RichText::new("Пока игра запущена, моды нельзя менять")
                .color(theme::WARNING)
                .size(theme::FONT_SMALL),
        );
    }
    if let Some(warning) = app.state(id).mods.warning.clone() {
        ui.label(
            RichText::new(warning)
                .color(theme::WARNING)
                .size(theme::FONT_SMALL),
        );
    }

    let mods_state = &app.state(id).mods;
    let list = match &mods_state.list {
        LoadState::Ready(list) => list.clone(),
        LoadState::Failed(err) => {
            let err = err.clone();
            if widgets::error_block(ui, &format!("Не удалось прочитать моды: {err}"), true)
            {
                app.reload_mods(id);
            }
            return;
        }
        _ => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("Читаю папку mods…").color(theme::TEXT_DIM));
            });
            return;
        }
    };
    if list.is_empty() {
        widgets::empty_state(
            ui,
            "Модов пока нет",
            "Найдите и установите моды во вкладке «Каталог»",
        );
        ui.vertical_centered(|ui| {
            if widgets::primary_button(ui, "Открыть каталог", true).clicked() {
                app.tab = Tab::Browse;
            }
        });
        return;
    }

    let updates: Vec<ModUpdate> = app
        .state(id)
        .mods
        .updates
        .ready()
        .cloned()
        .unwrap_or_default();
    let filter = app.state(id).mods.filter.to_lowercase();
    let busy = app.state(id).mods.busy || app.state(id).mods.updating;

    let mut action = None;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for m in list.iter().filter(|m| {
                filter.is_empty()
                    || m.title().to_lowercase().contains(&filter)
                    || m.local.file_name.to_lowercase().contains(&filter)
            }) {
                let update = updates.iter().find(|u| u.path == m.local.path);
                if let Some(a) = mod_row(ui, m, update, locked || busy) {
                    action = Some(a);
                }
                ui.add_space(theme::SPACE_XS);
            }
        });

    match action {
        Some(Action::Toggle(m, enabled)) => app.set_mod_enabled(id, m.local.path.clone(), enabled),
        Some(Action::Delete(m)) => {
            app.dialog = Some(Dialog::ConfirmDeleteMod {
                instance_id: id.to_string(),
                path: m.local.path.clone(),
                title: m.title(),
            });
        }
        Some(Action::Update(u)) => app.apply_updates(id, vec![*u]),
        None => {}
    }
}

enum Action {
    Toggle(Box<InstalledMod>, bool),
    Delete(Box<InstalledMod>),
    Update(Box<ModUpdate>),
}

fn toolbar(app: &mut App, ui: &mut Ui, id: &str, locked: bool) {
    let (checking, updating, n_updates, has_list) = {
        let m = &app.state(id).mods;
        (
            m.updates.is_loading(),
            m.updating,
            m.updates.ready().map_or(0, Vec::len),
            m.list.ready().is_some_and(|l| !l.is_empty()),
        )
    };
    ui.horizontal(|ui| {
        let filter = &mut app.state(id).mods.filter;
        ui.add(
            egui::TextEdit::singleline(filter)
                .hint_text("Фильтр по названию")
                .desired_width(theme::DIALOG_WIDTH / 2.0),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::button(ui, "Открыть папку").clicked() {
                let dir = app.paths.instance_dir(id).join("mods");
                app.send(Command::OpenPath(dir));
            }
            if widgets::button(ui, "Обновить список").clicked() {
                app.reload_mods(id);
            }
            if updating {
                ui.spinner();
                ui.label(RichText::new("Обновляю…").color(theme::TEXT_DIM));
            } else if n_updates > 0 {
                let label = format!("Обновить все ({n_updates})");
                if widgets::primary_button(ui, &label, !locked).clicked() {
                    let list = app
                        .state(id)
                        .mods
                        .updates
                        .ready()
                        .cloned()
                        .unwrap_or_default();
                    app.apply_updates(id, list);
                }
            }
            if checking {
                ui.spinner();
            } else if ui
                .add_enabled(
                    has_list && !updating,
                    egui::Button::new("Проверить обновления")
                        .min_size(egui::vec2(0.0, theme::BUTTON_HEIGHT)),
                )
                .clicked()
            {
                app.check_updates(id);
            }
        });
    });
}

fn mod_row(
    ui: &mut Ui,
    m: &InstalledMod,
    update: Option<&ModUpdate>,
    disabled: bool,
) -> Option<Action> {
    let mut action = None;
    let title = m.title();
    let frame = theme::card_frame().inner_margin(egui::Margin::symmetric(
        theme::CARD_MARGIN,
        theme::CARD_MARGIN / 2 + 2,
    ));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let icon = m.project.as_ref().and_then(|p| p.icon_url.as_deref());
            widgets::mod_icon(ui, icon, &title, theme::ICON_SM + 8.0);
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    let color = if m.local.enabled {
                        theme::TEXT
                    } else {
                        theme::TEXT_FAINT
                    };
                    ui.label(RichText::new(&title).color(color).strong());
                    if let Some(v) = &m.version {
                        ui.label(
                            RichText::new(&v.version_number)
                                .color(theme::TEXT_DIM)
                                .size(theme::FONT_SMALL),
                        );
                    }
                    if m.project.is_none() {
                        widgets::badge(ui, "не с Modrinth", theme::TEXT_FAINT);
                    }
                });
                ui.label(
                    RichText::new(&m.local.file_name)
                        .color(theme::TEXT_FAINT)
                        .size(theme::FONT_SMALL),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !disabled,
                        egui::Button::new(RichText::new("Удалить").color(theme::DANGER))
                            .frame(false),
                    )
                    .clicked()
                {
                    action = Some(Action::Delete(Box::new(m.clone())));
                }
                let mut on = m.local.enabled;
                if widgets::toggle(ui, &mut on, !disabled)
                    .on_hover_text(if m.local.enabled {
                        "Выключить мод"
                    } else {
                        "Включить мод"
                    })
                    .changed()
                {
                    action = Some(Action::Toggle(Box::new(m.clone()), on));
                }
                if let Some(u) = update {
                    let label = format!("Обновить до {}", u.new_version);
                    let hint = match &u.current_version {
                        Some(cur) => format!("Сейчас установлена {cur}"),
                        None => "Скачать новую версию".to_string(),
                    };
                    if widgets::primary_button(ui, &label, !disabled)
                        .on_hover_text(hint)
                        .clicked()
                    {
                        action = Some(Action::Update(Box::new(u.clone())));
                    }
                }
            });
        });
    });
    action
}
