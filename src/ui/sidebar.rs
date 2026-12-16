//! Left column: instance list, "new instance", nickname and settings.

use eframe::egui::{self, Align, CornerRadius, Layout, RichText, Sense, Stroke, Ui};

use super::dialogs::Dialog;
use super::{theme, widgets};
use crate::app::{App, LauncherUpdate, RunStatus, Tab};
use crate::core::instance::Loader;

pub fn show(app: &mut App, ui: &mut Ui) {
    // Brand row: logo, name and the background shortcut.
    ui.horizontal(|ui| {
        widgets::logo(ui, theme::LOGO);
        ui.label(
            RichText::new("B1 Launcher")
                .font(theme::heading(theme::FONT_BRAND))
                .color(theme::TEXT),
        );
        widgets::right_row(ui, |ui| {
            let bg = widgets::icon_text_button(
                ui,
                widgets::Icon::Image,
                "Фон",
                theme::HOVER_OVERLAY,
                theme::TEXT,
                Stroke::new(theme::STROKE, theme::BORDER_STRONG),
                theme::ICON_GHOST + theme::SPACE_XS,
            );
            if bg.on_hover_text("Фон и оформление").clicked() {
                app.tab = Tab::Appearance;
            }
        });
    });
    ui.add_space(theme::SPACE_SM);
    full_width_separator(ui);
    ui.add_space(theme::SPACE);
    update_banner(app, ui);

    ui.horizontal(|ui| {
        widgets::caption(ui, "Сборки");
        widgets::right_row(ui, |ui| {
            if widgets::ghost_icon_button(ui, widgets::Icon::Plus)
                .on_hover_text("Новая сборка")
                .clicked()
            {
                app.dialog = Some(Dialog::new_instance(app));
            }
            let importing = app.importing.is_some();
            let import = ui.add_enabled_ui(!importing, |ui| {
                widgets::ghost_icon_button(ui, widgets::Icon::Import)
            });
            if import
                .inner
                .on_hover_text("Импорт сборки Modrinth (.mrpack)")
                .clicked()
            {
                app.import_mrpack();
            }
        });
    });
    if let Some((stage, done, total)) = app.importing.clone() {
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
    ui.add_space(theme::SPACE_XS);

    let bottom_height = theme::AVATAR + theme::SPACE_XL + theme::SPACE;
    let list_height = (ui.available_height() - bottom_height).max(theme::ROW_HEIGHT);
    egui::ScrollArea::vertical()
        .max_height(list_height)
        .auto_shrink([false, false])
        .show(ui, |ui| instance_list(app, ui));

    ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
        account_bar(app, ui);
    });
}

/// A separator that reaches the sidebar edges through the panel margin.
fn full_width_separator(ui: &mut Ui) {
    let y = ui.cursor().top();
    let margin = f32::from(theme::PANEL_MARGIN);
    let x = (ui.max_rect().left() - margin)..=(ui.max_rect().right() + margin);
    ui.painter()
        .hline(x, y, Stroke::new(theme::STROKE, theme::BORDER));
    ui.add_space(theme::STROKE);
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

        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), theme::INSTANCE_ROW_HEIGHT),
            Sense::click(),
        );
        let fill = if is_selected {
            theme::SELECTED_OVERLAY
        } else if response.hovered() {
            theme::HOVER_OVERLAY
        } else {
            egui::Color32::TRANSPARENT
        };
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme::RADIUS), fill);
        let inner = rect.shrink2(egui::vec2(theme::SPACE + 2.0, theme::SPACE_SM - 1.0));
        let mut row = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(inner)
                .layout(Layout::top_down(Align::Min)),
        );
        row.spacing_mut().item_spacing.y = 1.0;
        row.horizontal(|ui| {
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
                    let name = RichText::new(&inst.name)
                        .font(theme::heading(theme::FONT_ROW))
                        .color(theme::TEXT);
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
                    let (dot, _) = ui.allocate_exact_size(
                        egui::vec2(theme::SPACE_SM, theme::SPACE_SM),
                        Sense::hover(),
                    );
                    ui.painter()
                        .circle_filled(dot.center(), theme::SPACE_XS, color);
                });
            }
        });
        let subtitle = match inst.loader {
            Loader::Vanilla => inst.mc_version.clone(),
            loader => format!("{} · {}", inst.mc_version, loader.label()),
        };
        row.add(
            egui::Label::new(
                RichText::new(subtitle)
                    .color(theme::TEXT_DIM)
                    .size(theme::FONT_SMALL),
            )
            .truncate()
            .selectable(false),
        );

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

fn account_bar(app: &mut App, ui: &mut Ui) {
    let name = app.config.selected_account().map(|a| a.name().to_string());
    let kind = app
        .config
        .selected_account()
        .map(|a| a.kind_label().to_string());
    let row = ui.horizontal(|ui| {
        // Avatar tile with the first letter.
        let (tile, _) = ui.allocate_exact_size(egui::Vec2::splat(theme::AVATAR), Sense::hover());
        ui.painter()
            .rect_filled(tile, CornerRadius::same(theme::RADIUS), theme::CARD_HOVER);
        let letter = name
            .as_deref()
            .and_then(|n| n.chars().next())
            .map(|c| c.to_uppercase().to_string())
            .unwrap_or_else(|| "?".into());
        ui.painter().text(
            tile.center(),
            egui::Align2::CENTER_CENTER,
            letter,
            theme::heading(theme::FONT_BODY),
            theme::TEXT,
        );

        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let title = name.clone().unwrap_or_else(|| "Добавить ник".into());
            ui.label(
                RichText::new(title)
                    .font(theme::heading(theme::FONT_ROW))
                    .color(theme::TEXT),
            );
            ui.label(
                RichText::new(kind.clone().unwrap_or_else(|| "Нет аккаунта".into()))
                    .color(theme::TEXT_DIM)
                    .size(theme::FONT_SMALL),
            );
        });

        widgets::right_row(ui, |ui| {
            if widgets::gear_button(ui)
                .on_hover_text("Настройки лаунчера")
                .clicked()
            {
                app.dialog = Some(Dialog::settings(app));
            }
            let switch =
                widgets::ghost_icon_button(ui, widgets::Icon::UpDown).on_hover_text("Сменить ник");
            let mut choose = None;
            let mut manage = false;
            egui::Popup::menu(&switch).show(|ui| {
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
            if manage || (switch.clicked() && app.config.accounts.is_empty()) {
                app.dialog = Some(Dialog::accounts());
            }
        });
    });
    // Bottom-up layout: draw the rule above the row explicitly.
    let y = row.response.rect.top() - theme::SPACE;
    let margin = f32::from(theme::PANEL_MARGIN);
    let max = ui.max_rect();
    ui.painter().hline(
        (max.left() - margin)..=(max.right() + margin),
        y,
        Stroke::new(theme::STROKE, theme::BORDER),
    );
    ui.add_space(theme::SPACE * 2.0);
}
