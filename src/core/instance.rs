//! Game instances (a.k.a. "сборки").

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Loader {
    #[default]
    Vanilla,
    Fabric,
    Quilt,
}

impl Loader {
    pub const ALL: [Loader; 3] = [Loader::Vanilla, Loader::Fabric, Loader::Quilt];

    pub fn label(self) -> &'static str {
        match self {
            Self::Vanilla => "Vanilla",
            Self::Fabric => "Fabric",
            Self::Quilt => "Quilt",
        }
    }

    /// Loader ids as Modrinth understands them.
    pub fn modrinth_loaders(self) -> &'static [&'static str] {
        match self {
            Self::Vanilla => &[],
            Self::Fabric => &["fabric"],
            Self::Quilt => &["quilt", "fabric"],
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
    if base.is_empty() || is_reserved_windows_name(&base) {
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

fn is_reserved_windows_name(name: &str) -> bool {
    const RESERVED: [&str; 22] = [
        "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
        "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
    ];
    let stem = name.split('.').next().unwrap_or(name);
    RESERVED.contains(&stem.to_ascii_lowercase().as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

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
