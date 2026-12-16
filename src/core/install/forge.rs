//! Forge / NeoForge installation: what their installer jar does for a
//! client, reimplemented. Modern installers (1.13+) list libraries and
//! "processors" (small Java tools that patch the game jar); legacy ones
//! (1.12.2 and older) just carry a version profile and the universal jar.
//!
//! The result is a version profile saved under `versions/<dir>/`, plus the
//! patched jars in `libraries/`. A marker file makes later launches skip the
//! installer entirely.

use std::collections::HashMap;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

use crate::core::archive::{self, read_zip_entry, safe_join};
use crate::core::error::{IoContext, LauncherError, Result};
use crate::core::install::libraries::{self, maven_path};
use crate::core::instance::Loader;
use crate::core::net::{self, DownloadItem, Net, run_blocking};
use crate::core::paths::Paths;
use crate::core::version::manifest::VersionJson;
use crate::core::version::rules::Env;
use crate::core::version::{forge, loader};

const MARKER: &str = "installed";

/// Everything needed to install one Forge/NeoForge version.
#[derive(Clone, Copy)]
pub struct Request<'a> {
    pub loader: Loader,
    pub mc: &'a str,
    pub version: &'a str,
    pub client_jar: &'a Path,
    pub java: &'a Path,
}

/// Returns the loader's version profile, installing it first if needed.
/// `stage(name, done, total)` reports progress.
pub async fn ensure_installed(
    net: &Net,
    paths: &Paths,
    req: Request<'_>,
    stage: impl Fn(&str, u64, u64) + Send + Sync + Clone + 'static,
) -> Result<VersionJson> {
    let dir_name = loader::profile_dir_name(req.loader, req.mc, req.version).ok_or_else(|| {
        LauncherError::Unsupported(
            crate::core::i18n::t("у Vanilla нет загрузчика", "Vanilla has no mod loader").into(),
        )
    })?;
    let dir = safe_join(&paths.versions(), &dir_name)?;
    let json_path = dir.join(format!("{dir_name}.json"));
    if dir.join(MARKER).is_file()
        && let Ok(data) = tokio::fs::read(&json_path).await
        && let Ok(version) = serde_json::from_slice::<VersionJson>(&data)
    {
        return Ok(version);
    }

    // 1. The installer jar.
    let url = forge::installer_url(req.loader, req.mc, req.version).ok_or_else(|| {
        LauncherError::Unsupported(
            crate::core::i18n::t("неизвестный загрузчик", "unknown mod loader").into(),
        )
    })?;
    let file_name = url
        .rsplit('/')
        .next()
        .unwrap_or("installer.jar")
        .to_string();
    let installer = paths.cache().join("installers").join(&file_name);
    stage(
        &crate::tr!(
            "Загрузка установщика {}",
            "Downloading the {} installer",
            req.loader.label()
        ),
        0,
        1,
    );
    net.download_all(vec![DownloadItem::new(&url, &installer)], |_, _| {})
        .await
        .map_err(|e| match e {
            LauncherError::Http { status: 404, .. } => LauncherError::Unsupported(crate::tr!(
                "Установщик {} {} не найден на сервере",
                "{} {} installer not found on the server",
                req.loader.label(),
                req.version
            )),
            other => other,
        })?;

    // 2. Read the profiles and unpack bundled files.
    let libs_root = paths.libraries();
    let work = paths
        .cache()
        .join("installers")
        .join(format!("{dir_name}-work"));
    let plan = {
        let installer = installer.clone();
        let libs_root = libs_root.clone();
        let work = work.clone();
        run_blocking(move || read_installer(&installer, &libs_root, &work)).await?
    };

    // 3. Libraries for the game and for the processors.
    let env = Env::current();
    let mut items = libraries::resolve(&plan.version, paths, &env).downloads();
    if let Some(profile_libs) = &plan.processor_libraries {
        items.extend(libraries::resolve(profile_libs, paths, &env).downloads());
    }
    {
        let stage = stage.clone();
        net.download_all(items, move |done, total| {
            stage(
                crate::core::i18n::t(
                    "Загрузка библиотек загрузчика",
                    "Downloading mod loader libraries",
                ),
                done,
                total,
            )
        })
        .await?;
    }

    // 4. Processors (modern installers only).
    if let Some(profile) = &plan.profile {
        let ctx = ProcessorContext {
            data: resolve_data(profile, &libs_root, &plan.extracted, req, &installer, paths)?,
            libs_root: libs_root.clone(),
            java: req.java.to_path_buf(),
        };
        let processors: Vec<&Processor> = profile
            .processors
            .iter()
            .filter(|p| {
                p.sides
                    .as_ref()
                    .is_none_or(|s| s.iter().any(|s| s == "client"))
            })
            .collect();
        let total = processors.len() as u64;
        for (i, processor) in processors.into_iter().enumerate() {
            stage(
                &crate::tr!("Установка {}", "Installing {}", req.loader.label()),
                i as u64,
                total,
            );
            run_processor(&ctx, processor).await?;
        }
    }

    // 5. Save the profile and mark the install as complete.
    let data = serde_json::to_vec_pretty(&plan.version)
        .map_err(|e| LauncherError::parse("version.json", e))?;
    let marker = dir.join(MARKER);
    run_blocking(move || {
        crate::core::config::write_atomic(&json_path, &data)?;
        std::fs::write(&marker, b"").ctx(&marker)?;
        let _ = std::fs::remove_dir_all(&work);
        Ok(())
    })
    .await?;
    Ok(plan.version)
}

