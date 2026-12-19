//! Modal dialogs: new instance, launcher settings, accounts, confirmations.

use eframe::egui::{self, Align, Layout, RichText, Ui};

use super::{theme, widgets};
use crate::app::App;
use crate::core::account::{self, Account};
use crate::core::config::{MEMORY_STEP_MB, MIN_MEMORY_MB, Settings};
use crate::core::instance::{Instance, Loader};

pub enum Dialog {
    NewInstance(NewInstanceForm),
    Settings(Box<Settings>),
    Accounts(AccountsForm),
    /// Downloaded game versions; keeps the unsaved settings form to return to.
    Versions(Box<Settings>),
    ConfirmDelete {
        id: String,
        name: String,
    },
    /// Mods that do not fit together; `from_launch` offers "launch anyway".
    ModProblems {
        instance_id: String,
        problems: Vec<crate::core::mods::deps::Problem>,
        from_launch: bool,
    },
    ConfirmDeleteMod {
        instance_id: String,
        path: std::path::PathBuf,
        title: String,
    },
    /// Why the game crashed; `disabled` holds suspects switched off here.
    Crash {
        instance_id: String,
        disabled: std::collections::HashSet<String>,
    },
    /// Snapshots of mods and configs.
    History {
        instance_id: String,
    },
    ConfirmRestore {
        instance_id: String,
        snapshot: crate::core::snapshot::SnapshotInfo,
    },
}

pub struct NewInstanceForm {
    pub name: String,
    pub version: Option<String>,
    pub show_snapshots: bool,
    pub loader: Loader,
    pub loader_version: Option<String>,
    pub error: Option<String>,
    /// Editing the version of an existing instance instead of creating one.
    pub edit_id: Option<String>,
}

#[derive(Default)]
pub struct AccountsForm {
    pub nickname: String,
    pub error: Option<String>,
}

impl Dialog {
    pub fn new_instance(app: &mut App) -> Self {
        app.ensure_manifest();
        Self::NewInstance(NewInstanceForm {
            name: String::new(),
            version: None,
            show_snapshots: app.config.settings.show_snapshots,
            loader: Loader::Vanilla,
            loader_version: None,
            error: None,
            edit_id: None,
        })
    }

    pub fn edit_version(app: &mut App, id: &str) -> Option<Self> {
        let inst = app.config.instance(id)?.clone();
        app.ensure_manifest();
        Some(Self::NewInstance(NewInstanceForm {
            name: inst.name,
            show_snapshots: app.config.settings.show_snapshots
                || app
                    .manifest
                    .ready()
                    .and_then(|m| m.find(&inst.mc_version))
                    .is_some_and(|v| !v.is_release()),
            version: Some(inst.mc_version),
            loader: inst.loader,
            loader_version: inst.loader_version,
            error: None,
            edit_id: Some(inst.id),
        }))
    }

    pub fn settings(app: &mut App) -> Self {
        app.settings_tab = crate::app::SettingsTab::General;
        Self::Settings(Box::new(app.config.settings.clone()))
    }

    pub fn accounts() -> Self {
        Self::Accounts(AccountsForm::default())
    }

    pub fn crash(instance_id: String) -> Self {
        Self::Crash {
            instance_id,
            disabled: Default::default(),
        }
    }

    /// Opens the history and loads the snapshot list.
    pub fn history(app: &mut App, instance_id: &str) -> Self {
        app.load_snapshots(instance_id);
        Self::History {
            instance_id: instance_id.to_string(),
        }
    }
}

