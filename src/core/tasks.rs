//! UI ↔ background messaging. The UI sends [`Command`]s over a tokio channel;
//! background tasks answer with [`Event`]s over a std channel and wake the UI.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use tokio::sync::mpsc::UnboundedReceiver;

use super::background::{self, Background, Rgba};
use super::config::Config;
use super::crash::{self, Diagnosis};
use super::error::LauncherError;
use super::install::versions::{self, StoredVersion};
use super::instance::{Instance, Loader};
use super::launch::{self, LaunchReporter, LaunchRequest};
use super::mods::manage::{self, InstalledMod};
use super::mods::modrinth::{self, SearchResponse, SortIndex};
use super::mods::mrpack;
use super::mods::updates::{self, ModUpdate};
use super::net::{Net, run_blocking};
use super::paths::Paths;
use super::snapshot::{self, SnapshotInfo};
use super::version::loader::{self, LoaderVersion};
use super::version::manifest::{self, VersionManifest};

/// Requests from the UI to the background.
#[derive(Debug)]
pub enum Command {
    SaveConfig(Box<Config>),
    OpenPath(PathBuf),
    LoadManifest,
    /// Reserves a folder for a new instance (its id may change) and reports back.
    CreateInstance {
        instance: Instance,
        taken: Vec<String>,
    },
    LoadLoaderVersions {
        loader: Loader,
        mc_version: String,
    },
    Launch(Box<LaunchRequest>),
    Kill {
        instance_id: String,
    },
    DeleteInstanceDir {
        instance_id: String,
    },
    /// Renames an instance folder after its display name changed.
    RenameInstanceDir {
        old_id: String,
        name: String,
        taken: Vec<String>,
    },
    /// Checks mod dependencies of an instance (after installing mods).
    CheckModDeps {
        instance: Instance,
    },
    ListVersions,
    DeleteVersion(String),
    LoadMods {
        instance: Instance,
        request_id: u64,
    },
    SearchMods {
        request_id: u64,
        query: String,
        mc_version: String,
        loader: Loader,
        offset: u32,
        sort: SortIndex,
    },
    InstallMod {
        instance: Instance,
        project_id: String,
        /// For the snapshot taken before the install.
        title: String,
        installed: HashSet<String>,
    },
    SetModEnabled {
        instance: Instance,
        path: PathBuf,
        enabled: bool,
    },
    DeleteMod {
        instance: Instance,
        path: PathBuf,
    },
    CheckUpdates {
        instance: Instance,
        mods: Vec<InstalledMod>,
    },
    ApplyUpdates {
        instance: Instance,
        updates: Vec<ModUpdate>,
    },
    /// Asks for a `.mrpack` file and imports it.
    ImportMrpack {
        existing_ids: Vec<String>,
    },
    /// Asks where to save and exports the instance.
    ExportMrpack {
        instance: Instance,
    },
    /// Asks for a Java executable.
    PickJava,
    /// Works out why the game crashed.
    DiagnoseCrash {
        instance: Instance,
        log: Vec<String>,
        exit_code: Option<i32>,
        /// Unix seconds; older crash reports are ignored.
        launched_at: u64,
    },
    ListSnapshots {
        instance_id: String,
    },
    RestoreSnapshot {
        instance_id: String,
        snapshot_id: String,
    },
    /// Opens a file with the system's default program.
    OpenFile(PathBuf),
    /// Ask for an image file and copy it into `backgrounds/`.
    PickBackground {
        keep: Option<String>,
    },
    RenderBackground {
        background: Background,
        blur: u8,
    },
    CheckLauncherUpdate {
        manual: bool,
    },
    ApplyLauncherUpdate,
    RestartLauncher,
}