/// Where the client jar must live so the loader recognises (and ignores) it:
/// modern Forge/NeoForge skip `${version_name}.jar` when scanning the classpath.
pub fn client_jar_copy(paths: &Paths, version: &VersionJson) -> Result<PathBuf> {
    let dir = safe_join(&paths.versions(), &version.id)?;
    safe_join(&dir, &format!("{}.jar", version.id))
}

// ---- Installer contents ------------------------------------------------------

#[derive(Debug, Deserialize)]
struct InstallProfile {
    #[serde(default)]
    data: HashMap<String, SidedValue>,
    #[serde(default)]
    processors: Vec<Processor>,
    #[serde(default)]
    libraries: Vec<Value>,
    /// Path of the version profile inside the installer, e.g. `/version.json`.
    #[serde(default)]
    json: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SidedValue {
    client: String,
}

#[derive(Debug, Deserialize)]
struct Processor {
    #[serde(default)]
    sides: Option<Vec<String>>,
    jar: String,
    #[serde(default)]
    classpath: Vec<String>,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    outputs: HashMap<String, String>,
}

struct Plan {
    version: VersionJson,
    /// Modern installers only.
    profile: Option<InstallProfile>,
    processor_libraries: Option<VersionJson>,
    /// Files from the installer referenced by `data` (`/data/client.lzma`).
    extracted: HashMap<String, PathBuf>,
}

fn read_installer(installer: &Path, libs_root: &Path, work: &Path) -> Result<Plan> {
    let file = std::fs::File::open(installer).ctx(installer)?;
    let mut zip = zip::ZipArchive::new(file)?;
    let raw = read_zip_entry(&mut zip, "install_profile.json")?.ok_or_else(|| {
        LauncherError::parse(
            crate::core::i18n::t("установщик", "installer"),
            crate::core::i18n::t("нет install_profile.json", "no install_profile.json"),
        )
    })?;
    let profile: Value = serde_json::from_slice(&raw)
        .map_err(|e| LauncherError::parse("install_profile.json", e))?;

    if profile.get("versionInfo").is_some() {
        return read_legacy(&mut zip, profile, libs_root);
    }

    let profile: InstallProfile = serde_json::from_value(profile)
        .map_err(|e| LauncherError::parse("install_profile.json", e))?;
    let json_name = profile
        .json
        .as_deref()
        .unwrap_or("/version.json")
        .trim_start_matches('/')
        .to_string();
    let raw = read_zip_entry(&mut zip, &json_name)?.ok_or_else(|| {
        LauncherError::parse(
            crate::core::i18n::t("установщик", "installer"),
            crate::tr!("нет {json_name}", "no {json_name}"),
        )
    })?;
    let version: VersionJson =
        serde_json::from_slice(&raw).map_err(|e| LauncherError::parse(&json_name, e))?;

    // Jars shipped inside the installer under `maven/`.
    archive::extract_zip_ext(
        installer,
        libs_root,
        |name| {
            name.strip_prefix("maven/")
                .filter(|n| !n.is_empty())
                .map(str::to_string)
        },
        false,
    )?;

    // Files referenced from `data` (`/data/client.lzma`).
    let mut extracted = HashMap::new();
    for value in profile.data.values() {
        let Some(inner) = value.client.strip_prefix('/') else {
            continue;
        };
        if extracted.contains_key(&value.client) {
            continue;
        }
        let bytes = read_zip_entry(&mut zip, inner)?.ok_or_else(|| {
            LauncherError::parse(
                crate::core::i18n::t("установщик", "installer"),
                crate::tr!("нет {inner}", "no {inner}"),
            )
        })?;
        let target = safe_join(work, inner)?;
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).ctx(parent)?;
        }
        std::fs::write(&target, bytes).ctx(&target)?;
        extracted.insert(value.client.clone(), target);
    }

    let processor_libraries = serde_json::from_value::<VersionJson>(serde_json::json!({
        "id": "processors",
        "libraries": profile.libraries,
    }))
    .map_err(|e| LauncherError::parse("install_profile.json", e))?;
    Ok(Plan {
        version,
        profile: Some(profile),
        processor_libraries: Some(processor_libraries),
        extracted,
    })
}