enum Outcome {
    Keep,
    Close,
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    let Some(mut dialog) = app.dialog.take() else {
        app.dialog_frames = 0;
        return;
    };
    app.dialog_frames = app.dialog_frames.saturating_add(1);
    let (title, width) = match &dialog {
        Dialog::NewInstance(f) if f.edit_id.is_some() => (
            crate::core::i18n::t("Версия сборки", "Instance version"),
            theme::DIALOG_WIDE,
        ),
        Dialog::NewInstance(_) => (
            crate::core::i18n::t("Новая сборка", "New instance"),
            theme::DIALOG_WIDE,
        ),
        Dialog::Settings(_) => (
            crate::core::i18n::t("Настройки лаунчера", "Launcher settings"),
            theme::DIALOG_WIDE,
        ),
        Dialog::Accounts(_) => (
            crate::core::i18n::t("Ники", "Nicknames"),
            theme::DIALOG_WIDTH,
        ),
        Dialog::Versions(_) => (
            crate::core::i18n::t(
                "Скачанные версии Minecraft",
                "Downloaded Minecraft versions",
            ),
            theme::DIALOG_WIDE,
        ),
        Dialog::ModProblems { .. } => (
            crate::core::i18n::t("Проблемы с модами", "Mod problems"),
            theme::DIALOG_WIDE,
        ),
        Dialog::ConfirmDelete { .. } => (
            crate::core::i18n::t("Удаление сборки", "Deleting an instance"),
            theme::DIALOG_WIDTH,
        ),
        Dialog::ConfirmDeleteMod { .. } => (
            crate::core::i18n::t("Удаление мода", "Deleting a mod"),
            theme::DIALOG_WIDTH,
        ),
        Dialog::Crash { .. } => (
            crate::core::i18n::t("Почему игра вылетела", "Why the game crashed"),
            theme::DIALOG_WIDE,
        ),
        Dialog::History { .. } => (
            crate::core::i18n::t("История сборки", "Instance history"),
            theme::DIALOG_WIDE,
        ),
        Dialog::ConfirmRestore { .. } => (
            crate::core::i18n::t("Вернуть сборку?", "Roll the instance back?"),
            theme::DIALOG_WIDTH,
        ),
    };
    let modal = egui::Modal::new(egui::Id::unique("dialog"))
        .frame(theme::dialog_frame())
        .backdrop_color(theme::MODAL_BACKDROP)
        .show(ctx, |ui| {
            ui.set_width(width);
            ui.label(
                RichText::new(title)
                    .font(theme::heading(theme::FONT_HEADING))
                    .color(theme::TEXT),
            );
            ui.add_space(theme::SPACE);
            match &mut dialog {
                Dialog::NewInstance(form) => new_instance(app, ui, form),
                Dialog::Settings(settings) => settings_dialog(app, ui, settings),
                Dialog::Accounts(form) => accounts_dialog(app, ui, form),
                Dialog::Versions(settings) => versions_dialog(app, ui, settings),
                Dialog::ModProblems {
                    instance_id,
                    problems,
                    from_launch,
                } => mod_problems(app, ui, instance_id, problems, *from_launch),
                Dialog::ConfirmDelete { id, name } => confirm_delete(app, ui, id, name),
                Dialog::ConfirmDeleteMod {
                    instance_id,
                    path,
                    title,
                } => confirm_delete_mod(app, ui, instance_id, path, title),
                Dialog::Crash {
                    instance_id,
                    disabled,
                } => close_if(super::crash_dialog::crash(app, ui, instance_id, disabled)),
                Dialog::History { instance_id } => {
                    close_if(super::crash_dialog::history(app, ui, instance_id))
                }
                Dialog::ConfirmRestore {
                    instance_id,
                    snapshot,
                } => close_if(super::crash_dialog::confirm_restore(
                    app,
                    ui,
                    instance_id,
                    snapshot,
                )),
            }
        });
    // The click that opened the dialog must not count as a click outside it.
    let close_requested = modal.should_close() && app.dialog_frames > 2;
    if matches!(modal.inner, Outcome::Keep) && !close_requested {
        app.dialog = Some(dialog);
    }
}

fn close_if(close: bool) -> Outcome {
    if close { Outcome::Close } else { Outcome::Keep }
}

fn footer(ui: &mut Ui, ok_label: &str, ok_enabled: bool) -> (bool, bool) {
    ui.add_space(theme::SPACE_LG);
    let mut ok = false;
    let mut cancel = false;
    widgets::right_row(ui, |ui| {
        ok = widgets::primary_button(ui, ok_label, ok_enabled).clicked();
        cancel = widgets::button(ui, crate::core::i18n::t("Отмена", "Cancel")).clicked();
    });
    (ok, cancel)
}

