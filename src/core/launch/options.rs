//! The game's `options.txt`: first-run defaults, and game settings shared
//! between instances (GUI scale, render distance, sound, controls...).
//!
//! When the game exits, its `options.txt` is remembered; before any instance
//! starts, the remembered values are put into its own file. Values that
//! belong to one instance (resource packs, last server) stay where they are.
//! Versions before 1.13 store controls differently, so they share a
//! separate set.

use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::core::config::Language;
use crate::core::error::{IoContext, LauncherError, Result};
use crate::core::paths::Paths;
use crate::core::version::loader::compare_versions;

const SHARED_FILE: &str = "shared-options.json";
/// Keys that are never shared: the instance's own resource packs and server.
const PER_INSTANCE: &[&str] = &["resourcePacks", "incompatibleResourcePacks", "lastServer"];
/// Data version of the file; kept from the instance's own file when it has one.
const VERSION_KEY: &str = "version";

/// Remembered options, one set per [`era`].
#[derive(Debug, Default, Serialize, Deserialize)]
struct Shared {
    #[serde(default)]
    eras: HashMap<String, SharedEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SharedEntry {
    /// The Minecraft version that wrote it.
    mc_version: String,
    text: String,
}

/// Old versions (before 1.13, alpha, beta) store key bindings as numbers.
fn era(mc_version: &str) -> &'static str {
    let ancient = ["a", "b", "c0", "rd-", "inf-"]
        .iter()
        .any(|p| mc_version.starts_with(p));
    let old = mc_version.starts_with("1.") && compare_versions(mc_version, "1.13").is_lt();
    if ancient || old { "legacy" } else { "modern" }
}

fn key(line: &str) -> &str {
    line.split_once(':').map_or(line, |(k, _)| k)
}

/// Puts the shared values into an instance's options. Without its own file
/// the instance takes all of them (except per-instance keys). Returns the
/// new contents if anything changed.
pub fn merge(own: Option<&str>, shared: &str) -> Option<String> {
    let shared_lines: Vec<&str> = shared
        .lines()
        .filter(|l| l.contains(':') && !PER_INSTANCE.contains(&key(l)))
        .collect();
    let own = own.filter(|t| !t.trim().is_empty());
    let mut out: Vec<String> = Vec::new();
    match own {
        None => out.extend(shared_lines.iter().map(|l| l.to_string())),
        Some(text) => {
            let by_key: HashMap<&str, &str> = shared_lines
                .iter()
                .filter(|l| key(l) != VERSION_KEY)
                .map(|l| (key(l), *l))
                .collect();
            let mut seen = std::collections::HashSet::new();
            for line in text.lines() {
                let k = key(line);
                seen.insert(k);
                out.push(by_key.get(k).copied().unwrap_or(line).to_string());
            }
            for line in &shared_lines {
                let k = key(line);
                if k != VERSION_KEY && !seen.contains(k) {
                    out.push(line.to_string());
                }
            }
        }
    }
    let mut result = out.join("\n");
    result.push('\n');
    match own {
        Some(text) if text.trim_end() == result.trim_end() => None,
        _ if out.is_empty() => None,
        _ => Some(result),
    }
}

fn read_shared(paths: &Paths) -> Shared {
    std::fs::read(paths.data_dir.join(SHARED_FILE))
        .ok()
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .unwrap_or_default()
}

/// Remembers the instance's `options.txt` as the shared settings. Blocking.
pub fn save_shared(paths: &Paths, game_dir: &Path, mc_version: &str) -> Result<()> {
    let path = game_dir.join("options.txt");
    let text = match std::fs::read(&path) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e).ctx(&path),
    };
    if text.trim().is_empty() {
        return Ok(());
    }
    let mut shared = read_shared(paths);
    shared.eras.insert(
        era(mc_version).to_string(),
        SharedEntry {
            mc_version: mc_version.to_string(),
            text,
        },
    );
    let json =
        serde_json::to_vec_pretty(&shared).map_err(|e| LauncherError::parse(SHARED_FILE, e))?;
    crate::core::config::write_atomic(&paths.data_dir.join(SHARED_FILE), &json)
}