/// 1.12.2 and older: `install` says where the universal jar goes,
/// `versionInfo` is the version profile.
fn read_legacy(
    zip: &mut zip::ZipArchive<impl Read + Seek>,
    mut profile: Value,
    libs_root: &Path,
) -> Result<Plan> {
    let install = profile.get("install").cloned().unwrap_or(Value::Null);
    let coords = install.get("path").and_then(Value::as_str);
    let file_path = install.get("filePath").and_then(Value::as_str);
    if let (Some(coords), Some(file_path)) = (coords, file_path) {
        let rel = maven_path(coords).ok_or_else(|| {
            LauncherError::parse(
                "install_profile.json",
                crate::core::i18n::t("некорректный install.path", "invalid install.path"),
            )
        })?;
        let target = safe_join(libs_root, &rel)?;
        if !target.is_file() {
            let bytes = read_zip_entry(zip, file_path)?.ok_or_else(|| {
                LauncherError::parse(
                    crate::core::i18n::t("установщик", "installer"),
                    crate::tr!("нет {file_path}", "no {file_path}"),
                )
            })?;
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).ctx(parent)?;
            }
            std::fs::write(&target, bytes).ctx(&target)?;
        }
    }
    let mut info = profile
        .get_mut("versionInfo")
        .map(Value::take)
        .unwrap_or(Value::Null);
    // Server-only libraries are not published for clients.
    if let Some(libs) = info.get_mut("libraries").and_then(Value::as_array_mut) {
        libs.retain(|l| l.get("clientreq").and_then(Value::as_bool) != Some(false));
    }
    let version: VersionJson =
        serde_json::from_value(info).map_err(|e| LauncherError::parse("versionInfo", e))?;
    Ok(Plan {
        version,
        profile: None,
        processor_libraries: None,
        extracted: HashMap::new(),
    })
}

// ---- Processors ----------------------------------------------------------------

struct ProcessorContext {
    data: HashMap<String, String>,
    libs_root: PathBuf,
    java: PathBuf,
}

