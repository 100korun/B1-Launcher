//! Fabric / Quilt: loader version lists, launcher profiles, profile merging.

use std::cmp::Ordering;
use std::collections::HashSet;

use serde::Deserialize;

use super::manifest::{Arguments, VersionJson};
use crate::core::error::{LauncherError, Result};
use crate::core::instance::Loader;
use crate::core::net::Net;
use crate::core::paths::Paths;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoaderVersion {
    pub version: String,
    pub stable: bool,
}

#[derive(Deserialize)]
struct ListEntry {
    loader: ListLoader,
}

#[derive(Deserialize)]
struct ListLoader {
    version: String,
    #[serde(default)]
    stable: Option<bool>,
}

fn meta_base(loader: Loader) -> Option<&'static str> {
    match loader {
        Loader::Fabric => Some("https://meta.fabricmc.net/v2/versions/loader"),
        Loader::Quilt => Some("https://meta.quiltmc.org/v3/versions/loader"),
        Loader::Vanilla | Loader::Forge | Loader::NeoForge => None,
    }
}

fn encode(segment: &str) -> String {
    segment
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'+' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

pub fn versions_url(loader: Loader, mc: &str) -> Option<String> {
    meta_base(loader).map(|base| format!("{base}/{}", encode(mc)))
}

pub fn profile_url(loader: Loader, mc: &str, loader_version: &str) -> Option<String> {
    meta_base(loader).map(|base| {
        format!(
            "{base}/{}/{}/profile/json",
            encode(mc),
            encode(loader_version)
        )
    })
}

/// Parses a loader list (Fabric or Quilt) and sorts it newest first, with
/// stable versions ahead of pre-releases of the same rank.
pub fn parse_versions(data: &[u8]) -> Result<Vec<LoaderVersion>> {
    let entries: Vec<ListEntry> =
        serde_json::from_slice(data).map_err(|e| LauncherError::parse("loader versions", e))?;
    let mut out: Vec<LoaderVersion> = entries
        .into_iter()
        .map(|e| {
            let stable = e
                .loader
                .stable
                .unwrap_or_else(|| !e.loader.version.contains('-'));
            LoaderVersion {
                version: e.loader.version,
                stable,
            }
        })
        .collect();
    out.sort_by(|a, b| compare_versions(&b.version, &a.version));
    out.dedup_by(|a, b| a.version == b.version);
    Ok(out)
}

/// The version a new instance should get by default.
pub fn recommended(versions: &[LoaderVersion]) -> Option<&LoaderVersion> {
    versions
        .iter()
        .find(|v| v.stable)
        .or_else(|| versions.first())
}

pub async fn fetch_versions(net: &Net, loader: Loader, mc: &str) -> Result<Vec<LoaderVersion>> {
    if loader.uses_installer() {
        return super::forge::fetch_versions(net, loader, mc).await;
    }
    let url = versions_url(loader, mc).ok_or_else(|| {
        LauncherError::Unsupported(
            crate::core::i18n::t("у Vanilla нет загрузчика", "Vanilla has no mod loader").into(),
        )
    })?;
    let unsupported = || {
        LauncherError::Unsupported(crate::tr!(
            "{} пока не поддерживает Minecraft {mc}",
            "{} does not support Minecraft {mc} yet",
            loader.label()
        ))
    };
    // Quilt answers 404 for game versions it does not know yet.
    let data = match net.get_bytes(&url).await {
        Err(LauncherError::Http { status: 404, .. }) => return Err(unsupported()),
        other => other?,
    };
    let versions = parse_versions(&data)?;
    if versions.is_empty() {
        return Err(unsupported());
    }
    Ok(versions)
}

/// Folder in `versions/` where a loader profile is cached.
pub fn profile_dir_name(loader: Loader, mc: &str, loader_version: &str) -> Option<String> {
    if loader == Loader::Vanilla {
        return None;
    }
    Some(format!(
        "{}-{loader_version}-{mc}",
        loader.label().to_lowercase()
    ))
}

/// Downloads (or reads the cached) loader profile JSON.
pub async fn fetch_profile(
    net: &Net,
    paths: &Paths,
    loader: Loader,
    mc: &str,
    loader_version: &str,
) -> Result<VersionJson> {
    let url = profile_url(loader, mc, loader_version).ok_or_else(|| {
        LauncherError::Unsupported(
            crate::core::i18n::t("у Vanilla нет загрузчика", "Vanilla has no mod loader").into(),
        )
    })?;
    let cache_name = profile_dir_name(loader, mc, loader_version).ok_or_else(|| {
        LauncherError::Unsupported(
            crate::core::i18n::t("у Vanilla нет загрузчика", "Vanilla has no mod loader").into(),
        )
    })?;
    let cache = crate::core::archive::safe_join(&paths.versions(), &cache_name)?
        .join(format!("{cache_name}.json"));
    let data = match net.get_bytes(&url).await {
        Ok(data) => {
            let bytes = data.clone();
            let path = cache.clone();
            let _ = crate::core::net::run_blocking(move || {
                crate::core::config::write_atomic(&path, &bytes)
            })
            .await;
            data
        }
        Err(e) => tokio::fs::read(&cache).await.map_err(|_| e)?,
    };
    serde_json::from_slice(&data).map_err(|e| LauncherError::parse(&cache_name, e))
}

/// Library identity without the version: `group:artifact[:classifier]`.
fn library_key(name: &str) -> String {
    let coords = name.split('@').next().unwrap_or(name);
    let parts: Vec<&str> = coords.split(':').collect();
    match parts.as_slice() {
        [g, a, _v] => format!("{g}:{a}"),
        [g, a, _v, c, ..] => format!("{g}:{a}:{c}"),
        _ => name.to_string(),
    }
}

/// Applies a child profile (`inheritsFrom`) on top of its parent.
/// Libraries are combined with the child's taking precedence, `mainClass`
/// comes from the child, argument lists are concatenated.
///
/// Only parent entries overridden by the child are dropped: duplicates inside
/// the parent (same artifact with different OS rules) are kept, since the
/// rules decide later which one applies.
pub fn merge(parent: VersionJson, child: VersionJson) -> VersionJson {
    let child_keys: HashSet<String> = child
        .libraries
        .iter()
        .map(|l| library_key(&l.name))
        .collect();
    let mut libraries = Vec::with_capacity(parent.libraries.len() + child.libraries.len());
    libraries.extend(child.libraries);
    libraries.extend(
        parent
            .libraries
            .into_iter()
            .filter(|l| !child_keys.contains(&library_key(&l.name))),
    );
    let arguments = match (parent.arguments, child.arguments) {
        (Some(p), Some(c)) => Some(Arguments {
            game: p.game.into_iter().chain(c.game).collect(),
            jvm: p.jvm.into_iter().chain(c.jvm).collect(),
        }),
        (p, c) => c.or(p),
    };
    VersionJson {
        id: child.id,
        inherits_from: None,
        main_class: child.main_class.or(parent.main_class),
        minecraft_arguments: child.minecraft_arguments.or(parent.minecraft_arguments),
        arguments,
        libraries,
        asset_index: child.asset_index.or(parent.asset_index),
        assets: child.assets.or(parent.assets),
        downloads: child.downloads.or(parent.downloads),
        java_version: child.java_version.or(parent.java_version),
        kind: child.kind.or(parent.kind),
        logging: child.logging.or(parent.logging),
    }
}

/// Compares dotted versions numerically; a pre-release (`-beta.1`) sorts
/// below the same release.
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    let split = |v: &str| -> (String, Option<String>) {
        let v = v.split('+').next().unwrap_or(v);
        match v.split_once('-') {
            Some((rel, pre)) => (rel.to_string(), Some(pre.to_string())),
            None => (v.to_string(), None),
        }
    };
    let (ra, pa) = split(a);
    let (rb, pb) = split(b);
    match compare_parts(&ra, &rb) {
        Ordering::Equal => match (pa, pb) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(x), Some(y)) => compare_parts(&x, &y),
        },
        other => other,
    }
}