fn new_instance(app: &mut App, ui: &mut Ui, form: &mut NewInstanceForm) -> Outcome {
    egui::Grid::new("new_instance")
        .num_columns(2)
        .spacing([theme::SPACE_LG, theme::SPACE])
        .show(ui, |ui| {
            if form.edit_id.is_none() {
                ui.label(crate::core::i18n::t("Название", "Name"));
                ui.add(
                    egui::TextEdit::singleline(&mut form.name)
                        .hint_text(form.version.clone().unwrap_or_else(|| {
                            crate::core::i18n::t("Моя сборка", "My instance").into()
                        }))
                        .desired_width(theme::FIELD_WIDTH)
                        .char_limit(48),
                );
                ui.end_row();
            }

            ui.label(crate::core::i18n::t("Версия", "Version"));
            ui.vertical(|ui| {
                version_picker(app, ui, form);
            });
            ui.end_row();

            ui.label(crate::core::i18n::t("Загрузчик", "Mod loader"));
            ui.horizontal(|ui| {
                for loader in Loader::ALL {
                    if ui
                        .selectable_value(&mut form.loader, loader, loader.label())
                        .changed()
                    {
                        form.loader_version = None;
                    }
                }
            });
            ui.end_row();

            if form.loader.supports_mods() {
                ui.label(crate::tr!("Версия {}", "{} version", form.loader.label()));
                ui.vertical(|ui| loader_picker(app, ui, form));
                ui.end_row();
            }
        });

    if let Some(err) = &form.error {
        ui.add_space(theme::SPACE_SM);
        ui.label(RichText::new(err).color(theme::DANGER));
    }

    let ready =
        form.version.is_some() && (!form.loader.supports_mods() || form.loader_version.is_some());
    if form.edit_id.is_some() {
        ui.add_space(theme::SPACE_SM);
        ui.label(
            RichText::new(crate::core::i18n::t("После смены версии проверьте обновления модов: старые версии модов могут не подойти.", "After changing the version, check for mod updates: old mod versions may not work."))
                .color(theme::TEXT_FAINT)
                .size(theme::FONT_SMALL),
        );
    }
    let ok_label = if form.edit_id.is_some() {
        crate::core::i18n::t("Сохранить", "Save")
    } else {
        crate::core::i18n::t("Создать", "Create")
    };
    let (ok, cancel) = footer(ui, ok_label, ready);
    if cancel {
        return Outcome::Close;
    }
    if ok && let (Some(id), Some(version)) = (form.edit_id.clone(), form.version.clone()) {
        if app
            .states
            .get(&id)
            .is_some_and(crate::app::InstanceState::is_busy)
        {
            form.error =
                Some(crate::core::i18n::t("Сначала закройте игру", "Close the game first").into());
            return Outcome::Keep;
        }
        if let Some(inst) = app.config.instance_mut(&id) {
            inst.mc_version = version;
            inst.loader = form.loader;
            inst.loader_version = form
                .loader_version
                .clone()
                .filter(|_| form.loader.supports_mods());
        }
        let tab = app.config.instance(&id).map(crate::app::default_tab);
        if let Some(tab) = tab
            && tab == crate::app::Tab::Logs
            && matches!(app.tab, crate::app::Tab::Mods | crate::app::Tab::Browse)
        {
            app.tab = tab;
        }
        app.state(&id).mods = crate::app::ModsState::default();
        app.browse.sent = None;
        app.save_config();
        app.toasts.success(crate::core::i18n::t(
            "Версия сборки изменена",
            "Instance version changed",
        ));
        return Outcome::Close;
    }
    if ok && let Some(version) = form.version.clone() {
        let name = match form.name.trim() {
            "" => version.clone(),
            n => n.to_string(),
        };
        // The folder id is picked in the background, where it can be reserved.
        let taken = app.config.instances.iter().map(|i| i.id.clone()).collect();
        let mut inst = Instance::new(String::new(), name, version, form.loader);
        inst.loader_version = form
            .loader_version
            .clone()
            .filter(|_| form.loader.supports_mods());
        app.send(crate::core::tasks::Command::CreateInstance {
            instance: inst,
            taken,
        });
        return Outcome::Close;
    }
    Outcome::Keep
}

