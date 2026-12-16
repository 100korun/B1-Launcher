//! Version JSON resolution and the client jar.

use std::path::PathBuf;

use crate::core::error::{LauncherError, Result};
use crate::core::net::{DownloadItem, Net};
use crate::core::paths::Paths;
use crate::core::version::manifest::{self, VersionJson};

/// Loads the vanilla version JSON for `id`, downloading it (hash-checked
/// against the manifest) if needed. Works offline when a copy exists.
pub async fn vanilla_version(net: &Net, paths: &Paths, id: &str) -> Result<VersionJson> {
    let path = paths.version_dir(id).join(format!("{id}.json"));
    match manifest::fetch_manifest(net, paths).await {
        Ok(manifest) => {
            let entry = manifest
                .find(id)
                .ok_or_else(|| LauncherError::VersionNotFound(id.to_string()))?;
            let item = DownloadItem::new(&entry.url, &path).sha1(entry.sha1.as_deref());
            net.download(&item, &|_| {}).await?;
        }
        Err(e) => {
            if !path.exists() {
                return Err(e);
            }
        }
    }
    read_version_json(&path).await
}

pub async fn read_version_json(path: &std::path::Path) -> Result<VersionJson> {
    let data = tokio::fs::read(path)
        .await
        .map_err(|e| LauncherError::io(path.display().to_string(), e))?;
    serde_json::from_slice(&data).map_err(|e| LauncherError::parse(path.display().to_string(), e))
}

/// Path of the client jar for a vanilla version id.
pub fn client_jar_path(paths: &Paths, id: &str) -> PathBuf {
    paths.version_dir(id).join(format!("{id}.jar"))
}

/// Downloads the client jar of `version` (which must be the vanilla JSON or
/// carry its `downloads`) into `versions/<jar_id>/<jar_id>.jar`.
pub async fn download_client(
    net: &Net,
    paths: &Paths,
    version: &VersionJson,
    jar_id: &str,
) -> Result<PathBuf> {
    let path = client_jar_path(paths, jar_id);
    let client = version
        .downloads
        .as_ref()
        .and_then(|d| d.client.as_ref())
        .ok_or_else(|| {
            LauncherError::parse(
                jar_id,
                crate::core::i18n::t("нет ссылки на client.jar", "no client.jar link"),
            )
        })?;
    let item = DownloadItem::new(&client.url, &path)
        .sha1(client.sha1.as_deref())
        .size(client.size);
    net.download(&item, &|_| {}).await?;
    Ok(path)
}

/// Downloads the log4j config (if any) and returns the JVM argument for it.
pub async fn logging_argument(
    net: &Net,
    paths: &Paths,
    version: &VersionJson,
) -> Result<Option<String>> {
    let Some(client) = version.logging.as_ref().and_then(|l| l.client.as_ref()) else {
        return Ok(None);
    };
    let file_name =
        crate::core::archive::safe_join(&paths.assets().join("log_configs"), &client.file.id)?;
    let item = DownloadItem::new(&client.file.url, &file_name)
        .sha1(client.file.sha1.as_deref())
        .size(client.file.size);
    net.download(&item, &|_| {}).await?;
    Ok(Some(
        client
            .argument
            .replace("${path}", &file_name.to_string_lossy()),
    ))
}
