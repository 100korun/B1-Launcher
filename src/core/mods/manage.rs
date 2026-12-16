//! Installed mods: scanning `mods/`, identification by sha1, install with
//! required dependencies, enable/disable and removal. No state is stored:
//! everything is derived from the files.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::modrinth::{self, Project, Version};
use crate::core::archive;
use crate::core::error::{IoContext, LauncherError, Result};
use crate::core::instance::Instance;
use crate::core::net::{self, DownloadItem, Net};
use crate::core::paths::Paths;

pub const DISABLED_SUFFIX: &str = ".disabled";

/// A jar found in `mods/`.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalMod {
    pub path: PathBuf,
    /// File name on disk (may end with `.disabled`).
    pub file_name: String,
    pub enabled: bool,
    pub size: u64,
    pub sha1: String,
}

#[derive(Debug, Clone)]
pub struct InstalledMod {
    pub local: LocalMod,
    pub project: Option<Project>,
    pub version: Option<Version>,
}

impl InstalledMod {
    pub fn title(&self) -> String {
        match &self.project {
            Some(p) => p.title.clone(),
            None => jar_name(&self.local.file_name)
                .trim_end_matches(".jar")
                .to_string(),
        }
    }

    pub fn project_id(&self) -> Option<&str> {
        self.project.as_ref().map(|p| p.id.as_str())
    }
}

/// `foo.jar.disabled` -> `foo.jar`
pub fn jar_name(file_name: &str) -> &str {
    file_name.strip_suffix(DISABLED_SUFFIX).unwrap_or(file_name)
}

pub fn is_mod_file(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    lower.ends_with(".jar") || lower.ends_with(".jar.disabled")
}

pub fn mods_dir(paths: &Paths, instance_id: &str) -> PathBuf {
    paths.instance_dir(instance_id).join("mods")
}

// ---- sha1 cache ---------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct CacheEntry {
    size: u64,
    mtime: u64,
    sha1: String,
}

/// sha1 per file, keyed by path and invalidated by size + mtime.
#[derive(Debug, Default, Serialize, Deserialize)]
struct HashCache {
    entries: HashMap<String, CacheEntry>,
}

fn cache_path(paths: &Paths) -> PathBuf {
    paths.cache().join("mod-hashes.json")
}

fn mtime_secs(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn sha1_sync(path: &Path) -> Result<String> {
    use sha1::Digest;
    use std::io::Read;
    let mut file = std::fs::File::open(path).ctx(path)?;
    let mut hasher = sha1::Sha1::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).ctx(path)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(net::to_hex(&hasher.finalize()))
}

/// Lists and hashes the mods of an instance (blocking).
pub fn scan_sync(paths: &Paths, instance_id: &str) -> Result<Vec<LocalMod>> {
    let dir = mods_dir(paths, instance_id);
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(LauncherError::io(dir.display().to_string(), e)),
    };
    let cache_file = cache_path(paths);
    let mut cache: HashCache = std::fs::read(&cache_file)
        .ok()
        .and_then(|d| serde_json::from_slice(&d).ok())
        .unwrap_or_default();
    let mut dirty = false;
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let file_name = entry.file_name().to_string_lossy().into_owned();
        if !is_mod_file(&file_name) {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        let key = path.to_string_lossy().into_owned();
        let size = meta.len();
        let mtime = mtime_secs(&meta);
        let sha1 = match cache.entries.get(&key) {
            Some(c) if c.size == size && c.mtime == mtime => c.sha1.clone(),
            _ => {
                let sha1 = sha1_sync(&path)?;
                cache.entries.insert(
                    key,
                    CacheEntry {
                        size,
                        mtime,
                        sha1: sha1.clone(),
                    },
                );
                dirty = true;
                sha1
            }
        };
        out.push(LocalMod {
            enabled: !file_name.ends_with(DISABLED_SUFFIX),
            path,
            file_name,
            size,
            sha1,
        });
    }
    // Drop entries of files that no longer exist.
    let before = cache.entries.len();
    cache.entries.retain(|k, _| Path::new(k).exists());
    dirty |= cache.entries.len() != before;
    if dirty && let Ok(data) = serde_json::to_vec(&cache) {
        let _ = crate::core::config::write_atomic(&cache_file, &data);
    }
    out.sort_by_key(|m| m.file_name.to_lowercase());
    Ok(out)
}

pub async fn scan(paths: &Paths, instance_id: &str) -> Result<Vec<LocalMod>> {
    let paths = paths.clone();
    let id = instance_id.to_string();
    net::run_blocking(move || scan_sync(&paths, &id)).await
}