fn loader_picker(app: &mut App, ui: &mut Ui, form: &mut NewInstanceForm) {
    let Some(mc) = form.version.clone() else {
        ui.label(
            RichText::new(crate::core::i18n::t(
                "Сначала выберите версию Minecraft",
                "Choose a Minecraft version first",
            ))
            .color(theme::TEXT_FAINT),
        );
        return;
    };
    match app.loader_versions(form.loader, &mc).clone() {
        crate::app::LoadState::Ready(versions) => {
            let valid = form
                .loader_version
                .as_ref()
                .is_some_and(|v| versions.iter().any(|x| &x.version == v));
            if !valid {
                form.loader_version =
                    crate::core::version::loader::recommended(&versions).map(|v| v.version.clone());
            }
            let selected = form.loader_version.clone().unwrap_or_default();
            egui::ComboBox::from_id_salt("loader_version")
                .selected_text(&selected)
                .width(theme::FIELD_WIDTH)
                .height(theme::COMBO_LIST_HEIGHT)
                .show_ui(ui, |ui| {
                    for v in &versions {
                        let label = if v.stable {
                            v.version.clone()
                        } else {
                            crate::tr!("{} (тест)", "{} (test)", v.version)
                        };
                        ui.selectable_value(
                            &mut form.loader_version,
                            Some(v.version.clone()),
                            label,
                        );
                    }
                });
        }
        crate::app::LoadState::Failed(err) => {
            form.loader_version = None;
            if widgets::error_block(ui, &err, true) {
                app.retry_loader_versions(form.loader, &mc);
            }
        }
        _ => {
            form.loader_version = None;
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(
                    RichText::new(crate::core::i18n::t(
                        "Загрузка версий…",
                        "Loading versions…",
                    ))
                    .color(theme::TEXT_DIM),
                );
            });
        }
    }
}

fn version_picker(app: &mut App, ui: &mut Ui, form: &mut NewInstanceForm) {
    match &app.manifest {
        crate::app::LoadState::Ready(manifest) => {
            if form.version.is_none() {
                form.version = Some(manifest.latest.release.clone());
            }
            let selected = form.version.clone().unwrap_or_default();
            egui::ComboBox::from_id_salt("mc_version")
                .selected_text(&selected)
                .width(theme::FIELD_WIDTH)
                .height(theme::COMBO_LIST_HEIGHT)
                .show_ui(ui, |ui| {
                    for v in manifest
                        .versions
                        .iter()
                        .filter(|v| form.show_snapshots || v.is_release())
                    {
                        let label = if v.is_release() {
                            v.id.clone()
                        } else {
                            format!("{} ({})", v.id, v.kind_label())
                        };
                        ui.selectable_value(&mut form.version, Some(v.id.clone()), label);
                    }
                });
            ui.checkbox(
                &mut form.show_snapshots,
                crate::core::i18n::t(
                    "Показывать снапшоты и старые версии",
                    "Show snapshots and old versions",
                ),
            );
        }
        crate::app::LoadState::Failed(err) => {
            let err = err.clone();
            if widgets::error_block(
                ui,
                &crate::tr!(
                    "Не удалось загрузить список версий: {err}",
                    "Could not load the version list: {err}"
                ),
                true,
            ) {
                app.ensure_manifest();
            }
        }
        _ => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(
                    RichText::new(crate::core::i18n::t(
                        "Загрузка списка версий…",
                        "Loading the version list…",
                    ))
                    .color(theme::TEXT_DIM),
                );
            });
        }
    }
}

