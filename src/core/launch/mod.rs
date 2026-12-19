//! Preparing and starting an instance.

pub mod args;
pub mod options;
pub mod process;

use std::collections::HashMap;
use std::path::PathBuf;

use tokio::sync::oneshot;

use crate::core::account::Account;
use crate::core::config::Settings;
use crate::core::error::{IoContext, LauncherError, Result};
use crate::core::install::{assets, client, forge, java, libraries};
use crate::core::instance::{Instance, Loader};
use crate::core::mods::deps;
use crate::core::net::{self, Net};
use crate::core::paths::Paths;
use crate::core::version::loader;
use crate::core::version::manifest::VersionJson;
use crate::core::version::rules::Env;

pub const LAUNCHER_NAME: &str = "b1-launcher";

/// Everything needed to start an instance.
#[derive(Debug, Clone)]
pub struct LaunchRequest {
    pub instance: Instance,
    pub account: Account,
    pub settings: Settings,
    /// Start even if installed mods report dependency problems.
    pub skip_mod_check: bool,
}

/// Progress/output callbacks for a launch.
pub trait LaunchReporter: Send + Sync + Clone + 'static {
    fn stage(&self, stage: &str, done: u64, total: u64);
    fn line(&self, line: String);
    fn started(&self);
}

/// The instance's loader version, or the recommended one when unset.
async fn loader_version(net: &Net, instance: &Instance) -> Result<String> {
    if let Some(v) = instance.loader_version.clone() {
        return Ok(v);
    }
    let versions = loader::fetch_versions(net, instance.loader, &instance.mc_version).await?;
    loader::recommended(&versions)
        .map(|v| v.version.clone())
        .ok_or_else(|| {
            LauncherError::Unsupported(crate::tr!(
                "нет версий {} для Minecraft {}",
                "no {} versions for Minecraft {}",
                instance.loader.label(),
                instance.mc_version
            ))
        })
}

/// Applies a Fabric/Quilt profile (if any) on top of vanilla.
pub async fn resolve_version(
    net: &Net,
    paths: &Paths,
    instance: &Instance,
    vanilla: VersionJson,
) -> Result<VersionJson> {
    if !instance.loader.supports_mods() {
        return Ok(vanilla);
    }
    let loader_version = loader_version(net, instance).await?;
    let profile = loader::fetch_profile(
        net,
        paths,
        instance.loader,
        &instance.mc_version,
        &loader_version,
    )
    .await?;
    Ok(loader::merge(vanilla, profile))
}

/// Downloads what is missing and runs the game until it exits.
/// Sending on `kill` (or dropping its sender) cancels the preparation or
/// stops the running game.
pub async fn launch(
    net: &Net,
    paths: &Paths,
    req: LaunchRequest,
    reporter: impl LaunchReporter,
    mut kill: oneshot::Receiver<()>,
) -> Result<Option<i32>> {
    let share_options = req.settings.share_game_options;
    let mc_version = req.instance.mc_version.clone();
    let (java_path, command, game_dir) = tokio::select! {
        prepared = prepare(net, paths, req, reporter.clone()) => prepared?,
        _ = &mut kill => return Err(LauncherError::Cancelled),
    };
    let r_line = reporter.clone();
    let r_started = reporter.clone();
    let result = process::run(
        &java_path,
        &command,
        &game_dir,
        move |line| r_line.line(line),
        move || r_started.started(),
        kill,
    )
    .await;
    if share_options {
        // The settings the player left the game with go to other instances.
        let paths = paths.clone();
        let saved =
            net::run_blocking(move || options::save_shared(&paths, &game_dir, &mc_version)).await;
        if let Err(e) = saved {
            tracing::warn!("could not remember game settings: {e}");
        }
    }
    result
}