/// Local mods with Modrinth metadata. Without network the list is still
/// returned, with a warning.
pub async fn load(
    net: &Net,
    paths: &Paths,
    instance_id: &str,
) -> Result<(Vec<InstalledMod>, Option<String>)> {
    let local = scan(paths, instance_id).await?;
    let hashes: Vec<String> = local.iter().map(|m| m.sha1.clone()).collect();
    let identified = async {
        let versions = modrinth::versions_from_hashes(net, &hashes).await?;
        let ids: Vec<String> = versions
            .values()
            .map(|v| v.project_id.clone())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let projects = modrinth::projects(net, &ids).await?;
        Ok::<_, LauncherError>((versions, projects))
    }
    .await;
    let (versions, projects, warning) = match identified {
        Ok((v, p)) => (v, p, None),
        Err(e) => (
            HashMap::new(),
            Vec::new(),
            Some(crate::tr!(
                "Не удалось получить данные с Modrinth: {e}",
                "Could not get data from Modrinth: {e}"
            )),
        ),
    };
    let projects: HashMap<String, Project> =
        projects.into_iter().map(|p| (p.id.clone(), p)).collect();
    let mods = local
        .into_iter()
        .map(|local| {
            let version = versions.get(&local.sha1).cloned();
            let project = version
                .as_ref()
                .and_then(|v| projects.get(&v.project_id).cloned());
            InstalledMod {
                local,
                project,
                version,
            }
        })
        .collect();
    Ok((mods, warning))
}

/// Picks the version to install: newest release, otherwise newest of any kind.
pub fn pick_version(versions: Vec<Version>) -> Option<Version> {
    let mut versions = versions;
    versions.sort_by(|a, b| b.date_published.cmp(&a.date_published));
    let release = versions.iter().position(|v| v.version_type == "release");
    match release {
        Some(i) => Some(versions.swap_remove(i)),
        None => versions.into_iter().next(),
    }
}

/// Download URL check: Modrinth API only serves files from its CDN.
fn check_cdn_url(url: &str) -> Result<()> {
    if url.starts_with("https://cdn.modrinth.com/") {
        Ok(())
    } else {
        Err(LauncherError::ForbiddenUrl(url.to_string()))
    }
}

/// Destination for a downloaded mod file inside `mods/`.
pub fn mod_destination(mods: &Path, file_name: &str) -> Result<PathBuf> {
    if !file_name.to_ascii_lowercase().ends_with(".jar") {
        return Err(LauncherError::UnsafePath(file_name.to_string()));
    }
    let path = archive::safe_join(mods, file_name)?;
    // Must be a direct child of mods/.
    if path.parent() != Some(mods) {
        return Err(LauncherError::UnsafePath(file_name.to_string()));
    }
    Ok(path)
}

/// Installs a project and, recursively, its missing required dependencies.
/// `installed` holds project ids already present. Returns installed titles.
pub async fn install(
    net: &Net,
    paths: &Paths,
    instance: &Instance,
    project_id: &str,
    installed: &HashSet<String>,
) -> Result<Vec<String>> {
    let mods = mods_dir(paths, &instance.id);
    tokio::fs::create_dir_all(&mods).await.ctx(&mods)?;

    let mut queue: VecDeque<(String, Option<String>)> = VecDeque::new();
    queue.push_back((project_id.to_string(), None));
    let mut visited: HashSet<String> = HashSet::new();
    let mut done = Vec::new();

    while let Some((project, version_id)) = queue.pop_front() {
        if !visited.insert(project.clone()) {
            continue;
        }
        let is_root = project == project_id;
        if !is_root && installed.contains(&project) {
            continue;
        }
        let version = match version_id {
            Some(id) => modrinth::version(net, &id).await?,
            None => {
                let versions = modrinth::project_versions(
                    net,
                    &project,
                    instance.loader,
                    &instance.mc_version,
                )
                .await?;
                pick_version(versions).ok_or_else(|| {
                    LauncherError::Unsupported(crate::tr!(
                        "нет версии мода {project} для Minecraft {} ({})",
                        "no version of mod {project} for Minecraft {} ({})",
                        instance.mc_version,
                        instance.loader.label()
                    ))
                })?
            }
        };
        let file = version.primary_file().ok_or_else(|| {
            LauncherError::parse(
                &version.id,
                crate::core::i18n::t("у версии нет файлов", "the version has no files"),
            )
        })?;
        check_cdn_url(&file.url)?;
        let dest = mod_destination(&mods, &file.filename)?;
        let item = DownloadItem::new(&file.url, &dest)
            .sha1(Some(&file.hashes.sha1))
            .size(Some(file.size));
        net.download(&item, &|_| {}).await?;
        done.push(version.name.clone());

        for dep in version.dependencies.iter().filter(|d| d.is_required()) {
            match (&dep.project_id, &dep.version_id) {
                (Some(pid), vid) => {
                    if !installed.contains(pid) {
                        queue.push_back((pid.clone(), vid.clone()));
                    }
                }
                (None, Some(vid)) => {
                    let v = modrinth::version(net, vid).await?;
                    if !installed.contains(&v.project_id) {
                        queue.push_back((v.project_id, Some(v.id)));
                    }
                }
                (None, None) => {}
            }
        }
    }
    Ok(done)
}

