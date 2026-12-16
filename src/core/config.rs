//! Persistent launcher state stored in `launcher.json`.

use super::background::Appearance;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::account::Account;
use super::error::{IoContext, LauncherError, Result};
use super::instance::Instance;

pub const DEFAULT_MEMORY_MB: u32 = 4096;
pub const MIN_MEMORY_MB: u32 = 1024;
pub const MAX_MEMORY_MB: u32 = 32768;
/// Memory slider step.
pub const MEMORY_STEP_MB: u32 = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    Ru,
    En,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub memory_mb: u32,
    /// Explicit Java executable. `None` means automatic (downloaded runtime).
    pub java_path: Option<String>,
    pub show_snapshots: bool,
    pub hide_on_launch: bool,
    /// Extra JVM arguments applied to all instances.
    pub jvm_args: String,
    /// Custom location for game data; `None` uses the default folder.
    pub data_dir: Option<PathBuf>,
    pub check_launcher_updates: bool,
    /// Game settings (`options.txt`) carry over between instances.
    pub share_game_options: bool,
    /// Launcher language; also the game's language on its first start.
    pub language: Language,
    pub appearance: Appearance,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            memory_mb: DEFAULT_MEMORY_MB,
            java_path: None,
            show_snapshots: false,
            hide_on_launch: true,
            jvm_args: String::new(),
            data_dir: None,
            check_launcher_updates: true,
            share_game_options: true,
            language: crate::core::i18n::system_language(),
            appearance: Appearance::default(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub settings: Settings,
    pub instances: Vec<Instance>,
    pub accounts: Vec<Account>,
    /// Index into `accounts`.
    pub selected_account: Option<usize>,
    /// Id of the selected instance.
    pub selected_instance: Option<String>,
}

impl Config {
    /// Loads the config; a missing file yields defaults. A corrupt file is kept
    /// aside as `launcher.json.bak` so user data is not silently lost.
    pub fn load(path: &Path) -> Result<Self> {
        let data = match std::fs::read(path) {
            Ok(data) => data,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(LauncherError::io(path.display().to_string(), e)),
        };
        match serde_json::from_slice::<Self>(&data) {
            Ok(mut config) => {
                config.sanitize();
                Ok(config)
            }
            Err(e) => {
                let backup = path.with_extension("json.bak");
                std::fs::copy(path, &backup).ctx(&backup)?;
                Err(LauncherError::parse(
                    crate::tr!(
                        "launcher.json повреждён, копия сохранена в {}",
                        "launcher.json is damaged, a copy was saved to {}",
                        backup.display()
                    ),
                    e,
                ))
            }
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let data = serde_json::to_vec_pretty(self)
            .map_err(|e| LauncherError::parse("launcher.json", e))?;
        write_atomic(path, &data)
    }

    pub fn selected_account(&self) -> Option<&Account> {
        self.selected_account.and_then(|i| self.accounts.get(i))
    }

    pub fn instance(&self, id: &str) -> Option<&Instance> {
        self.instances.iter().find(|i| i.id == id)
    }

    pub fn instance_mut(&mut self, id: &str) -> Option<&mut Instance> {
        self.instances.iter_mut().find(|i| i.id == id)
    }

    /// Fixes values a hand-edited file could break.
    fn sanitize(&mut self) {
        self.settings.memory_mb = self.settings.memory_mb.clamp(MIN_MEMORY_MB, MAX_MEMORY_MB);
        self.settings.appearance.sanitize();
        if self
            .selected_account
            .is_some_and(|i| i >= self.accounts.len())
        {
            self.selected_account = if self.accounts.is_empty() {
                None
            } else {
                Some(0)
            };
        }
        if let Some(id) = &self.selected_instance
            && self.instance(id).is_none()
        {
            self.selected_instance = None;
        }
    }
}

/// Writes `data` to `<path>.part` and renames it over `path`.
pub fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).ctx(parent)?;
    }
    let tmp = part_path(path);
    std::fs::write(&tmp, data).ctx(&tmp)?;
    std::fs::rename(&tmp, path).ctx(path)
}

/// `foo.jar` -> `foo.jar.part`
pub fn part_path(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(".part");
    path.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_defaults() {
        let dir = std::env::temp_dir().join(format!("b1-config-test-{}", std::process::id()));
        let path = dir.join("launcher.json");
        let _ = std::fs::remove_dir_all(&dir);

        assert_eq!(Config::load(&path).unwrap(), Config::default());

        let mut config = Config::default();
        config.accounts.push(Account::offline("Steve").unwrap());
        config.selected_account = Some(0);
        config.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap(), config);

        std::fs::write(&path, "{not json").unwrap();
        assert!(Config::load(&path).is_err());
        assert!(dir.join("launcher.json.bak").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sanitize_fixes_indices() {
        let json = r#"{"settings":{"memory_mb":10},"selected_account":5,"selected_instance":"x"}"#;
        let mut config: Config = serde_json::from_str(json).unwrap();
        config.sanitize();
        assert_eq!(config.settings.memory_mb, MIN_MEMORY_MB);
        assert_eq!(config.selected_account, None);
        assert_eq!(config.selected_instance, None);
        assert!(config.settings.hide_on_launch);
    }
}
