//! Per-instance settings tab.

use eframe::egui::{self, RichText, Ui};

use super::dialogs::Dialog;
use super::{theme, widgets};
use crate::app::App;
use crate::core::config::{MEMORY_STEP_MB, MIN_MEMORY_MB};
use crate::core::instance::Instance;
use crate::core::tasks::Command;

pub fn show(app: &mut App, ui: &mut Ui, id: &str) {
    let global_memory = app.config.settings.memory_mb;
    let max_memory = app.max_memory_mb;
    let Some(instance) = app.config.instance_mut(id) else {
        return;
    };
    let mut save = false;
    let mut renamed = None;
    let mut open_dir = false;
    let mut delete = false;
    let mut export = false;
    let mut change_version = false;
    let exporting = app.exporting.contains(id);
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            theme::card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::Grid::new("instance_settings")
                    .num_columns(2)
                    .spacing([theme::SPACE_LG, theme::SPACE])
                    .show(ui, |ui| {
                        ui.label("Название");
                        let r = ui.add(
                            egui::TextEdit::singleline(&mut instance.name)
                                .desired_width(theme::NAME_FIELD_WIDTH)
                                .char_limit(48),
                        );
                        if r.lost_focus() {
                            instance.name = Instance::clean_name(&instance.name, &instance.id);
                            save = true;
                            renamed = Some(instance.name.clone());
                        }
                        ui.end_row();

                        ui.label("Версия");
                        let loader = match &instance.loader_version {
                            Some(v) => format!("{} {v}", instance.loader.label()),
                            None => instance.loader.label().to_string(),
                        };
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "Minecraft {} · {loader}",
                                    instance.mc_version
                                ))
                                .color(theme::TEXT_DIM),
                            );
                            change_version = ui.small_button("Изменить").clicked();
                        });
                        ui.end_row();

                        ui.label("Память");
                        ui.vertical(|ui| {
                            let mut custom = instance.memory_mb.is_some();
                            if ui
                                .checkbox(&mut custom, "Своё значение для этой сборки")
                                .changed()
                            {
                                instance.memory_mb = custom.then_some(global_memory);
                                save = true;
                            }
                            if let Some(mem) = instance.memory_mb.as_mut() {
                                let r = ui.add(
                                    egui::Slider::new(mem, MIN_MEMORY_MB..=max_memory)
                                        .step_by(f64::from(MEMORY_STEP_MB))
                                        .suffix(" МБ"),
                                );
                                if r.drag_stopped() || (r.changed() && !r.dragged()) {
                                    save = true;
                                }
                            } else {
                                ui.label(
                                    RichText::new(format!(
                                        "Как в настройках лаунчера: {global_memory} МБ"
                                    ))
                                    .color(theme::TEXT_FAINT)
                                    .size(theme::FONT_SMALL),
                                );
                            }
                        });
                        ui.end_row();

                        ui.label("Аргументы JVM");
                        let r = ui.add(
                            egui::TextEdit::singleline(&mut instance.jvm_args)
                                .hint_text("например, -XX:+UseZGC")
                                .desired_width(theme::DIALOG_WIDTH),
                        );
                        save |= r.lost_focus();
                        ui.end_row();

                        ui.label("Java");
                        ui.vertical(|ui| {
                            let mut custom = instance.java_path.is_some();
                            if ui
                                .checkbox(&mut custom, "Своя Java для этой сборки")
                                .changed()
                            {
                                instance.java_path = custom.then(String::new);
                                save = true;
                            }
                            if let Some(path) = instance.java_path.as_mut() {
                                let r = ui.add(
                                    egui::TextEdit::singleline(path)
                                        .hint_text("путь к javaw.exe / java")
                                        .desired_width(theme::DIALOG_WIDTH),
                                );
                                save |= r.lost_focus();
                            }
                        });
                        ui.end_row();
                    });
            });

            ui.add_space(theme::SPACE);
            ui.horizontal(|ui| {
                open_dir = widgets::button(ui, "Открыть папку").clicked();
                if exporting {
                    ui.spinner();
                    ui.label(RichText::new("Экспорт…").color(theme::TEXT_DIM));
                } else {
                    export = widgets::button(ui, "Экспорт .mrpack")
                        .on_hover_text("Сохранить сборку в файл, чтобы поделиться с друзьями")
                        .clicked();
                }
                delete = widgets::danger_button(ui, "Удалить сборку").clicked();
            });
        });
    if save {
        app.save_config();
    }
    if let Some(name) = renamed {
        app.rename_instance_dir(id, &name);
    }
    if export {
        app.export_mrpack(id);
    }
    if change_version {
        if app.state(id).is_busy() {
            app.toasts.error("Сначала закройте игру");
        } else {
            app.dialog = Dialog::edit_version(app, id);
        }
    }
    if open_dir {
        let dir = app.paths.instance_dir(id);
        app.send(Command::OpenPath(dir));
    }
    if delete {
        let name = app
            .config
            .instance(id)
            .map(|i| i.name.clone())
            .unwrap_or_default();
        app.dialog = Some(Dialog::ConfirmDelete {
            id: id.to_string(),
            name,
        });
    }
}
