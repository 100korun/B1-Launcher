//! Locations of launcher data on disk.

use std::path::{Path, PathBuf};

use super::error::{LauncherError, Result};

/// All directories the launcher works with.
#[derive(Debug, Clone)]
pub struct Paths {
    /// Holds `launcher.json`. Never moves, even if game data is relocated.
    pub config_dir: PathBuf,
    /// Root for game data (`minecraft/`, `instances/`, `java/`, `cache/`).
    pub data_dir: PathBuf,
}

impl Paths {
    /// Resolves the data directory: `B1_LAUNCHER_HOME` if set, otherwise the
    /// default per-user directory
    /// (`%APPDATA%\B1 Launcher` on Windows, `~/.local/share/b1launcher` on Linux).
    pub fn default_dirs() -> Result<Self> {
        // Portable/dev override.
        if let Some(home) = std::env::var_os("B1_LAUNCHER_HOME").filter(|h| !h.is_empty()) {
            let root = PathBuf::from(home);
            return Ok(Self {
                config_dir: root.clone(),
                data_dir: root,
            });
        }
        let dirs = directories::ProjectDirs::from("", "", "B1 Launcher").ok_or_else(|| {
            LauncherError::Other(
                crate::core::i18n::t(
                    "Не удалось определить папку пользователя",
                    "Could not determine the user folder",
                )
                .into(),
            )
        })?;
        let root = if cfg!(windows) {
            // ProjectDirs appends `\data` on Windows; keep the tree flat instead.
            dirs.data_dir()
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| dirs.data_dir().to_path_buf())
        } else {
            dirs.data_dir().to_path_buf()
        };
        Ok(Self {
            config_dir: root.clone(),
            data_dir: root,
        })
    }

    /// Same config location, but game data in a user-chosen directory.
    pub fn with_data_dir(&self, data_dir: Option<&Path>) -> Self {
        match data_dir {
            Some(dir) if !dir.as_os_str().is_empty() => Self {
                config_dir: self.config_dir.clone(),
                data_dir: dir.to_path_buf(),
            },
            _ => self.clone(),
        }
    }

    /// Custom window backgrounds; next to the config so moving game data
    /// does not lose them.
    pub fn backgrounds(&self) -> PathBuf {
        self.config_dir.join("backgrounds")
    }

    pub fn config_file(&self) -> PathBuf {
        self.config_dir.join("launcher.json")
    }

    pub fn minecraft(&self) -> PathBuf {
        self.data_dir.join("minecraft")
    }

    pub fn versions(&self) -> PathBuf {
        self.minecraft().join("versions")
    }

    pub fn version_dir(&self, id: &str) -> PathBuf {
        self.versions().join(id)
    }

    pub fn libraries(&self) -> PathBuf {
        self.minecraft().join("libraries")
    }

    pub fn assets(&self) -> PathBuf {
        self.minecraft().join("assets")
    }

    pub fn instances(&self) -> PathBuf {
        self.data_dir.join("instances")
    }

    pub fn instance_dir(&self, id: &str) -> PathBuf {
        self.instances().join(id)
    }

    pub fn java(&self) -> PathBuf {
        self.data_dir.join("java")
    }

    pub fn cache(&self) -> PathBuf {
        self.data_dir.join("cache")
    }
}
