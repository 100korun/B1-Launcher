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
                .hint_text(crate::core::i18n::t(
                    "Поиск модов на Modrinth",
                    "Search mods on Modrinth",
                ))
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
            if widgets::error_block(
                ui,
                &crate::tr!("Поиск не удался: {err}", "Search failed: {err}"),
                true,
            ) {
                app.search_mods(id, true);
            }
            return;
        }
        _ => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(
                    RichText::new(crate::core::i18n::t("Поиск…", "Searching…"))
                        .color(theme::TEXT_DIM),
                );
            });
            return;
        }
    };
    if results.hits.is_empty() {
        widgets::empty_state(
            ui,
            crate::core::i18n::t("Ничего не найдено", "Nothing found"),
            crate::core::i18n::t("Попробуйте другой запрос", "Try another query"),
        );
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
            theme::table_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                for (i, hit) in results.hits.iter().enumerate() {
                    if i > 0 {
                        let y = ui.cursor().top();
                        ui.painter().hline(
                            ui.max_rect().x_range(),
                            y,
                            egui::Stroke::new(theme::STROKE, theme::BORDER),
                        );
                        ui.add_space(theme::STROKE);
                    }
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
                    if row(ui, hit, state) {
                        install = Some((hit.project_id.clone(), hit.title.clone()));
                    }
                }
            });
            ui.add_space(theme::SPACE);

            // Pager.
            let total = results.total_hits;
            let current = results.offset / PAGE_SIZE + 1;
            let pages = total.div_ceil(PAGE_SIZE).max(1);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        results.offset > 0,
                        egui::Button::new(crate::core::i18n::t("← Назад", "← Back")),
                    )
                    .clicked()
                {
                    page = Some(results.offset.saturating_sub(PAGE_SIZE));
                }
                ui.label(
                    RichText::new(crate::tr!(
                        "Страница {current} из {pages} · найдено {total}",
                        "Page {current} of {pages} · {total} found"
                    ))
                    .color(theme::TEXT_DIM),
                );
                if ui
                    .add_enabled(
                        results.offset + PAGE_SIZE < total,
                        egui::Button::new(crate::core::i18n::t("Далее →", "Next →")),
                    )
                    .clicked()
                {
                    page = Some(results.offset + PAGE_SIZE);
                }
            });
        });

    if let Some((project, title)) = install {
        app.install_mod(id, &project, &title);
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

/// One catalog entry; returns `true` when "Установить" was clicked.
fn row(ui: &mut Ui, hit: &SearchHit, state: CardState) -> bool {
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.set_height(theme::CATALOG_ROW_HEIGHT);
        widgets::mod_icon(ui, hit.icon_url.as_deref(), &hit.title, theme::CATALOG_ICON);
        ui.add_space(theme::SPACE_XS);
        // Text column: leaves room for downloads and the action on the right.
        let text_width = (ui.available_width() - theme::CATALOG_RIGHT_WIDTH).max(theme::SPACE_XL);
        ui.allocate_ui_with_layout(
            egui::vec2(text_width, theme::CATALOG_ROW_HEIGHT),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_width(text_width);
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add_space(theme::SPACE_SM);
                ui.horizontal(|ui| {
                    let title = ui
                        .add(
                            egui::Label::new(
                                RichText::new(&hit.title)
                                    .font(theme::heading(theme::FONT_ROW))
                                    .color(theme::TEXT),
                            )
                            .truncate()
                            .sense(egui::Sense::click()),
                        )
                        .on_hover_text(crate::core::i18n::t(
                            "Открыть страницу на Modrinth",
                            "Open the Modrinth page",
                        ))
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if title.clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(hit.page_url()));
                    }
                    if !hit.author.is_empty() {
                        ui.add(
                            egui::Label::new(
                                RichText::new(crate::tr!("от {}", "by {}", hit.author))
                                    .color(theme::TEXT_FAINT)
                                    .size(theme::FONT_SMALL),
                            )
                            .truncate(),
                        );
                    }
                });
                widgets::clamped_text(ui, &hit.description, 2, theme::FONT_SMALL, theme::TEXT_DIM);
            },
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            match state {
                CardState::Available => {
                    clicked = widgets::primary_button(
                        ui,
                        crate::core::i18n::t("Установить", "Install"),
                        true,
                    )
                    .clicked();
                }
                CardState::Installing => {
                    ui.label(
                        RichText::new(crate::core::i18n::t("Установка…", "Installing…"))
                            .color(theme::TEXT_DIM),
                    );
                    ui.spinner();
                }
                CardState::Installed => {
                    widgets::done_pill(ui, crate::core::i18n::t("Установлен", "Installed"));
                }
                CardState::Unknown => {
                    ui.spinner();
                }
                CardState::Locked => {
                    widgets::primary_button(
                        ui,
                        crate::core::i18n::t("Установить", "Install"),
                        false,
                    )
                    .on_disabled_hover_text(crate::core::i18n::t(
                        "Закройте игру, чтобы устанавливать моды",
                        "Close the game to install mods",
                    ));
                }
            }
            ui.add_space(theme::SPACE);
            ui.label(
                RichText::new(crate::tr!(
                    "{} загрузок",
                    "{} downloads",
                    widgets::format_count(hit.downloads)
                ))
                .color(theme::TEXT_FAINT)
                .size(theme::FONT_SMALL),
            );
        });
    });
    clicked
}
