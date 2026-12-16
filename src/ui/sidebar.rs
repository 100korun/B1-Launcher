//! Left column: instance list, "new instance", nickname and settings.

use eframe::egui::{self, Align, CornerRadius, Layout, RichText, Sense, Stroke, Ui};

use super::dialogs::Dialog;
use super::{theme, widgets};
use crate::app::{App, LauncherUpdate, RunStatus};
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
    });
    ui.add_space(theme::SPACE_SM);
    full_width_separator(ui);
    ui.add_space(theme::SPACE);
    update_banner(app, ui);

    ui.horizontal(|ui| {
        widgets::caption(ui, crate::core::i18n::t("Сборки", "Instances"));
        widgets::right_row(ui, |ui| {
            if widgets::ghost_icon_button(ui, widgets::Icon::Plus)
                .on_hover_text(crate::core::i18n::t("Новая сборка", "New instance"))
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
                .on_hover_text(crate::core::i18n::t(
                    "Импорт сборки Modrinth (.mrpack)",
                    "Import a Modrinth instance (.mrpack)",
                ))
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
                crate::tr!(
                    "{stage}: {done} из {total} МБ",
                    "{stage}: {done} of {total} MB"
                )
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
        ui.label(
            RichText::new(crate::core::i18n::t("Сборок пока нет", "No instances yet"))
                .color(theme::TEXT_FAINT),
        );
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
        let pad_x = theme::SPACE + 2.0;
        let is_renaming = matches!(renaming.as_ref(), Some((rid, _)) if *rid == inst.id);
        let subtitle = match inst.loader {
            Loader::Vanilla => inst.mc_version.clone(),
            loader => format!("{} · {}", inst.mc_version, loader.label()),
        };
        // Two lines, centred as a block in the row.
        let name_h = theme::FONT_ROW + 4.0;
        let sub_h = theme::FONT_SMALL + 3.0;
        let top = rect.center().y - (name_h + sub_h) / 2.0;
        let text_width = rect.width() - pad_x * 2.0 - theme::SPACE;
        if let Some((_, buf)) = renaming.as_mut().filter(|_| is_renaming) {
            // The field takes the whole row (the subtitle is hidden meanwhile).
            let edit_rect = egui::Rect::from_center_size(
                rect.center(),
                egui::vec2(rect.width() - theme::SPACE, theme::BUTTON_HEIGHT),
            );
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(edit_rect));
            let r = child.add(
                egui::TextEdit::singleline(buf)
                    .desired_width(edit_rect.width())
                    .align(egui::Align2::LEFT_CENTER)
                    .min_size(edit_rect.size())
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
        } else {
            let name = widgets::elided_galley(
                ui,
                &inst.name,
                theme::heading(theme::FONT_ROW),
                theme::TEXT,
                text_width,
            );
            ui.painter()
                .galley(egui::pos2(rect.left() + pad_x, top), name, theme::TEXT);
        }
        if !is_renaming {
            let sub = widgets::elided_galley(
                ui,
                &subtitle,
                theme::body(theme::FONT_SMALL),
                theme::TEXT_DIM,
                text_width,
            );
            ui.painter().galley(
                egui::pos2(rect.left() + pad_x, top + name_h + 1.0),
                sub,
                theme::TEXT_DIM,
            );
        }
        if running || preparing {
            let color = if running {
                theme::ACCENT
            } else {
                theme::WARNING
            };
            ui.painter().circle_filled(
                egui::pos2(rect.right() - pad_x, rect.center().y),
                theme::SPACE_XS,
                color,
            );
        }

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
            if ui
                .button(crate::core::i18n::t("Переименовать", "Rename"))
                .clicked()
            {
                start_rename = Some((inst.id.clone(), inst.name.clone()));
                ui.close();
            }
            if ui
                .button(crate::core::i18n::t("Открыть папку", "Open folder"))
                .clicked()
            {
                open_dir = Some(inst.id.clone());
                ui.close();
            }
            ui.separator();
            let delete = egui::Button::new(
                RichText::new(crate::core::i18n::t("Удалить…", "Delete…")).color(theme::DANGER),
            );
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
        LauncherUpdate::Available(v) => (
            crate::tr!("Доступна версия {v}", "Version {v} is available"),
            Some(crate::core::i18n::t("Обновить", "Update")),
        ),
        LauncherUpdate::Installing(v) => (crate::tr!("Устанавливаю {v}…", "Installing {v}…"), None),
        LauncherUpdate::Installed(v) => (
            crate::tr!("Установлена {v}", "{v} installed"),
            Some(crate::core::i18n::t("Перезапустить", "Restart")),
        ),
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
    let row = ui.horizontal(|ui| {
        widgets::avatar(ui, name.as_deref(), theme::AVATAR);

        let title = name
            .clone()
            .unwrap_or_else(|| crate::core::i18n::t("Добавить ник", "Add nickname").into());
        ui.add(
            egui::Label::new(
                RichText::new(title)
                    .font(theme::heading(theme::FONT_ROW))
                    .color(theme::TEXT),
            )
            .truncate()
            .selectable(false),
        );

        widgets::right_row(ui, |ui| {
            if widgets::gear_button(ui)
                .on_hover_text(crate::core::i18n::t(
                    "Настройки лаунчера",
                    "Launcher settings",
                ))
                .clicked()
            {
                app.dialog = Some(Dialog::settings(app));
            }
            let switch = widgets::ghost_icon_button(ui, widgets::Icon::UpDown)
                .on_hover_text(crate::core::i18n::t("Сменить ник", "Switch nickname"));
            let mut choose = None;
            let mut manage = false;
            egui::Popup::menu(&switch).gap(theme::SPACE_XS).show(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (i, acc) in app.config.accounts.iter().enumerate() {
                    let selected = app.config.selected_account == Some(i);
                    let row = widgets::menu_row(
                        ui,
                        |ui| widgets::avatar(ui, Some(acc.name()), theme::AVATAR_SM),
                        acc.name(),
                        selected,
                    );
                    if row.clicked() {
                        choose = Some(i);
                    }
                }
                if !app.config.accounts.is_empty() {
                    ui.separator();
                }
                let manage_row = widgets::menu_row(
                    ui,
                    |ui| {
                        let (r, _) = ui.allocate_exact_size(
                            egui::Vec2::splat(theme::AVATAR_SM),
                            Sense::hover(),
                        );
                        let icon = egui::Rect::from_center_size(
                            r.center(),
                            egui::Vec2::splat(theme::ICON_GLYPH),
                        );
                        widgets::paint_icon(
                            ui.painter(),
                            icon,
                            widgets::Icon::Plus,
                            theme::TEXT_DIM,
                        );
                    },
                    crate::core::i18n::t("Управление никами…", "Manage nicknames…"),
                    false,
                );
                if manage_row.clicked() {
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