fn settings_dialog(app: &mut App, ui: &mut Ui, s: &mut Settings) -> Outcome {
    use crate::app::SettingsTab;
    let items = [
        (
            SettingsTab::General,
            crate::core::i18n::t("Основные", "General"),
            None,
        ),
        (
            SettingsTab::Appearance,
            crate::core::i18n::t("Оформление", "Appearance"),
            None,
        ),
    ];
    widgets::tab_bar(ui, &items, &mut app.settings_tab, 0.0);
    ui.add_space(theme::SPACE);
    if app.settings_tab == SettingsTab::Appearance {
        super::background::page(app, ui);
        ui.add_space(theme::SPACE);
        let mut close = false;
        widgets::right_row(ui, |ui| {
            close = widgets::button(ui, crate::core::i18n::t("Готово", "Done")).clicked();
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.label(
                    RichText::new(crate::core::i18n::t(
                        "Оформление применяется сразу",
                        "Appearance changes apply immediately",
                    ))
                    .color(theme::TEXT_FAINT)
                    .size(theme::FONT_SMALL),
                );
            });
        });
        return if close { Outcome::Close } else { Outcome::Keep };
    }
    egui::Grid::new("settings")
        .num_columns(2)
        .spacing([theme::SPACE_LG, theme::SPACE])
        .show(ui, |ui| {
            ui.label("Язык / Language");
            ui.horizontal(|ui| {
                use crate::core::config::Language;
                ui.selectable_value(&mut s.language, Language::En, "English");
                ui.selectable_value(&mut s.language, Language::Ru, "Русский");
            });
            ui.end_row();

            ui.label(crate::core::i18n::t("Память (RAM)", "Memory (RAM)"));
            ui.add(
                egui::Slider::new(&mut s.memory_mb, MIN_MEMORY_MB..=app.max_memory_mb)
                    .step_by(f64::from(MEMORY_STEP_MB))
                    .suffix(crate::core::i18n::t(" МБ", " MB")),
            );
            ui.end_row();

            ui.label("Java");
            ui.vertical(|ui| {
                let mut auto = s.java_path.is_none();
                if ui
                    .checkbox(
                        &mut auto,
                        crate::core::i18n::t(
                            "Скачивать нужную версию автоматически",
                            "Download the right version automatically",
                        ),
                    )
                    .changed()
                {
                    s.java_path = if auto { None } else { Some(String::new()) };
                }
                let mut browse = false;
                if let Some(path) = s.java_path.as_mut() {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(path)
                                .hint_text(crate::core::i18n::t(
                                    "путь к javaw.exe / java",
                                    "path to javaw.exe / java",
                                ))
                                .desired_width(theme::FIELD_WIDTH_WITH_BUTTON),
                        );
                        browse = widgets::button(ui, crate::core::i18n::t("Обзор…", "Browse…"))
                            .clicked();
                    });
                }
                if browse {
                    app.send(crate::core::tasks::Command::PickJava);
                }
            });
            ui.end_row();

            ui.label(crate::core::i18n::t("Аргументы JVM", "JVM arguments"));
            ui.add(
                egui::TextEdit::singleline(&mut s.jvm_args)
                    .hint_text(crate::core::i18n::t("для всех сборок", "for all instances"))
                    .desired_width(theme::FIELD_WIDTH_WIDE),
            );
            ui.end_row();

            ui.label(crate::core::i18n::t("Версии", "Versions"));
            ui.checkbox(
                &mut s.show_snapshots,
                crate::core::i18n::t("Показывать снапшоты", "Show snapshots"),
            );
            ui.end_row();

            ui.label(crate::core::i18n::t("Настройки игры", "Game settings"));
            ui.checkbox(
                &mut s.share_game_options,
                crate::core::i18n::t("Общие для всех сборок", "Shared by all instances"),
            )
            .on_hover_text(crate::core::i18n::t(
                "Масштаб интерфейса, прорисовка, звук, управление и другие настройки из игры запоминаются при выходе и переносятся в любую сборку при запуске. Пакеты ресурсов у каждой сборки свои.",
                "GUI scale, render distance, sound, controls and other in-game settings are remembered on exit and carried into any instance on launch. Each instance keeps its own resource packs.",
            ));
            ui.end_row();

            ui.label(crate::core::i18n::t(
                "При запуске игры",
                "When the game starts",
            ));
            ui.checkbox(
                &mut s.hide_on_launch,
                crate::core::i18n::t("Сворачивать лаунчер", "Minimise the launcher"),
            );
            ui.end_row();

            ui.label(crate::core::i18n::t("Обновления", "Updates"));
            ui.vertical(|ui| {
                ui.checkbox(
                    &mut s.check_launcher_updates,
                    crate::core::i18n::t("Проверять при запуске", "Check on startup"),
                );
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(crate::tr!(
                            "Версия {}",
                            "Version {}",
                            crate::core::updater::current_version()
                        ))
                        .color(theme::TEXT_DIM),
                    );
                    match &app.launcher_update {
                        crate::app::LauncherUpdate::Checking => {
                            ui.spinner();
                        }
                        crate::app::LauncherUpdate::Available(v) => {
                            let label = crate::tr!("Обновить до {v}", "Update to {v}");
                            if ui.small_button(label).clicked() {
                                app.apply_launcher_update();
                            }
                        }
                        crate::app::LauncherUpdate::Installing(_) => {
                            ui.spinner();
                        }
                        crate::app::LauncherUpdate::Installed(v) => {
                            ui.label(
                                RichText::new(crate::tr!(
                                    "{v} установлена, перезапустите",
                                    "{v} installed, restart"
                                ))
                                .color(theme::ACCENT),
                            );
                        }
                        _ => {
                            if ui
                                .small_button(crate::core::i18n::t(
                                    "Проверить обновления",
                                    "Check for updates",
                                ))
                                .clicked()
                            {
                                app.check_launcher_update(true);
                            }
                        }
                    }
                });
            });
            ui.end_row();
        });

    ui.add_space(theme::SPACE_SM);
    ui.label(
        RichText::new(crate::tr!(
            "Данные лаунчера: {}",
            "Launcher data: {}",
            app.paths.data_dir.display()
        ))
        .color(theme::TEXT_FAINT)
        .size(theme::FONT_SMALL),
    );
    let mut open_versions = false;
    ui.horizontal(|ui| {
        if ui
            .link(crate::core::i18n::t(
                "Открыть папку лаунчера",
                "Open the launcher folder",
            ))
            .clicked()
        {
            let dir = app.paths.data_dir.clone();
            app.send(crate::core::tasks::Command::OpenPath(dir));
        }
        open_versions = ui
            .link(crate::core::i18n::t(
                "Скачанные версии Minecraft",
                "Downloaded Minecraft versions",
            ))
            .clicked();
    });
    if open_versions {
        app.stored_versions = crate::app::LoadState::Loading;
        app.send(crate::core::tasks::Command::ListVersions);
        app.dialog = Some(Dialog::Versions(Box::new(s.clone())));
        return Outcome::Close;
    }

    let (ok, cancel) = footer(ui, crate::core::i18n::t("Сохранить", "Save"), true);
    if cancel {
        return Outcome::Close;
    }
    if ok {
        if let Some(path) = s.java_path.as_mut() {
            *path = path.trim().trim_matches('"').to_string();
        }
        // Appearance is edited live on its own tab; keep the current one.
        let appearance = app.config.settings.appearance.clone();
        app.config.settings = s.clone();
        app.config.settings.appearance = appearance;
        crate::core::i18n::set(app.config.settings.language);
        app.save_config();
        app.toasts.success(crate::core::i18n::t(
            "Настройки сохранены",
            "Settings saved",
        ));
        return Outcome::Close;
    }
    Outcome::Keep
}