/// The era of an existing `options.txt` by its data version (1.13 is 1519;
/// files without one are older).
fn era_of_text(text: &str) -> &'static str {
    let data_version = text
        .lines()
        .find(|l| key(l) == VERSION_KEY)
        .and_then(|l| l.split_once(':'))
        .and_then(|(_, v)| v.trim().parse::<u32>().ok())
        .unwrap_or(0);
    if data_version >= 1519 {
        "modern"
    } else {
        "legacy"
    }
}

/// Before anything was remembered: the most recently written
/// `options.txt` of the same era among the instances.
fn newest_instance_options(paths: &Paths, era: &str) -> Option<String> {
    std::fs::read_dir(paths.instances())
        .ok()?
        .flatten()
        .filter_map(|dir| {
            let path = dir.path().join("options.txt");
            let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok()?;
            let text = String::from_utf8_lossy(&std::fs::read(&path).ok()?).into_owned();
            (era_of_text(&text) == era).then_some((modified, text))
        })
        .max_by_key(|(modified, _)| *modified)
        .map(|(_, text)| text)
}

/// Puts the remembered settings into `<game_dir>/options.txt`. Blocking.
pub fn apply_shared(paths: &Paths, game_dir: &Path, mc_version: &str) -> Result<()> {
    let era = era(mc_version);
    let remembered = read_shared(paths).eras.get(era).map(|e| e.text.clone());
    let Some(shared) = remembered.or_else(|| newest_instance_options(paths, era)) else {
        return Ok(());
    };
    let path = game_dir.join("options.txt");
    let own = match std::fs::read(&path) {
        Ok(bytes) => Some(String::from_utf8_lossy(&bytes).into_owned()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e).ctx(&path),
    };
    if let Some(text) = merge(own.as_deref(), &shared) {
        crate::core::config::write_atomic(&path, text.as_bytes())?;
    }
    Ok(())
}

/// The game's language code for the launcher language. Before 1.11 the
/// region part was upper-case (`ru_RU`).
pub fn game_language(language: Language, mc_version: &str) -> String {
    let code = match language {
        Language::Ru => "ru_ru",
        Language::En => "en_us",
    };
    let old = mc_version.starts_with("1.")
        && mc_version.split('.').count() >= 2
        && compare_versions(mc_version, "1.11").is_lt();
    match code.split_once('_') {
        Some((lang, region)) if old => format!("{lang}_{}", region.to_uppercase()),
        _ => code.to_string(),
    }
}

/// Adds the launcher's defaults that are missing: the language (only when
/// the player has not chosen one in the game) and a skipped accessibility
/// onboarding screen. Returns the new contents if anything changed.
pub fn with_defaults(existing: Option<&str>, lang: &str) -> Option<String> {
    let text = existing.unwrap_or("");
    let has = |key: &str| text.lines().any(|l| l.split(':').next() == Some(key));
    let mut add = Vec::new();
    if !has("lang") {
        add.push(format!("lang:{lang}"));
    }
    if !has("onboardAccessibility") {
        add.push("onboardAccessibility:false".to_string());
    }
    if add.is_empty() {
        return None;
    }
    let mut out = text.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    for line in add {
        out.push_str(&line);
        out.push('\n');
    }
    Some(out)
}