/// Values for `{KEY}` placeholders: the profile's `data` plus built-ins.
fn resolve_data(
    profile: &InstallProfile,
    libs_root: &Path,
    extracted: &HashMap<String, PathBuf>,
    req: Request<'_>,
    installer: &Path,
    paths: &Paths,
) -> Result<HashMap<String, String>> {
    let path = |p: &Path| p.to_string_lossy().into_owned();
    let mut data = HashMap::new();
    for (key, value) in &profile.data {
        let v = &value.client;
        let resolved = if let Some(file) = extracted.get(v) {
            path(file)
        } else if let Some(coords) = v.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
            path(&artifact_path(libs_root, coords)?)
        } else if let Some(literal) = v.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')) {
            literal.to_string()
        } else {
            v.clone()
        };
        data.insert(key.clone(), resolved);
    }
    data.insert("SIDE".into(), "client".into());
    data.insert("MINECRAFT_JAR".into(), path(req.client_jar));
    data.insert("MINECRAFT_VERSION".into(), req.mc.to_string());
    data.insert("ROOT".into(), path(&paths.minecraft()));
    data.insert("INSTALLER".into(), path(installer));
    data.insert("LIBRARY_DIR".into(), path(libs_root));
    Ok(data)
}

fn artifact_path(libs_root: &Path, coords: &str) -> Result<PathBuf> {
    let rel = maven_path(coords).ok_or_else(|| {
        LauncherError::parse(
            crate::core::i18n::t("установщик", "installer"),
            crate::tr!(
                "некорректный артефакт {coords}",
                "invalid artifact {coords}"
            ),
        )
    })?;
    safe_join(libs_root, &rel)
}

