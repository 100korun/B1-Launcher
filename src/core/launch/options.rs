//! First-run defaults in the game's `options.txt`.

use std::path::Path;

use crate::core::config::Language;
use crate::core::error::{IoContext, Result};
use crate::core::version::loader::compare_versions;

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
    fn language_codes_per_version() {
        assert_eq!(game_language(Language::Ru, "1.21.4"), "ru_ru");
        assert_eq!(game_language(Language::Ru, "26.4"), "ru_ru");
        assert_eq!(game_language(Language::Ru, "1.8.9"), "ru_RU");
        assert_eq!(game_language(Language::En, "1.12.2"), "en_us");
    }
}