/// Enables or disables a mod by renaming it. Returns the new path.
pub fn set_enabled(path: &Path, enabled: bool) -> Result<PathBuf> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or_else(|| LauncherError::UnsafePath(path.display().to_string()))?;
    let currently = !name.ends_with(DISABLED_SUFFIX);
    if currently == enabled {
        return Ok(path.to_path_buf());
    }
    let new_name = if enabled {
        jar_name(&name).to_string()
    } else {
        format!("{name}{DISABLED_SUFFIX}")
    };
    let target = path.with_file_name(new_name);
    if target.exists() {
        return Err(LauncherError::Other(crate::tr!(
            "Файл {} уже существует",
            "File {} already exists",
            target.display()
        )));
    }
    std::fs::rename(path, &target).ctx(path)?;
    Ok(target)
}

pub fn remove(path: &Path) -> Result<()> {
    std::fs::remove_file(path).ctx(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::version::manifest::fixture;

    fn temp_paths(tag: &str) -> Paths {
        let dir = std::env::temp_dir().join(format!("b1-mods-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Paths {
            config_dir: dir.clone(),
            data_dir: dir,
        }
    }

    #[test]
    fn names() {
        assert_eq!(jar_name("a.jar.disabled"), "a.jar");
        assert_eq!(jar_name("a.jar"), "a.jar");
        assert!(is_mod_file("A.JAR"));
        assert!(is_mod_file("a.jar.disabled"));
        assert!(!is_mod_file("a.zip"));
    }

    #[test]
    fn scan_toggle_and_cache() {
        let paths = temp_paths("scan");
        let mods = mods_dir(&paths, "x");
        std::fs::create_dir_all(&mods).unwrap();
        std::fs::write(mods.join("one.jar"), b"hello").unwrap();
        std::fs::write(mods.join("two.jar.disabled"), b"world").unwrap();
        std::fs::write(mods.join("readme.txt"), b"skip").unwrap();

        let list = scan_sync(&paths, "x").unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].file_name, "one.jar");
        assert!(list[0].enabled);
        assert_eq!(list[0].sha1, "aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434d");
        assert!(!list[1].enabled);
        assert!(cache_path(&paths).exists());

        let disabled = set_enabled(&list[0].path, false).unwrap();
        assert!(disabled.to_string_lossy().ends_with("one.jar.disabled"));
        let enabled = set_enabled(&disabled, true).unwrap();
        assert!(enabled.ends_with("one.jar"));
        // Same state is a no-op.
        assert_eq!(set_enabled(&enabled, true).unwrap(), enabled);

        // Cached hash is reused, a changed file is rehashed.
        let again = scan_sync(&paths, "x").unwrap();
        assert_eq!(again[0].sha1, list[0].sha1);
        std::fs::write(mods.join("one.jar"), b"changed!").unwrap();
        let changed = scan_sync(&paths, "x").unwrap();
        assert_ne!(changed[0].sha1, list[0].sha1);

        remove(&mods.join("one.jar")).unwrap();
        assert_eq!(scan_sync(&paths, "x").unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&paths.data_dir);
    }

    #[test]
    fn destinations_are_confined() {
        let mods = Path::new("mods");
        assert!(mod_destination(mods, "a.jar").is_ok());
        assert!(mod_destination(mods, "../a.jar").is_err());
        assert!(mod_destination(mods, "sub/a.jar").is_err());
        assert!(mod_destination(mods, "a.exe").is_err());
        assert!(check_cdn_url("https://cdn.modrinth.com/data/x.jar").is_ok());
        assert!(check_cdn_url("http://cdn.modrinth.com/data/x.jar").is_err());
        assert!(check_cdn_url("https://evil.com/x.jar").is_err());
    }

    #[test]
    fn picks_release_first() {
        let mut v: Vec<Version> =
            serde_json::from_str(&fixture("modrinth_project_versions.json")).unwrap();
        v[0].version_type = "beta".into();
        v[0].date_published = "2099-01-01".into();
        let picked = pick_version(v.clone()).unwrap();
        assert_eq!(picked.version_type, "release");
        for x in &mut v {
            x.version_type = "alpha".into();
        }
        assert_eq!(pick_version(v).unwrap().date_published, "2099-01-01");
        assert!(pick_version(Vec::new()).is_none());
    }
}
