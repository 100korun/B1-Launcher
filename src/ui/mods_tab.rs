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
            RichText::new(crate::core::i18n::t(
                "Пока игра запущена, моды нельзя менять",
                "Mods can't be changed while the game is running",
            ))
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
            if widgets::error_block(
                ui,
                &crate::tr!(
                    "Не удалось прочитать моды: {err}",
                    "Could not read mods: {err}"
                ),
                true,
            ) {
                app.reload_mods(id);
            }
            return;
        }
        _ => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(
                    RichText::new(crate::core::i18n::t(
                        "Читаю папку mods…",
                        "Reading the mods folder…",
                    ))
                    .color(theme::TEXT_DIM),
                );
            });
            return;
        }
    };
    if list.is_empty() {
        widgets::empty_state(
            ui,
            crate::core::i18n::t("Модов пока нет", "No mods yet"),
            crate::core::i18n::t(
                "Найдите и установите моды во вкладке «Каталог»",
                "Find and install mods in the \"Browse\" tab",
            ),
        );
        ui.vertical_centered(|ui| {
            if widgets::primary_button(
                ui,
                crate::core::i18n::t("Открыть каталог", "Browse mods"),
                true,
            )
            .clicked()
            {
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
    let busy = {
        let state = app.state(id);
        state.mods.busy || state.mods.updating || state.restoring
    };

    let mut action = None;
    let shown: Vec<&InstalledMod> = list
        .iter()
        .filter(|m| {
            filter.is_empty()
                || m.title().to_lowercase().contains(&filter)
                || m.local.file_name.to_lowercase().contains(&filter)
        })
        .collect();
    theme::table_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        table_header(ui);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for m in shown {
                    separator(ui);
                    let update = updates.iter().find(|u| u.path == m.local.path);
                    if let Some(a) = mod_row(ui, m, update, locked || busy) {
                        action = Some(a);
                    }
                }
            });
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
    let locked = locked || app.state(id).restoring;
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
        // Buttons first, from the right; the filter takes what is left, so
        // the buttons never cover it.
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::button(ui, crate::core::i18n::t("Открыть папку", "Open folder")).clicked()
            {
                let dir = app.paths.instance_dir(id).join("mods");
                app.send(Command::OpenPath(dir));
            }
            if widgets::button(ui, crate::core::i18n::t("История", "History"))
                .on_hover_text(crate::core::i18n::t(
                    "Снимки модов и их настроек: вернуть сборку как было",
                    "Snapshots of mods and their settings: roll the instance back",
                ))
                .clicked()
            {
                app.dialog = Some(Dialog::history(app, id));
            }
            if widgets::button(ui, crate::core::i18n::t("Обновить список", "Refresh list"))
                .clicked()
            {
                app.reload_mods(id);
            }
            if updating {
                ui.spinner();
                ui.label(
                    RichText::new(crate::core::i18n::t("Обновляю…", "Updating…"))
                        .color(theme::TEXT_DIM),
                );
            } else if n_updates > 0 {
                let label = crate::tr!("Обновить все ({n_updates})", "Update all ({n_updates})");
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
                    egui::Button::new(crate::core::i18n::t(
                        "Проверить обновления",
                        "Check for updates",
                    ))
                    .min_size(egui::vec2(0.0, theme::BUTTON_HEIGHT)),
                )
                .clicked()
            {
                app.check_updates(id);
            }
            let room = (ui.available_width() - theme::SPACE).max(theme::FILTER_MIN_WIDTH);
            let width = room.min(theme::FILTER_WIDTH);
            ui.add_space(room - width);
            let filter = &mut app.state(id).mods.filter;
            ui.add(
                egui::TextEdit::singleline(filter)
                    .hint_text(crate::core::i18n::t("Фильтр по названию", "Filter by name"))
                    .desired_width(width),
            );
        });
    });
}

/// Column positions shared by the header and every row, so they line up.
struct Columns {
    toggle: egui::Rect,
    /// Icon + title/file name.
    name: egui::Rect,
    version: egui::Rect,
    actions: egui::Rect,
}

fn columns(row: egui::Rect) -> Columns {
    let gap = theme::SPACE;
    let actions_left = row.right() - theme::ACTIONS_COLUMN;
    let version_left = actions_left - theme::VERSION_COLUMN;
    let name_left = row.left() + theme::TOGGLE_WIDTH + gap;
    let span = |l: f32, r: f32| egui::Rect::from_x_y_ranges(l..=r, row.y_range());
    Columns {
        toggle: span(row.left(), row.left() + theme::TOGGLE_WIDTH),
        name: span(name_left, (version_left - gap).max(name_left)),
        version: span(version_left, actions_left - gap),
        actions: span(actions_left, row.right()),
    }
}

fn child(ui: &mut Ui, rect: egui::Rect, layout: Layout) -> Ui {
    ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(layout))
}

