//! Locating a Java runtime for a given major version.

use std::path::{Path, PathBuf};

use crate::core::error::{LauncherError, Result};

/// Name of the Java executable to start the game with.
pub fn java_binary_name() -> &'static str {
    if cfg!(windows) { "javaw.exe" } else { "java" }
}

/// Looks for `bin/<java>` under `home` (also one level deeper, as archives
/// usually contain a single top folder).
pub fn find_java_in(home: &Path) -> Option<PathBuf> {
    let direct = home.join("bin").join(java_binary_name());
    if direct.is_file() {
        return Some(direct);
    }
    let entries = std::fs::read_dir(home).ok()?;
    for entry in entries.flatten() {
        let candidate = entry.path().join("bin").join(java_binary_name());
        if candidate.is_file() {
            return Some(candidate);
        }
        // macOS layout: Contents/Home/bin
        let mac = entry
            .path()
            .join("Contents/Home/bin")
            .join(java_binary_name());
        if mac.is_file() {
            return Some(mac);
        }
    }
    None
}

/// Uses an explicitly configured Java path.
pub fn explicit_java(path: &str) -> Result<PathBuf> {
    let p = PathBuf::from(path.trim().trim_matches('"'));
    if p.is_file() {
        return Ok(p);
    }
    if p.is_dir()
        && let Some(found) = find_java_in(&p)
    {
        return Ok(found);
    }
    Err(LauncherError::JavaNotFound(format!(
        "указанный путь не существует: {}",
        p.display()
    )))
}