/// Downloads what is missing and builds the Java command line.
async fn prepare(
    net: &Net,
    paths: &Paths,
    req: LaunchRequest,
    reporter: impl LaunchReporter,
) -> Result<(PathBuf, Vec<String>, PathBuf)> {
    let LaunchRequest {
        instance,
        account,
        settings,
        skip_mod_check,
    } = req;
    let env = Env::current();
    let game_dir = paths.instance_dir(&instance.id);
    tokio::fs::create_dir_all(&game_dir).await.ctx(&game_dir)?;
    {
        let dir = game_dir.clone();
        let language = settings.language;
        let mc = instance.mc_version.clone();
        let share = settings.share_game_options;
        let shared_paths = paths.clone();
        net::run_blocking(move || {
            if share && let Err(e) = options::apply_shared(&shared_paths, &dir, &mc) {
                // Not worth failing the launch over.
                tracing::warn!("could not apply shared game settings: {e}");
            }
            options::ensure(&dir, language, &mc)
        })
        .await?;
    }

    reporter.stage(
        crate::core::i18n::t("Загрузка версии", "Downloading the version"),
        0,
        1,
    );
    let vanilla = client::vanilla_version(net, paths, &instance.mc_version).await?;
    let mut client_jar =
        client::download_client(net, paths, &vanilla, &instance.mc_version).await?;
    let version = if instance.loader.uses_installer() {
        // Forge/NeoForge installers run Java tools, so Java comes first.
        let loader_version = loader_version(net, &instance).await?;
        reporter.stage(
            crate::core::i18n::t("Подготовка Java", "Preparing Java"),
            0,
            1,
        );
        let java = {
            let r = reporter.clone();
            resolve_java(
                net,
                paths,
                &instance,
                &settings,
                vanilla.java_major(),
                move |done, total| {
                    r.stage(
                        crate::core::i18n::t("Загрузка Java", "Downloading Java"),
                        done,
                        total,
                    )
                },
            )
            .await?
        };
        let r = reporter.clone();
        let profile = forge::ensure_installed(
            net,
            paths,
            forge::Request {
                loader: instance.loader,
                mc: &instance.mc_version,
                version: &loader_version,
                client_jar: &client_jar,
                java: &java,
            },
            move |stage, done, total| r.stage(stage, done, total),
        )
        .await?;
        let version = loader::merge(vanilla.clone(), profile);
        client_jar = copy_client_jar(paths, &version, &client_jar).await?;
        version
    } else {
        resolve_version(net, paths, &instance, vanilla.clone()).await?
    };
    let logging_arg = client::logging_argument(net, paths, &vanilla).await?;

    if !skip_mod_check && matches!(instance.loader, Loader::Fabric | Loader::Quilt) {
        reporter.stage(
            crate::core::i18n::t("Проверка модов", "Checking mods"),
            0,
            1,
        );
        let mods_dir = game_dir.join("mods");
        let env = mod_environment(&instance, &version);
        let problems = net::run_blocking(move || {
            let mods = deps::scan(&mods_dir, env.quilt)?;
            Ok(deps::check(&mods, &env))
        })
        .await?;
        if !problems.is_empty() {
            return Err(LauncherError::ModProblems(problems));
        }
    }
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) && !has_arm64_natives(&version) {
        return Err(LauncherError::Unsupported(crate::tr!(
            "На Mac с Apple Silicon пока запускаются только версии Minecraft 1.19 и новее (у {} нет библиотек для arm64)",
            "On Apple Silicon Macs only Minecraft 1.19 and newer run for now ({} has no arm64 libraries)",
            instance.mc_version
        )));
    }
    let libs = libraries::resolve(&version, paths, &env);
    {
        let r = reporter.clone();
        net.download_all(libs.downloads(), move |done, total| {
            r.stage(
                crate::core::i18n::t("Загрузка библиотек", "Downloading libraries"),
                done,
                total,
            )
        })
        .await?;
    }
    // Per instance: a running game keeps its DLLs locked, so two instances of
    // the same version must not share (and overwrite) one natives folder.
    let natives_dir = paths
        .version_dir(&version.id)
        .join("natives")
        .join(&instance.id);
    if !libs.natives.is_empty() {
        reporter.stage(
            crate::core::i18n::t("Распаковка natives", "Unpacking natives"),
            0,
            1,
        );
        let natives = libs.natives.clone();
        let dir = natives_dir.clone();
        net::run_blocking(move || libraries::extract_natives(&natives, &dir)).await?;
    }

    let installed_assets = {
        let r = reporter.clone();
        assets::install(net, paths, &vanilla, &game_dir, move |done, total| {
            r.stage(
                crate::core::i18n::t("Загрузка ресурсов", "Downloading assets"),
                done,
                total,
            )
        })
        .await?
    };

    reporter.stage(
        crate::core::i18n::t("Подготовка Java", "Preparing Java"),
        0,
        1,
    );
    let java_path = {
        let r = reporter.clone();
        resolve_java(
            net,
            paths,
            &instance,
            &settings,
            version.java_major(),
            move |done, total| {
                r.stage(
                    crate::core::i18n::t("Загрузка Java", "Downloading Java"),
                    done,
                    total,
                )
            },
        )
        .await?
    };

    reporter.stage(crate::core::i18n::t("Запуск", "Launching"), 0, 1);
    let separator = if cfg!(windows) { ";" } else { ":" };
    let mut classpath: Vec<String> = libs
        .classpath
        .iter()
        .map(|f| f.path.to_string_lossy().into_owned())
        .collect();
    classpath.push(client_jar.to_string_lossy().into_owned());

    let vars = variables(
        &account,
        &version,
        &vanilla,
        &game_dir,
        &installed_assets,
        &natives_dir,
        paths,
        classpath.join(separator),
        separator,
    );

    // A value saved on a bigger machine (or before the limit existed) must
    // not ask for more memory than this computer has.
    let memory = instance
        .memory_mb
        .unwrap_or(settings.memory_mb)
        .min(crate::core::system::max_memory_mb());
    let mut user_args = args::split_user_args(&settings.jvm_args);
    user_args.extend(args::split_user_args(&instance.jvm_args));

    let mut command = vec![format!("-Xmx{memory}M")];
    // Java writes to pipes in the system code page (cp1251 on Russian
    // Windows); ask for UTF-8 so the log tab shows Cyrillic correctly.
    // `sun.*` covers Java 8-17, the plain names cover Java 18+.
    command.extend(
        [
            "-Dstdout.encoding=UTF-8",
            "-Dstderr.encoding=UTF-8",
            "-Dsun.stdout.encoding=UTF-8",
            "-Dsun.stderr.encoding=UTF-8",
        ]
        .map(String::from),
    );
    command.extend(args::default_gc_args(&user_args));
    command.extend(user_args);
    if let Some(arg) = logging_arg {
        command.push(arg);
    }
    command.extend(args::jvm_args(&version, &env, &vars));
    command.push(
        version
            .main_class
            .clone()
            .or_else(|| vanilla.main_class.clone())
            .unwrap_or_else(|| "net.minecraft.client.main.Main".into()),
    );
    command.extend(args::game_args(&version, &env, &vars));

    reporter.line(crate::tr!(
        "[B1 Launcher] Java: {}, память: {memory} МБ, версия: {}",
        "[B1 Launcher] Java: {}, memory: {memory} MB, version: {}",
        java_path.display(),
        version.id
    ));
    Ok((java_path, command, game_dir))
}

