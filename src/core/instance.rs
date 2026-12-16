//! Game instances (a.k.a. "сборки").

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Loader {
    #[default]
    Vanilla,
    Fabric,
    Quilt,
    Forge,
    NeoForge,
}

impl Loader {
    pub const ALL: [Loader; 5] = [
        Loader::Vanilla,
        Loader::Fabric,
        Loader::Quilt,
        Loader::Forge,
        Loader::NeoForge,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Vanilla => "Vanilla",
            Self::Fabric => "Fabric",
            Self::Quilt => "Quilt",
            Self::Forge => "Forge",
            Self::NeoForge => "NeoForge",
        }
    }

    /// Forge and NeoForge are installed by running their installer.
    pub fn uses_installer(self) -> bool {
        matches!(self, Self::Forge | Self::NeoForge)
    }

    /// Loader ids as Modrinth understands them.
    pub fn modrinth_loaders(self) -> &'static [&'static str] {
        match self {
            Self::Vanilla => &[],
            Self::Fabric => &["fabric"],
            Self::Quilt => &["quilt", "fabric"],
            Self::Forge => &["forge"],
            Self::NeoForge => &["neoforge"],
        }
    }

    pub fn supports_mods(self) -> bool {
        !matches!(self, Self::Vanilla)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Instance {
    /// Folder name under `instances/`; stable, never changes after creation.
    pub id: String,
    pub name: String,
    pub mc_version: String,
    #[serde(default)]
    pub loader: Loader,
    #[serde(default)]
    pub loader_version: Option<String>,
    /// Overrides the global memory setting (MiB).
    #[serde(default)]
    pub memory_mb: Option<u32>,
    /// Extra JVM arguments, whitespace separated.
    #[serde(default)]
    pub jvm_args: String,
    /// Overrides the global Java path.
    #[serde(default)]
    pub java_path: Option<String>,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub last_played: Option<u64>,
}

impl Instance {
    /// Trims a user-entered name; an empty name falls back to the instance id.
    pub fn clean_name(name: &str, id: &str) -> String {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            id.to_string()
        } else {
            trimmed.to_string()
        }
    }

    pub fn new(id: String, name: String, mc_version: String, loader: Loader) -> Self {
        Self {
            id,
            name,
            mc_version,
            loader,
            loader_version: None,
            memory_mb: None,
            jvm_args: String::new(),
            java_path: None,
            created_at: now_unix(),
            last_played: None,
        }
    }
}

pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Builds a filesystem-safe folder id from a display name that does not clash
/// with any of `existing`.
pub fn make_instance_id(name: &str, existing: &[&str]) -> String {
    let mut base: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    // Collapse dashes and trim separators and dots (Windows dislikes trailing dots).
    while base.contains("--") {
        base = base.replace("--", "-");
    }
    let base = base.trim_matches(|c| c == '-' || c == '.' || c == '_');
    let mut base: String = base.chars().take(32).collect();
    if base.is_empty() || crate::core::archive::is_reserved_windows_name(&base) {
        base = format!("instance-{base}").trim_end_matches('-').to_string();
    }
    let taken = |candidate: &str| existing.iter().any(|e| e.eq_ignore_ascii_case(candidate));
    if !taken(&base) {
        return base;
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|c| !taken(c))
        .unwrap_or(base)
}

/// Picks an id for `name` and atomically creates its folder, so concurrent
/// creations (or a folder whose deletion is still pending) never share one.
pub fn reserve_dir(
    paths: &crate::core::paths::Paths,
    name: &str,
    taken: &[String],
) -> crate::core::error::Result<String> {
    use crate::core::error::{IoContext, LauncherError};
    let root = paths.instances();
    std::fs::create_dir_all(&root).ctx(&root)?;
    let mut taken: Vec<String> = taken.to_vec();
    for _ in 0..1000 {
        let refs: Vec<&str> = taken.iter().map(String::as_str).collect();
        let id = make_instance_id(name, &refs);
        let dir = root.join(&id);
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok(id),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => taken.push(id),
            Err(e) => return Err(LauncherError::io(dir.display().to_string(), e)),
        }
    }
    Err(LauncherError::Other(
        "Не удалось подобрать имя папки для сборки".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserves_unique_dirs() {
        let dir = std::env::temp_dir().join(format!("b1-reserve-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let paths = crate::core::paths::Paths {
            config_dir: dir.clone(),
            data_dir: dir.clone(),
        };
        let a = reserve_dir(&paths, "Pack", &[]).unwrap();
        let b = reserve_dir(&paths, "Pack", &[]).unwrap();
        let c = reserve_dir(&paths, "Pack", &["pack-3".to_string()]).unwrap();
        assert_eq!(
            (a.as_str(), b.as_str(), c.as_str()),
            ("pack", "pack-2", "pack-4")
        );
        assert!(paths.instance_dir("pack-2").is_dir());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn instance_ids() {
        assert_eq!(make_instance_id("My Pack 1.21", &[]), "my-pack-1.21");
        assert_eq!(make_instance_id("Моя сборка", &[]), "instance");
        assert_eq!(make_instance_id("Моя сборка", &["instance"]), "instance-2");
        assert_eq!(make_instance_id("con", &[]), "instance-con");
        assert_eq!(make_instance_id("test", &["TEST", "test-2"]), "test-3");
        assert_eq!(make_instance_id("..evil..", &[]), "evil");
    }
}
