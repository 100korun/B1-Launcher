//! Application state and the eframe entry points.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use eframe::egui;
use tokio::sync::mpsc::UnboundedSender;

use crate::core::config::Config;
use crate::core::crash::Diagnosis;
use crate::core::install::versions::StoredVersion;
use crate::core::instance::{Instance, Loader};
use crate::core::launch::LaunchRequest;
use crate::core::mods::manage::InstalledMod;
use crate::core::mods::modrinth::{SearchResponse, SortIndex};
use crate::core::mods::updates::ModUpdate;
use crate::core::net::Net;
use crate::core::paths::Paths;
use crate::core::snapshot::SnapshotInfo;
use crate::core::tasks::{self, Command, Event, EventSink, Waker};
use crate::core::version::loader::LoaderVersion;
use crate::core::version::manifest::VersionManifest;
use crate::ui::dialogs::Dialog;
use crate::ui::widgets::Toasts;
use crate::ui::{dialogs, instance_view, sidebar, theme};

/// State of data loaded in the background.
#[derive(Debug, Clone, Default)]
pub enum LoadState<T> {
    #[default]
    Idle,
    Loading,
    Ready(T),
    Failed(String),
}

impl<T> LoadState<T> {
    pub fn ready(&self) -> Option<&T> {
        match self {
            Self::Ready(v) => Some(v),
            _ => None,
        }
    }

    pub fn is_loading(&self) -> bool {
        matches!(self, Self::Loading)
    }
}