fn versions_dialog(app: &mut App, ui: &mut Ui, settings: &mut Settings) -> Outcome {
    use crate::app::LoadState;
    use crate::core::install::versions;

    ui.label(
        RichText::new(crate::core::i18n::t(
            "Файлы версий общие для всех сборок. Удалить можно только версии, \
             которые не нужны ни одной сборке.",
            "Version files are shared by all instances. Only versions that no \
             instance needs can be deleted.",
        ))
        .color(theme::TEXT_DIM),
    );
    ui.add_space(theme::SPACE_SM);

    let mut delete = None;
    match &app.stored_versions {
        LoadState::Idle | LoadState::Loading => {
            ui.spinner();
        }
        LoadState::Failed(e) => {
            ui.label(RichText::new(e).color(theme::DANGER));
        }
        LoadState::Ready(list) if list.is_empty() => {
            ui.label(
                RichText::new(crate::core::i18n::t(
                    "Скачанных версий нет",
                    "No downloaded versions",
                ))
                .color(theme::TEXT_FAINT),
            );
        }
        LoadState::Ready(list) => {
            let total: u64 = list.iter().map(|v| v.size).sum();
            egui::ScrollArea::vertical()
                .max_height(theme::COMBO_LIST_HEIGHT)
                .show(ui, |ui| {
                    egui::Grid::new("stored_versions")
                        .num_columns(3)
                        .striped(true)
                        .spacing([theme::SPACE_LG, theme::SPACE_SM])
                        .show(ui, |ui| {
                            for v in list {
                                let users: Vec<&str> = app
                                    .config
                                    .instances
                                    .iter()
                                    .filter(|i| versions::dirs_used_by(i).contains(&v.id))
                                    .map(|i| i.name.as_str())
                                    .collect();
                                ui.label(RichText::new(&v.id).color(theme::TEXT));
                                ui.label(
                                    RichText::new(widgets::format_megabytes(v.size))
                                        .color(theme::TEXT_DIM),
                                );
                                if users.is_empty() {
                                    if ui
                                        .small_button(crate::core::i18n::t("Удалить", "Delete"))
                                        .clicked()
                                    {
                                        delete = Some(v.id.clone());
                                    }
                                } else {
                                    ui.label(
                                        RichText::new(crate::core::i18n::t(
                                            "используется",
                                            "in use",
                                        ))
                                        .color(theme::TEXT_FAINT),
                                    )
                                    .on_hover_text(users.join(", "));
                                }
                                ui.end_row();
                            }
                        });
                });
            ui.add_space(theme::SPACE_SM);
            ui.label(
                RichText::new(crate::tr!(
                    "Всего: {}",
                    "Total: {}",
                    widgets::format_megabytes(total)
                ))
                .color(theme::TEXT_DIM),
            );
        }
    }
    if let Some(id) = delete {
        app.stored_versions = LoadState::Loading;
        app.send(crate::core::tasks::Command::DeleteVersion(id));
    }

    ui.add_space(theme::SPACE);
    let mut back = false;
    widgets::right_row(ui, |ui| {
        back = widgets::button(ui, crate::core::i18n::t("Назад", "Back")).clicked();
    });
    if back {
        app.dialog = Some(Dialog::Settings(Box::new(std::mem::take(settings))));
        return Outcome::Close;
    }
    Outcome::Keep
}

