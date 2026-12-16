//! Version manifest and version JSON (`versions/<id>/<id>.json`) models.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::rules::Rule;
use crate::core::error::{LauncherError, Result};
use crate::core::net::Net;
use crate::core::paths::Paths;

pub const MANIFEST_URL: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionManifest {
    pub latest: Latest,
    pub versions: Vec<VersionEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Latest {
    pub release: String,
    pub snapshot: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionEntry {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
    #[serde(default)]
    pub release_time: String,
    #[serde(default)]
    pub sha1: Option<String>,
}

impl VersionEntry {
    pub fn is_release(&self) -> bool {
        self.kind == "release"
    }

    pub fn kind_label(&self) -> &str {
        match self.kind.as_str() {
            "release" => crate::core::i18n::t("релиз", "release"),
            "snapshot" => crate::core::i18n::t("снапшот", "snapshot"),
            "old_beta" => crate::core::i18n::t("бета", "beta"),
            "old_alpha" => crate::core::i18n::t("альфа", "alpha"),
            other => other,
        }
    }
}

impl VersionManifest {
    pub fn find(&self, id: &str) -> Option<&VersionEntry> {
        self.versions.iter().find(|v| v.id == id)
    }
}

/// Fetches the manifest and keeps a copy for offline use; falls back to that
/// copy when the network is unavailable.
pub async fn fetch_manifest(net: &Net, paths: &Paths) -> Result<VersionManifest> {
    let cache = paths.versions().join("version_manifest_v2.json");
    match net.get_bytes(MANIFEST_URL).await {
        Ok(bytes) => {
            let manifest: VersionManifest = serde_json::from_slice(&bytes)
                .map_err(|e| LauncherError::parse("version_manifest_v2.json", e))?;
            let _ = crate::core::net::run_blocking(move || {
                crate::core::config::write_atomic(&cache, &bytes)
            })
            .await;
            Ok(manifest)
        }
        Err(net_err) => {
            let data = tokio::fs::read(&cache).await.map_err(|_| net_err)?;
            serde_json::from_slice(&data)
                .map_err(|e| LauncherError::parse("version_manifest_v2.json", e))
        }
    }
}

// ---- Version JSON -----------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionJson {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inherits_from: Option<String>,
    #[serde(default)]
    pub main_class: Option<String>,
    /// Old (pre-1.13) argument string.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minecraft_arguments: Option<String>,
    /// New (1.13+) argument lists with rules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arguments: Option<Arguments>,
    #[serde(default)]
    pub libraries: Vec<Library>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_index: Option<AssetIndexRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assets: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub downloads: Option<VersionDownloads>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub java_version: Option<JavaVersion>,
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logging: Option<Logging>,
}

impl VersionJson {
    /// Java major version required by this version; 8 when unspecified.
    pub fn java_major(&self) -> u32 {
        self.java_version.as_ref().map_or(8, |j| j.major_version)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Arguments {
    #[serde(default)]
    pub game: Vec<Argument>,
    #[serde(default)]
    pub jvm: Vec<Argument>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Argument {
    Plain(String),
    Conditional { rules: Vec<Rule>, value: ArgValue },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ArgValue {
    One(String),
    Many(Vec<String>),
}

impl ArgValue {
    pub fn values(&self) -> &[String] {
        match self {
            Self::One(v) => std::slice::from_ref(v),
            Self::Many(v) => v,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Library {
    /// Maven coordinates `group:artifact:version[:classifier][@ext]`.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub downloads: Option<LibraryDownloads>,
    /// Maven repository base (Fabric/Quilt libraries).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<Vec<Rule>>,
    /// OS name -> classifier, e.g. `"windows": "natives-windows-${arch}"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub natives: Option<HashMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extract: Option<Extract>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha1: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LibraryDownloads {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact: Option<Artifact>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub classifiers: Option<HashMap<String, Artifact>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Artifact {
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub sha1: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub url: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Extract {
    #[serde(default)]
    pub exclude: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetIndexRef {
    pub id: String,
    #[serde(default)]
    pub sha1: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub total_size: Option<u64>,
    pub url: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VersionDownloads {
    #[serde(default)]
    pub client: Option<FileDownload>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileDownload {
    #[serde(default)]
    pub sha1: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JavaVersion {
    pub major_version: u32,
    #[serde(default)]
    pub component: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Logging {
    #[serde(default)]
    pub client: Option<LoggingClient>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoggingClient {
    pub argument: String,
    pub file: LoggingFile,
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoggingFile {
    pub id: String,
    #[serde(default)]
    pub sha1: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
    pub url: String,
}

// ---- Asset index ------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetIndex {
    /// Pre-1.6: copy assets into `<gameDir>/resources`.
    #[serde(default)]
    pub map_to_resources: bool,
    /// 1.6–1.7.2: copy assets into `assets/virtual/legacy`.
    #[serde(default, rename = "virtual")]
    pub is_virtual: bool,
    pub objects: HashMap<String, AssetObject>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetObject {
    pub hash: String,
    pub size: u64,
}

#[cfg(test)]
pub(crate) fn fixture(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_manifest() {
        let m: VersionManifest =
            serde_json::from_str(&fixture("version_manifest_v2.json")).unwrap();
        assert!(!m.latest.release.is_empty());
        let v = m.find("1.21.4").unwrap();
        assert!(v.is_release());
        assert!(v.url.ends_with("1.21.4.json"));
        assert!(v.sha1.is_some());
        assert!(m.versions.iter().any(|v| v.kind == "old_alpha"));
    }

    #[test]
    fn parses_modern_version() {
        let v: VersionJson = serde_json::from_str(&fixture("version_1.21.4.json")).unwrap();
        assert_eq!(v.id, "1.21.4");
        assert_eq!(v.java_major(), 21);
        assert_eq!(
            v.main_class.as_deref(),
            Some("net.minecraft.client.main.Main")
        );
        let args = v.arguments.as_ref().unwrap();
        assert!(
            args.game
                .iter()
                .any(|a| matches!(a, Argument::Plain(s) if s == "--username"))
        );
        assert!(
            args.jvm
                .iter()
                .any(|a| matches!(a, Argument::Conditional { .. }))
        );
        assert!(v.minecraft_arguments.is_none());
        assert!(v.downloads.unwrap().client.is_some());
        assert_eq!(v.asset_index.unwrap().id, "19");
        assert!(v.logging.unwrap().client.is_some());
    }

    #[test]
    fn parses_newest_version() {
        let v: VersionJson = serde_json::from_str(&fixture("version_26.4.json")).unwrap();
        assert_eq!(v.java_major(), 25);
        assert!(v.libraries.len() > 50);
    }

    #[test]
    fn parses_legacy_versions() {
        let v: VersionJson = serde_json::from_str(&fixture("version_1.12.2.json")).unwrap();
        assert!(v.arguments.is_none());
        assert!(
            v.minecraft_arguments
                .unwrap()
                .contains("${auth_player_name}")
        );
        let natives = v.libraries.iter().filter(|l| l.natives.is_some()).count();
        assert!(natives > 0);
        let lwjgl = v
            .libraries
            .iter()
            .find(|l| l.natives.is_some() && l.extract.is_some())
            .unwrap();
        assert!(
            lwjgl
                .extract
                .as_ref()
                .unwrap()
                .exclude
                .contains(&"META-INF/".to_string())
        );

        let v: VersionJson = serde_json::from_str(&fixture("version_1.5.2.json")).unwrap();
        assert_eq!(v.assets.as_deref(), Some("pre-1.6"));
        assert!(v.logging.is_none());
        assert_eq!(v.java_major(), 8);
    }

    #[test]
    fn java_defaults_to_8() {
        let v: VersionJson = serde_json::from_str(r#"{"id":"x"}"#).unwrap();
        assert_eq!(v.java_major(), 8);
    }

    #[test]
    fn parses_asset_indexes() {
        let idx: AssetIndex = serde_json::from_str(&fixture("assets_pre-1.6.json")).unwrap();
        assert!(idx.map_to_resources);
        assert!(!idx.objects.is_empty());
        let idx: AssetIndex = serde_json::from_str(&fixture("assets_19.json")).unwrap();
        assert!(!idx.map_to_resources && !idx.is_virtual);
    }
}
