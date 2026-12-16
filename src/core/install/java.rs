//! Locating Java, and downloading Eclipse Temurin from Adoptium when needed.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::core::archive;
use crate::core::error::{IoContext, LauncherError, Result};
use crate::core::net::{self, DownloadItem, Hash, Net};
use crate::core::paths::Paths;

/// Name of the Java executable to start the game with.
pub fn java_binary_name() -> &'static str {
    if cfg!(windows) { "javaw.exe" } else { "java" }
}

/// Looks for `bin/<java>` under `home` (also one level deeper, as archives
/// usually contain a single top folder).
pub fn find_java_in(home: &Path) -> Option<PathBuf> {
    let direct = home.join("bin").join(java_binary_name());
    if direct.is_file() {
        return Some(direct);
    }
    let entries = std::fs::read_dir(home).ok()?;
    for entry in entries.flatten() {
        let candidate = entry.path().join("bin").join(java_binary_name());
        if candidate.is_file() {
            return Some(candidate);
        }
        // macOS layout: Contents/Home/bin
        let mac = entry
            .path()
            .join("Contents/Home/bin")
            .join(java_binary_name());
        if mac.is_file() {
            return Some(mac);
        }
    }
    None
}

/// Uses an explicitly configured Java path (file or Java home directory).
pub fn explicit_java(path: &str) -> Result<PathBuf> {
    let p = PathBuf::from(path.trim().trim_matches('"'));
    if p.is_file() {
        return Ok(p);
    }
    if p.is_dir()
        && let Some(found) = find_java_in(&p)
    {
        return Ok(found);
    }
    Err(LauncherError::JavaNotFound(crate::tr!(
        "указанный путь не существует: {}",
        "the given path does not exist: {}",
        p.display()
    )))
}

/// Adoptium names for this platform.
pub fn adoptium_platform() -> Result<(&'static str, &'static str)> {
    let os = if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "mac"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        return Err(LauncherError::Unsupported(
            crate::core::i18n::t(
                "автоскачивание Java не поддерживается на этой ОС",
                "automatic Java download is not supported on this OS",
            )
            .into(),
        ));
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "aarch64",
        other => {
            return Err(LauncherError::Unsupported(crate::tr!(
                "автоскачивание Java не поддерживается для архитектуры {other}",
                "automatic Java download is not supported for the {other} architecture"
            )));
        }
    };
    Ok((os, arch))
}

pub fn assets_url(major: u32, os: &str, arch: &str, image: &str) -> String {
    format!(
        "https://api.adoptium.net/v3/assets/latest/{major}/hotspot?architecture={arch}&image_type={image}&os={os}&vendor=eclipse"
    )
}

#[derive(Debug, Deserialize)]
pub struct AdoptiumAsset {
    pub binary: AdoptiumBinary,
    pub release_name: String,
}

#[derive(Debug, Deserialize)]
pub struct AdoptiumBinary {
    pub package: AdoptiumPackage,
}

#[derive(Debug, Deserialize)]
pub struct AdoptiumPackage {
    pub checksum: String,
    pub link: String,
    pub name: String,
    pub size: u64,
}

/// Directory of the managed runtime for a major version.
pub fn managed_home(paths: &Paths, major: u32) -> PathBuf {
    paths.java().join(major.to_string())
}

/// Already downloaded runtime, if any.
pub fn managed_java(paths: &Paths, major: u32) -> Option<PathBuf> {
    find_java_in(&managed_home(paths, major))
}

fn install_lock(major: u32) -> std::sync::Arc<tokio::sync::Mutex<()>> {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};
    static LOCKS: OnceLock<Mutex<HashMap<u32, Arc<tokio::sync::Mutex<()>>>>> = OnceLock::new();
    let map = LOCKS.get_or_init(Mutex::default);
    let mut map = match map.lock() {
        Ok(m) => m,
        Err(poisoned) => poisoned.into_inner(),
    };
    map.entry(major).or_default().clone()
}

