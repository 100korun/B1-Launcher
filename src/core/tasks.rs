//! UI ↔ background messaging. The UI sends [`Command`]s over a tokio channel;
//! background tasks answer with [`Event`]s over a std channel and wake the UI.

use std::path::PathBuf;
use std::sync::Arc;

use tokio::sync::mpsc::UnboundedReceiver;

use super::config::Config;
use super::error::LauncherError;
use super::net::Net;
use super::paths::Paths;
use super::version::manifest::{self, VersionManifest};

/// Requests from the UI to the background.
#[derive(Debug)]
pub enum Command {
    SaveConfig(Box<Config>),
    OpenPath(PathBuf),
    LoadManifest,
}

/// Notifications from the background to the UI.
#[derive(Debug)]
pub enum Event {
    Error { context: String, message: String },
    Info(String),
    ManifestLoaded(Result<VersionManifest, String>),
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
