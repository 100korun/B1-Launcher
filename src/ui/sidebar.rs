//! Left column: instance list, "new instance", nickname and settings.

use eframe::egui::{self, Align, CornerRadius, Layout, RichText, Sense, Stroke, Ui};

use super::dialogs::Dialog;
use super::{theme, widgets};
use crate::app::{App, LauncherUpdate, RunStatus};
use crate::core::instance::Loader;

pub fn show(app: &mut App, ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("B1 Launcher")
                .font(theme::heading(theme::FONT_HEADING))
                .color(theme::TEXT),
        );
    });
    ui.add_space(theme::SPACE);
    update_banner(app, ui);

    ui.horizontal(|ui| {
        let width = ui.available_width();
        let new = egui::Button::new(
            RichText::new("+ Новая сборка")
                .color(theme::ON_ACCENT)
                .strong(),
        )
        .fill(theme::ACCENT)
        .stroke(Stroke::NONE)
        .min_size(egui::vec2(width, theme::BUTTON_HEIGHT));
        if ui.add(new).clicked() {
            app.dialog = Some(Dialog::new_instance(app));
        }
    });
    ui.add_space(theme::SPACE_XS);
    match app.importing.clone() {
        Some((stage, done, total)) => {
            ui.horizontal(|ui| {
                ui.spinner();
                let text = if total > 0 {
                    format!("{stage}: {done} из {total} МБ")
                } else {
                    format!("{stage}…")
                };
                ui.label(
                    RichText::new(text)
                        .color(theme::TEXT_DIM)
                        .size(theme::FONT_SMALL),
                );
            });
            if total > 0 {
                ui.add(
                    egui::ProgressBar::new(done as f32 / total as f32)
                        .desired_height(theme::PROGRESS_HEIGHT / 2.0)
                        .fill(theme::ACCENT),
                );
            }
        }
        None => {
            let width = ui.available_width();
            let import = egui::Button::new("Импорт .mrpack")
                .min_size(egui::vec2(width, theme::BUTTON_HEIGHT));
            if ui
                .add(import)
                .on_hover_text("Импортировать сборку Modrinth")
                .clicked()
            {
                app.import_mrpack();
            }
        }
    }
    ui.add_space(theme::SPACE_SM);
    widgets::caption(ui, "Сборки");
    ui.add_space(theme::SPACE_XS);

    let bottom_height = theme::BUTTON_HEIGHT * 2.0 + theme::SPACE_XL;
    let list_height = (ui.available_height() - bottom_height).max(theme::ROW_HEIGHT);
    egui::ScrollArea::vertical()
        .max_height(list_height)
        .auto_shrink([false, false])
        .show(ui, |ui| instance_list(app, ui));

    ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
        account_bar(app, ui);
    });
}

fn instance_list(app: &mut App, ui: &mut Ui) {
    if app.config.instances.is_empty() {
        ui.label(RichText::new("Сборок пока нет").color(theme::TEXT_FAINT));
        return;
    }
    let selected = app.config.selected_instance.clone();
    let mut clicked = None;
    let mut start_rename = None;
    let mut finish_rename = None;
    let mut open_dir = None;
    let mut delete_request = None;
    let mut renaming = app.renaming.take();
    for inst in &app.config.instances {
        let is_selected = selected.as_deref() == Some(inst.id.as_str());
        let status = app.states.get(&inst.id).map(|s| &s.status);
        let running = matches!(status, Some(RunStatus::Running));
        let preparing = matches!(status, Some(RunStatus::Preparing { .. }));

        let fill = if is_selected {
            theme::CARD_HOVER
        } else {
            theme::SIDEBAR_BG
        };
        let response = egui::Frame::new()
            .fill(fill)
            .corner_radius(CornerRadius::same(theme::RADIUS))
            .inner_margin(egui::Margin::symmetric(
                theme::CARD_MARGIN - 2,
                theme::CARD_MARGIN / 2 + 2,
            ))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    match renaming.as_mut() {
                        Some((rid, buf)) if *rid == inst.id => {
                            let r = ui.add(
                                egui::TextEdit::singleline(buf)
                                    .desired_width(ui.available_width())
                                    .char_limit(48),
                            );
                            if !r.has_focus() && !r.lost_focus() {
                                r.request_focus();
                            }
                            let (enter, esc) = ui.input(|i| {
                                (
                                    i.key_pressed(egui::Key::Enter),
                                    i.key_pressed(egui::Key::Escape),
                                )
                            });
                            if esc {
                                finish_rename = Some(None);
                            } else if enter || r.lost_focus() {
                                finish_rename = Some(Some(buf.clone()));
                            }
                        }
                        _ => {
                            let name = RichText::new(&inst.name).color(theme::TEXT).strong();
                            ui.add(egui::Label::new(name).truncate().selectable(false));
                        }
                    }
                    if running || preparing {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let color = if running {
                                theme::ACCENT
                            } else {
                                theme::WARNING
                            };
                            let (rect, _) = ui.allocate_exact_size(
                                egui::vec2(theme::SPACE_SM, theme::SPACE_SM),
                                Sense::hover(),
                            );
                            ui.painter()
                                .circle_filled(rect.center(), theme::SPACE_XS, color);
                        });
                    }
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = theme::SPACE_XS;
                    widgets::badge(ui, &inst.mc_version, theme::TEXT_DIM);
                    widgets::badge(ui, inst.loader.label(), loader_color(inst.loader));
                });
            })
            .response
            .interact(Sense::click());

        if is_selected {
            let rect = response.rect;
            let bar = egui::Rect::from_min_size(
                rect.left_top() + egui::vec2(0.0, theme::SPACE_SM),
                egui::vec2(
                    theme::SELECTION_BAR_WIDTH,
                    rect.height() - 2.0 * theme::SPACE_SM,
                ),
            );
            ui.painter()
                .rect_filled(bar, CornerRadius::same(theme::RADIUS_SM), theme::ACCENT);
        }
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.double_clicked() {
            start_rename = Some((inst.id.clone(), inst.name.clone()));
        } else if response.clicked() {
            clicked = Some(inst.id.clone());
        }
        response.context_menu(|ui| {
            if ui.button("Переименовать").clicked() {
                start_rename = Some((inst.id.clone(), inst.name.clone()));
                ui.close();
            }
            if ui.button("Открыть папку").clicked() {
                open_dir = Some(inst.id.clone());
                ui.close();
            }
            ui.separator();
            let delete = egui::Button::new(RichText::new("Удалить…").color(theme::DANGER));
            if ui.add(delete).clicked() {
                delete_request = Some((inst.id.clone(), inst.name.clone()));
                ui.close();
            }
        });
        ui.add_space(theme::SPACE_XS / 2.0);
    }
    match finish_rename {
        Some(Some(name)) => {
            if let Some((id, _)) = &renaming {
                app.rename_instance(id, &name);
            }
        }
        Some(None) => {}
        None => app.renaming = renaming,
    }
    if let Some(id) = open_dir {
        let dir = app.paths.instance_dir(&id);
        app.send(crate::core::tasks::Command::OpenPath(dir));
    }
    if let Some((id, name)) = delete_request {
        app.dialog = Some(super::dialogs::Dialog::ConfirmDelete { id, name });
    }
    if let Some(r) = start_rename {
        app.renaming = Some(r);
    }
    if let Some(id) = clicked {
        app.select_instance(&id);
    }
}