/// Returns the managed Java for `major`, downloading it first if missing.
/// `on_progress(done_mb, total_mb)` reports the download.
pub async fn ensure_managed(
    net: &Net,
    paths: &Paths,
    major: u32,
    on_progress: impl Fn(u64, u64) + Send + Sync,
) -> Result<PathBuf> {
    if let Some(java) = managed_java(paths, major) {
        return Ok(java);
    }
    // Two launches needing the same runtime must not install it twice.
    let lock = install_lock(major);
    let _guard = lock.lock().await;
    if let Some(java) = managed_java(paths, major) {
        return Ok(java);
    }
    let (os, arch) = adoptium_platform()?;
    // Prefer a JRE; some old majors on some platforms only ship a JDK.
    let mut asset = None;
    for image in ["jre", "jdk"] {
        let list: Vec<AdoptiumAsset> = net.get_json(&assets_url(major, os, arch, image)).await?;
        if let Some(first) = list.into_iter().next() {
            asset = Some(first);
            break;
        }
    }
    let asset = asset.ok_or_else(|| {
        LauncherError::JavaNotFound(crate::tr!(
            "Adoptium не предлагает Java {major} для {os}/{arch}",
            "Adoptium does not offer Java {major} for {os}/{arch}"
        ))
    })?;
    let package = asset.binary.package;
    if !package.link.starts_with("https://") {
        return Err(LauncherError::ForbiddenUrl(package.link));
    }

    let java_root = paths.java();
    let archive_path = archive::safe_join(&java_root.join(".downloads"), &package.name)?;
    let item = DownloadItem {
        url: package.link.clone(),
        path: archive_path.clone(),
        hash: Some(Hash::Sha256(package.checksum.to_ascii_lowercase())),
        size: Some(package.size),
    };
    let total_mb = package.size.div_ceil(1024 * 1024);
    let received = std::sync::atomic::AtomicU64::new(0);
    let last_mb = std::sync::atomic::AtomicU64::new(0);
    on_progress(0, total_mb);
    net.download(&item, &|n| {
        use std::sync::atomic::Ordering::Relaxed;
        let done_mb = (received.fetch_add(n, Relaxed) + n) / (1024 * 1024);
        // Report once per megabyte, not per network chunk.
        if last_mb.swap(done_mb, Relaxed) != done_mb {
            on_progress(done_mb, total_mb);
        }
    })
    .await?;

    let home = managed_home(paths, major);
    let staging = java_root.join(format!(".{major}.extracting"));
    let name = package.name.clone();
    let release = asset.release_name.clone();
    let result = net::run_blocking(move || {
        let _ = std::fs::remove_dir_all(&staging);
        std::fs::create_dir_all(&staging).ctx(&staging)?;
        if name.ends_with(".zip") {
            archive::extract_zip(&archive_path, &staging, |n| Some(n.to_string()))?;
        } else if name.ends_with(".tar.gz") {
            archive::extract_tar_gz(&archive_path, &staging)?;
        } else {
            return Err(LauncherError::Archive(crate::tr!(
                "неизвестный формат архива {name}",
                "unknown archive format {name}"
            )));
        }
        if find_java_in(&staging).is_none() {
            return Err(LauncherError::JavaNotFound(
                crate::core::i18n::t(
                    "в архиве нет исполняемого файла Java",
                    "the archive has no Java executable",
                )
                .into(),
            ));
        }
        std::fs::write(staging.join(".b1-release"), &release).ctx(&staging)?;
        let _ = std::fs::remove_dir_all(&home);
        std::fs::rename(&staging, &home).ctx(&home)?;
        let _ = std::fs::remove_file(&archive_path);
        Ok(())
    })
    .await;
    result?;
    managed_java(paths, major).ok_or_else(|| {
        LauncherError::JavaNotFound(crate::tr!(
            "Java {major} не установилась",
            "Java {major} did not install"
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::version::manifest::fixture;

    #[test]
    fn parses_adoptium_assets() {
        let list: Vec<AdoptiumAsset> =
            serde_json::from_str(&fixture("adoptium_21_windows.json")).unwrap();
        let p = &list[0].binary.package;
        assert_eq!(p.checksum.len(), 64);
        assert!(p.link.starts_with("https://"));
        assert!(p.name.ends_with(".zip"));
        assert!(p.size > 0);
    }

    #[test]
    fn assets_url_format() {
        assert_eq!(
            assets_url(21, "windows", "x64", "jre"),
            "https://api.adoptium.net/v3/assets/latest/21/hotspot?architecture=x64&image_type=jre&os=windows&vendor=eclipse"
        );
    }

    #[test]
    fn finds_java_one_level_deep() {
        let dir = std::env::temp_dir().join(format!("b1-java-test-{}", std::process::id()));
        let bin = dir.join("jdk-21").join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        assert!(find_java_in(&dir).is_none());
        std::fs::write(bin.join(java_binary_name()), b"").unwrap();
        assert_eq!(find_java_in(&dir).unwrap(), bin.join(java_binary_name()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