#[allow(clippy::too_many_arguments)]
fn variables(
    account: &Account,
    version: &VersionJson,
    vanilla: &VersionJson,
    game_dir: &std::path::Path,
    installed_assets: &assets::InstalledAssets,
    natives_dir: &std::path::Path,
    paths: &Paths,
    classpath: String,
    separator: &str,
) -> HashMap<&'static str, String> {
    let uuid = account.uuid().simple().to_string();
    let path = |p: &std::path::Path| p.to_string_lossy().into_owned();
    HashMap::from([
        ("auth_player_name", account.name().to_string()),
        ("version_name", version.id.clone()),
        ("game_directory", path(game_dir)),
        ("assets_root", path(&installed_assets.assets_root)),
        ("assets_index_name", installed_assets.index_name.clone()),
        ("game_assets", path(&installed_assets.game_assets)),
        ("auth_uuid", uuid),
        ("auth_access_token", account.access_token().to_string()),
        ("auth_session", account.access_token().to_string()),
        ("auth_xuid", "0".to_string()),
        ("clientid", "0".to_string()),
        ("user_type", account.user_type().to_string()),
        ("user_properties", "{}".to_string()),
        (
            "version_type",
            vanilla.kind.clone().unwrap_or_else(|| "release".into()),
        ),
        ("natives_directory", path(natives_dir)),
        ("launcher_name", LAUNCHER_NAME.to_string()),
        ("launcher_version", env!("CARGO_PKG_VERSION").to_string()),
        ("classpath", classpath),
        ("classpath_separator", separator.to_string()),
        ("library_directory", path(&paths.libraries())),
        ("resolution_width", "854".to_string()),
        ("resolution_height", "480".to_string()),
    ])
}

/// What mods can depend on besides other mods: the game and the loader
/// (its version read from the resolved profile's libraries).
pub fn mod_environment(instance: &Instance, version: &VersionJson) -> deps::Environment {
    let quilt = instance.loader == Loader::Quilt;
    let (prefix, id) = if quilt {
        ("org.quiltmc:quilt-loader:", "quilt_loader")
    } else {
        ("net.fabricmc:fabric-loader:", "fabricloader")
    };
    let loader = version
        .libraries
        .iter()
        .find_map(|l| l.name.strip_prefix(prefix))
        .map(|v| v.to_string())
        .or_else(|| instance.loader_version.clone())
        .map(|v| (id.to_string(), v));
    deps::Environment {
        minecraft: instance.mc_version.clone(),
        loader,
        quilt,
    }
}

/// Whether the version ships native libraries for Apple Silicon (1.19+).
fn has_arm64_natives(version: &VersionJson) -> bool {
    version
        .libraries
        .iter()
        .any(|l| l.name.contains("natives-macos-arm64"))
}