fn compare_parts(a: &str, b: &str) -> Ordering {
    let pa: Vec<&str> = a.split(['.', '-']).collect();
    let pb: Vec<&str> = b.split(['.', '-']).collect();
    for i in 0..pa.len().max(pb.len()) {
        let x = pa.get(i).copied().unwrap_or("0");
        let y = pb.get(i).copied().unwrap_or("0");
        let ord = match (x.parse::<u64>(), y.parse::<u64>()) {
            (Ok(x), Ok(y)) => x.cmp(&y),
            (Ok(_), Err(_)) => Ordering::Greater,
            (Err(_), Ok(_)) => Ordering::Less,
            _ => x.cmp(y),
        };
        if ord != Ordering::Equal {
            return ord;
        }
    }
    Ordering::Equal
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::version::manifest::{Argument, fixture};

    #[test]
    fn version_ordering() {
        assert_eq!(compare_versions("0.16.10", "0.16.9"), Ordering::Greater);
        assert_eq!(
            compare_versions("0.20.0", "0.20.0-beta.9"),
            Ordering::Greater
        );
        assert_eq!(
            compare_versions("0.20.0-beta.10", "0.20.0-beta.9"),
            Ordering::Greater
        );
        assert_eq!(compare_versions("1.0", "1.0.0"), Ordering::Equal);
        assert_eq!(compare_versions("0.24.0", "0.25.0-beta.1"), Ordering::Less);
    }

    #[test]
    fn fabric_list() {
        let v = parse_versions(fixture("fabric_loaders_1.21.4.json").as_bytes()).unwrap();
        assert!(v.len() >= 2);
        assert!(compare_versions(&v[0].version, &v[1].version) == Ordering::Greater);
        assert!(recommended(&v).unwrap().stable);
    }

    #[test]
    fn quilt_list_is_sorted_and_prefers_stable() {
        let v = parse_versions(fixture("quilt_loaders_1.21.4.json").as_bytes()).unwrap();
        for pair in v.windows(2) {
            assert_ne!(
                compare_versions(&pair[0].version, &pair[1].version),
                Ordering::Less,
                "{} before {}",
                pair[0].version,
                pair[1].version
            );
        }
        let rec = recommended(&v).unwrap();
        assert!(rec.stable);
        assert!(!rec.version.contains('-'));
        // The newest stable release in the fixture.
        assert_eq!(rec.version, "0.24.0");
    }

    #[test]
    fn urls() {
        assert_eq!(
            profile_url(Loader::Fabric, "1.21.4", "0.16.9").unwrap(),
            "https://meta.fabricmc.net/v2/versions/loader/1.21.4/0.16.9/profile/json"
        );
        assert_eq!(
            versions_url(Loader::Quilt, "1.21.4").unwrap(),
            "https://meta.quiltmc.org/v3/versions/loader/1.21.4"
        );
        assert_eq!(
            versions_url(Loader::Fabric, "a b/c")
                .unwrap()
                .rsplit('/')
                .next(),
            Some("a%20b%2Fc")
        );
        assert!(versions_url(Loader::Vanilla, "1.21.4").is_none());
    }

    #[test]
    fn merge_fabric_profile() {
        let parent: VersionJson = serde_json::from_str(&fixture("version_1.21.4.json")).unwrap();
        let child: VersionJson =
            serde_json::from_str(&fixture("fabric_profile_1.21.4.json")).unwrap();
        assert_eq!(child.inherits_from.as_deref(), Some("1.21.4"));
        let parent_libs = parent.libraries.len();
        let child_libs = child.libraries.len();
        let child_main = child.main_class.clone();
        let parent_game_args = parent.arguments.as_ref().unwrap().game.len();

        let merged = merge(parent, child);
        assert_eq!(merged.main_class, child_main);
        assert!(merged.id.starts_with("fabric-loader-"));
        assert!(merged.libraries.len() <= parent_libs + child_libs);
        assert!(merged.libraries.len() > parent_libs);
        assert!(merged.asset_index.is_some());
        assert!(merged.downloads.is_some());
        assert_eq!(merged.java_major(), 21);
        let args = merged.arguments.unwrap();
        assert_eq!(args.game.len(), parent_game_args);
        assert!(
            args.jvm
                .iter()
                .any(|a| matches!(a, Argument::Plain(s) if s.contains("FabricMcEmu")))
        );
        // Fabric libraries have no `downloads` and resolve through maven + url.
        let loader_lib = merged
            .libraries
            .iter()
            .find(|l| l.name.starts_with("net.fabricmc:fabric-loader:"))
            .unwrap();
        assert!(loader_lib.downloads.is_none());
        assert!(loader_lib.url.is_some());
    }

    #[test]
    fn merge_prefers_child_libraries() {
        let parent: VersionJson = serde_json::from_str(
            r#"{"id":"p","mainClass":"P","libraries":[{"name":"org.ow2.asm:asm:9.1"},{"name":"a:b:1"}]}"#,
        )
        .unwrap();
        let child: VersionJson = serde_json::from_str(
            r#"{"id":"c","inheritsFrom":"p","libraries":[{"name":"org.ow2.asm:asm:9.6","url":"https://maven.fabricmc.net/"}]}"#,
        )
        .unwrap();
        let merged = merge(parent, child);
        let names: Vec<&str> = merged.libraries.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, vec!["org.ow2.asm:asm:9.6", "a:b:1"]);
        assert_eq!(merged.main_class.as_deref(), Some("P"));
    }

    #[test]
    fn merge_keeps_parent_duplicates_with_rules() {
        let parent: VersionJson = serde_json::from_str(&fixture("version_1.12.2.json")).unwrap();
        let lwjgl_before = parent
            .libraries
            .iter()
            .filter(|l| l.name.starts_with("org.lwjgl.lwjgl:lwjgl:"))
            .count();
        assert!(
            lwjgl_before >= 2,
            "fixture has OS-specific LWJGL duplicates"
        );
        let child: VersionJson =
            serde_json::from_str(r#"{"id":"c","inheritsFrom":"1.12.2","libraries":[]}"#).unwrap();
        let merged = merge(parent, child);
        let lwjgl_after = merged
            .libraries
            .iter()
            .filter(|l| l.name.starts_with("org.lwjgl.lwjgl:lwjgl:"))
            .count();
        assert_eq!(lwjgl_before, lwjgl_after);
    }

    #[test]
    fn quilt_profile_parses() {
        let child: VersionJson =
            serde_json::from_str(&fixture("quilt_profile_1.21.4.json")).unwrap();
        assert!(child.main_class.unwrap().contains("quiltmc"));
        assert!(child.libraries.iter().all(|l| l.url.is_some()));
    }
}
