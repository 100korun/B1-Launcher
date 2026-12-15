//! Libraries: download list, classpath and natives extraction.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::core::archive;
use crate::core::error::Result;
use crate::core::net::DownloadItem;
use crate::core::paths::Paths;
use crate::core::version::manifest::{Library, VersionJson};
use crate::core::version::rules::{self, Env};

pub const MOJANG_LIBRARIES: &str = "https://libraries.minecraft.net/";

/// Converts `group:artifact:version[:classifier][@ext]` to a repository path.
pub fn maven_path(name: &str) -> Option<String> {
    let (coords, ext) = match name.split_once('@') {
        Some((c, e)) => (c, e),
        None => (name, "jar"),
    };
    let parts: Vec<&str> = coords.split(':').collect();
    let (group, artifact, version, classifier) = match parts.as_slice() {
        [g, a, v] => (*g, *a, *v, None),
        [g, a, v, c] => (*g, *a, *v, Some(*c)),
        _ => return None,
    };
    if [group, artifact, version, ext]
        .iter()
        .any(|p| p.is_empty() || p.contains("..") || p.contains('/') || p.contains('\\'))
    {
        return None;
    }
    let file = match classifier {
        Some(c) => format!("{artifact}-{version}-{c}.{ext}"),
        None => format!("{artifact}-{version}.{ext}"),
    };
    Some(format!(
        "{}/{artifact}/{version}/{file}",
        group.replace('.', "/")
    ))
}

/// A resolved library file.
#[derive(Debug, Clone)]
pub struct LibraryFile {
    pub download: Option<DownloadItem>,
    pub path: PathBuf,
}

/// Natives jar to unpack.
#[derive(Debug, Clone)]
pub struct NativeFile {
    pub file: LibraryFile,
    pub exclude: Vec<String>,
}

#[derive(Debug, Default)]
pub struct ResolvedLibraries {
    pub classpath: Vec<LibraryFile>,
    pub natives: Vec<NativeFile>,
}

impl ResolvedLibraries {
    pub fn downloads(&self) -> Vec<DownloadItem> {
        let mut seen = HashSet::new();
        self.classpath
            .iter()
            .chain(self.natives.iter().map(|n| &n.file))
            .filter_map(|f| f.download.clone())
            .filter(|d| seen.insert(d.path.clone()))
            .collect()
    }
}

fn join_url(base: &str, path: &str) -> String {
    format!("{}/{}", base.trim_end_matches('/'), path)
}

fn main_artifact(lib: &Library, root: &Path) -> Option<LibraryFile> {
    if let Some(artifact) = lib.downloads.as_ref().and_then(|d| d.artifact.as_ref()) {
        let rel = artifact.path.clone().or_else(|| maven_path(&lib.name))?;
        let path = archive::safe_join(root, &rel).ok()?;
        let download = (!artifact.url.is_empty()).then(|| {
            DownloadItem::new(&artifact.url, &path)
                .sha1(artifact.sha1.as_deref())
                .size(artifact.size)
        });
        return Some(LibraryFile { download, path });
    }
    // A natives-only entry (old LWJGL) has classifiers but no artifact.
    if lib
        .downloads
        .as_ref()
        .is_some_and(|d| d.classifiers.is_some())
    {
        return None;
    }
    let rel = maven_path(&lib.name)?;
    let path = archive::safe_join(root, &rel).ok()?;
    let base = lib.url.as_deref().unwrap_or(MOJANG_LIBRARIES);
    let download = DownloadItem::new(join_url(base, &rel), &path)
        .sha1(lib.sha1.as_deref())
        .size(lib.size);
    Some(LibraryFile {
        download: Some(download),
        path,
    })
}

fn native_artifact(lib: &Library, env: &Env, root: &Path) -> Option<NativeFile> {
    let classifier = lib
        .natives
        .as_ref()?
        .get(env.os.as_str())?
        .replace("${arch}", env.arch_bits());
    let exclude = lib
        .extract
        .as_ref()
        .map(|e| e.exclude.clone())
        .unwrap_or_default();
    if let Some(artifact) = lib
        .downloads
        .as_ref()
        .and_then(|d| d.classifiers.as_ref())
        .and_then(|c| c.get(&classifier))
    {
        let rel = artifact
            .path
            .clone()
            .or_else(|| maven_path(&format!("{}:{classifier}", lib.name)))?;
        let path = archive::safe_join(root, &rel).ok()?;
        let download = (!artifact.url.is_empty()).then(|| {
            DownloadItem::new(&artifact.url, &path)
                .sha1(artifact.sha1.as_deref())
                .size(artifact.size)
        });
        return Some(NativeFile {
            file: LibraryFile { download, path },
            exclude,
        });
    }
    let rel = maven_path(&format!("{}:{classifier}", lib.name))?;
    let path = archive::safe_join(root, &rel).ok()?;
    let base = lib.url.as_deref().unwrap_or(MOJANG_LIBRARIES);
    Some(NativeFile {
        file: LibraryFile {
            download: Some(DownloadItem::new(join_url(base, &rel), &path)),
            path,
        },
        exclude,
    })
}

