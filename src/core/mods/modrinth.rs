//! Minimal Modrinth API v2 client.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::core::error::Result;
use crate::core::instance::Loader;
use crate::core::net::Net;

pub const API: &str = "https://api.modrinth.com/v2";
pub const PAGE_SIZE: u32 = 20;

#[derive(Debug, Clone, Deserialize)]
pub struct SearchResponse {
    pub hits: Vec<SearchHit>,
    pub offset: u32,
    pub total_hits: u32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SearchHit {
    pub project_id: String,
    pub slug: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub icon_url: Option<String>,
    #[serde(default)]
    pub downloads: u64,
}

impl SearchHit {
    pub fn page_url(&self) -> String {
        format!("https://modrinth.com/mod/{}", self.slug)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Version {
    pub id: String,
    pub project_id: String,
    #[serde(default)]
    pub name: String,
    pub version_number: String,
    #[serde(default)]
    pub version_type: String,
    pub files: Vec<VersionFile>,
    #[serde(default)]
    pub dependencies: Vec<Dependency>,
    #[serde(default)]
    pub game_versions: Vec<String>,
    #[serde(default)]
    pub loaders: Vec<String>,
    #[serde(default)]
    pub date_published: String,
}

impl Version {
    /// The primary file, or the first one when none is flagged.
    pub fn primary_file(&self) -> Option<&VersionFile> {
        self.files
            .iter()
            .find(|f| f.primary)
            .or_else(|| self.files.first())
    }

    pub fn file_with_sha1(&self, sha1: &str) -> Option<&VersionFile> {
        self.files
            .iter()
            .find(|f| f.hashes.sha1.eq_ignore_ascii_case(sha1))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionFile {
    pub hashes: FileHashes,
    pub url: String,
    pub filename: String,
    #[serde(default)]
    pub primary: bool,
    #[serde(default)]
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileHashes {
    pub sha1: String,
    #[serde(default)]
    pub sha512: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Dependency {
    #[serde(default)]
    pub version_id: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub file_name: Option<String>,
    pub dependency_type: String,
}

impl Dependency {
    pub fn is_required(&self) -> bool {
        self.dependency_type == "required"
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub slug: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub icon_url: Option<String>,
}

/// Sort orders supported by search.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortIndex {
    #[default]
    Relevance,
    Downloads,
    Follows,
    Updated,
    Newest,
}

impl SortIndex {
    pub const ALL: [SortIndex; 5] = [
        Self::Relevance,
        Self::Downloads,
        Self::Follows,
        Self::Updated,
        Self::Newest,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Relevance => "relevance",
            Self::Downloads => "downloads",
            Self::Follows => "follows",
            Self::Updated => "updated",
            Self::Newest => "newest",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Relevance => crate::core::i18n::t("По релевантности", "Relevance"),
            Self::Downloads => crate::core::i18n::t("По загрузкам", "Downloads"),
            Self::Follows => crate::core::i18n::t("По подпискам", "Follows"),
            Self::Updated => crate::core::i18n::t("Недавно обновлённые", "Recently updated"),
            Self::Newest => crate::core::i18n::t("Новые", "Newest"),
        }
    }
}

/// Percent-encodes a query component.
pub fn encode(value: &str) -> String {
    value
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn json_list(items: &[&str]) -> String {
    serde_json::to_string(items).unwrap_or_else(|_| "[]".into())
}

pub fn search_url(query: &str, mc: &str, loader: Loader, offset: u32, sort: SortIndex) -> String {
    let loader_facet: Vec<String> = loader
        .modrinth_loaders()
        .iter()
        .map(|l| format!("categories:{l}"))
        .collect();
    let mut facets = vec![
        vec!["project_type:mod".to_string()],
        vec![format!("versions:{mc}")],
    ];
    if !loader_facet.is_empty() {
        facets.push(loader_facet);
    }
    let facets = serde_json::to_string(&facets).unwrap_or_default();
    format!(
        "{API}/search?query={}&facets={}&index={}&offset={offset}&limit={PAGE_SIZE}",
        encode(query.trim()),
        encode(&facets),
        sort.as_str()
    )
}

pub async fn search(
    net: &Net,
    query: &str,
    mc: &str,
    loader: Loader,
    offset: u32,
    sort: SortIndex,
) -> Result<SearchResponse> {
    net.get_json(&search_url(query, mc, loader, offset, sort))
        .await
}

pub fn project_versions_url(project: &str, loader: Loader, mc: &str) -> String {
    format!(
        "{API}/project/{}/version?loaders={}&game_versions={}",
        encode(project),
        encode(&json_list(loader.modrinth_loaders())),
        encode(&json_list(&[mc]))
    )
}

/// Versions of a project compatible with the instance, newest first.
pub async fn project_versions(
    net: &Net,
    project: &str,
    loader: Loader,
    mc: &str,
) -> Result<Vec<Version>> {
    net.get_json(&project_versions_url(project, loader, mc))
        .await
}

pub async fn version(net: &Net, id: &str) -> Result<Version> {
    net.get_json(&format!("{API}/version/{}", encode(id))).await
}

/// Identifies files by sha1. Unknown hashes are simply absent.
pub async fn versions_from_hashes(
    net: &Net,
    hashes: &[String],
) -> Result<HashMap<String, Version>> {
    if hashes.is_empty() {
        return Ok(HashMap::new());
    }
    let body = serde_json::json!({ "hashes": hashes, "algorithm": "sha1" });
    net.post_json(&format!("{API}/version_files"), &body).await
}

/// Latest compatible version for each known file hash.
pub async fn latest_from_hashes(
    net: &Net,
    hashes: &[String],
    loader: Loader,
    mc: &str,
) -> Result<HashMap<String, Version>> {
    if hashes.is_empty() {
        return Ok(HashMap::new());
    }
    let body = serde_json::json!({
        "hashes": hashes,
        "algorithm": "sha1",
        "loaders": loader.modrinth_loaders(),
        "game_versions": [mc],
    });
    net.post_json(&format!("{API}/version_files/update"), &body)
        .await
}

pub async fn projects(net: &Net, ids: &[String]) -> Result<Vec<Project>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    let mut out = Vec::new();
    // Keep URLs short.
    for chunk in ids.chunks(100) {
        let url = format!("{API}/projects?ids={}", encode(&json_list(chunk)));
        let mut part: Vec<Project> = net.get_json(&url).await?;
        out.append(&mut part);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::version::manifest::fixture;

    #[test]
    fn parses_search() {
        let r: SearchResponse = serde_json::from_str(&fixture("modrinth_search.json")).unwrap();
        assert!(!r.hits.is_empty());
        let hit = &r.hits[0];
        assert_eq!(hit.slug, "sodium");
        assert!(hit.downloads > 0);
        assert!(hit.icon_url.is_some());
    }

    #[test]
    fn parses_versions() {
        let v: Vec<Version> =
            serde_json::from_str(&fixture("modrinth_project_versions.json")).unwrap();
        let primary = v[0].primary_file().unwrap();
        assert!(primary.filename.ends_with(".jar"));
        assert_eq!(primary.hashes.sha1.len(), 40);
        assert_eq!(primary.hashes.sha512.len(), 128);
        assert!(
            v[0].file_with_sha1(&primary.hashes.sha1.to_uppercase())
                .is_some()
        );

        let v: Vec<Version> =
            serde_json::from_str(&fixture("modrinth_versions_with_deps.json")).unwrap();
        let required: Vec<_> = v[0]
            .dependencies
            .iter()
            .filter(|d| d.is_required())
            .collect();
        assert_eq!(required.len(), 1);
        assert_eq!(required[0].project_id.as_deref(), Some("AANobbMI"));
    }

    #[test]
    fn parses_hash_lookups_and_projects() {
        let m: HashMap<String, Version> =
            serde_json::from_str(&fixture("modrinth_version_files.json")).unwrap();
        assert_eq!(m.len(), 1);
        let u: HashMap<String, Version> =
            serde_json::from_str(&fixture("modrinth_update.json")).unwrap();
        let (old_hash, newest) = u.iter().next().unwrap();
        assert_ne!(newest.primary_file().unwrap().hashes.sha1, *old_hash);
        let p: Vec<Project> = serde_json::from_str(&fixture("modrinth_projects.json")).unwrap();
        assert_eq!(p.len(), 2);
    }

    #[test]
    fn search_url_has_facets() {
        let url = search_url(
            "sodium extra",
            "1.21.4",
            Loader::Quilt,
            20,
            SortIndex::Downloads,
        );
        assert!(url.starts_with("https://api.modrinth.com/v2/search?query=sodium%20extra&facets="));
        let facets = url
            .split("facets=")
            .nth(1)
            .unwrap()
            .split('&')
            .next()
            .unwrap();
        let decoded = percent_decode(facets);
        assert_eq!(
            decoded,
            r#"[["project_type:mod"],["versions:1.21.4"],["categories:quilt","categories:fabric"]]"#
        );
        assert!(url.contains("index=downloads"));
        assert!(url.contains("offset=20"));
    }

    #[test]
    fn versions_url_for_quilt() {
        let url = project_versions_url("fabric-api", Loader::Quilt, "1.21.4");
        let loaders = url
            .split("loaders=")
            .nth(1)
            .unwrap()
            .split('&')
            .next()
            .unwrap();
        assert_eq!(percent_decode(loaders), r#"["quilt","fabric"]"#);
    }

    fn percent_decode(s: &str) -> String {
        let bytes = s.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%' {
                out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap());
                i += 3;
            } else {
                out.push(bytes[i]);
                i += 1;
            }
        }
        String::from_utf8(out).unwrap()
    }
}
