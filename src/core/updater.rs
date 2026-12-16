//! Launcher self-update from GitHub Releases.
//!
//! Release assets are expected to be named `b1-launcher-<target>.zip` (Windows,
//! binary at the root), `b1-launcher-<target>.tar.gz` (Linux, binary at the
//! root) or `b1-launcher-<target>.zip` (macOS, holding `B1 Launcher.app`), as
//! produced by `.github/workflows/release.yml`. On macOS the whole running
//! `.app` bundle is swapped for the new one.

use crate::core::error::{LauncherError, Result};
use crate::core::net;

pub const REPO_OWNER: &str = "100korun";
pub const REPO_NAME: &str = "B1-Launcher";
pub const BIN_NAME: &str = "b1-launcher";
/// The app bundle inside the macOS release archive.
#[cfg(target_os = "macos")]
const MAC_BUNDLE: &str = "B1 Launcher.app";

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

fn updater() -> Result<self_update::backends::github::Update> {
    let mut builder = self_update::backends::github::Update::configure();
    builder
        .repo_owner(REPO_OWNER)
        .repo_name(REPO_NAME)
        .bin_name(BIN_NAME)
        .current_version(current_version())
        .show_download_progress(false)
        .show_output(false)
        .no_confirm(true);
    // The installed bundle defaults to the `.app` around the running binary.
    #[cfg(target_os = "macos")]
    builder.bundle_path_in_archive(MAC_BUNDLE);
    builder.build().map_err(|e| {
        LauncherError::Other(crate::tr!(
            "Обновление лаунчера: {e}",
            "Launcher update: {e}"
        ))
    })
}

/// Returns the newest released version if it is newer than this build.
pub async fn check() -> Result<Option<String>> {
    net::run_blocking(|| {
        let releases = updater()?.get_newer_releases().map_err(|e| {
            let text = e.to_string();
            if text.contains("404") {
                LauncherError::Other(
                    crate::core::i18n::t("релизы на GitHub не найдены (репозиторий закрыт или релизов ещё нет)", "no releases found on GitHub (the repository is private or has no releases yet)").into(),
                )
            } else {
                LauncherError::Network(format!("GitHub Releases: {text}"))
            }
        })?;
        Ok(releases.latest().map(|r| r.version().to_string()))
    })
    .await
}

/// Downloads the newest release and replaces the running executable.
/// Returns the installed version.
pub async fn apply() -> Result<String> {
    net::run_blocking(|| {
        let status = updater()?.update().map_err(|e| {
            LauncherError::Other(crate::tr!(
                "Не удалось обновить лаунчер: {e}",
                "Could not update the launcher: {e}"
            ))
        })?;
        Ok(status.version().to_string())
    })
    .await
}

/// Starts a fresh copy of the launcher (after an update).
pub fn restart() -> Result<()> {
    let exe = std::env::current_exe().map_err(|e| {
        LauncherError::io(crate::core::i18n::t("путь к лаунчеру", "launcher path"), e)
    })?;
    std::process::Command::new(&exe)
        .spawn()
        .map_err(|e| LauncherError::io(exe.display().to_string(), e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    /// Needs network: `cargo test updater_check -- --ignored --nocapture`
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn updater_check() {
        let result = super::check().await;
        println!("check: {result:?}");
        if let Err(e) = result {
            // A private repo or one without releases is reported in plain words.
            assert!(e.to_string().contains("релиз"), "{e}");
        }
    }
}
