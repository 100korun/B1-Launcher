//! Building the Java command line from a version JSON.

use std::collections::HashMap;

use crate::core::version::manifest::{Argument, VersionJson};
use crate::core::version::rules::{self, Env};

/// Replaces `${name}` placeholders. Unknown placeholders are left untouched.
pub fn substitute(template: &str, vars: &HashMap<&str, String>) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        match after.find('}') {
            Some(end) => {
                let key = &after[..end];
                match vars.get(key) {
                    Some(value) => out.push_str(value),
                    None => {
                        out.push_str("${");
                        out.push_str(key);
                        out.push('}');
                    }
                }
                rest = &after[end + 1..];
            }
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

fn expand(args: &[Argument], env: &Env, vars: &HashMap<&str, String>) -> Vec<String> {
    let mut out = Vec::new();
    for arg in args {
        match arg {
            Argument::Plain(s) => out.push(substitute(s, vars)),
            Argument::Conditional { rules: r, value } => {
                if rules::is_allowed(Some(r), env) {
                    out.extend(value.values().iter().map(|s| substitute(s, vars)));
                }
            }
        }
    }
    out
}

/// JVM arguments from the version (or the legacy defaults).
pub fn jvm_args(version: &VersionJson, env: &Env, vars: &HashMap<&str, String>) -> Vec<String> {
    match version.arguments.as_ref() {
        Some(a) if !a.jvm.is_empty() => expand(&a.jvm, env, vars),
        _ => {
            let mut out = Vec::new();
            if env.os == rules::OsName::Windows {
                out.push(
                    "-XX:HeapDumpPath=MojangTricksIntelDriversForPerformance_javaw.exe_minecraft.exe.heapdump"
                        .to_string(),
                );
            }
            out.push(substitute("-Djava.library.path=${natives_directory}", vars));
            out.push("-cp".to_string());
            out.push(substitute("${classpath}", vars));
            out
        }
    }
}

/// Game arguments; prefers the new format, falls back to `minecraftArguments`.
pub fn game_args(version: &VersionJson, env: &Env, vars: &HashMap<&str, String>) -> Vec<String> {
    if let Some(a) = version.arguments.as_ref()
        && !a.game.is_empty()
    {
        return expand(&a.game, env, vars);
    }
    version
        .minecraft_arguments
        .as_deref()
        .unwrap_or_default()
        .split_whitespace()
        .map(|s| substitute(s, vars))
        .collect()
}

/// Splits user-provided arguments on whitespace, honoring double quotes.
pub fn split_user_args(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut has_token = false;
    for c in input.chars() {
        match c {
            '"' => {
                in_quotes = !in_quotes;
                has_token = true;
            }
            c if c.is_whitespace() && !in_quotes => {
                if has_token {
                    out.push(std::mem::take(&mut current));
                    has_token = false;
                }
            }
            c => {
                current.push(c);
                has_token = true;
            }
        }
    }
    if has_token {
        out.push(current);
    }
    out
}

/// Default GC tuning used by the official launcher; skipped when the user
/// chose a collector themselves.
pub fn default_gc_args(user_args: &[String]) -> Vec<String> {
    if user_args
        .iter()
        .any(|a| a.starts_with("-XX:+Use") && a.ends_with("GC"))
    {
        return Vec::new();
    }
    [
        "-XX:+UnlockExperimentalVMOptions",
        "-XX:+UseG1GC",
        "-XX:G1NewSizePercent=20",
        "-XX:G1ReservePercent=20",
        "-XX:MaxGCPauseMillis=50",
        "-XX:G1HeapRegionSize=32M",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::version::manifest::fixture;
    use crate::core::version::rules::OsName;

    fn vars() -> HashMap<&'static str, String> {
        [
            ("auth_player_name", "Steve"),
            ("version_name", "1.21.4"),
            ("game_directory", "/game"),
            ("assets_root", "/assets"),
            ("assets_index_name", "19"),
            ("auth_uuid", "uuid"),
            ("auth_access_token", "0"),
            ("auth_session", "0"),
            ("user_type", "legacy"),
            ("version_type", "release"),
            ("natives_directory", "/natives"),
            ("launcher_name", "b1-launcher"),
            ("launcher_version", "0.1.0"),
            ("classpath", "a.jar;b.jar"),
            ("game_assets", "/assets/virtual/legacy"),
            ("clientid", ""),
            ("auth_xuid", ""),
            ("user_properties", "{}"),
        ]
        .into_iter()
        .map(|(k, v)| (k, v.to_string()))
        .collect()
    }

    fn env(os: OsName) -> Env {
        Env {
            os,
            arch: "x86_64".into(),
            has_custom_resolution: false,
        }
    }

    #[test]
    fn substitution() {
        let v = vars();
        assert_eq!(
            substitute("--name ${auth_player_name}!", &v),
            "--name Steve!"
        );
        assert_eq!(substitute("${unknown}", &v), "${unknown}");
        assert_eq!(substitute("${broken", &v), "${broken");
        assert_eq!(
            substitute("x${version_name}y${auth_uuid}", &v),
            "x1.21.4yuuid"
        );
    }

    #[test]
    fn modern_arguments() {
        let version: VersionJson = serde_json::from_str(&fixture("version_1.21.4.json")).unwrap();
        let v = vars();
        let game = game_args(&version, &env(OsName::Windows), &v);
        let pos = game.iter().position(|a| a == "--username").unwrap();
        assert_eq!(game[pos + 1], "Steve");
        assert!(!game.iter().any(|a| a == "--demo"));
        assert!(!game.iter().any(|a| a.contains("quickPlay")));
        assert!(!game.iter().any(|a| a.contains("${")));

        let jvm = jvm_args(&version, &env(OsName::Windows), &v);
        assert!(jvm.iter().any(|a| a.starts_with("-XX:HeapDumpPath")));
        assert!(!jvm.iter().any(|a| a == "-XstartOnFirstThread"));
        let cp = jvm.iter().position(|a| a == "-cp").unwrap();
        assert_eq!(jvm[cp + 1], "a.jar;b.jar");
        assert!(jvm.contains(&"-Djava.library.path=/natives".to_string()));

        let jvm_linux = jvm_args(&version, &env(OsName::Linux), &v);
        assert!(!jvm_linux.iter().any(|a| a.starts_with("-XX:HeapDumpPath")));
    }

    #[test]
    fn legacy_arguments() {
        let version: VersionJson = serde_json::from_str(&fixture("version_1.12.2.json")).unwrap();
        let v = vars();
        let game = game_args(&version, &env(OsName::Linux), &v);
        assert_eq!(game[0], "--username");
        assert_eq!(game[1], "Steve");
        assert!(!game.iter().any(|a| a.contains("${")));
        let jvm = jvm_args(&version, &env(OsName::Linux), &v);
        assert_eq!(
            jvm,
            vec!["-Djava.library.path=/natives", "-cp", "a.jar;b.jar"]
        );

        let version: VersionJson = serde_json::from_str(&fixture("version_1.5.2.json")).unwrap();
        let game = game_args(&version, &env(OsName::Linux), &v);
        assert_eq!(game[0], "Steve");
        assert!(game.contains(&"/assets/virtual/legacy".to_string()));
    }

    #[test]
    fn user_arg_splitting() {
        assert_eq!(
            split_user_args("  -Xss2M   -Dfoo=bar "),
            vec!["-Xss2M", "-Dfoo=bar"]
        );
        assert_eq!(
            split_user_args(r#"-Dpath="C:\My Games" -X"#),
            vec![r"-Dpath=C:\My Games", "-X"]
        );
        assert_eq!(split_user_args(r#""""#), vec![""]);
        assert!(split_user_args("").is_empty());
    }

    #[test]
    fn gc_defaults() {
        assert!(!default_gc_args(&[]).is_empty());
        assert!(default_gc_args(&["-XX:+UseZGC".into()]).is_empty());
    }
}
