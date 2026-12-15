//! Application state and the eframe entry points.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use eframe::egui;
use tokio::sync::mpsc::UnboundedSender;

use crate::core::config::Config;
use crate::core::instance::{Instance, Loader};
use crate::core::launch::LaunchRequest;
use crate::core::net::Net;
use crate::core::paths::Paths;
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

/// Per-instance runtime state (not persisted).
#[derive(Debug)]
pub struct InstanceState {
    pub status: RunStatus,
    pub logs: VecDeque<String>,
    pub last_error: Option<String>,
}

impl Default for InstanceState {
    fn default() -> Self {
        Self {
            status: RunStatus::Idle,
            logs: VecDeque::new(),
            last_error: None,
        }
    }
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Mods,
    Browse,
    Settings,
    Logs,
}

struct CtxWaker(egui::Context);

impl Waker for CtxWaker {
    fn wake(&self) {
        self.0.request_repaint();
    }
}

pub struct App {
    /// Kept alive for the lifetime of the app; background work runs here.
    _runtime: tokio::runtime::Runtime,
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
        if let Some(err) = startup_error {
            toasts.error(err);
        }

        match Net::new() {
            Ok(net) => {
                let ctx = tasks::Ctx::new(paths.clone(), net, events);
                runtime.spawn(tasks::run_dispatcher(cmd_rx, ctx));
            }
            Err(e) => toasts.error(format!("Не удалось инициализировать сеть: {e}")),
        }

        let mut app = Self {
            _runtime: runtime,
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
            hidden_for_game: false,
        };
        if app.config.selected_instance.is_none() {
            app.config.selected_instance = app.config.instances.first().map(|i| i.id.clone());
        }
        if let Some(inst) = app.selected_instance() {
            app.tab = default_tab(inst);
        }
        app.ensure_manifest();
        app
    }

    pub fn send(&mut self, cmd: Command) {
        if self.cmd_tx.send(cmd).is_err() {
            self.toasts
                .error("Фоновые задачи остановлены, перезапустите лаунчер");
        }
    }

    pub fn save_config(&mut self) {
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

    pub fn delete_instance(&mut self, id: &str) {
        if self.states.get(id).is_some_and(InstanceState::is_busy) {
            self.toasts
                .error("Нельзя удалить сборку, пока она запускается или запущена");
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
        let Some(instance) = self.config.instance(id).cloned() else {
            return;
        };
        if self.state(id).is_busy() {
            return;
        }
        let Some(account) = self.config.selected_account().cloned() else {
            self.toasts.error("Сначала добавьте ник внизу слева");
            self.dialog = Some(Dialog::accounts());
            return;
        };
        let settings = self.config.settings.clone();
        {
            let state = self.state(id);
            state.status = RunStatus::Preparing {
                stage: "Подготовка".into(),
                done: 0,
                total: 0,
            };
            state.last_error = None;
            state.logs.clear();
        }
        if let Some(inst) = self.config.instance_mut(id) {
            inst.last_played = Some(crate::core::instance::now_unix());
        }
        self.save_config();
        self.send(Command::Launch(Box::new(LaunchRequest {
            instance,
            account,
            settings,
        })));
    }

    pub fn kill(&mut self, id: &str) {
        self.send(Command::Kill {
            instance_id: id.to_string(),
        });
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
            Event::Error { context, message } => {
                self.toasts.error(format!("{context}: {message}"));
            }
            Event::Info(text) => self.toasts.info(text),
            Event::ManifestLoaded(result) => self.manifest = result.into(),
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
                let state = self.state(&instance_id);
                if state.status != RunStatus::Running {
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
                let state = self.state(&instance_id);
                state.status = RunStatus::Idle;
                let message = match code {
                    Some(0) | None => "[B1 Launcher] Игра закрыта".to_string(),
                    Some(code) => format!("[B1 Launcher] Игра завершилась с кодом {code}"),
                };
                state.push_log(message);
                if let Some(code) = code.filter(|c| *c != 0) {
                    state.last_error = Some(format!(
                        "Игра завершилась с ошибкой (код {code}). Подробности во вкладке «Логи»."
                    ));
                    self.tab = Tab::Logs;
                }
                self.restore_window(ctx);
            }
            Event::LaunchFailed {
                instance_id,
                message,
            } => {
                let state = self.state(&instance_id);
                state.status = RunStatus::Idle;
                state.push_log(format!("[B1 Launcher] Ошибка: {message}"));
                state.last_error = Some(message.clone());
                self.toasts
                    .error(format!("Не удалось запустить: {message}"));
                self.restore_window(ctx);
            }
        }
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
        egui::Panel::left("sidebar")
            .exact_size(theme::SIDEBAR_WIDTH)
            .resizable(false)
            .show_separator_line(false)
            .frame(theme::sidebar_frame())
            .show(ui, |ui| sidebar::show(self, ui));

        egui::CentralPanel::default()
            .frame(theme::central_frame())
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
        if let Err(e) = self.config.save(&self.paths.config_file()) {
            tracing::error!("failed to save config on exit: {e}");
        }
    }
}
