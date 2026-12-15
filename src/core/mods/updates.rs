//! Update checks: sha1 of every jar -> `/version_files/update`; an update
//! exists when the newest version's primary file has a different hash.

use std::collections::HashMap;
use std::path::PathBuf;

use super::manage::{self, DISABLED_SUFFIX, InstalledMod};
use super::modrinth::{self, Version, VersionFile};
use crate::core::error::{LauncherError, Result};
use crate::core::instance::Instance;
use crate::core::net::{DownloadItem, Net};
use crate::core::paths::Paths;

#[derive(Debug, Clone)]
pub struct ModUpdate {
    pub path: PathBuf,
    pub enabled: bool,
    pub current_sha1: String,
    pub title: String,
    pub current_version: Option<String>,
    pub new_version: String,
    pub file: VersionFile,
}

/// Compares installed files with the newest compatible versions.
pub fn find_updates(mods: &[InstalledMod], latest: &HashMap<String, Version>) -> Vec<ModUpdate> {
    mods.iter()
        .filter_map(|m| {
            let newest = latest.get(&m.local.sha1)?;
            let file = newest.primary_file()?;
            if file.hashes.sha1.eq_ignore_ascii_case(&m.local.sha1) {
                return None;
            }
            // Same version, different file (e.g. a secondary jar): not an update.
            if m.version.as_ref().is_some_and(|v| v.id == newest.id) {
                return None;
            }
            Some(ModUpdate {
                path: m.local.path.clone(),
                enabled: m.local.enabled,
                current_sha1: m.local.sha1.clone(),
                title: m.title(),
                current_version: m.version.as_ref().map(|v| v.version_number.clone()),
                new_version: newest.version_number.clone(),
                file: file.clone(),
            })
        })
        .collect()
}

pub async fn check(
    net: &Net,
    instance: &Instance,
    mods: &[InstalledMod],
) -> Result<Vec<ModUpdate>> {
    let hashes: Vec<String> = mods.iter().map(|m| m.local.sha1.clone()).collect();
    let latest =
        modrinth::latest_from_hashes(net, &hashes, instance.loader, &instance.mc_version).await?;
    Ok(find_updates(mods, &latest))
}

/// Downloads the new file first, then removes the old one. A disabled mod
/// stays disabled.
pub async fn apply(
    net: &Net,
    paths: &Paths,
    instance: &Instance,
    update: &ModUpdate,
) -> Result<()> {
    if !update.file.url.starts_with("https://cdn.modrinth.com/") {
        return Err(LauncherError::ForbiddenUrl(update.file.url.clone()));
    }
    let mods = manage::mods_dir(paths, &instance.id);
    let jar = manage::mod_destination(&mods, &update.file.filename)?;
    let dest = if update.enabled {
        jar
    } else {
        let mut name = jar
            .file_name()
            .map(|n| n.to_os_string())
            .unwrap_or_default();
        name.push(DISABLED_SUFFIX);
        jar.with_file_name(name)
    };
    let item = DownloadItem::new(&update.file.url, &dest)
        .sha1(Some(&update.file.hashes.sha1))
        .size(Some(update.file.size));
    net.download(&item, &|_| {}).await?;
    if dest != update.path {
        match tokio::fs::remove_file(&update.path).await {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(LauncherError::io(update.path.display().to_string(), e)),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::mods::manage::LocalMod;
    use crate::core::version::manifest::fixture;

    fn installed(sha1: &str, enabled: bool) -> InstalledMod {
        InstalledMod {
            local: LocalMod {
                path: PathBuf::from("mods/fabric-api-old.jar"),
                file_name: "fabric-api-old.jar".into(),
                enabled,
                size: 1,
                sha1: sha1.into(),
            },
            project: None,
            version: None,
        }
    }

    #[test]
    fn detects_update_from_fixture() {
        let latest: HashMap<String, Version> =
            serde_json::from_str(&fixture("modrinth_update.json")).unwrap();
        let (old_hash, newest) = latest.iter().next().unwrap();
        let mods = vec![installed(old_hash, false), installed("ffff", true)];
        let updates = find_updates(&mods, &latest);
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].new_version, newest.version_number);
        assert!(!updates[0].enabled);
    }

    #[test]
    fn up_to_date_mod_has_no_update() {
        let latest: HashMap<String, Version> =
            serde_json::from_str(&fixture("modrinth_update.json")).unwrap();
        let newest = latest.values().next().unwrap().clone();
        let current = newest.primary_file().unwrap().hashes.sha1.clone();
        let map = HashMap::from([(current.clone(), newest)]);
        assert!(find_updates(&[installed(&current, true)], &map).is_empty());
    }
}