/// Notifications from the background to the UI.
#[derive(Debug)]
pub enum Event {
    Error {
        context: String,
        message: String,
    },
    ManifestLoaded(Result<VersionManifest, String>),
    VersionsListed(Result<Vec<StoredVersion>, String>),
    /// Installed mods do not fit together (before a launch or after an install).
    ModProblems {
        instance_id: String,
        problems: Vec<crate::core::mods::deps::Problem>,
        from_launch: bool,
    },
    InstanceDirRenamed {
        old_id: String,
        result: Result<String, String>,
    },
    InstanceCreated(Result<Instance, String>),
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
    ModsLoaded {
        instance_id: String,
        request_id: u64,
        result: Result<(Vec<InstalledMod>, Option<String>), String>,
    },
    SearchResults {
        request_id: u64,
        result: Result<SearchResponse, String>,
    },
    ModInstalled {
        instance_id: String,
        project_id: String,
        result: Result<Vec<String>, String>,
    },
    /// Files in `mods/` changed; the UI should reload the list.
    ModsChanged {
        instance_id: String,
    },
    UpdatesFound {
        instance_id: String,
        result: Result<Vec<ModUpdate>, String>,
    },
    UpdatesApplied {
        instance_id: String,
        result: Result<usize, String>,
    },
    ImportProgress {
        stage: String,
        done: u64,
        total: u64,
    },
    /// `Ok(None)` when the user cancelled the file dialog.
    ImportFinished(Result<Option<Instance>, String>),
    ExportFinished {
        instance_id: String,
        result: Result<Option<PathBuf>, String>,
    },
    JavaPicked(PathBuf),
    CrashDiagnosed {
        instance_id: String,
        /// The launch this diagnosis is about (`InstanceState::launched_at`).
        launched_at: u64,
        /// `None`: the game exited normally and left no crash report.
        diagnosis: Option<Diagnosis>,
    },
    SnapshotsListed {
        instance_id: String,
        result: Result<Vec<SnapshotInfo>, String>,
    },
    SnapshotRestored {
        instance_id: String,
        result: Result<(), String>,
    },
    BackgroundImported(Result<String, String>),
    BackgroundRendered {
        background: Background,
        blur: u8,
        result: Result<Option<Vec<Rgba>>, String>,
    },
    LauncherUpdateChecked {
        manual: bool,
        result: Result<Option<String>, String>,
    },
    LauncherUpdateApplied(Result<String, String>),
    /// A new launcher process was started; this one should close.
    Quit,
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
            // A small write done right here: it keeps saves in order and does
            // not queue behind hash checks in the blocking pool.
            let path = ctx.paths.config_file();
            let result = tokio::task::block_in_place(|| config.save(&path));
            if let Err(e) = result {
                ctx.events.error(
                    crate::core::i18n::t("Сохранение настроек", "Saving settings"),
                    &e,
                );
            }
        }
        Command::CreateInstance {
            mut instance,
            taken,
        } => {
            let paths = ctx.paths.clone();
            let events = ctx.events.clone();
            tokio::spawn(async move {
                let name = instance.name.clone();
                let result = super::net::run_blocking(move || {
                    super::instance::reserve_dir(&paths, &name, &taken)
                })
                .await
                .map(|id| {
                    instance.id = id;
                    instance
                })
                .map_err(|e| e.to_string());
                events.send(Event::InstanceCreated(result));
            });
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
                    Err(LauncherError::Cancelled) => ctx.events.send(Event::GameExited {
                        instance_id,
                        code: None,
                    }),
                    Err(LauncherError::ModProblems(problems)) => {
                        ctx.events.send(Event::ModProblems {
                            instance_id,
                            problems,
                            from_launch: true,
                        })
                    }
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
        Command::RenameInstanceDir {
            old_id,
            name,
            taken,
        } => {
            let ctx = ctx.clone();
            tokio::spawn(async move {
                let paths = ctx.paths.clone();
                let id = old_id.clone();
                let result =
                    run_blocking(move || super::instance::rename_dir(&paths, &id, &name, &taken))
                        .await
                        .map_err(|e| e.to_string());
                ctx.events
                    .send(Event::InstanceDirRenamed { old_id, result });
            });
        }
        Command::CheckModDeps { instance } => {
            let ctx = ctx.clone();
            tokio::spawn(async move {
                if !matches!(instance.loader, Loader::Fabric | Loader::Quilt) {
                    return;
                }
                let mods_dir = ctx.paths.instance_dir(&instance.id).join("mods");
                let env = crate::core::mods::deps::Environment {
                    minecraft: instance.mc_version.clone(),
                    loader: instance.loader_version.clone().map(|v| {
                        let id = if instance.loader == Loader::Quilt {
                            "quilt_loader"
                        } else {
                            "fabricloader"
                        };
                        (id.to_string(), v)
                    }),
                    quilt: instance.loader == Loader::Quilt,
                };
                let result = run_blocking(move || {
                    let mods = crate::core::mods::deps::scan(&mods_dir, env.quilt)?;
                    Ok(crate::core::mods::deps::check(&mods, &env))
                })
                .await;
                if let Ok(problems) = result
                    && !problems.is_empty()
                {
                    ctx.events.send(Event::ModProblems {
                        instance_id: instance.id,
                        problems,
                        from_launch: false,
                    });
                }
            });
        }
        Command::ListVersions => {
            let ctx = ctx.clone();
            tokio::spawn(async move {
                let paths = ctx.paths.clone();
                let result = run_blocking(move || versions::list(&paths))
                    .await
                    .map_err(|e| e.to_string());
                ctx.events.send(Event::VersionsListed(result));
            });
        }
        Command::DeleteVersion(id) => {
            let ctx = ctx.clone();
            tokio::spawn(async move {
                let paths = ctx.paths.clone();
                if let Err(e) = run_blocking(move || {
                    versions::delete(&paths, &id)?;
                    Ok(())
                })
                .await
                {
                    ctx.events.error(
                        crate::core::i18n::t("Удаление версии", "Deleting a version"),
                        &e,
                    );
                }
                let paths = ctx.paths.clone();
                let result = run_blocking(move || versions::list(&paths))
                    .await
                    .map_err(|e| e.to_string());
                ctx.events.send(Event::VersionsListed(result));
            });
        }
        Command::DeleteInstanceDir { instance_id } => {
            let dir = ctx.paths.instance_dir(&instance_id);
            let events = ctx.events.clone();
            tokio::spawn(async move {
                match tokio::fs::remove_dir_all(&dir).await {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => events.error(
                        crate::core::i18n::t("Удаление сборки", "Deleting an instance"),
                        &LauncherError::io(dir.display().to_string(), e),
                    ),
                }
            });
        }
        Command::LoadMods {
            instance,
            request_id,
        } => {
            let ctx = ctx.clone();
            tokio::spawn(async move {
                let result = manage::load(&ctx.net, &ctx.paths, &instance.id)
                    .await
                    .map_err(|e| e.to_string());
                ctx.events.send(Event::ModsLoaded {
                    instance_id: instance.id,
                    request_id,
                    result,
                });
            });
        }
        Command::SearchMods {
            request_id,
            query,
            mc_version,
            loader,
            offset,
            sort,
        } => {
            let ctx = ctx.clone();
            tokio::spawn(async move {
                let result = modrinth::search(&ctx.net, &query, &mc_version, loader, offset, sort)
                    .await
                    .map_err(|e| e.to_string());
                ctx.events.send(Event::SearchResults { request_id, result });
            });
        }
        Command::InstallMod {
            instance,
            project_id,
            title,
            installed,
        } => {
            let ctx = ctx.clone();
            tokio::spawn(async move {
                let paths = ctx.paths.clone();
                let (id, played) = (instance.id.clone(), instance.last_played);
                let taken =
                    run_blocking(move || snapshot::create_for_install(&paths, &id, title, played))
                        .await;
                if let Err(e) = taken {
                    snapshot_failed(&ctx, &e);
                }
                let result =
                    manage::install(&ctx.net, &ctx.paths, &instance, &project_id, &installed)
                        .await
                        .map_err(|e| e.to_string());
                ctx.events.send(Event::ModInstalled {
                    instance_id: instance.id,
                    project_id,
                    result,
                });
            });
        }
        Command::SetModEnabled {
            instance,
            path,
            enabled,
        } => {
            let ctx = ctx.clone();
            tokio::spawn(async move {
                let result = super::net::run_blocking(move || {
                    manage::set_enabled(&path, enabled).map(|_| ())
                })
                .await;
                if let Err(e) = result {
                    ctx.events.error(
                        crate::core::i18n::t("Переключение мода", "Toggling a mod"),
                        &e,
                    );
                }
                ctx.events.send(Event::ModsChanged {
                    instance_id: instance.id,
                });
            });
        }
        Command::DeleteMod { instance, path } => {
            let ctx = ctx.clone();
            tokio::spawn(async move {
                let result = super::net::run_blocking(move || manage::remove(&path)).await;
                if let Err(e) = result {
                    ctx.events
                        .error(crate::core::i18n::t("Удаление мода", "Deleting a mod"), &e);
                }
                ctx.events.send(Event::ModsChanged {
                    instance_id: instance.id,
                });
            });
        }
        Command::CheckUpdates { instance, mods } => {
            let ctx = ctx.clone();
            tokio::spawn(async move {
                let result = updates::check(&ctx.net, &instance, &mods)
                    .await
                    .map_err(|e| e.to_string());
                ctx.events.send(Event::UpdatesFound {
                    instance_id: instance.id,
                    result,
                });
            });
        }
        Command::ApplyUpdates {
            instance,
            updates: list,
        } => {
            let ctx = ctx.clone();
            tokio::spawn(async move {
                let reason = snapshot::Reason::Update { count: list.len() };
                take_snapshot(&ctx, &instance.id, reason).await;
                let mut applied = 0;
                let mut errors = Vec::new();
                // Sequential: each update replaces a file in the same folder.
                for update in &list {
                    match updates::apply(&ctx.net, &ctx.paths, &instance, update).await {
                        Ok(()) => applied += 1,
                        Err(e) => errors.push(format!("{}: {e}", update.title)),
                    }
                }
                let result = if errors.is_empty() {
                    Ok(applied)
                } else {
                    Err(errors.join("\n"))
                };
                ctx.events.send(Event::UpdatesApplied {
                    instance_id: instance.id,
                    result,
                });
            });
        }
        Command::ImportMrpack { existing_ids } => {
            let ctx = ctx.clone();
            tokio::spawn(async move {
                let picked = rfd::AsyncFileDialog::new()
                    .set_title(crate::core::i18n::t(
                        "Импорт сборки .mrpack",
                        "Importing a .mrpack instance",
                    ))
                    .add_filter(
                        crate::core::i18n::t("Сборка Modrinth", "Modrinth instance"),
                        &["mrpack"],
                    )
                    .pick_file()
                    .await;
                let Some(file) = picked else {
                    ctx.events.send(Event::ImportFinished(Ok(None)));
                    return;
                };
                ctx.events.send(Event::ImportProgress {
                    stage: crate::core::i18n::t("Распаковка", "Unpacking").into(),
                    done: 0,
                    total: 0,
                });
                let events = ctx.events.clone();
                let result = mrpack::import(
                    &ctx.net,
                    &ctx.paths,
                    file.path(),
                    &existing_ids,
                    move |done, total| {
                        events.send(Event::ImportProgress {
                            stage: crate::core::i18n::t("Загрузка файлов", "Downloading files")
                                .into(),
                            done,
                            total,
                        })
                    },
                )
                .await
                .map(Some)
                .map_err(|e| e.to_string());
                ctx.events.send(Event::ImportFinished(result));
            });
        }
        Command::ExportMrpack { instance } => {
            let ctx = ctx.clone();
            tokio::spawn(async move {
                let picked = rfd::AsyncFileDialog::new()
                    .set_title(crate::core::i18n::t(
                        "Экспорт сборки",
                        "Exporting the instance",
                    ))
                    .add_filter(
                        crate::core::i18n::t("Сборка Modrinth", "Modrinth instance"),
                        &["mrpack"],
                    )
                    .set_file_name(format!("{}.mrpack", sanitize_file_name(&instance.name)))
                    .save_file()
                    .await;
                let result = match picked {
                    None => Ok(None),
                    Some(file) => {
                        let mut path = file.path().to_path_buf();
                        if path.extension().is_none_or(|e| e != "mrpack") {
                            path.set_extension("mrpack");
                        }
                        mrpack::export(&ctx.net, &ctx.paths, &instance, &path)
                            .await
                            .map(|()| Some(path))
                            .map_err(|e| e.to_string())
                    }
                };
                ctx.events.send(Event::ExportFinished {
                    instance_id: instance.id,
                    result,
                });
            });
        }
        Command::PickBackground { keep } => {
            let ctx = ctx.clone();
            tokio::spawn(async move {
                let Some(file) = rfd::AsyncFileDialog::new()
                    .set_title(crate::core::i18n::t(
                        "Выберите картинку для фона",
                        "Choose a background image",
                    ))
                    .add_filter("PNG, JPG, WebP, GIF", background::IMAGE_EXTENSIONS)
                    .pick_file()
                    .await
                else {
                    return;
                };
                let source = file.path().to_path_buf();
                let paths = ctx.paths.clone();
                let result =
                    run_blocking(move || background::import(&paths, &source, keep.as_deref()))
                        .await
                        .map_err(|e| e.to_string());
                ctx.events.send(Event::BackgroundImported(result));
            });
        }
        Command::RenderBackground { background, blur } => {
            let ctx = ctx.clone();
            tokio::spawn(async move {
                let paths = ctx.paths.clone();
                let bg = background.clone();
                let result = run_blocking(move || background::render(&paths, &bg, blur))
                    .await
                    .map_err(|e| e.to_string());
                ctx.events.send(Event::BackgroundRendered {
                    background,
                    blur,
                    result,
                });
            });
        }
        Command::PickJava => {
            let events = ctx.events.clone();
            tokio::spawn(async move {
                let mut dialog = rfd::AsyncFileDialog::new()
                    .set_title(crate::core::i18n::t("Выберите Java", "Choose Java"));
                if cfg!(windows) {
                    dialog = dialog.add_filter("Java", &["exe"]);
                }
                if let Some(file) = dialog.pick_file().await {
                    events.send(Event::JavaPicked(file.path().to_path_buf()));
                }
            });
        }
        Command::DiagnoseCrash {
            instance,
            log,
            exit_code,
            launched_at,
        } => {
            let ctx = ctx.clone();
            tokio::spawn(async move {
                let dir = ctx.paths.instance_dir(&instance.id);
                let with_mods = instance.loader.supports_mods();
                // Forge / NeoForge show their own error screen on broken
                // mods and then exit normally: only a fresh crash report
                // tells that something went wrong.
                let normal_exit = matches!(exit_code, Some(0) | None);
                let result = run_blocking(move || {
                    let input = crash::collect(&dir, log, exit_code, launched_at);
                    if normal_exit && input.crash_report.is_none() && input.jvm_report.is_none() {
                        return Ok(None);
                    }
                    let index = if with_mods {
                        crash::ModIndex::build(&dir.join("mods"))
                    } else {
                        crash::ModIndex::default()
                    };
                    Ok(Some(crash::analyze(&input, &index)))
                })
                .await;
                let diagnosis = result.unwrap_or_else(|e| {
                    ctx.events
                        .error(crate::core::i18n::t("Разбор вылета", "Crash analysis"), &e);
                    // Still answer, so the UI stops waiting.
                    (!normal_exit).then(|| Diagnosis {
                        exit_code,
                        causes: vec![crash::Cause::Unknown],
                        ..Default::default()
                    })
                });
                ctx.events.send(Event::CrashDiagnosed {
                    instance_id: instance.id,
                    launched_at,
                    diagnosis,
                });
            });
        }
        Command::ListSnapshots { instance_id } => {
            let ctx = ctx.clone();
            tokio::spawn(async move {
                let paths = ctx.paths.clone();
                let id = instance_id.clone();
                let result = run_blocking(move || snapshot::list(&paths, &id))
                    .await
                    .map_err(|e| e.to_string());
                ctx.events.send(Event::SnapshotsListed {
                    instance_id,
                    result,
                });
            });
        }
        Command::RestoreSnapshot {
            instance_id,
            snapshot_id,
        } => {
            let ctx = ctx.clone();
            tokio::spawn(async move {
                let paths = ctx.paths.clone();
                let id = instance_id.clone();
                let result = run_blocking(move || snapshot::restore(&paths, &id, &snapshot_id))
                    .await
                    .map_err(|e| e.to_string());
                ctx.events.send(Event::SnapshotRestored {
                    instance_id: instance_id.clone(),
                    result,
                });
                let paths = ctx.paths.clone();
                let id = instance_id.clone();
                let result = run_blocking(move || snapshot::list(&paths, &id))
                    .await
                    .map_err(|e| e.to_string());
                ctx.events.send(Event::SnapshotsListed {
                    instance_id,
                    result,
                });
            });
        }
        Command::OpenFile(path) => {
            let events = ctx.events.clone();
            tokio::spawn(async move {
                let result = super::net::run_blocking(move || {
                    open::that_detached(&path)
                        .map_err(|e| LauncherError::io(path.display().to_string(), e))
                })
                .await;
                if let Err(e) = result {
                    events.error(crate::core::i18n::t("Открытие файла", "Opening a file"), &e);
                }
            });
        }
        Command::CheckLauncherUpdate { manual } => {
            let events = ctx.events.clone();
            tokio::spawn(async move {
                let result = super::updater::check().await.map_err(|e| e.to_string());
                events.send(Event::LauncherUpdateChecked { manual, result });
            });
        }
        Command::ApplyLauncherUpdate => {
            let events = ctx.events.clone();
            tokio::spawn(async move {
                let result = super::updater::apply().await.map_err(|e| e.to_string());
                events.send(Event::LauncherUpdateApplied(result));
            });
        }
        Command::RestartLauncher => match super::updater::restart() {
            Ok(()) => ctx.events.send(Event::Quit),
            Err(e) => ctx
                .events
                .error(crate::core::i18n::t("Перезапуск", "Restart"), &e),
        },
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
                    events.error(
                        crate::core::i18n::t("Открытие папки", "Opening a folder"),
                        &e,
                    );
                }
            });
        }
    }
}

/// Saves `mods/` and `config/` before they change. A failure is reported but
/// does not stop the install or update.
async fn take_snapshot(ctx: &Ctx, instance_id: &str, reason: snapshot::Reason) {
    let paths = ctx.paths.clone();
    let id = instance_id.to_string();
    if let Err(e) = run_blocking(move || snapshot::create(&paths, &id, reason)).await {
        snapshot_failed(ctx, &e);
    }
}

fn snapshot_failed(ctx: &Ctx, e: &LauncherError) {
    ctx.events.error(
        crate::core::i18n::t("Снимок сборки", "Instance snapshot"),
        e,
    );
}

/// Replaces characters that are invalid in file names.
fn sanitize_file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if "<>:\"/\\|?*".contains(c) || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches('.');
    if trimmed.is_empty() {
        "modpack".into()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::sanitize_file_name;

    #[test]
    fn file_names() {
        assert_eq!(sanitize_file_name("My: Pack?"), "My_ Pack_");
        assert_eq!(sanitize_file_name("  ..."), "modpack");
        assert_eq!(sanitize_file_name("Сборка"), "Сборка");
    }
}