/// Resolves all libraries allowed on this OS.
pub fn resolve(version: &VersionJson, paths: &Paths, env: &Env) -> ResolvedLibraries {
    let root = paths.libraries();
    let mut out = ResolvedLibraries::default();
    let mut seen = HashSet::new();
    for lib in &version.libraries {
        if !rules::is_allowed(lib.rules.as_deref(), env) {
            continue;
        }
        if lib.natives.is_some()
            && let Some(native) = native_artifact(lib, env, &root)
        {
            out.natives.push(native);
        }
        if let Some(file) = main_artifact(lib, &root)
            && seen.insert(file.path.clone())
        {
            out.classpath.push(file);
        }
    }
    out
}

/// Unpacks natives jars into `dest`, honoring `extract.exclude`.
pub fn extract_natives(natives: &[NativeFile], dest: &Path) -> Result<()> {
    std::fs::create_dir_all(dest)
        .map_err(|e| crate::core::error::LauncherError::io(dest.display().to_string(), e))?;
    for native in natives {
        archive::extract_zip_ext(
            &native.file.path,
            dest,
            |name| {
                let excluded = name.starts_with("META-INF/")
                    || native
                        .exclude
                        .iter()
                        .any(|ex| name.starts_with(ex.as_str()));
                (!excluded).then(|| name.to_string())
            },
            true,
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::version::manifest::fixture;
    use crate::core::version::rules::OsName;

    fn paths() -> Paths {
        Paths {
            config_dir: PathBuf::from("cfg"),
            data_dir: PathBuf::from("data"),
        }
    }

    fn env(os: OsName) -> Env {
        Env {
            os,
            arch: "x86_64".into(),
            has_custom_resolution: false,
        }
    }

    #[test]
    fn maven_paths() {
        assert_eq!(
            maven_path("net.fabricmc:fabric-loader:0.16.9").unwrap(),
            "net/fabricmc/fabric-loader/0.16.9/fabric-loader-0.16.9.jar"
        );
        assert_eq!(
            maven_path("org.lwjgl:lwjgl:3.3.3:natives-windows").unwrap(),
            "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows.jar"
        );
        assert_eq!(
            maven_path("com.example:thing:1.0@zip").unwrap(),
            "com/example/thing/1.0/thing-1.0.zip"
        );
        assert!(maven_path("bad").is_none());
        assert!(maven_path("a:..:1").is_none());
    }

    #[test]
    fn legacy_natives_per_os() {
        let v: VersionJson = serde_json::from_str(&fixture("version_1.12.2.json")).unwrap();
        let win = resolve(&v, &paths(), &env(OsName::Windows));
        assert!(!win.natives.is_empty());
        assert!(
            win.natives
                .iter()
                .all(|n| n.file.path.to_string_lossy().contains("natives-windows"))
        );
        let lin = resolve(&v, &paths(), &env(OsName::Linux));
        assert!(
            lin.natives
                .iter()
                .all(|n| n.file.path.to_string_lossy().contains("natives-linux"))
        );
        // The excluded META-INF is carried along.
        assert!(
            win.natives
                .iter()
                .any(|n| n.exclude.iter().any(|e| e == "META-INF/"))
        );
    }

    #[test]
    fn modern_libraries_filtered_by_os() {
        let v: VersionJson = serde_json::from_str(&fixture("version_1.21.4.json")).unwrap();
        let win = resolve(&v, &paths(), &env(OsName::Windows));
        assert!(win.natives.is_empty());
        let names: Vec<String> = win
            .classpath
            .iter()
            .map(|f| f.path.to_string_lossy().replace('\\', "/"))
            .collect();
        assert!(names.iter().any(|n| n.ends_with("natives-windows.jar")));
        assert!(!names.iter().any(|n| n.ends_with("natives-linux.jar")));
        assert!(!names.iter().any(|n| n.contains("natives-macos")));
        assert!(win.downloads().iter().all(|d| d.hash.is_some()));
    }
}
