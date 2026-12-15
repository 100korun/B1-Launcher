//! Application state and the eframe entry points.

use std::sync::Arc;
use std::sync::mpsc::Receiver;

use eframe::egui;
use tokio::sync::mpsc::UnboundedSender;

use crate::core::config::Config;
use crate::core::net::Net;
use crate::core::paths::Paths;
use crate::core::tasks::{self, Command, Event, EventSink, Waker};
use crate::core::version::manifest::VersionManifest;
use crate::ui::widgets::Toasts;
use crate::ui::{instance_view, sidebar, theme};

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
                let ctx = tasks::Ctx {
                    paths: paths.clone(),
                    net,
                    events,
                };
                runtime.spawn(tasks::run_dispatcher(cmd_rx, ctx));
            }
            Err(e) => toasts.error(format!("Не удалось инициализировать сеть: {e}")),
        }

        Self {
            _runtime: runtime,
            cmd_tx,
            ev_rx,
            paths,
            config,
            toasts,
            manifest: LoadState::Idle,
        }
    }

    /// Starts loading the version manifest unless it is loaded or loading.
    pub fn ensure_manifest(&mut self) {
        if matches!(self.manifest, LoadState::Idle | LoadState::Failed(_)) {
            self.manifest = LoadState::Loading;
            self.send(Command::LoadManifest);
        }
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

    fn process_events(&mut self) {
        while let Ok(event) = self.ev_rx.try_recv() {
            match event {
                Event::Error { context, message } => {
                    self.toasts.error(format!("{context}: {message}"));
                }
                Event::Info(text) => self.toasts.info(text),
                Event::ManifestLoaded(result) => self.manifest = result.into(),
            }
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, _ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.process_events();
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
        self.toasts.show(&ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Commands still queued may never run; persist the final state directly.
        if let Err(e) = self.config.save(&self.paths.config_file()) {
            tracing::error!("failed to save config on exit: {e}");
        }
    }
}