fn accounts_dialog(app: &mut App, ui: &mut Ui, form: &mut AccountsForm) -> Outcome {
    ui.label(
        RichText::new(crate::core::i18n::t(
            "Офлайн-аккаунты: только ник, без пароля. Вход через Microsoft появится позже.",
            "Offline accounts: just a nickname, no password. Microsoft sign-in will come later.",
        ))
        .color(theme::TEXT_DIM),
    );
    ui.add_space(theme::SPACE_SM);

    let mut remove = None;
    let mut select = None;
    for (i, acc) in app.config.accounts.iter().enumerate() {
        let selected = app.config.selected_account == Some(i);
        theme::card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let label = RichText::new(acc.name()).color(theme::TEXT).strong();
                if ui.add(egui::RadioButton::new(selected, label)).clicked() {
                    select = Some(i);
                }
                widgets::badge(ui, acc.kind_label(), theme::TEXT_DIM);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .small_button(crate::core::i18n::t("Удалить", "Delete"))
                        .clicked()
                    {
                        remove = Some(i);
                    }
                });
            });
        });
    }
    if let Some(i) = select {
        app.config.selected_account = Some(i);
        app.save_config();
    }
    if let Some(i) = remove {
        app.config.accounts.remove(i);
        app.config.selected_account = match app.config.selected_account {
            _ if app.config.accounts.is_empty() => None,
            Some(s) if s > i => Some(s - 1),
            Some(s) if s == i => Some(0),
            other => other,
        };
        app.save_config();
    }

    ui.add_space(theme::SPACE);
    let mut add = false;
    ui.horizontal(|ui| {
        let r = ui.add(
            egui::TextEdit::singleline(&mut form.nickname)
                .hint_text(crate::core::i18n::t("Новый ник", "New nickname"))
                .char_limit(16)
                .desired_width(theme::FIELD_WIDTH_WITH_BUTTON),
        );
        if r.changed() {
            form.error = None;
        }
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        add = widgets::primary_button(
            ui,
            crate::core::i18n::t("Добавить", "Add"),
            !form.nickname.trim().is_empty(),
        )
        .clicked()
            || enter;
    });
    if add {
        let nick = form.nickname.trim().to_string();
        if !account::is_valid_nickname(&nick) {
            form.error = Some(account::validation_message().to_string());
        } else if app
            .config
            .accounts
            .iter()
            .any(|a| a.name().eq_ignore_ascii_case(&nick))
        {
            form.error = Some(
                crate::core::i18n::t("Такой ник уже есть", "This nickname already exists").into(),
            );
        } else if let Ok(acc) = Account::offline(&nick) {
            app.config.accounts.push(acc);
            app.config.selected_account = Some(app.config.accounts.len() - 1);
            app.save_config();
            form.nickname.clear();
        }
    }
    if let Some(err) = &form.error {
        ui.label(RichText::new(err).color(theme::DANGER));
    }

    ui.add_space(theme::SPACE);
    let mut close = false;
    widgets::right_row(ui, |ui| {
        close = widgets::button(ui, crate::core::i18n::t("Готово", "Done")).clicked();
    });
    if close { Outcome::Close } else { Outcome::Keep }
}

