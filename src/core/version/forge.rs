//! Forge / NeoForge: version lists and installer locations.

use crate::core::error::{LauncherError, Result};
use crate::core::instance::Loader;
use crate::core::net::Net;

use super::loader::{LoaderVersion, compare_versions};

const FORGE_MAVEN: &str = "https://maven.minecraftforge.net/net/minecraftforge/forge";
const NEOFORGE_MAVEN: &str = "https://maven.neoforged.net/releases/net/neoforged/neoforge";
/// NeoForge for 1.20.1 was still published as `net.neoforged:forge`.
const NEOFORGE_LEGACY_MAVEN: &str = "https://maven.neoforged.net/releases/net/neoforged/forge";
const NEOFORGE_LEGACY_MC: &str = "1.20.1";

fn maven_base(loader: Loader, mc: &str) -> Option<&'static str> {
    match loader {
        Loader::Forge => Some(FORGE_MAVEN),
        Loader::NeoForge if mc == NEOFORGE_LEGACY_MC => Some(NEOFORGE_LEGACY_MAVEN),
        Loader::NeoForge => Some(NEOFORGE_MAVEN),
        _ => None,
    }
}

/// Whether maven versions carry the game version as a `<mc>-` prefix.
fn prefixed(loader: Loader, mc: &str) -> bool {
    loader == Loader::Forge || mc == NEOFORGE_LEGACY_MC
}

/// Pulls every `<version>` out of a `maven-metadata.xml`.
pub fn parse_metadata(xml: &str) -> Vec<String> {
    xml.split("<version>")
        .skip(1)
        .filter_map(|part| {
            part.split_once("</version>")
                .map(|(v, _)| v.trim().to_string())
        })
        .filter(|v| !v.is_empty())
        .collect()
}

/// NeoForge numbers its releases after the game version:
/// 1.21.4 -> `21.4.x`, 1.21 -> `21.0.x`, 26.4 -> `26.4.0.x`.
fn neoforge_prefix(mc: &str) -> Option<String> {
    let parts: Vec<&str> = mc.split('.').collect();
    if parts.iter().any(|p| p.parse::<u32>().is_err()) {
        return None; // snapshots, pre-releases
    }
    Some(match parts.as_slice() {
        ["1", minor] => format!("{minor}.0."),
        ["1", minor, patch] => format!("{minor}.{patch}."),
        [year, drop] => format!("{year}.{drop}.0."),
        [year, drop, hotfix] => format!("{year}.{drop}.{hotfix}."),
        _ => return None,
    })
}

/// Loader versions for one game version, newest first. The stored version
/// is the loader's own number (`54.0.12` for Forge, `21.4.75` for NeoForge).
pub fn versions_for(loader: Loader, mc: &str, all: &[String]) -> Vec<LoaderVersion> {
    let mut out: Vec<LoaderVersion> = if prefixed(loader, mc) {
        let prefix = format!("{mc}-");
        all.iter()
            .filter_map(|v| v.strip_prefix(&prefix))
            // Very old Forge builds repeat the game version as a suffix.
            .map(|v| v.split_once('-').map_or(v, |(head, _)| head))
            .map(|v| LoaderVersion {
                version: v.to_string(),
                stable: true,
            })
            .collect()
    } else {
        let Some(prefix) = neoforge_prefix(mc) else {
            return Vec::new();
        };
        all.iter()
            .filter(|v| v.starts_with(&prefix))
            .map(|v| LoaderVersion {
                version: v.clone(),
                stable: !v.contains("beta") && !v.contains("alpha"),
            })
            .collect()
    };
    out.sort_by(|a, b| compare_versions(&b.version, &a.version));
    out.dedup_by(|a, b| a.version == b.version);
    out
}

/// The full maven version of the installer artifact.
pub fn artifact_version(loader: Loader, mc: &str, version: &str) -> String {
    if prefixed(loader, mc) {
        format!("{mc}-{version}")
    } else {
        version.to_string()
    }
}

pub fn installer_url(loader: Loader, mc: &str, version: &str) -> Option<String> {
    let base = maven_base(loader, mc)?;
    let full = artifact_version(loader, mc, version);
    let name = base.rsplit('/').next().unwrap_or("forge");
    Some(format!("{base}/{full}/{name}-{full}-installer.jar"))
}

pub async fn fetch_versions(net: &Net, loader: Loader, mc: &str) -> Result<Vec<LoaderVersion>> {
    let base = maven_base(loader, mc).ok_or_else(|| {
        LauncherError::Unsupported(
            crate::core::i18n::t(
                "у этого загрузчика нет установщика",
                "this mod loader has no installer",
            )
            .into(),
        )
    })?;
    let data = net.get_bytes(&format!("{base}/maven-metadata.xml")).await?;
    let xml = String::from_utf8_lossy(&data);
    let versions = versions_for(loader, mc, &parse_metadata(&xml));
    if versions.is_empty() {
        return Err(LauncherError::Unsupported(crate::tr!(
            "{} пока не поддерживает Minecraft {mc}",
            "{} does not support Minecraft {mc} yet",
            loader.label()
        )));
    }
    Ok(versions)
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = "<metadata><versioning><versions>\
        <version>1.21.4-54.0.12</version><version>1.21.4-54.1.0</version>\
        <version>1.7.10-10.13.4.1614-1.7.10</version><version>1.21.1-52.0.1</version>\
        <version>21.4.0-beta</version><version>21.4.161</version><version>21.4.75</version>\
        <version>21.1.90</version><version>26.4.0.34-beta</version>\
        </versions></versioning></metadata>";

    #[test]
    fn forge_versions_filter_by_game_version() {
        let all = parse_metadata(XML);
        let v = versions_for(Loader::Forge, "1.21.4", &all);
        let names: Vec<_> = v.iter().map(|v| v.version.as_str()).collect();
        assert_eq!(names, ["54.1.0", "54.0.12"]);
        let old = versions_for(Loader::Forge, "1.7.10", &all);
        assert_eq!(old[0].version, "10.13.4.1614");
    }

    #[test]
    fn neoforge_versions_follow_game_version() {
        let all = parse_metadata(XML);
        let v = versions_for(Loader::NeoForge, "1.21.4", &all);
        let names: Vec<_> = v.iter().map(|v| v.version.as_str()).collect();
        assert_eq!(names, ["21.4.161", "21.4.75", "21.4.0-beta"]);
        assert!(!v[2].stable);
        let new = versions_for(Loader::NeoForge, "26.4", &all);
        assert_eq!(new[0].version, "26.4.0.34-beta");
        assert!(versions_for(Loader::NeoForge, "1.21.4-pre1", &all).is_empty());
    }

    #[test]
    fn installer_urls() {
        assert_eq!(
            installer_url(Loader::Forge, "1.21.4", "54.1.0").unwrap(),
            "https://maven.minecraftforge.net/net/minecraftforge/forge/1.21.4-54.1.0/forge-1.21.4-54.1.0-installer.jar"
        );
        assert_eq!(
            installer_url(Loader::NeoForge, "1.21.4", "21.4.161").unwrap(),
            "https://maven.neoforged.net/releases/net/neoforged/neoforge/21.4.161/neoforge-21.4.161-installer.jar"
        );
        assert_eq!(
            installer_url(Loader::NeoForge, "1.20.1", "47.1.106").unwrap(),
            "https://maven.neoforged.net/releases/net/neoforged/forge/1.20.1-47.1.106/forge-1.20.1-47.1.106-installer.jar"
        );
    }
}