/// Shown when a newer launcher version exists.
fn update_banner(app: &mut App, ui: &mut Ui) {
    let (text, button) = match &app.launcher_update {
        LauncherUpdate::Available(v) => (format!("Доступна версия {v}"), Some("Обновить")),
        LauncherUpdate::Installing(v) => (format!("Устанавливаю {v}…"), None),
        LauncherUpdate::Installed(v) => (format!("Установлена {v}"), Some("Перезапустить")),
        _ => return,
    };
    let mut clicked = false;
    egui::Frame::new()
        .fill(theme::ACCENT_DIM)
        .stroke(Stroke::new(theme::STROKE, theme::ACCENT))
        .corner_radius(CornerRadius::same(theme::RADIUS))
        .inner_margin(egui::Margin::same(theme::CARD_MARGIN / 2 + 2))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(text)
                    .color(theme::TEXT)
                    .size(theme::FONT_SMALL),
            );
            match button {
                Some(label) => clicked = ui.small_button(label).clicked(),
                None => {
                    ui.spinner();
                }
            }
        });
    ui.add_space(theme::SPACE_SM);
    if clicked {
        match app.launcher_update {
            LauncherUpdate::Installed(_) => app.send(crate::core::tasks::Command::RestartLauncher),
            _ => app.apply_launcher_update(),
        }
    }
}

pub fn loader_color(loader: Loader) -> egui::Color32 {
    match loader {
        Loader::Vanilla => theme::BADGE_VANILLA,
        Loader::Fabric => theme::BADGE_FABRIC,
        Loader::Quilt => theme::BADGE_QUILT,
    }
}

fn account_bar(app: &mut App, ui: &mut Ui) {
    ui.horizontal(|ui| {
        if widgets::gear_button(ui)
            .on_hover_text("Настройки лаунчера")
            .clicked()
        {
            app.dialog = Some(Dialog::settings(app));
        }

        let selected_name = app
            .config
            .selected_account()
            .map(|a| a.name().to_string())
            .unwrap_or_else(|| "Добавить ник".into());
        let width = ui.available_width();
        let mut choose = None;
        let mut manage = false;
        egui::ComboBox::from_id_salt("account")
            .selected_text(RichText::new(selected_name).color(theme::TEXT))
            .width(width)
            .height(theme::COMBO_LIST_HEIGHT)
            .show_ui(ui, |ui| {
                for (i, acc) in app.config.accounts.iter().enumerate() {
                    let selected = app.config.selected_account == Some(i);
                    if ui.selectable_label(selected, acc.name()).clicked() {
                        choose = Some(i);
                    }
                }
                if !app.config.accounts.is_empty() {
                    ui.separator();
                }
                if ui.selectable_label(false, "Управление никами…").clicked() {
                    manage = true;
                }
            });
        if let Some(i) = choose {
            app.config.selected_account = Some(i);
            app.save_config();
        }
        if manage {
            app.dialog = Some(Dialog::accounts());
        }
    });
    ui.add_space(theme::SPACE_XS);
    widgets::caption(ui, "Игрок");
    ui.add_space(theme::SPACE_XS);
    ui.separator();
}
