//! Downloaded game versions in `minecraft/versions`: listing and removal.

use std::path::Path;

use crate::core::archive::safe_join;
use crate::core::error::{IoContext, Result};
use crate::core::instance::Instance;
use crate::core::paths::Paths;
use crate::core::version::loader;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredVersion {
    pub id: String,
    pub size: u64,
}

/// Folder names in `versions/` an instance needs: the game version and,
/// for Fabric/Quilt, the cached loader profile.
pub fn dirs_used_by(instance: &Instance) -> Vec<String> {
    let mut dirs = vec![instance.mc_version.clone()];
    if let Some(lv) = &instance.loader_version
        && let Some(dir) = loader::profile_dir_name(instance.loader, &instance.mc_version, lv)
    {
        dirs.push(dir);
    }
    dirs
}

/// Lists version folders with their size on disk, sorted by id.
pub fn list(paths: &Paths) -> Result<Vec<StoredVersion>> {
    let root = paths.versions();
    let entries = match std::fs::read_dir(&root) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).ctx(&root),
    };
    let mut out = Vec::new();
    for entry in entries {
        let entry = entry.ctx(&root)?;
        if !entry.file_type().ctx(&entry.path())?.is_dir() {
            continue;
        }
        out.push(StoredVersion {
            id: entry.file_name().to_string_lossy().into_owned(),
            size: dir_size(&entry.path()),
        });
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(out)
}

/// Removes one version folder. The id must be a plain folder name.
pub fn delete(paths: &Paths, id: &str) -> Result<()> {
    let dir = safe_join(&paths.versions(), id)?;
    match std::fs::remove_dir_all(&dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e).ctx(&dir),
        _ => Ok(()),
    }
}

fn dir_size(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_size(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map(|m| m.len()).unwrap_or(0),
            _ => 0,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::instance::Loader;

    #[test]
    fn instance_uses_game_and_loader_dirs() {
        let mut inst = Instance::new("a".into(), "A".into(), "1.21.4".into(), Loader::Fabric);
        inst.loader_version = Some("0.16.9".into());
        assert_eq!(dirs_used_by(&inst), ["1.21.4", "fabric-0.16.9-1.21.4"]);
        let vanilla = Instance::new("b".into(), "B".into(), "1.20.1".into(), Loader::Vanilla);
        assert_eq!(dirs_used_by(&vanilla), ["1.20.1"]);
    }

    #[test]
    fn delete_rejects_escaping_ids() {
        let tmp = std::env::temp_dir().join(format!("b1-versions-{}", std::process::id()));
        let paths = Paths {
            config_dir: tmp.clone(),
            data_dir: tmp.clone(),
        };
        assert!(delete(&paths, "../instances").is_err());
        let _ = std::fs::remove_dir_all(tmp);
    }
}
