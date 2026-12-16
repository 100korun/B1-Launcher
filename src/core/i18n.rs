//! Two UI languages. Text is written as Russian/English pairs right where
//! it is used: [`t`] for plain strings, [`crate::tr!`] for `format!`-style
//! ones. The current language is global and can change at runtime; tests
//! run in Russian.

use std::sync::atomic::{AtomicBool, Ordering};

use super::config::Language;

static ENGLISH: AtomicBool = AtomicBool::new(false);

pub fn set(language: Language) {
    ENGLISH.store(language == Language::En, Ordering::Relaxed);
}

pub fn is_en() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

/// Picks the string for the current language.
pub fn t(ru: &'static str, en: &'static str) -> &'static str {
    if is_en() { en } else { ru }
}

/// `format!` with a Russian and an English template (same arguments).
#[macro_export]
macro_rules! tr {
    ($ru:literal, $en:literal $(, $($arg:tt)*)?) => {
        if $crate::core::i18n::is_en() {
            format!($en $(, $($arg)*)?)
        } else {
            format!($ru $(, $($arg)*)?)
        }
    };
}

/// The language of the operating system's UI: Russian for ru/uk/be
/// locales, English otherwise.
pub fn system_language() -> Language {
    let locale = system_locale().unwrap_or_default().to_lowercase();
    if ["ru", "uk", "be"].iter().any(|p| locale.starts_with(p)) {
        Language::Ru
    } else {
        Language::En
    }
}

#[cfg(windows)]
fn system_locale() -> Option<String> {
    use windows_sys::Win32::Globalization::GetUserDefaultLocaleName;
    let mut buf = [0u16; 85];
    // SAFETY: the buffer is valid for `buf.len()` UTF-16 units, as passed.
    let len = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
    (len > 1).then(|| String::from_utf16_lossy(&buf[..len as usize - 1]))
}

#[cfg(not(windows))]
fn system_locale() -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_by_language() {
        assert!(!is_en());
        assert_eq!(t("Играть", "Play"), "Играть");
        let n = 3;
        assert_eq!(crate::tr!("Модов: {n}", "Mods: {n}"), "Модов: 3");
    }
}