fn table_header(ui: &mut Ui) {
    let (row, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), theme::TABLE_HEADER_HEIGHT),
        egui::Sense::hover(),
    );
    let cols = columns(row);
    let head = |ui: &Ui, x: f32, text: &str| {
        ui.painter().text(
            egui::pos2(x, row.center().y),
            egui::Align2::LEFT_CENTER,
            text,
            theme::body(theme::FONT_SMALL),
            theme::TEXT_FAINT,
        );
    };
    head(ui, cols.name.left(), crate::core::i18n::t("МОД", "MOD"));
    head(
        ui,
        cols.version.left(),
        crate::core::i18n::t("ВЕРСИЯ", "VERSION"),
    );
}

fn separator(ui: &mut Ui) {
    let rect = ui.max_rect();
    let y = ui.cursor().top();
    ui.painter().hline(
        rect.x_range(),
        y,
        egui::Stroke::new(theme::STROKE, theme::BORDER),
    );
    ui.add_space(theme::STROKE);
}

fn mod_row(
    ui: &mut Ui,
    m: &InstalledMod,
    update: Option<&ModUpdate>,
    disabled: bool,
) -> Option<Action> {
    let mut action = None;
    let title = m.title();
    let (row, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), theme::MOD_ROW_HEIGHT),
        egui::Sense::hover(),
    );
    let cols = columns(row);

    let mut toggle_ui = child(ui, cols.toggle, Layout::left_to_right(Align::Center));
    let mut on = m.local.enabled;
    if widgets::toggle(&mut toggle_ui, &mut on, !disabled)
        .on_hover_text(if m.local.enabled {
            crate::core::i18n::t("Выключить мод", "Disable mod")
        } else {
            crate::core::i18n::t("Включить мод", "Enable mod")
        })
        .changed()
    {
        action = Some(Action::Toggle(Box::new(m.clone()), on));
    }

    let mut name_ui = child(ui, cols.name, Layout::left_to_right(Align::Center));
    name_ui.spacing_mut().item_spacing.x = theme::SPACE_SM;
    let icon = m.project.as_ref().and_then(|p| p.icon_url.as_deref());
    widgets::mod_icon(&mut name_ui, icon, &title, theme::ICON_SM);
    name_ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.add_space((theme::MOD_ROW_HEIGHT - 2.0 * theme::LINE_HEIGHT) / 2.0);
        ui.horizontal(|ui| {
            let color = if m.local.enabled {
                theme::TEXT
            } else {
                theme::TEXT_FAINT
            };
            ui.add(
                egui::Label::new(
                    RichText::new(&title)
                        .font(theme::heading(theme::FONT_ROW))
                        .color(color),
                )
                .truncate(),
            );
            if m.project.is_none() {
                widgets::badge(
                    ui,
                    crate::core::i18n::t("не с Modrinth", "not from Modrinth"),
                    theme::TEXT_FAINT,
                );
            }
        });
        ui.add(
            egui::Label::new(
                RichText::new(&m.local.file_name)
                    .color(theme::TEXT_FAINT)
                    .size(theme::FONT_SMALL),
            )
            .truncate(),
        );
    });

    let mut version_ui = child(ui, cols.version, Layout::top_down(Align::Min));
    version_ui.spacing_mut().item_spacing.y = 1.0;
    let lines = if update.is_some() { 2.0 } else { 1.0 };
    version_ui.add_space((theme::MOD_ROW_HEIGHT - lines * theme::LINE_HEIGHT) / 2.0);
    let version = m
        .version
        .as_ref()
        .map_or("—", |v| v.version_number.as_str());
    version_ui.add(egui::Label::new(RichText::new(version).color(theme::TEXT_DIM)).truncate());
    if let Some(u) = update {
        version_ui.add(
            egui::Label::new(
                RichText::new(format!("→ {}", u.new_version))
                    .color(theme::ACCENT)
                    .size(theme::FONT_SMALL),
            )
            .truncate(),
        );
    }

    let mut actions_ui = child(ui, cols.actions, Layout::right_to_left(Align::Center));
    if widgets::danger_ghost_button(
        &mut actions_ui,
        crate::core::i18n::t("Удалить", "Delete"),
        !disabled,
    )
    .clicked()
    {
        action = Some(Action::Delete(Box::new(m.clone())));
    }
    if let Some(u) = update {
        let hint = match &u.current_version {
            Some(cur) => crate::tr!("Сейчас установлена {cur}", "Currently installed: {cur}"),
            None => {
                crate::core::i18n::t("Скачать новую версию", "Download the new version").to_string()
            }
        };
        if widgets::primary_button(
            &mut actions_ui,
            crate::core::i18n::t("Обновить", "Update"),
            !disabled,
        )
        .on_hover_text(hint)
        .clicked()
        {
            action = Some(Action::Update(Box::new(u.clone())));
        }
    }
    action
}