impl<T> From<Result<T, String>> for LoadState<T> {
    fn from(result: Result<T, String>) -> Self {
        match result {
            Ok(v) => Self::Ready(v),
            Err(e) => Self::Failed(e),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum RunStatus {
    Idle,
    Preparing {
        stage: String,
        done: u64,
        total: u64,
    },
    Running,
}

/// Mods of one instance as seen by the UI.
#[derive(Debug, Default)]
pub struct ModsState {
    pub list: LoadState<Vec<InstalledMod>>,
    pub warning: Option<String>,
    pub updates: LoadState<Vec<ModUpdate>>,
    /// Project ids being installed.
    pub installing: HashSet<String>,
    /// A rename/delete is in flight.
    pub busy: bool,
    pub updating: bool,
    pub filter: String,
    /// An update check was asked for before the list was loaded.
    pub check_pending: bool,
    /// Id of the newest list request; older answers are ignored.
    pub request_id: u64,
}

/// Per-instance runtime state (not persisted).
#[derive(Debug)]
pub struct InstanceState {
    pub status: RunStatus,
    pub logs: VecDeque<String>,
    pub last_error: Option<String>,
    pub mods: ModsState,
    /// The user pressed "Остановить": the exit code is not an error.
    pub kill_requested: bool,
    /// Start of the current stage (name, time, progress then) for speed.
    pub stage_clock: Option<(String, f64, u64)>,
    /// Download speed of the current stage, MB/s.
    pub speed: Option<f64>,
    /// Unix time of the last launch (to tell fresh crash reports apart).
    pub launched_at: u64,
    /// The launch before that one: snapshots taken after it hold the state
    /// the game last started with.
    pub previous_launch: Option<u64>,
    /// Why the last run crashed, once analysed.
    pub crash: Option<Diagnosis>,
    pub diagnosing: bool,
    /// Snapshots of `mods/` and `config/`, loaded on demand.
    pub snapshots: LoadState<Vec<SnapshotInfo>>,
    /// A snapshot is being restored.
    pub restoring: bool,
}

impl Default for InstanceState {
    fn default() -> Self {
        Self {
            status: RunStatus::Idle,
            logs: VecDeque::new(),
            last_error: None,
            mods: ModsState::default(),
            kill_requested: false,
            stage_clock: None,
            speed: None,
            launched_at: 0,
            previous_launch: None,
            crash: None,
            diagnosing: false,
            snapshots: LoadState::Idle,
            restoring: false,
        }
    }
}

/// Modrinth catalog state.
#[derive(Debug, Default)]
pub struct BrowseState {
    pub query: String,
    pub sort: SortIndex,
    pub offset: u32,
    pub request_id: u64,
    pub results: LoadState<SearchResponse>,
    /// Parameters of the last request: instance, query, sort, offset.
    pub sent: Option<(String, String, SortIndex, u32)>,
    /// Time of the last keystroke, for debouncing.
    pub last_edit: f64,
}

impl InstanceState {
    pub fn push_log(&mut self, line: String) {
        if self.logs.len() >= theme::LOG_LINES_MAX {
            self.logs.pop_front();
        }
        self.logs.push_back(line);
    }

    pub fn is_busy(&self) -> bool {
        self.status != RunStatus::Idle
    }

    /// Mods are being installed, updated, renamed or removed.
    pub fn mods_busy(&self) -> bool {
        self.mods.busy || self.mods.updating || self.restoring || !self.mods.installing.is_empty()
    }
}

/// Launcher self-update state.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum LauncherUpdate {
    #[default]
    Unknown,
    Checking,
    UpToDate,
    Available(String),
    Installing(String),
    Installed(String),
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Mods,
    Browse,
    Settings,
    Logs,
}

/// Tabs of the launcher settings dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    General,
    Appearance,
}

struct CtxWaker(egui::Context);

impl Waker for CtxWaker {
    fn wake(&self) {
        self.0.request_repaint();
    }
}

pub struct App {
    /// Background work runs here; shut down without waiting on exit.
    runtime: Option<tokio::runtime::Runtime>,
    /// `launcher.json` could not be loaded: do not overwrite it on exit
    /// unless the user changed something.
    keep_config_file: bool,
    cmd_tx: UnboundedSender<Command>,
    ev_rx: Receiver<Event>,
    pub paths: Paths,
    pub config: Config,
    pub toasts: Toasts,
    pub manifest: LoadState<VersionManifest>,
    pub loader_versions: HashMap<(Loader, String), LoadState<Vec<LoaderVersion>>>,
    pub states: HashMap<String, InstanceState>,
    pub tab: Tab,
    pub dialog: Option<Dialog>,
    /// Frames the current dialog has been shown for.
    pub dialog_frames: u32,
    pub browse: BrowseState,
    /// `.mrpack` import in progress: stage, done, total.
    pub importing: Option<(String, u64, u64)>,
    /// Instances being exported.
    pub exporting: HashSet<String>,
    /// Instance being renamed inline in the sidebar: (id, edited name).
    pub renaming: Option<(String, String)>,
    /// Folders in `minecraft/versions`, loaded when the versions dialog opens.
    pub stored_versions: LoadState<Vec<StoredVersion>>,
    pub background: crate::ui::background::BackgroundState,
    pub settings_tab: SettingsTab,
    /// Memory slider limit: installed RAM minus a reserve for the system.
    pub max_memory_mb: u32,
    pub launcher_update: LauncherUpdate,
    /// Window was minimized because a game started.
    hidden_for_game: bool,
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        runtime: tokio::runtime::Runtime,
        base_paths: Paths,
        config: Config,
        startup_error: Option<String>,
    ) -> Self {
        let paths = base_paths.with_data_dir(config.settings.data_dir.as_deref());
        let (cmd_tx, cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let (ev_tx, ev_rx) = std::sync::mpsc::channel();
        let events = EventSink::new(ev_tx, Arc::new(CtxWaker(cc.egui_ctx.clone())));

        let mut toasts = Toasts::default();
        let keep_config_file = startup_error.is_some();
        if let Some(err) = startup_error {
            toasts.error(err);
        }

        match Net::new() {
            Ok(net) => {
                let ctx = tasks::Ctx::new(paths.clone(), net, events);
                runtime.spawn(tasks::run_dispatcher(cmd_rx, ctx));
            }
            Err(e) => toasts.error(crate::tr!(
                "Не удалось инициализировать сеть: {e}",
                "Could not initialise networking: {e}"
            )),
        }

        let mut app = Self {
            runtime: Some(runtime),
            keep_config_file,
            cmd_tx,
            ev_rx,
            paths,
            config,
            toasts,
            manifest: LoadState::Idle,
            loader_versions: HashMap::new(),
            states: HashMap::new(),
            tab: Tab::Logs,
            dialog: None,
            dialog_frames: 0,
            browse: BrowseState::default(),
            importing: None,
            exporting: HashSet::new(),
            renaming: None,
            stored_versions: LoadState::Idle,
            background: Default::default(),
            settings_tab: SettingsTab::General,
            max_memory_mb: crate::core::system::max_memory_mb(),
            launcher_update: LauncherUpdate::Unknown,
            hidden_for_game: false,
        };
        if app.config.selected_instance.is_none() {
            app.config.selected_instance = app.config.instances.first().map(|i| i.id.clone());
        }
        if let Some(inst) = app.selected_instance() {
            app.tab = default_tab(inst);
        }
        app.ensure_manifest();
        if app.config.settings.check_launcher_updates && !cfg!(debug_assertions) {
            app.check_launcher_update(false);
        }
        app
    }

    pub fn check_launcher_update(&mut self, manual: bool) {
        if matches!(
            self.launcher_update,
            LauncherUpdate::Checking | LauncherUpdate::Installing(_) | LauncherUpdate::Installed(_)
        ) {
            return;
        }
        self.launcher_update = LauncherUpdate::Checking;
        self.send(Command::CheckLauncherUpdate { manual });
    }

    pub fn apply_launcher_update(&mut self) {
        if let LauncherUpdate::Available(v) = &self.launcher_update {
            if self.any_running() {
                self.toasts.error(crate::core::i18n::t(
                    "Закройте игру перед обновлением лаунчера",
                    "Close the game before updating the launcher",
                ));
                return;
            }
            self.launcher_update = LauncherUpdate::Installing(v.clone());
            self.send(Command::ApplyLauncherUpdate);
        }
    }

    pub fn send(&mut self, cmd: Command) {
        if self.cmd_tx.send(cmd).is_err() {
            self.toasts.error(crate::core::i18n::t(
                "Фоновые задачи остановлены, перезапустите лаунчер",
                "Background tasks have stopped, restart the launcher",
            ));
        }
    }

    pub fn save_config(&mut self) {
        self.keep_config_file = false;
        let config = Box::new(self.config.clone());
        self.send(Command::SaveConfig(config));
    }

    /// Starts loading the version manifest unless it is loaded or loading.
    pub fn ensure_manifest(&mut self) {
        if matches!(self.manifest, LoadState::Idle | LoadState::Failed(_)) {
            self.manifest = LoadState::Loading;
            self.send(Command::LoadManifest);
        }
    }

    /// Loader versions for a Minecraft version, requested on first use.
    pub fn loader_versions(&mut self, loader: Loader, mc: &str) -> &LoadState<Vec<LoaderVersion>> {
        let key = (loader, mc.to_string());
        let needs_load = matches!(self.loader_versions.get(&key), None | Some(LoadState::Idle));
        if needs_load {
            self.loader_versions.insert(key.clone(), LoadState::Loading);
            self.send(Command::LoadLoaderVersions {
                loader,
                mc_version: mc.to_string(),
            });
        }
        self.loader_versions.entry(key).or_default()
    }

    pub fn retry_loader_versions(&mut self, loader: Loader, mc: &str) {
        self.loader_versions.remove(&(loader, mc.to_string()));
    }

    pub fn selected_instance(&self) -> Option<&Instance> {
        self.config
            .selected_instance
            .as_deref()
            .and_then(|id| self.config.instance(id))
    }

    pub fn state(&mut self, id: &str) -> &mut InstanceState {
        self.states.entry(id.to_string()).or_default()
    }

    pub fn select_instance(&mut self, id: &str) {
        if self.config.selected_instance.as_deref() == Some(id) {
            return;
        }
        self.config.selected_instance = Some(id.to_string());
        if let Some(inst) = self.config.instance(id) {
            let tab = default_tab(inst);
            if !(self.tab == Tab::Settings || self.tab == Tab::Logs) || tab == Tab::Logs {
                self.tab = tab;
            }
        }
        self.save_config();
    }

    pub fn add_instance(&mut self, instance: Instance) {
        let id = instance.id.clone();
        self.tab = default_tab(&instance);
        self.config.instances.push(instance);
        self.config.selected_instance = Some(id);
        self.save_config();
    }

    pub fn rename_instance(&mut self, id: &str, name: &str) {
        let Some(inst) = self.config.instance_mut(id) else {
            return;
        };
        inst.name = Instance::clean_name(name, id);
        let name = inst.name.clone();
        self.save_config();
        self.rename_instance_dir(id, &name);
    }

    /// Moves the instance folder to match its name (not while the game runs).
    pub fn rename_instance_dir(&mut self, id: &str, name: &str) {
        if self
            .states
            .get(id)
            .is_some_and(|s| s.is_busy() || s.restoring)
        {
            self.toasts.info(crate::core::i18n::t(
                "Папка сборки переименуется при следующем переименовании, когда игра закрыта",
                "The instance folder will be renamed next time you rename it with the game closed",
            ));
            return;
        }
        let taken = self.config.instances.iter().map(|i| i.id.clone()).collect();
        self.send(Command::RenameInstanceDir {
            old_id: id.to_string(),
            name: name.to_string(),
            taken,
        });
    }

    fn on_instance_dir_renamed(&mut self, old_id: String, result: Result<String, String>) {
        let new_id = match result {
            Ok(new_id) if new_id != old_id => new_id,
            Ok(_) => return,
            Err(e) => {
                self.toasts.error(e);
                return;
            }
        };
        if let Some(inst) = self.config.instance_mut(&old_id) {
            inst.id = new_id.clone();
        }
        if self.config.selected_instance.as_deref() == Some(old_id.as_str()) {
            self.config.selected_instance = Some(new_id.clone());
        }
        if let Some(state) = self.states.remove(&old_id) {
            self.states.insert(new_id.clone(), state);
        }
        if self.exporting.remove(&old_id) {
            self.exporting.insert(new_id.clone());
        }
        self.save_config();
    }

    pub fn delete_instance(&mut self, id: &str) {
        if self
            .states
            .get(id)
            .is_some_and(|s| s.is_busy() || s.restoring)
        {
            self.toasts.error(crate::core::i18n::t(
                "Нельзя удалить сборку, пока она запускается или запущена",
                "Can't delete an instance while it is starting or running",
            ));
            return;
        }
        self.config.instances.retain(|i| i.id != id);
        self.states.remove(id);
        if self.config.selected_instance.as_deref() == Some(id) {
            self.config.selected_instance = self.config.instances.first().map(|i| i.id.clone());
        }
        self.send(Command::DeleteInstanceDir {
            instance_id: id.to_string(),
        });
        self.save_config();
    }

    pub fn launch(&mut self, id: &str) {
        self.launch_with(id, false);
    }

    /// `skip_mod_check`: start even if mods report dependency problems.
    pub fn launch_with(&mut self, id: &str, skip_mod_check: bool) {
        let Some(instance) = self.config.instance(id).cloned() else {
            return;
        };
        if self.state(id).is_busy() {
            return;
        }
        if self.state(id).mods_busy() {
            self.toasts.error(crate::core::i18n::t(
                "Дождитесь окончания установки или обновления модов",
                "Wait until mods finish installing or updating",
            ));
            return;
        }
        let Some(account) = self.config.selected_account().cloned() else {
            self.toasts.error(crate::core::i18n::t(
                "Сначала добавьте ник внизу слева",
                "Add a nickname at the bottom left first",
            ));
            self.dialog = Some(Dialog::accounts());
            return;
        };
        let settings = self.config.settings.clone();
        let previous_launch = instance.last_played;
        {
            let state = self.state(id);
            state.previous_launch = previous_launch;
            state.status = RunStatus::Preparing {
                stage: crate::core::i18n::t("Подготовка", "Preparing").into(),
                done: 0,
                total: 0,
            };
            state.last_error = None;
            state.kill_requested = false;
            state.logs.clear();
            state.launched_at = crate::core::instance::now_unix();
            state.crash = None;
            state.diagnosing = false;
        }
        if let Some(inst) = self.config.instance_mut(id) {
            inst.last_played = Some(crate::core::instance::now_unix());
        }
        self.save_config();
        self.send(Command::Launch(Box::new(LaunchRequest {
            instance,
            account,
            settings,
            skip_mod_check,
        })));
    }

    pub fn kill(&mut self, id: &str) {
        self.state(id).kill_requested = true;
        self.send(Command::Kill {
            instance_id: id.to_string(),
        });
    }

    /// Loads the mod list on first view.
    pub fn ensure_mods(&mut self, id: &str) {
        if matches!(self.state(id).mods.list, LoadState::Idle) {
            self.reload_mods(id);
        }
    }

    pub fn reload_mods(&mut self, id: &str) {
        let Some(instance) = self.config.instance(id).cloned() else {
            return;
        };
        let mods = &mut self.state(id).mods;
        mods.list = LoadState::Loading;
        mods.request_id += 1;
        let request_id = mods.request_id;
        self.send(Command::LoadMods {
            instance,
            request_id,
        });
    }

    pub fn installed_project_ids(&self, id: &str) -> HashSet<String> {
        self.states
            .get(id)
            .and_then(|s| s.mods.list.ready())
            .map(|mods| {
                mods.iter()
                    .filter_map(|m| m.project_id().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn install_mod(&mut self, id: &str, project_id: &str, title: &str) {
        let Some(instance) = self.config.instance(id).cloned() else {
            return;
        };
        if self.state(id).is_busy() {
            self.toasts.error(crate::core::i18n::t(
                "Закройте игру, чтобы устанавливать моды",
                "Close the game to install mods",
            ));
            return;
        }
        if self.rollback_running(id) {
            return;
        }
        let installed = self.installed_project_ids(id);
        if !self
            .state(id)
            .mods
            .installing
            .insert(project_id.to_string())
        {
            return;
        }
        self.send(Command::InstallMod {
            instance,
            project_id: project_id.to_string(),
            title: title.to_string(),
            installed,
        });
    }

    /// Shows a toast and returns `true` while a snapshot is being restored:
    /// mods must not change under it.
    fn rollback_running(&mut self, id: &str) -> bool {
        let running = self.state(id).restoring;
        if running {
            self.toasts.error(crate::core::i18n::t(
                "Дождитесь окончания отката сборки",
                "Wait until the rollback finishes",
            ));
        }
        running
    }

    pub fn set_mod_enabled(&mut self, id: &str, path: std::path::PathBuf, enabled: bool) {
        let Some(instance) = self.config.instance(id).cloned() else {
            return;
        };
        if self.rollback_running(id) {
            return;
        }
        self.state(id).mods.busy = true;
        self.send(Command::SetModEnabled {
            instance,
            path,
            enabled,
        });
    }

    pub fn delete_mod(&mut self, id: &str, path: std::path::PathBuf) {
        let Some(instance) = self.config.instance(id).cloned() else {
            return;
        };
        if self.rollback_running(id) {
            return;
        }
        self.state(id).mods.busy = true;
        self.send(Command::DeleteMod { instance, path });
    }

    pub fn check_updates(&mut self, id: &str) {
        let Some(instance) = self.config.instance(id).cloned() else {
            return;
        };
        let Some(mods) = self.state(id).mods.list.ready().cloned() else {
            // Checked as soon as the list arrives.
            self.state(id).mods.check_pending = true;
            self.ensure_mods(id);
            return;
        };
        self.state(id).mods.check_pending = false;
        self.state(id).mods.updates = LoadState::Loading;
        self.send(Command::CheckUpdates { instance, mods });
    }

    pub fn apply_updates(&mut self, id: &str, updates: Vec<ModUpdate>) {
        let Some(instance) = self.config.instance(id).cloned() else {
            return;
        };
        if updates.is_empty() || self.rollback_running(id) {
            return;
        }
        self.state(id).mods.updating = true;
        self.send(Command::ApplyUpdates { instance, updates });
    }

    pub fn load_snapshots(&mut self, id: &str) {
        let state = self.state(id);
        if state.snapshots.is_loading() {
            return;
        }
        state.snapshots = LoadState::Loading;
        self.send(Command::ListSnapshots {
            instance_id: id.to_string(),
        });
    }

    /// Puts mods and configs back as they were in a snapshot.
    pub fn restore_snapshot(&mut self, id: &str, snapshot_id: &str) {
        let state = self.state(id);
        if state.is_busy() {
            self.toasts.error(crate::core::i18n::t(
                "Закройте игру, чтобы вернуть сборку",
                "Close the game to roll the instance back",
            ));
            return;
        }
        if state.mods_busy() {
            self.toasts.error(crate::core::i18n::t(
                "Дождитесь окончания установки или обновления модов",
                "Wait until mods finish installing or updating",
            ));
            return;
        }
        state.restoring = true;
        state.snapshots = LoadState::Loading;
        self.send(Command::RestoreSnapshot {
            instance_id: id.to_string(),
            snapshot_id: snapshot_id.to_string(),
        });
    }

    /// Sends a catalog search if the parameters changed.
    pub fn search_mods(&mut self, id: &str, force: bool) {
        let Some(instance) = self.config.instance(id).cloned() else {
            return;
        };
        let key = (
            id.to_string(),
            self.browse.query.trim().to_string(),
            self.browse.sort,
            self.browse.offset,
        );
        if !force && self.browse.sent.as_ref() == Some(&key) {
            return;
        }
        self.browse.request_id += 1;
        self.browse.sent = Some(key);
        self.browse.results = LoadState::Loading;
        let cmd = Command::SearchMods {
            request_id: self.browse.request_id,
            query: self.browse.query.trim().to_string(),
            mc_version: instance.mc_version,
            loader: instance.loader,
            offset: self.browse.offset,
            sort: self.browse.sort,
        };
        self.send(cmd);
    }

    pub fn import_mrpack(&mut self) {
        if self.importing.is_some() {
            return;
        }
        self.importing = Some((
            crate::core::i18n::t("Выбор файла", "File picker").into(),
            0,
            0,
        ));
        let existing_ids = self.config.instances.iter().map(|i| i.id.clone()).collect();
        self.send(Command::ImportMrpack { existing_ids });
    }

    pub fn export_mrpack(&mut self, id: &str) {
        let Some(instance) = self.config.instance(id).cloned() else {
            return;
        };
        if self.exporting.insert(id.to_string()) {
            self.send(Command::ExportMrpack { instance });
        }
    }

    pub fn any_running(&self) -> bool {
        self.states.values().any(|s| s.status == RunStatus::Running)
    }

    fn process_events(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.ev_rx.try_recv() {
            self.handle_event(ctx, event);
        }
    }

    fn handle_event(&mut self, ctx: &egui::Context, event: Event) {
        match event {
            Event::ModsLoaded {
                instance_id,
                request_id,
                result,
            } => {
                let mods = &mut self.state(&instance_id).mods;
                if mods.request_id != request_id {
                    return;
                }
                match result {
                    Ok((list, warning)) => {
                        mods.list = LoadState::Ready(list);
                        mods.warning = warning;
                        if mods.check_pending {
                            self.check_updates(&instance_id);
                        }
                    }
                    Err(e) => {
                        mods.list = LoadState::Failed(e);
                        mods.check_pending = false;
                    }
                }
            }
            Event::SearchResults { request_id, result } => {
                if request_id == self.browse.request_id {
                    self.browse.results = result.into();
                }
            }
            Event::ModInstalled {
                instance_id,
                project_id,
                result,
            } => {
                self.state(&instance_id).mods.installing.remove(&project_id);
                match result {
                    Ok(names) => self.toasts.success(crate::tr!(
                        "Установлено: {}",
                        "Installed: {}",
                        names.join(", ")
                    )),
                    Err(e) => self.toasts.error(crate::tr!(
                        "Не удалось установить мод: {e}",
                        "Could not install the mod: {e}"
                    )),
                }
                self.after_mods_changed(&instance_id);
                if let Some(instance) = self.config.instance(&instance_id).cloned() {
                    self.send(Command::CheckModDeps { instance });
                }
            }
            Event::ModsChanged { instance_id } => {
                self.state(&instance_id).mods.busy = false;
                self.after_mods_changed(&instance_id);
            }
            Event::UpdatesFound {
                instance_id,
                result,
            } => {
                if let Ok(list) = &result {
                    if list.is_empty() {
                        self.toasts.info(crate::core::i18n::t(
                            "Все моды обновлены",
                            "All mods are up to date",
                        ));
                    }
                } else if let Err(e) = &result {
                    self.toasts
                        .error(crate::tr!("Проверка обновлений: {e}", "Update check: {e}"));
                }
                self.state(&instance_id).mods.updates = result.into();
            }
            Event::UpdatesApplied {
                instance_id,
                result,
            } => {
                self.state(&instance_id).mods.updating = false;
                match result {
                    Ok(n) => self
                        .toasts
                        .success(crate::tr!("Обновлено модов: {n}", "Mods updated: {n}")),
                    Err(e) => self.toasts.error(crate::tr!(
                        "Не все моды обновились:\n{e}",
                        "Not all mods were updated:\n{e}"
                    )),
                }
                self.after_mods_changed(&instance_id);
            }
            Event::ImportProgress { stage, done, total } => {
                self.importing = Some((stage, done, total));
            }
            Event::ImportFinished(result) => {
                self.importing = None;
                match result {
                    Ok(Some(mut instance)) => {
                        // Another instance may have taken the id meanwhile.
                        if self.config.instance(&instance.id).is_some() {
                            self.toasts.error(crate::core::i18n::t(
                                "Сборка с такой папкой уже есть",
                                "An instance with this folder already exists",
                            ));
                            return;
                        }
                        instance.created_at = crate::core::instance::now_unix();
                        self.toasts.success(crate::tr!(
                            "Сборка «{}» импортирована",
                            "Instance \"{}\" imported",
                            instance.name
                        ));
                        self.add_instance(instance);
                    }
                    Ok(None) => {}
                    Err(e) => self
                        .toasts
                        .sticky_error(crate::tr!("Импорт не удался: {e}", "Import failed: {e}")),
                }
            }
            Event::ExportFinished {
                instance_id,
                result,
            } => {
                self.exporting.remove(&instance_id);
                match result {
                    Ok(Some(path)) => self.toasts.success(crate::tr!(
                        "Сборка сохранена: {}",
                        "Instance saved: {}",
                        path.display()
                    )),
                    Ok(None) => {}
                    Err(e) => self
                        .toasts
                        .error(crate::tr!("Экспорт не удался: {e}", "Export failed: {e}")),
                }
            }
            Event::BackgroundImported(result) => {
                crate::ui::background::on_imported(self, result);
            }
            Event::BackgroundRendered {
                background,
                blur,
                result,
            } => crate::ui::background::on_rendered(self, ctx, background, blur, result),
            Event::CrashDiagnosed {
                instance_id,
                launched_at,
                diagnosis,
            } => {
                let state = self.state(&instance_id);
                // About an earlier run: the instance was launched again since.
                if state.launched_at != launched_at || state.is_busy() {
                    return;
                }
                state.diagnosing = false;
                let Some(diagnosis) = diagnosis else {
                    return;
                };
                if state.last_error.is_none() {
                    state.last_error = Some(
                        crate::core::i18n::t(
                            "Игра закрылась из-за ошибки загрузки.",
                            "The game closed because of a loading error.",
                        )
                        .into(),
                    );
                }
                state.crash = Some(diagnosis);
                self.load_snapshots(&instance_id);
                let selected =
                    self.config.selected_instance.as_deref() == Some(instance_id.as_str());
                if selected && self.dialog.is_none() {
                    self.dialog = Some(Dialog::crash(instance_id));
                }
            }
            Event::SnapshotsListed {
                instance_id,
                result,
            } => {
                let state = self.state(&instance_id);
                if !state.restoring {
                    state.snapshots = result.into();
                }
            }
            Event::SnapshotRestored {
                instance_id,
                result,
            } => {
                self.state(&instance_id).restoring = false;
                match result {
                    Ok(()) => self.toasts.success(crate::core::i18n::t(
                        "Сборка возвращена к снимку. Откат тоже можно отменить в «Истории».",
                        "The instance was rolled back. The rollback can be undone in \"History\" too.",
                    )),
                    Err(e) => self
                        .toasts
                        .error(crate::tr!("Откат не удался: {e}", "Rollback failed: {e}")),
                }
                self.after_mods_changed(&instance_id);
            }
            Event::JavaPicked(path) => {
                if let Some(Dialog::Settings(settings)) = self.dialog.as_mut() {
                    settings.java_path = Some(path.to_string_lossy().into_owned());
                }
            }
            Event::LauncherUpdateChecked { manual, result } => {
                self.launcher_update = match result {
                    Ok(Some(v)) => LauncherUpdate::Available(v),
                    Ok(None) => {
                        if manual {
                            self.toasts.info(crate::core::i18n::t(
                                "У вас последняя версия лаунчера",
                                "You have the latest launcher version",
                            ));
                        }
                        LauncherUpdate::UpToDate
                    }
                    Err(e) => {
                        if manual {
                            self.toasts
                                .error(crate::tr!("Проверка обновлений: {e}", "Update check: {e}"));
                        }
                        LauncherUpdate::Failed(e)
                    }
                };
            }
            Event::LauncherUpdateApplied(result) => match result {
                Ok(v) => {
                    self.toasts.success(crate::tr!(
                        "Лаунчер обновлён до {v}. Перезапустите его.",
                        "Launcher updated to {v}. Restart it."
                    ));
                    self.launcher_update = LauncherUpdate::Installed(v);
                }
                Err(e) => {
                    self.toasts.error(e.clone());
                    self.launcher_update = LauncherUpdate::Failed(e);
                }
            },
            Event::Quit => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Event::Error { context, message } => {
                self.toasts.error(format!("{context}: {message}"));
            }
            Event::ManifestLoaded(result) => self.manifest = result.into(),
            Event::VersionsListed(result) => self.stored_versions = result.into(),
            Event::InstanceDirRenamed { old_id, result } => {
                self.on_instance_dir_renamed(old_id, result);
            }
            Event::InstanceCreated(result) => match result {
                Ok(instance) => {
                    self.toasts.success(crate::tr!(
                        "Сборка «{}» создана",
                        "Instance \"{}\" created",
                        instance.name
                    ));
                    self.add_instance(instance);
                }
                Err(e) => self.toasts.error(crate::tr!(
                    "Не удалось создать сборку: {e}",
                    "Could not create the instance: {e}"
                )),
            },
            Event::LoaderVersionsLoaded {
                loader,
                mc_version,
                result,
            } => {
                self.loader_versions
                    .insert((loader, mc_version), result.into());
            }
            Event::Progress {
                instance_id,
                stage,
                done,
                total,
            } => {
                // Only while preparing: a late event must not revive a
                // launch that already failed or finished.
                let now = ctx.input(|i| i.time);
                let state = self.state(&instance_id);
                if matches!(state.status, RunStatus::Preparing { .. }) {
                    match &state.stage_clock {
                        Some((s, start, from)) if *s == stage => {
                            let elapsed = now - start;
                            // Wait a moment so the first burst of cached files
                            // does not show an absurd speed.
                            state.speed = (elapsed > 2.0 && done > *from)
                                .then(|| (done - from) as f64 / elapsed);
                        }
                        _ => {
                            state.stage_clock = Some((stage.clone(), now, done));
                            state.speed = None;
                        }
                    }
                    state.status = RunStatus::Preparing { stage, done, total };
                }
            }
            Event::Log { instance_id, line } => self.state(&instance_id).push_log(line),
            Event::GameStarted { instance_id } => {
                self.state(&instance_id).status = RunStatus::Running;
                if self.config.settings.hide_on_launch {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    self.hidden_for_game = true;
                }
            }
            Event::GameExited { instance_id, code } => {
                let selected =
                    self.config.selected_instance.as_deref() == Some(instance_id.as_str());
                let state = self.state(&instance_id);
                let was_preparing = matches!(state.status, RunStatus::Preparing { .. });
                state.status = RunStatus::Idle;
                let killed = std::mem::take(&mut state.kill_requested);
                let message = match code {
                    _ if killed && was_preparing => crate::core::i18n::t(
                        "[B1 Launcher] Запуск отменён",
                        "[B1 Launcher] Launch cancelled",
                    )
                    .to_string(),
                    _ if killed => crate::core::i18n::t(
                        "[B1 Launcher] Игра остановлена",
                        "[B1 Launcher] Game stopped",
                    )
                    .to_string(),
                    Some(0) | None => crate::core::i18n::t(
                        "[B1 Launcher] Игра закрыта",
                        "[B1 Launcher] Game closed",
                    )
                    .to_string(),
                    Some(code) => crate::tr!(
                        "[B1 Launcher] Игра завершилась с кодом {code}",
                        "[B1 Launcher] Game exited with code {code}"
                    ),
                };
                state.push_log(message);
                let ran = !killed && !was_preparing;
                let crashed = code.filter(|c| *c != 0 && ran);
                if let Some(code) = crashed {
                    state.last_error = Some(crate::tr!(
                        "Игра завершилась с ошибкой (код {code}).",
                        "The game exited with an error (code {code})."
                    ));
                }
                // A normal exit is checked too, quietly: Forge and NeoForge
                // show broken mods on their own screen and exit with 0.
                if ran {
                    let log: Vec<String> = state.logs.iter().cloned().collect();
                    let launched_at = state.launched_at;
                    if selected && crashed.is_some() {
                        self.tab = Tab::Logs;
                    }
                    if let Some(instance) = self.config.instance(&instance_id).cloned() {
                        self.state(&instance_id).diagnosing = crashed.is_some();
                        self.send(Command::DiagnoseCrash {
                            instance,
                            log,
                            exit_code: code,
                            launched_at,
                        });
                    }
                }
                self.restore_window(ctx);
            }
            Event::ModProblems {
                instance_id,
                problems,
                from_launch,
            } => {
                if from_launch {
                    let state = self.state(&instance_id);
                    state.status = RunStatus::Idle;
                    state.push_log(
                        crate::core::i18n::t(
                            "[B1 Launcher] Запуск остановлен: моды несовместимы",
                            "[B1 Launcher] Launch stopped: mods are incompatible",
                        )
                        .to_string(),
                    );
                    self.restore_window(ctx);
                }
                if self.dialog.is_none() {
                    self.dialog = Some(Dialog::ModProblems {
                        instance_id,
                        problems,
                        from_launch,
                    });
                }
            }
            Event::LaunchFailed {
                instance_id,
                message,
            } => {
                let state = self.state(&instance_id);
                state.status = RunStatus::Idle;
                state.push_log(crate::tr!(
                    "[B1 Launcher] Ошибка: {message}",
                    "[B1 Launcher] Error: {message}"
                ));
                state.last_error = Some(message.clone());
                self.toasts.error(crate::tr!(
                    "Не удалось запустить: {message}",
                    "Could not launch: {message}"
                ));
                self.restore_window(ctx);
            }
        }
    }

    fn after_mods_changed(&mut self, id: &str) {
        self.state(id).mods.updates = LoadState::Idle;
        self.reload_mods(id);
    }

    fn restore_window(&mut self, ctx: &egui::Context) {
        if self.hidden_for_game && !self.any_running() {
            self.hidden_for_game = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }
}

/// Vanilla instances have no mods, so they open on the logs tab.
pub fn default_tab(instance: &Instance) -> Tab {
    if instance.loader.supports_mods() {
        Tab::Mods
    } else {
        Tab::Logs
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.process_events(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let has_background = crate::ui::background::paint(self, ui);
        egui::Panel::left("sidebar")
            .exact_size(theme::SIDEBAR_WIDTH)
            .resizable(false)
            .show_separator_line(false)
            .frame(theme::sidebar_frame())
            .show(ui, |ui| sidebar::show(self, ui));

        egui::CentralPanel::default()
            .frame(theme::central_frame(has_background))
            .show(ui, |ui| instance_view::show(self, ui));

        let ctx = ui.ctx().clone();
        dialogs::show(self, &ctx);
        self.toasts.show(&ctx);

        // Keep progress animations alive while something is running.
        if self.states.values().any(InstanceState::is_busy) {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Commands still queued may never run; persist the final state directly.
        if !self.keep_config_file
            && let Err(e) = self.config.save(&self.paths.config_file())
        {
            tracing::error!("failed to save config on exit: {e}");
        }
        // Do not hang the closing window on long blocking tasks (update
        // download, JRE extraction); running games are separate processes.
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}
