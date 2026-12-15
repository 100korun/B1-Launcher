//! `rules` blocks of libraries and arguments.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Allow,
    Disallow,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OsRule {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub arch: Option<String>,
    /// A regex against the OS version. Only used for old macOS/Windows 10
    /// quirks that do not apply to us, so a rule with it never matches.
    #[serde(default)]
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub action: Action,
    #[serde(default)]
    pub os: Option<OsRule>,
    #[serde(default)]
    pub features: Option<HashMap<String, bool>>,
}

/// Operating system names as used in version JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OsName {
    Windows,
    Linux,
    Osx,
}

impl OsName {
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::Osx
        } else {
            Self::Linux
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::Linux => "linux",
            Self::Osx => "osx",
        }
    }
}

/// Launch environment the rules are evaluated against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Env {
    pub os: OsName,
    /// `std::env::consts::ARCH` style: `x86`, `x86_64`, `aarch64`.
    pub arch: String,
    pub has_custom_resolution: bool,
}

impl Env {
    pub fn current() -> Self {
        Self {
            os: OsName::current(),
            arch: std::env::consts::ARCH.to_string(),
            has_custom_resolution: false,
        }
    }

    /// Value substituted for `${arch}` in native classifiers.
    pub fn arch_bits(&self) -> &'static str {
        if self.arch == "x86" || self.arch == "arm" {
            "32"
        } else {
            "64"
        }
    }

    fn feature(&self, name: &str) -> bool {
        match name {
            "has_custom_resolution" => self.has_custom_resolution,
            // Demo mode and quick play are never requested by the launcher.
            _ => false,
        }
    }
}

impl Rule {
    fn matches(&self, env: &Env) -> bool {
        if let Some(os) = &self.os {
            if let Some(name) = &os.name
                && name != env.os.as_str()
            {
                return false;
            }
            if let Some(arch) = &os.arch {
                let ok = match arch.as_str() {
                    "x86" => env.arch == "x86",
                    "x86_64" | "amd64" => env.arch == "x86_64",
                    "arm64" | "aarch64" => env.arch == "aarch64",
                    other => env.arch == other,
                };
                if !ok {
                    return false;
                }
            }
            if os.version.is_some() {
                return false;
            }
        }
        if let Some(features) = &self.features
            && features
                .iter()
                .any(|(name, want)| env.feature(name) != *want)
        {
            return false;
        }
        true
    }
}

/// No rules means allowed; otherwise the last matching rule decides,
/// starting from "disallowed".
pub fn is_allowed(rules: Option<&[Rule]>, env: &Env) -> bool {
    let Some(rules) = rules else { return true };
    if rules.is_empty() {
        return true;
    }
    rules.iter().fold(false, |allowed, rule| {
        if rule.matches(env) {
            rule.action == Action::Allow
        } else {
            allowed
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(os: OsName, arch: &str) -> Env {
        Env {
            os,
            arch: arch.into(),
            has_custom_resolution: false,
        }
    }

    fn rules(json: &str) -> Vec<Rule> {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn empty_rules_allow() {
        assert!(is_allowed(None, &env(OsName::Windows, "x86_64")));
        assert!(is_allowed(Some(&[]), &env(OsName::Windows, "x86_64")));
    }

    #[test]
    fn os_allow_only() {
        let r = rules(r#"[{"action":"allow","os":{"name":"windows"}}]"#);
        assert!(is_allowed(Some(&r), &env(OsName::Windows, "x86_64")));
        assert!(!is_allowed(Some(&r), &env(OsName::Linux, "x86_64")));
    }

    #[test]
    fn allow_then_disallow() {
        let r = rules(r#"[{"action":"allow"},{"action":"disallow","os":{"name":"osx"}}]"#);
        assert!(is_allowed(Some(&r), &env(OsName::Linux, "x86_64")));
        assert!(!is_allowed(Some(&r), &env(OsName::Osx, "aarch64")));
    }

    #[test]
    fn version_regex_never_matches() {
        let r = rules(
            r#"[{"action":"allow"},{"action":"disallow","os":{"name":"osx","version":"^10\\.5\\.\\d$"}}]"#,
        );
        assert!(is_allowed(Some(&r), &env(OsName::Osx, "x86_64")));
    }

    #[test]
    fn arch_and_features() {
        let r = rules(r#"[{"action":"allow","os":{"arch":"x86"}}]"#);
        assert!(!is_allowed(Some(&r), &env(OsName::Windows, "x86_64")));
        assert!(is_allowed(Some(&r), &env(OsName::Windows, "x86")));

        let r = rules(r#"[{"action":"allow","features":{"has_custom_resolution":true}}]"#);
        let mut e = env(OsName::Windows, "x86_64");
        assert!(!is_allowed(Some(&r), &e));
        e.has_custom_resolution = true;
        assert!(is_allowed(Some(&r), &e));

        let r = rules(r#"[{"action":"allow","features":{"is_demo_user":true}}]"#);
        assert!(!is_allowed(Some(&r), &e));
    }
}