/// Replaces `{KEY}` tokens and a whole-argument `[maven:coords]`.
fn substitute(arg: &str, ctx: &ProcessorContext) -> Result<String> {
    if let Some(coords) = arg.strip_prefix('[').and_then(|a| a.strip_suffix(']')) {
        return Ok(artifact_path(&ctx.libs_root, coords)?
            .to_string_lossy()
            .into_owned());
    }
    let mut out = String::with_capacity(arg.len());
    let mut rest = arg;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('}') {
            Some(end) => {
                let key = &after[..end];
                match ctx.data.get(key) {
                    Some(value) => out.push_str(value),
                    None => {
                        return Err(LauncherError::parse(
                            crate::core::i18n::t("установщик", "installer"),
                            crate::tr!(
                                "неизвестная переменная {{{key}}}",
                                "unknown variable {{{key}}}"
                            ),
                        ));
                    }
                }
                rest = &after[end + 1..];
            }
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    Ok(out)
}

/// `outputs` maps files to their expected SHA-1; both sides may be tokens.
fn expected_outputs(
    processor: &Processor,
    ctx: &ProcessorContext,
) -> Result<Vec<(PathBuf, String)>> {
    processor
        .outputs
        .iter()
        .map(|(file, hash)| {
            let file = PathBuf::from(substitute(file, ctx)?);
            let hash = substitute(hash, ctx)?.trim_matches('\'').to_string();
            Ok((file, hash))
        })
        .collect()
}

fn outputs_valid(outputs: &[(PathBuf, String)]) -> bool {
    !outputs.is_empty()
        && outputs.iter().all(|(file, hash)| {
            net::sha1_file_sync(file).is_ok_and(|h| h.eq_ignore_ascii_case(hash))
        })
}

fn main_class(jar: &Path) -> Result<String> {
    let file = std::fs::File::open(jar).ctx(jar)?;
    let mut zip = zip::ZipArchive::new(file)?;
    let manifest = read_zip_entry(&mut zip, "META-INF/MANIFEST.MF")?.unwrap_or_default();
    String::from_utf8_lossy(&manifest)
        .lines()
        .find_map(|l| l.strip_prefix("Main-Class:"))
        .map(|c| c.trim().to_string())
        .ok_or_else(|| {
            LauncherError::parse(
                jar.display().to_string(),
                crate::core::i18n::t(
                    "в манифесте нет Main-Class",
                    "the manifest has no Main-Class",
                ),
            )
        })
}

async fn run_processor(ctx: &ProcessorContext, processor: &Processor) -> Result<()> {
    let outputs = expected_outputs(processor, ctx)?;
    {
        let outputs = outputs.clone();
        if run_blocking(move || Ok(outputs_valid(&outputs))).await? {
            return Ok(());
        }
    }
    let jar = artifact_path(&ctx.libs_root, &processor.jar)?;
    let main = {
        let jar = jar.clone();
        run_blocking(move || main_class(&jar)).await?
    };
    let mut classpath = vec![jar.to_string_lossy().into_owned()];
    for coords in &processor.classpath {
        classpath.push(
            artifact_path(&ctx.libs_root, coords)?
                .to_string_lossy()
                .into_owned(),
        );
    }
    let separator = if cfg!(windows) { ";" } else { ":" };
    let mut args = vec!["-cp".to_string(), classpath.join(separator), main];
    for arg in &processor.args {
        args.push(substitute(arg, ctx)?);
    }

    let mut cmd = tokio::process::Command::new(&ctx.java);
    cmd.args(&args)
        // A cancelled launch drops this future; do not leave the tool running.
        .kill_on_drop(true)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(crate::core::launch::process::CREATE_NO_WINDOW);
    let output = cmd.output().await.map_err(|e| {
        LauncherError::io(
            crate::tr!("запуск {}", "starting {}", ctx.java.display()),
            e,
        )
    })?;
    if !output.status.success() {
        let log = String::from_utf8_lossy(&output.stderr);
        let log = if log.trim().is_empty() {
            String::from_utf8_lossy(&output.stdout)
        } else {
            log
        };
        let tail: Vec<&str> = log.lines().rev().take(6).collect();
        let tail: Vec<&str> = tail.into_iter().rev().collect();
        return Err(LauncherError::Other(crate::tr!(
            "Шаг установки {} завершился с ошибкой:\n{}",
            "Install step {} failed:\n{}",
            processor.jar,
            tail.join("\n")
        )));
    }
    if !outputs.is_empty() {
        let check = outputs.clone();
        if !run_blocking(move || Ok(outputs_valid(&check))).await? {
            return Err(LauncherError::HashMismatch(
                outputs
                    .first()
                    .map(|(f, _)| f.display().to_string())
                    .unwrap_or_default(),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> ProcessorContext {
        ProcessorContext {
            data: HashMap::from([
                ("SIDE".to_string(), "client".to_string()),
                ("ROOT".to_string(), "/mc".to_string()),
            ]),
            libs_root: PathBuf::from("/libs"),
            java: PathBuf::from("java"),
        }
    }

    #[test]
    fn substitutes_tokens_and_artifacts() {
        let c = ctx();
        assert_eq!(substitute("--side", &c).unwrap(), "--side");
        assert_eq!(substitute("{SIDE}", &c).unwrap(), "client");
        assert_eq!(substitute("{ROOT}/run.sh", &c).unwrap(), "/mc/run.sh");
        let art = substitute("[net.neoforged:neoforge:21.4.161:client]", &c).unwrap();
        assert!(
            art.replace('\\', "/")
                .ends_with("libs/net/neoforged/neoforge/21.4.161/neoforge-21.4.161-client.jar")
        );
        assert!(substitute("{MISSING}", &c).is_err());
    }

    #[test]
    fn rejects_escaping_artifacts() {
        assert!(substitute("[..:evil:1]", &ctx()).is_err());
    }

    #[test]
    fn legacy_profile_drops_server_only_libraries() {
        let profile = serde_json::json!({
            "install": {},
            "versionInfo": {
                "id": "1.12.2-forge-14.23.5.2860",
                "inheritsFrom": "1.12.2",
                "mainClass": "net.minecraft.launchwrapper.Launch",
                "minecraftArguments": "--tweakClass net.minecraftforge.fml.common.launcher.FMLTweaker",
                "libraries": [
                    {"name": "net.minecraft:launchwrapper:1.12"},
                    {"name": "server:only:1", "clientreq": false}
                ]
            }
        });
        let mut buf = std::io::Cursor::new(Vec::new());
        zip::ZipWriter::new(&mut buf).finish().unwrap();
        let mut zip = zip::ZipArchive::new(buf).unwrap();
        let plan = read_legacy(&mut zip, profile, Path::new("libs")).unwrap();
        assert_eq!(plan.version.libraries.len(), 1);
        assert_eq!(
            plan.version.main_class.as_deref(),
            Some("net.minecraft.launchwrapper.Launch")
        );
    }
}