/// Forge/NeoForge expect the game jar as `versions/<id>/<id>.jar` of their own
/// profile (they skip it by that name when scanning the classpath).
async fn copy_client_jar(
    paths: &Paths,
    version: &VersionJson,
    vanilla_jar: &std::path::Path,
) -> Result<PathBuf> {
    let target = forge::client_jar_copy(paths, version)?;
    let source = vanilla_jar.to_path_buf();
    let dest = target.clone();
    net::run_blocking(move || {
        let same = match (std::fs::metadata(&source), std::fs::metadata(&dest)) {
            (Ok(a), Ok(b)) => a.len() == b.len(),
            _ => false,
        };
        if !same {
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent).ctx(parent)?;
            }
            let part = dest.with_extension("jar.part");
            std::fs::copy(&source, &part).ctx(&part)?;
            std::fs::rename(&part, &dest).ctx(&dest)?;
        }
        Ok(())
    })
    .await?;
    Ok(target)
}

/// Picks the Java executable: instance override, global setting, or the
/// managed runtime (downloaded on first use).
async fn resolve_java(
    net: &Net,
    paths: &Paths,
    instance: &Instance,
    settings: &Settings,
    major: u32,
    on_progress: impl Fn(u64, u64) + Send + Sync,
) -> Result<PathBuf> {
    let not_empty = |p: &&str| !p.trim().is_empty();
    // Set from the crash dialog when Java was too old: automatic Java of at
    // least that version wins over the global Java path (only the
    // instance's own path overrides it).
    let forced_auto = instance.min_java.is_some();
    let global = settings.java_path.as_deref().filter(|_| !forced_auto);
    let explicit = instance
        .java_path
        .as_deref()
        .filter(not_empty)
        .or(global.filter(not_empty));
    if let Some(path) = explicit {
        return java::explicit_java(path);
    }
    let major = major.max(instance.min_java.unwrap_or(0));
    java::ensure_managed(net, paths, major, on_progress).await
}

#[cfg(test)]
mod smoke {
    //! Real end-to-end launch. Needs network and a display; run with
    //! `B1_TEST_DATA=<dir> B1_TEST_VERSION=1.21.4 cargo test smoke -- --ignored --nocapture`.

    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Collect {
        lines: Arc<Mutex<Vec<String>>>,
        kill: Arc<Mutex<Option<oneshot::Sender<()>>>>,
    }

    impl LaunchReporter for Collect {
        fn stage(&self, stage: &str, done: u64, total: u64) {
            if done == total || done.is_multiple_of(500) {
                println!("{stage}: {done}/{total}");
            }
        }
        fn line(&self, line: String) {
            println!("> {line}");
            let ready = line.contains("Backend library")
                || line.contains("LWJGL")
                || line.contains("Loading for game");
            if let Ok(mut lines) = self.lines.lock() {
                lines.push(line);
            }
            if ready && let Some(kill) = self.kill.lock().ok().and_then(|mut k| k.take()) {
                let _ = kill.send(());
            }
        }
        fn started(&self) {
            println!("started");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn smoke_launch() {
        let data = std::env::var("B1_TEST_DATA").expect("B1_TEST_DATA");
        let version = std::env::var("B1_TEST_VERSION").unwrap_or_else(|_| "1.21.4".into());
        let loader = match std::env::var("B1_TEST_LOADER").as_deref() {
            Ok("fabric") => crate::core::instance::Loader::Fabric,
            Ok("quilt") => crate::core::instance::Loader::Quilt,
            Ok("forge") => crate::core::instance::Loader::Forge,
            Ok("neoforge") => crate::core::instance::Loader::NeoForge,
            _ => crate::core::instance::Loader::Vanilla,
        };
        let paths = Paths {
            config_dir: PathBuf::from(&data),
            data_dir: PathBuf::from(&data),
        };
        let net = Net::new().unwrap();
        let mut instance =
            Instance::new(format!("smoke-{version}"), "Smoke".into(), version, loader);
        instance.loader_version = std::env::var("B1_TEST_LOADER_VERSION").ok();
        let settings = Settings {
            java_path: std::env::var("B1_TEST_JAVA").ok(),
            ..Settings::default()
        };
        let (kill_tx, kill_rx) = oneshot::channel();
        let reporter = Collect::default();
        *reporter.kill.lock().unwrap() = Some(kill_tx);
        let req = LaunchRequest {
            instance,
            account: Account::offline("Steve").unwrap(),
            settings,
            skip_mod_check: true,
        };
        let code = launch(&net, &paths, req, reporter.clone(), kill_rx).await;
        println!("exit: {code:?}");
        let lines = reporter.lines.lock().unwrap();
        assert!(code.is_ok(), "{code:?}");
        assert!(
            lines.iter().any(|l| l.contains("Steve")),
            "player name not in log"
        );
        // The game must really get to rendering, not crash right after login.
        assert!(
            !lines
                .iter()
                .any(|l| l.contains("NoClassDefFoundError") || l.contains("Crash report saved")),
            "the game crashed"
        );
        assert!(
            lines.iter().any(|l| l.contains("LWJGL")),
            "LWJGL never initialized"
        );
    }
}
