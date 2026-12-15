//! UI ↔ background messaging. The UI sends [`Command`]s over a tokio channel;
//! background tasks answer with [`Event`]s over a std channel and wake the UI.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use tokio::sync::mpsc::UnboundedReceiver;

use super::config::Config;
use super::error::LauncherError;
use super::instance::Loader;
use super::launch::{self, LaunchReporter, LaunchRequest};
use super::net::Net;
use super::paths::Paths;
use super::version::loader::{self, LoaderVersion};
use super::version::manifest::{self, VersionManifest};

/// Requests from the UI to the background.
#[derive(Debug)]
pub enum Command {
    SaveConfig(Box<Config>),
    OpenPath(PathBuf),
    LoadManifest,
    LoadLoaderVersions { loader: Loader, mc_version: String },
    Launch(Box<LaunchRequest>),
    Kill { instance_id: String },
    DeleteInstanceDir { instance_id: String },
}

/// Notifications from the background to the UI.
#[derive(Debug)]
pub enum Event {
    Error {
        context: String,
        message: String,
    },
    Info(String),
    ManifestLoaded(Result<VersionManifest, String>),
    LoaderVersionsLoaded {
        loader: Loader,
        mc_version: String,
        result: Result<Vec<LoaderVersion>, String>,
    },
    Progress {
        instance_id: String,
        stage: String,
        done: u64,
        total: u64,
    },
    Log {
        instance_id: String,
        line: String,
    },
    GameStarted {
        instance_id: String,
    },
    GameExited {
        instance_id: String,
        code: Option<i32>,
    },
    LaunchFailed {
        instance_id: String,
        message: String,
    },
}

/// Something that can wake the UI thread (an `egui::Context` in the app).
pub trait Waker: Send + Sync + 'static {
    fn wake(&self);
}

/// Cloneable handle used by background tasks to report events.
#[derive(Clone)]
pub struct EventSink {
    tx: std::sync::mpsc::Sender<Event>,
    waker: Arc<dyn Waker>,
}

impl EventSink {
    pub fn new(tx: std::sync::mpsc::Sender<Event>, waker: Arc<dyn Waker>) -> Self {
        Self { tx, waker }
    }

    pub fn send(&self, event: Event) {
        // The receiver only disappears when the app is shutting down.
        let _ = self.tx.send(event);
        self.waker.wake();
    }

    pub fn error(&self, context: impl Into<String>, err: &LauncherError) {
        self.send(Event::Error {
            context: context.into(),
            message: err.to_string(),
        });
    }
}

/// Shared state for background tasks.
#[derive(Clone)]
pub struct Ctx {
    pub paths: Paths,
    pub net: Net,
    pub events: EventSink,
    /// Kill switches of running games by instance id.
    pub running: Arc<Mutex<HashMap<String, tokio::sync::oneshot::Sender<()>>>>,
}

impl Ctx {
    pub fn new(paths: Paths, net: Net, events: EventSink) -> Self {
        Self {
            paths,
            net,
            events,
            running: Arc::default(),
        }
    }
}

#[derive(Clone)]
struct Reporter {
    events: EventSink,
    instance_id: String,
}

impl LaunchReporter for Reporter {
    fn stage(&self, stage: &str, done: u64, total: u64) {
        self.events.send(Event::Progress {
            instance_id: self.instance_id.clone(),
            stage: stage.to_string(),
            done,
            total,
        });
    }

    fn line(&self, line: String) {
        self.events.send(Event::Log {
            instance_id: self.instance_id.clone(),
            line,
        });
    }

    fn started(&self) {
        self.events.send(Event::GameStarted {
            instance_id: self.instance_id.clone(),
        });
    }
}

/// Receives commands until the UI drops its sender.
pub async fn run_dispatcher(mut rx: UnboundedReceiver<Command>, ctx: Ctx) {
    while let Some(cmd) = rx.recv().await {
        handle(cmd, &ctx).await;
    }
}

async fn handle(cmd: Command, ctx: &Ctx) {
    match cmd {
        // Saved inline (not spawned) so writes keep their order.
        Command::SaveConfig(config) => {
            let path = ctx.paths.config_file();
            let result = super::net::run_blocking(move || config.save(&path)).await;
            if let Err(e) = result {
                ctx.events.error("Сохранение настроек", &e);
            }
        }
        Command::LoadManifest => {
            let ctx = ctx.clone();
            tokio::spawn(async move {
                let result = manifest::fetch_manifest(&ctx.net, &ctx.paths)
                    .await
                    .map_err(|e| e.to_string());
                ctx.events.send(Event::ManifestLoaded(result));
            });
        }
        Command::LoadLoaderVersions { loader, mc_version } => {
            let ctx = ctx.clone();
            tokio::spawn(async move {
                let result = loader::fetch_versions(&ctx.net, loader, &mc_version)
                    .await
                    .map_err(|e| e.to_string());
                ctx.events.send(Event::LoaderVersionsLoaded {
                    loader,
                    mc_version,
                    result,
                });
            });
        }
        Command::Launch(req) => {
            let ctx = ctx.clone();
            tokio::spawn(async move {
                let instance_id = req.instance.id.clone();
                let (kill_tx, kill_rx) = tokio::sync::oneshot::channel();
                if let Ok(mut running) = ctx.running.lock() {
                    running.insert(instance_id.clone(), kill_tx);
                }
                let reporter = Reporter {
                    events: ctx.events.clone(),
                    instance_id: instance_id.clone(),
                };
                let result = launch::launch(&ctx.net, &ctx.paths, *req, reporter, kill_rx).await;
                if let Ok(mut running) = ctx.running.lock() {
                    running.remove(&instance_id);
                }
                match result {
                    Ok(code) => ctx.events.send(Event::GameExited { instance_id, code }),
                    Err(e) => ctx.events.send(Event::LaunchFailed {
                        instance_id,
                        message: e.to_string(),
                    }),
                }
            });
        }
        Command::Kill { instance_id } => {
            let sender = ctx
                .running
                .lock()
                .ok()
                .and_then(|mut running| running.remove(&instance_id));
            if let Some(sender) = sender {
                let _ = sender.send(());
            }
        }
        Command::DeleteInstanceDir { instance_id } => {
            let dir = ctx.paths.instance_dir(&instance_id);
            let events = ctx.events.clone();
            tokio::spawn(async move {
                match tokio::fs::remove_dir_all(&dir).await {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => events.error(
                        "Удаление сборки",
                        &LauncherError::io(dir.display().to_string(), e),
                    ),
                }
            });
        }
        Command::OpenPath(path) => {
            let events = ctx.events.clone();
            tokio::spawn(async move {
                let result = super::net::run_blocking(move || {
                    std::fs::create_dir_all(&path)
                        .map_err(|e| LauncherError::io(path.display().to_string(), e))?;
                    open::that_detached(&path)
                        .map_err(|e| LauncherError::io(path.display().to_string(), e))
                })
                .await;
                if let Err(e) = result {
                    events.error("Открытие папки", &e);
                }
            });
        }
    }
}
