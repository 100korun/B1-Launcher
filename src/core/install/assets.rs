//! Asset index and objects, including legacy virtual/resources layouts.

use std::path::{Path, PathBuf};

use crate::core::archive;
use crate::core::error::{IoContext, LauncherError, Result};
use crate::core::net::{self, DownloadItem, Net};
use crate::core::paths::Paths;
use crate::core::version::manifest::{AssetIndex, VersionJson};

pub const RESOURCES_URL: &str = "https://resources.download.minecraft.net";

#[derive(Debug, Clone)]
pub struct InstalledAssets {
    pub index_name: String,
    pub assets_root: PathBuf,
    /// Value for `${game_assets}` (legacy versions).
    pub game_assets: PathBuf,
}

pub fn object_path(assets_root: &Path, hash: &str) -> Option<PathBuf> {
    let valid = hash.len() >= 2 && hash.chars().all(|c| c.is_ascii_hexdigit());
    valid.then(|| assets_root.join("objects").join(&hash[..2]).join(hash))
}

pub fn object_url(hash: &str) -> String {
    format!("{RESOURCES_URL}/{}/{hash}", &hash[..2])
}

/// Builds the download list for an index.
pub fn object_downloads(index: &AssetIndex, assets_root: &Path) -> Vec<DownloadItem> {
    let mut seen = std::collections::HashSet::new();
    index
        .objects
        .values()
        .filter(|o| seen.insert(o.hash.to_ascii_lowercase()))
        .filter_map(|o| {
            let hash = o.hash.to_ascii_lowercase();
            let path = object_path(assets_root, &hash)?;
            Some(
                DownloadItem::new(object_url(&hash), path)
                    .sha1(Some(&hash))
                    .size(Some(o.size)),
            )
        })
        .collect()
}

pub async fn install(
    net: &Net,
    paths: &Paths,
    version: &VersionJson,
    game_dir: &Path,
    on_progress: impl Fn(u64, u64) + Send + Sync + 'static,
) -> Result<InstalledAssets> {
    let assets_root = paths.assets();
    let index_ref = version.asset_index.as_ref().ok_or_else(|| {
        LauncherError::parse(
            &version.id,
            crate::core::i18n::t("нет assetIndex", "no assetIndex"),
        )
    })?;
    let index_name = index_ref.id.clone();
    let index_path =
        archive::safe_join(&assets_root.join("indexes"), &format!("{index_name}.json"))?;
    let item = DownloadItem::new(&index_ref.url, &index_path)
        .sha1(index_ref.sha1.as_deref())
        .size(index_ref.size);
    net.download(&item, &|_| {}).await?;
    let data = tokio::fs::read(&index_path).await.ctx(&index_path)?;
    let index: AssetIndex =
        serde_json::from_slice(&data).map_err(|e| LauncherError::parse(&index_name, e))?;

    net.download_all(object_downloads(&index, &assets_root), on_progress)
        .await?;

    let game_assets = if index.map_to_resources {
        game_dir.join("resources")
    } else if index.is_virtual {
        archive::safe_join(&assets_root.join("virtual"), &index_name)?
    } else {
        assets_root.clone()
    };
    if index.map_to_resources || index.is_virtual {
        let root = assets_root.clone();
        let target = game_assets.clone();
        net::run_blocking(move || copy_legacy(&index, &root, &target)).await?;
    }

    Ok(InstalledAssets {
        index_name,
        assets_root,
        game_assets,
    })
}

/// Copies objects to their readable names for old versions.
fn copy_legacy(index: &AssetIndex, assets_root: &Path, target: &Path) -> Result<()> {
    for (name, object) in &index.objects {
        let Some(src) = object_path(assets_root, &object.hash.to_ascii_lowercase()) else {
            continue;
        };
        let dest = archive::safe_join(target, name)?;
        if std::fs::metadata(&dest).is_ok_and(|m| m.len() == object.size) {
            continue;
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).ctx(parent)?;
        }
        std::fs::copy(&src, &dest).ctx(&dest)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::version::manifest::fixture;

    #[test]
    fn object_layout() {
        let root = Path::new("assets");
        let p = object_path(root, "abcdef").unwrap();
        assert_eq!(p, root.join("objects").join("ab").join("abcdef"));
        assert!(object_path(root, "../x").is_none());
        assert_eq!(
            object_url("abcdef"),
            "https://resources.download.minecraft.net/ab/abcdef"
        );
    }

    #[test]
    fn downloads_from_index() {
        let idx: AssetIndex = serde_json::from_str(&fixture("assets_19.json")).unwrap();
        let items = object_downloads(&idx, Path::new("assets"));
        assert_eq!(items.len(), idx.objects.len());
        assert!(items.iter().all(|i| i.hash.is_some() && i.size.is_some()));
    }
}