/// Applies [`with_defaults`] to `<game_dir>/options.txt`.
pub fn ensure(game_dir: &Path, language: Language, mc_version: &str) -> Result<()> {
    let path = game_dir.join("options.txt");
    let existing = match std::fs::read(&path) {
        Ok(bytes) => Some(String::from_utf8_lossy(&bytes).into_owned()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e).ctx(&path),
    };
    if let Some(text) = with_defaults(existing.as_deref(), &game_language(language, mc_version)) {
        crate::core::config::write_atomic(&path, text.as_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_options_get_language_and_skip_onboarding() {
        let text = with_defaults(None, "ru_ru").unwrap();
        assert_eq!(text, "lang:ru_ru\nonboardAccessibility:false\n");
    }

    #[test]
    fn players_choice_is_kept() {
        let text = "version:4189\nlang:en_us\nfov:0.5";
        let out = with_defaults(Some(text), "ru_ru").unwrap();
        assert!(out.contains("lang:en_us") && !out.contains("ru_ru"));
        assert!(out.ends_with("fov:0.5\nonboardAccessibility:false\n"));
        assert_eq!(with_defaults(Some(&out), "ru_ru"), None);
    }

    #[test]
    fn new_instance_takes_shared_settings_but_not_packs() {
        let shared = "version:4189\nguiScale:2\nrenderDistance:16\nresourcePacks:[\"file/x.zip\"]\nlastServer:mc.example.org\n";
        let out = merge(None, shared).unwrap();
        assert_eq!(out, "version:4189\nguiScale:2\nrenderDistance:16\n");
    }

    #[test]
    fn own_file_gets_shared_values_and_keeps_its_own_keys() {
        let own = "version:3955\nguiScale:0\nresourcePacks:[\"vanilla\",\"file/own.zip\"]\nkey_key.sodium.menu:key.keyboard.o\n";
        let shared = "version:4189\nguiScale:2\nrenderDistance:16\nresourcePacks:[]\n";
        let out = merge(Some(own), shared).unwrap();
        assert_eq!(
            out,
            "version:3955\nguiScale:2\nresourcePacks:[\"vanilla\",\"file/own.zip\"]\nkey_key.sodium.menu:key.keyboard.o\nrenderDistance:16\n"
        );
        // Applying again changes nothing.
        assert_eq!(merge(Some(&out), shared), None);
        assert_eq!(merge(Some(own), ""), None);
    }

    #[test]
    fn eras_split_at_1_13() {
        assert_eq!(era("1.12.2"), "legacy");
        assert_eq!(era("1.8.9"), "legacy");
        assert_eq!(era("b1.7.3"), "legacy");
        assert_eq!(era("1.13"), "modern");
        assert_eq!(era("1.21.4"), "modern");
        assert_eq!(era("26.4"), "modern");
        assert_eq!(era("24w14a"), "modern");
    }

    #[test]
    fn shared_settings_round_trip_between_instances() {
        let dir = std::env::temp_dir().join(format!(
            "b1-options-{}",
            crate::core::snapshot::unique_suffix()
        ));
        let paths = Paths {
            config_dir: dir.clone(),
            data_dir: dir.clone(),
        };
        let (a, b, old) = (dir.join("a"), dir.join("b"), dir.join("old"));
        for d in [&a, &b, &old] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(a.join("options.txt"), "version:4189\nguiScale:2\n").unwrap();
        save_shared(&paths, &a, "1.21.4").unwrap();
        apply_shared(&paths, &b, "1.20.1").unwrap();
        assert_eq!(
            std::fs::read_to_string(b.join("options.txt")).unwrap(),
            "version:4189\nguiScale:2\n"
        );
        // A 1.12 instance does not get modern settings.
        apply_shared(&paths, &old, "1.12.2").unwrap();
        assert!(!old.join("options.txt").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn first_time_settings_come_from_the_newest_instance() {
        let dir = std::env::temp_dir().join(format!(
            "b1-options-seed-{}",
            crate::core::snapshot::unique_suffix()
        ));
        let paths = Paths {
            config_dir: dir.clone(),
            data_dir: dir.clone(),
        };
        let tuned = paths.instance_dir("tuned");
        let legacy = paths.instance_dir("legacy");
        let fresh = paths.instance_dir("fresh");
        for d in [&tuned, &legacy, &fresh] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(tuned.join("options.txt"), "version:4189\nguiScale:2\n").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        // Newer, but from 1.12: does not count for a modern instance.
        std::fs::write(legacy.join("options.txt"), "version:1343\nguiScale:4\n").unwrap();
        apply_shared(&paths, &fresh, "1.21.4").unwrap();
        assert_eq!(
            std::fs::read_to_string(fresh.join("options.txt")).unwrap(),
            "version:4189\nguiScale:2\n"
        );
        assert_eq!(era_of_text("guiScale:2"), "legacy");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn language_codes_per_version() {
        assert_eq!(game_language(Language::Ru, "1.21.4"), "ru_ru");
        assert_eq!(game_language(Language::Ru, "26.4"), "ru_ru");
        assert_eq!(game_language(Language::Ru, "1.8.9"), "ru_RU");
        assert_eq!(game_language(Language::En, "1.12.2"), "en_us");
    }
}