fn mod_problems(
    app: &mut App,
    ui: &mut Ui,
    instance_id: &str,
    problems: &mut Vec<crate::core::mods::deps::Problem>,
    from_launch: bool,
) -> Outcome {
    ui.label(
        RichText::new(if from_launch {
            crate::core::i18n::t(
                "Игра не запущена: установленные моды не подходят друг к другу.",
                "The game was not started: the installed mods do not fit together.",
            )
        } else {
            crate::core::i18n::t(
                "Установленные моды не подходят друг к другу:",
                "The installed mods do not fit together:",
            )
        })
        .color(theme::TEXT_DIM),
    );
    ui.add_space(theme::SPACE_SM);
    let mut disable = None;
    egui::ScrollArea::vertical()
        .max_height(theme::COMBO_LIST_HEIGHT)
        .show(ui, |ui| {
            for (i, problem) in problems.iter().enumerate() {
                theme::card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    // The button goes below: next to it long texts do not fit.
                    ui.add(
                        egui::Label::new(RichText::new(problem.describe()).color(theme::TEXT))
                            .wrap(),
                    );
                    ui.add_space(theme::SPACE_XS);
                    widgets::right_row(ui, |ui| {
                        let label =
                            crate::tr!("Выключить «{}»", "Disable \"{}\"", problem.mod_name());
                        if widgets::button(ui, &label).clicked() {
                            disable = Some(i);
                        }
                    });
                });
                ui.add_space(theme::SPACE_XS);
            }
        });
    if let Some(i) = disable {
        let file = problems[i].file_name().to_string();
        let path = app.paths.instance_dir(instance_id).join("mods").join(&file);
        app.set_mod_enabled(instance_id, path, false);
        // Every problem reported by that jar goes away with it.
        problems.retain(|p| p.file_name() != file);
        if problems.is_empty() {
            return Outcome::Close;
        }
    }
    ui.add_space(theme::SPACE);
    let mut outcome = Outcome::Keep;
    widgets::right_row(ui, |ui| {
        if from_launch
            && widgets::primary_button(
                ui,
                crate::core::i18n::t("Запустить всё равно", "Launch anyway"),
                true,
            )
            .clicked()
        {
            app.launch_with(instance_id, true);
            outcome = Outcome::Close;
        }
        if widgets::button(
            ui,
            crate::core::i18n::t("Проверить обновления", "Check for updates"),
        )
        .clicked()
        {
            app.select_instance(instance_id);
            app.tab = crate::app::Tab::Mods;
            app.check_updates(instance_id);
            outcome = Outcome::Close;
        }
        if widgets::button(ui, crate::core::i18n::t("Закрыть", "Close")).clicked() {
            outcome = Outcome::Close;
        }
    });
    outcome
}

fn confirm_delete(app: &mut App, ui: &mut Ui, id: &str, name: &str) -> Outcome {
    ui.label(crate::tr!(
        "Удалить сборку «{name}» вместе с её папкой (миры, моды, настройки)? Это действие нельзя отменить.",
        "Delete the instance \"{name}\" together with its folder (worlds, mods, settings)? This cannot be undone."
    ));
    ui.add_space(theme::SPACE_LG);
    let mut outcome = Outcome::Keep;
    widgets::right_row(ui, |ui| {
        if widgets::danger_button(ui, crate::core::i18n::t("Удалить", "Delete")).clicked() {
            app.delete_instance(id);
            outcome = Outcome::Close;
        }
        if widgets::button(ui, crate::core::i18n::t("Отмена", "Cancel")).clicked() {
            outcome = Outcome::Close;
        }
    });
    outcome
}

fn confirm_delete_mod(
    app: &mut App,
    ui: &mut Ui,
    instance_id: &str,
    path: &std::path::Path,
    title: &str,
) -> Outcome {
    ui.label(crate::tr!(
        "Удалить мод «{title}»?",
        "Delete the mod \"{title}\"?"
    ));
    ui.label(
        RichText::new(
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
        )
        .color(theme::TEXT_FAINT)
        .size(theme::FONT_SMALL),
    );
    ui.add_space(theme::SPACE_LG);
    let mut outcome = Outcome::Keep;
    widgets::right_row(ui, |ui| {
        if widgets::danger_button(ui, crate::core::i18n::t("Удалить", "Delete")).clicked() {
            app.delete_mod(instance_id, path.to_path_buf());
            outcome = Outcome::Close;
        }
        if widgets::button(ui, crate::core::i18n::t("Отмена", "Cancel")).clicked() {
            outcome = Outcome::Close;
        }
    });
    outcome
}
