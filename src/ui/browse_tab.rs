//! Modrinth catalog: search and install.

use eframe::egui::{self, Align, Layout, RichText, Ui};

use super::{theme, widgets};
use crate::app::{App, LoadState};
use crate::core::mods::modrinth::{PAGE_SIZE, SearchHit, SortIndex};

/// Delay after the last keystroke before searching.
const DEBOUNCE_SECS: f64 = 0.4;

pub fn show(app: &mut App, ui: &mut Ui, id: &str) {
    app.ensure_mods(id);
    let now = ui.input(|i| i.time);

    ui.horizontal(|ui| {
        let r = ui.add(
            egui::TextEdit::singleline(&mut app.browse.query)
                .hint_text("Поиск модов на Modrinth")
                .desired_width(theme::DIALOG_WIDTH),
        );
        if r.changed() {
            app.browse.last_edit = now;
            app.browse.offset = 0;
        }
        let mut sort = app.browse.sort;
        egui::ComboBox::from_id_salt("sort")
            .selected_text(sort.label())
            .show_ui(ui, |ui| {
                for s in SortIndex::ALL {
                    ui.selectable_value(&mut sort, s, s.label());
                }
            });
        if sort != app.browse.sort {
            app.browse.sort = sort;
            app.browse.offset = 0;
        }
    });
    ui.add_space(theme::SPACE_SM);

    let waiting = now - app.browse.last_edit < DEBOUNCE_SECS;
    if waiting {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs_f64(DEBOUNCE_SECS));
    } else {
        app.search_mods(id, false);
    }

    let results = match &app.browse.results {
        LoadState::Ready(r) => r.clone(),
        LoadState::Failed(err) => {
            let err = err.clone();
            if widgets::error_block(ui, &format!("Поиск не удался: {err}"), true) {
                app.search_mods(id, true);
            }
            return;
        }
        _ => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("Поиск…").color(theme::TEXT_DIM));
            });
            return;
        }
    };
    if results.hits.is_empty() {
        widgets::empty_state(ui, "Ничего не найдено", "Попробуйте другой запрос");
        return;
    }

    let installed = app.installed_project_ids(id);
    let installing = app.state(id).mods.installing.clone();
    let mods_ready = app.state(id).mods.list.ready().is_some();
    let game_busy = app.state(id).is_busy();
    let mut install = None;
    let mut page = None;

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let spacing = theme::SPACE;
            let width = ui.available_width();
            let cols =
                (((width + spacing) / (theme::CARD_MIN_WIDTH + spacing)).floor() as usize).max(1);
            let card_w = (width - spacing * (cols as f32 - 1.0)) / cols as f32;
            for row in results.hits.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = spacing;
                    for hit in row {
                        let state = if installing.contains(&hit.project_id) {
                            CardState::Installing
                        } else if installed.contains(&hit.project_id) {
                            CardState::Installed
                        } else if game_busy {
                            CardState::Locked
                        } else if !mods_ready {
                            CardState::Unknown
                        } else {
                            CardState::Available
                        };
                        // Fixed-size slot: content can never widen the grid.
                        let (rect, _) = ui.allocate_exact_size(
                            egui::vec2(card_w, theme::CARD_HEIGHT),
                            egui::Sense::hover(),
                        );
                        let mut child = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(rect)
                                .layout(Layout::top_down(Align::Min)),
                        );
                        child.set_clip_rect(rect.intersect(ui.clip_rect()));
                        if card(&mut child, hit, state, card_w) {
                            install = Some(hit.project_id.clone());
                        }
                    }
                });
                ui.add_space(spacing);
            }

            // Pager.
            let total = results.total_hits;
            let current = results.offset / PAGE_SIZE + 1;
            let pages = total.div_ceil(PAGE_SIZE).max(1);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(results.offset > 0, egui::Button::new("← Назад"))
                    .clicked()
                {
                    page = Some(results.offset.saturating_sub(PAGE_SIZE));
                }
                ui.label(
                    RichText::new(format!("Страница {current} из {pages} · найдено {total}"))
                        .color(theme::TEXT_DIM),
                );
                if ui
                    .add_enabled(
                        results.offset + PAGE_SIZE < total,
                        egui::Button::new("Далее →"),
                    )
                    .clicked()
                {
                    page = Some(results.offset + PAGE_SIZE);
                }
            });
        });

    if let Some(project) = install {
        app.install_mod(id, &project);
    }
    if let Some(offset) = page {
        app.browse.offset = offset;
        app.search_mods(id, false);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum CardState {
    Available,
    Installing,
    Installed,
    /// Installed mods are still loading.
    Unknown,
    /// The game is running or starting.
    Locked,
}

/// Returns `true` when "Установить" was clicked.
fn card(ui: &mut Ui, hit: &SearchHit, state: CardState, width: f32) -> bool {
    let mut clicked = false;
    let inner = width - 2.0 * (f32::from(theme::CARD_MARGIN) + theme::STROKE);
    theme::card_frame().show(ui, |ui| {
        ui.set_width(inner);
        ui.set_height(theme::CARD_HEIGHT - 2.0 * (f32::from(theme::CARD_MARGIN) + theme::STROKE));
        ui.horizontal_top(|ui| {
            widgets::mod_icon(ui, hit.icon_url.as_deref(), &hit.title, theme::ICON_LG);
            ui.vertical(|ui| {
                let title = ui
                    .add(
                        egui::Label::new(RichText::new(&hit.title).color(theme::TEXT).strong())
                            .truncate()
                            .sense(egui::Sense::click()),
                    )
                    .on_hover_text("Открыть страницу на Modrinth")
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if title.clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(hit.page_url()));
                }
                if !hit.author.is_empty() {
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("от {}", hit.author))
                                .color(theme::TEXT_FAINT)
                                .size(theme::FONT_SMALL),
                        )
                        .truncate(),
                    );
                }
                widgets::clamped_text(ui, &hit.description, 2, theme::FONT_SMALL, theme::TEXT_DIM);
            });
        });
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                match state {
                    CardState::Available => {
                        clicked = widgets::primary_button(ui, "Установить", true).clicked();
                    }
                    CardState::Installing => {
                        ui.label(RichText::new("Установка…").color(theme::TEXT_DIM));
                        ui.spinner();
                    }
                    CardState::Installed => {
                        widgets::badge(ui, "Установлен", theme::ACCENT);
                    }
                    CardState::Unknown => {
                        ui.spinner();
                    }
                    CardState::Locked => {
                        widgets::primary_button(ui, "Установить", false)
                            .on_disabled_hover_text("Закройте игру, чтобы устанавливать моды");
                    }
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!(
                                "{} загрузок",
                                widgets::format_count(hit.downloads)
                            ))
                            .color(theme::TEXT_FAINT)
                            .size(theme::FONT_SMALL),
                        )
                        .truncate(),
                    );
                });
            });
        });
    });
    clicked
}
