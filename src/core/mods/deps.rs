//! Dependency checks between installed Fabric/Quilt mods. Modrinth only
//! says "needs mod X"; the real version ranges live inside the jars
//! (`fabric.mod.json` / `quilt.mod.json`: `depends`, `breaks`), including
//! jars nested in other jars (Fabric API ships its modules that way).

use std::collections::HashMap;
use std::io::{Cursor, Read, Seek};
use std::path::Path;

use serde_json::Value;

use crate::core::archive::read_zip_entry;
use crate::core::error::{IoContext, Result};
use crate::core::version::loader::compare_versions;

/// How deep nested jars are followed.
const MAX_NESTING: usize = 3;

/// One requirement or incompatibility: a mod id and version ranges, any of
/// which may match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dep {
    pub id: String,
    pub ranges: Vec<String>,
}

/// Metadata of one installed (top-level) mod jar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModMeta {
    pub file_name: String,
    pub id: String,
    pub name: String,
    /// Empty when the metadata has no version.
    pub version: String,
    /// Ids this jar provides: its own id, `provides` aliases, nested mods.
    /// A version is empty when the metadata has none.
    pub provides: Vec<(String, String)>,
    pub depends: Vec<Dep>,
    pub breaks: Vec<Dep>,
}

/// Versions of things that are not mod jars.
#[derive(Debug, Clone)]
pub struct Environment {
    pub minecraft: String,
    /// `("fabricloader", "0.16.9")` or `("quilt_loader", "0.26.0")`.
    pub loader: Option<(String, String)>,
    pub quilt: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// `mod_name` needs `dep` which is not installed.
    Missing {
        mod_name: String,
        file_name: String,
        dep: String,
        need: String,
    },
    /// `dep` is installed in version `have`, `mod_name` needs `need`.
    WrongVersion {
        mod_name: String,
        file_name: String,
        dep: String,
        need: String,
        have: String,
    },
    /// `mod_name` does not work together with `other` (`have`).
    Breaks {
        mod_name: String,
        file_name: String,
        other: String,
        have: String,
    },
}

impl Problem {
    /// The jar of the mod that reported the problem (to disable it).
    pub fn file_name(&self) -> &str {
        match self {
            Self::Missing { file_name, .. }
            | Self::WrongVersion { file_name, .. }
            | Self::Breaks { file_name, .. } => file_name,
        }
    }

    pub fn mod_name(&self) -> &str {
        match self {
            Self::Missing { mod_name, .. }
            | Self::WrongVersion { mod_name, .. }
            | Self::Breaks { mod_name, .. } => mod_name,
        }
    }

    /// A sentence for the user in the current language.
    pub fn describe(&self) -> String {
        match self {
            Self::Missing {
                mod_name,
                dep,
                need,
                ..
            } => crate::tr!(
                "«{mod_name}» требует {dep} {need}, но он не установлен",
                "\"{mod_name}\" needs {dep} {need}, but it is not installed"
            ),
            Self::WrongVersion {
                mod_name,
                dep,
                need,
                have,
                ..
            } => crate::tr!(
                "«{mod_name}» требует {dep} {need}, установлена {have}",
                "\"{mod_name}\" needs {dep} {need}, installed: {have}"
            ),
            Self::Breaks {
                mod_name,
                other,
                have,
                ..
            } => crate::tr!(
                "«{mod_name}» несовместим с {other} {have}",
                "\"{mod_name}\" is incompatible with {other} {have}"
            ),
        }
    }
}

/// Reads metadata from every enabled `*.jar` in `mods_dir`. Jars without
/// Fabric/Quilt metadata are skipped. `quilt` tells which loader runs them.
pub fn scan(mods_dir: &Path, quilt: bool) -> Result<Vec<ModMeta>> {
    let entries = match std::fs::read_dir(mods_dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).ctx(mods_dir),
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let file_name = entry.file_name().to_string_lossy().into_owned();
        if !file_name.to_ascii_lowercase().ends_with(".jar") || !path.is_file() {
            continue;
        }
        let Ok(file) = std::fs::File::open(&path) else {
            continue;
        };
        let Ok(mut zip) = zip::ZipArchive::new(std::io::BufReader::new(file)) else {
            continue;
        };
        if let Some(meta) = read_jar(&mut zip, file_name, quilt, 0) {
            out.push(meta);
        }
    }
    out.sort_by(|a, b| a.file_name.cmp(&b.file_name));
    Ok(out)
}

/// Metadata of one opened jar (nested jars included), `None` for jars
/// without Fabric/Quilt metadata.
pub fn read_meta(
    zip: &mut zip::ZipArchive<impl Read + Seek>,
    file_name: String,
) -> Option<ModMeta> {
    read_jar(zip, file_name, false, 0)
}

/// Universal jars carry both files, with different dependencies. Each loader
/// reads its own one, so the other is only a fallback.
fn read_own_meta(
    zip: &mut zip::ZipArchive<impl Read + Seek>,
    file_name: &str,
    quilt: bool,
) -> Option<(ModMeta, Vec<String>)> {
    let order = if quilt {
        ["quilt.mod.json", "fabric.mod.json"]
    } else {
        ["fabric.mod.json", "quilt.mod.json"]
    };
    for name in order {
        let Ok(Some(raw)) = read_zip_entry(zip, name) else {
            continue;
        };
        // Some mods put raw newlines inside JSON strings; Fabric tolerates it.
        let text = String::from_utf8_lossy(&raw).replace(['\n', '\r'], " ");
        let json = serde_json::from_str(&text).ok()?;
        return if name == "quilt.mod.json" {
            parse_quilt(&json, file_name.to_string())
        } else {
            parse_fabric(&json, file_name.to_string())
        };
    }
    None
}

fn read_jar(
    zip: &mut zip::ZipArchive<impl Read + Seek>,
    file_name: String,
    quilt: bool,
    depth: usize,
) -> Option<ModMeta> {
    let (mut meta, nested) = read_own_meta(zip, &file_name, quilt)?;
    if depth < MAX_NESTING {
        for path in nested {
            let Ok(Some(bytes)) = read_zip_entry(zip, &path) else {
                continue;
            };
            let Ok(mut inner) = zip::ZipArchive::new(Cursor::new(bytes)) else {
                continue;
            };
            if let Some(child) = read_jar(&mut inner, path, quilt, depth + 1) {
                meta.provides.extend(child.provides);
            }
        }
    }
    Some(meta)
}

/// Fabric: `depends`/`breaks` map ids to a range string or a list of them.
fn fabric_deps(value: Option<&Value>) -> Vec<Dep> {
    let Some(Value::Object(map)) = value else {
        return Vec::new();
    };
    map.iter()
        .map(|(id, v)| Dep {
            id: id.clone(),
            ranges: match v {
                Value::String(s) => vec![s.clone()],
                Value::Array(a) => a
                    .iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect(),
                _ => vec!["*".into()],
            },
        })
        .collect()
}

fn parse_fabric(json: &Value, file_name: String) -> Option<(ModMeta, Vec<String>)> {
    let id = json.get("id")?.as_str()?.to_string();
    let version = json
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let name = json
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or(&id)
        .to_string();
    let mut provides = vec![(id.clone(), version.clone())];
    if let Some(list) = json.get("provides").and_then(Value::as_array) {
        provides.extend(
            list.iter()
                .filter_map(Value::as_str)
                .map(|p| (p.to_string(), version.clone())),
        );
    }
    let nested = json
        .get("jars")
        .and_then(Value::as_array)
        .map(|jars| {
            jars.iter()
                .filter_map(|j| j.get("file").and_then(Value::as_str).map(String::from))
                .collect()
        })
        .unwrap_or_default();
    Some((
        ModMeta {
            file_name,
            id,
            name,
            version,
            provides,
            depends: fabric_deps(json.get("depends")),
            breaks: fabric_deps(json.get("breaks")),
        },
        nested,
    ))
}

/// Quilt: lists of `"id"` or `{ "id", "versions", "optional" }`.
fn quilt_deps(value: Option<&Value>) -> Vec<Dep> {
    let Some(Value::Array(list)) = value else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|v| match v {
            Value::String(id) => Some(Dep {
                id: id.clone(),
                ranges: vec!["*".into()],
            }),
            Value::Object(o) => {
                if o.get("optional").and_then(Value::as_bool) == Some(true) {
                    return None;
                }
                let id = o.get("id")?.as_str()?.to_string();
                let ranges = match o.get("versions") {
                    Some(Value::String(s)) => vec![s.clone()],
                    Some(Value::Array(a)) => a
                        .iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect(),
                    _ => vec!["*".into()],
                };
                // Quilt allows `group:id`; the id part is what mods provide.
                let id = id.rsplit(':').next().unwrap_or(&id).to_string();
                Some(Dep { id, ranges })
            }
            _ => None,
        })
        .collect()
}

fn parse_quilt(json: &Value, file_name: String) -> Option<(ModMeta, Vec<String>)> {
    let ql = json.get("quilt_loader")?;
    let id = ql.get("id")?.as_str()?.to_string();
    let version = ql
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let name = ql
        .get("metadata")
        .and_then(|m| m.get("name"))
        .and_then(Value::as_str)
        .unwrap_or(&id)
        .to_string();
    let mut provides = vec![(id.clone(), version.clone())];
    if let Some(list) = ql.get("provides").and_then(Value::as_array) {
        for p in list {
            match p {
                Value::String(s) => provides.push((s.clone(), version.clone())),
                Value::Object(o) => {
                    if let Some(pid) = o.get("id").and_then(Value::as_str) {
                        let v = o.get("version").and_then(Value::as_str).unwrap_or(&version);
                        provides.push((pid.to_string(), v.to_string()));
                    }
                }
                _ => {}
            }
        }
    }
    let nested = ql
        .get("jars")
        .and_then(Value::as_array)
        .map(|j| {
            j.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    Some((
        ModMeta {
            file_name,
            id,
            name,
            version,
            provides,
            depends: quilt_deps(ql.get("depends")),
            breaks: quilt_deps(ql.get("breaks")),
        },
        nested,
    ))
}

/// Ids whose versions the launcher cannot judge reliably.
fn ignored(id: &str, env: &Environment) -> bool {
    matches!(id, "java" | "fabric-language-kotlin-dummy")
        || (env.quilt && matches!(id, "fabricloader" | "fabric-loader"))
}

/// Finds missing dependencies, wrong versions and declared incompatibilities.
pub fn check(mods: &[ModMeta], env: &Environment) -> Vec<Problem> {
    let mut available: HashMap<&str, &str> = HashMap::new();
    available.insert("minecraft", &env.minecraft);
    if let Some((id, v)) = &env.loader {
        available.insert(id, v);
        if id == "fabricloader" {
            available.insert("fabric-loader", v);
        }
    }
    // Like the loader, take the newest copy of each id. Copies without a
    // version (a stub or broken metadata) do not count as installed: the
    // loader would not accept them either, and "installed: 0" misleads.
    for m in mods {
        for (id, v) in &m.provides {
            if v.trim().is_empty() {
                continue;
            }
            available
                .entry(id)
                .and_modify(|have| {
                    if compare_versions(v, have) == std::cmp::Ordering::Greater {
                        *have = v;
                    }
                })
                .or_insert(v);
        }
    }
    let mut problems = Vec::new();
    for m in mods {
        for dep in &m.depends {
            if ignored(&dep.id, env) {
                continue;
            }
            let need = dep.ranges.join(" | ");
            match available.get(dep.id.as_str()) {
                None => problems.push(Problem::Missing {
                    mod_name: m.name.clone(),
                    file_name: m.file_name.clone(),
                    dep: dep.id.clone(),
                    need,
                }),
                Some(have) if !matches_any(have, &dep.ranges) => {
                    problems.push(Problem::WrongVersion {
                        mod_name: m.name.clone(),
                        file_name: m.file_name.clone(),
                        dep: dep.id.clone(),
                        need,
                        have: have.to_string(),
                    })
                }
                Some(_) => {}
            }
        }
        for dep in &m.breaks {
            if ignored(&dep.id, env) {
                continue;
            }
            if let Some(have) = available.get(dep.id.as_str())
                && matches_any(have, &dep.ranges)
            {
                problems.push(Problem::Breaks {
                    mod_name: m.name.clone(),
                    file_name: m.file_name.clone(),
                    other: dep.id.clone(),
                    have: have.to_string(),
                });
            }
        }
    }
    problems
}

fn matches_any(version: &str, ranges: &[String]) -> bool {
    ranges.is_empty() || ranges.iter().any(|r| matches_range(version, r))
}

/// Fabric/Quilt version predicates: `*`, `1.2.x`, `=1.2`, `>=1.2 <2`,
/// `~1.2.3`, `^1.2.3`, a bare version (exact). Space-separated parts must all
/// match. Unparsable predicates are treated as satisfied (never block a launch
/// on our own misunderstanding).
pub fn matches_range(version: &str, range: &str) -> bool {
    let range = range.trim();
    if range.is_empty() || range == "*" {
        return true;
    }
    range
        .split_whitespace()
        .all(|part| matches_part(version, part))
}

fn matches_part(version: &str, part: &str) -> bool {
    use std::cmp::Ordering::{Equal, Greater, Less};
    let (op, target) = ["<=", ">=", "<", ">", "=", "~", "^"]
        .iter()
        .find_map(|op| part.strip_prefix(op).map(|rest| (*op, rest.trim())))
        .unwrap_or(("", part));
    if target.is_empty() || target == "*" {
        return true;
    }
    // `1.20.x` / `1.20.*`: prefix match.
    if let Some(prefix) = target
        .strip_suffix(".x")
        .or_else(|| target.strip_suffix(".X"))
        .or_else(|| target.strip_suffix(".*"))
    {
        return core_version(version) == prefix
            || core_version(version).starts_with(&format!("{prefix}."));
    }
    let ord = compare_versions(version, target);
    match op {
        ">=" => ord != Less,
        "<=" => ord != Greater,
        ">" => ord == Greater,
        "<" => ord == Less,
        "~" => ord != Less && compare_versions(version, &bump(target, 1)) == Less,
        "^" => {
            let parts: Vec<&str> = core_version(target).split('.').collect();
            let level = if parts.first() == Some(&"0") { 1 } else { 0 };
            ord != Less && compare_versions(version, &bump(target, level)) == Less
        }
        // `1.2.3` also accepts `1.2.3-fabric`, but `1.20.1-4.5` is exact:
        // there the part after the dash is the real mod version.
        _ => ord == Equal || core_version(version) == target.split('+').next().unwrap_or(target),
    }
}

/// `1.2.3-beta+build` -> `1.2.3`.
fn core_version(v: &str) -> &str {
    let v = v.split('+').next().unwrap_or(v);
    v.split('-').next().unwrap_or(v)
}

/// The smallest version above all versions sharing the first `index + 1`
/// components: bump(1.2.3, 0) = 2, bump(1.2.3, 1) = 1.3.
fn bump(target: &str, index: usize) -> String {
    let mut parts: Vec<u64> = core_version(target)
        .split('.')
        .map(|p| p.parse().unwrap_or(0))
        .collect();
    while parts.len() <= index {
        parts.push(0);
    }
    parts.truncate(index + 1);
    parts[index] += 1;
    parts
        .iter()
        .map(u64::to_string)
        .collect::<Vec<_>>()
        .join(".")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Scans a real mods folder: `B1_MODS_DIR=<dir> B1_MC=<ver> B1_LOADER=<ver>
    /// cargo test scan_real_mods -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn scan_real_mods() {
        let dir = std::env::var("B1_MODS_DIR").expect("B1_MODS_DIR");
        let mods = scan(Path::new(&dir), false).unwrap();
        for m in &mods {
            println!(
                "{} {} {} provides {}",
                m.file_name,
                m.id,
                m.version,
                m.provides.len()
            );
        }
        let env = Environment {
            minecraft: std::env::var("B1_MC").unwrap_or_else(|_| "1.21.4".into()),
            loader: std::env::var("B1_LOADER")
                .ok()
                .map(|v| ("fabricloader".into(), v)),
            quilt: false,
        };
        for p in check(&mods, &env) {
            println!("PROBLEM: {}", p.describe());
        }
    }

    #[test]
    fn version_ranges() {
        assert!(matches_range("0.6.1", ">=0.6"));
        assert!(!matches_range("0.5.8", ">=0.6"));
        assert!(matches_range("1.21.4", "1.21.x"));
        assert!(!matches_range("1.21.4", "1.20.x"));
        assert!(matches_range("1.21.4", ">=1.21 <1.22"));
        assert!(matches_range("1.21.4", "~1.21.1"));
        assert!(!matches_range("1.22", "~1.21.1"));
        assert!(matches_range("0.3.9", "^0.3.1"));
        assert!(!matches_range("0.4.0", "^0.3.1"));
        assert!(matches_range("1.9", "^1.2"));
        assert!(matches_range("0.169.4+26.4.1", ">=0.160.0"));
        assert!(matches_range("26.4", ">=1.21"));
        assert!(matches_range("1.2.3", "*"));
        assert!(matches_range("1.2.3", "1.2.3"));
        assert!(!matches_range("1.2.4", "=1.2.3"));
        assert!(matches_range("1.2.3-fabric", "=1.2.3"));
        assert!(matches_range("1.20.1-4.5", "=1.20.1-4.5"));
        assert!(!matches_range("1.20.1-4.8", "=1.20.1-4.5"));
    }

    #[test]
    fn universal_jar_uses_metadata_of_the_running_loader() {
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("fabric.mod.json", opts).unwrap();
        zip.write_all(br#"{"id":"a","version":"1","depends":{"fabric-api":"*"}}"#)
            .unwrap();
        zip.start_file("quilt.mod.json", opts).unwrap();
        zip.write_all(
            br#"{"quilt_loader":{"id":"a","version":"1","depends":["quilt_resource_loader"]}}"#,
        )
        .unwrap();
        let mut zip = zip::ZipArchive::new(zip.finish().unwrap()).unwrap();
        let mut dep = |quilt| {
            let meta = read_jar(&mut zip, "a.jar".into(), quilt, 0).unwrap();
            meta.depends[0].id.clone()
        };
        assert_eq!(dep(false), "fabric-api");
        assert_eq!(dep(true), "quilt_resource_loader");
    }

    fn meta(id: &str, version: &str, depends: &[(&str, &str)], breaks: &[(&str, &str)]) -> ModMeta {
        let deps = |list: &[(&str, &str)]| {
            list.iter()
                .map(|(i, r)| Dep {
                    id: i.to_string(),
                    ranges: vec![r.to_string()],
                })
                .collect()
        };
        ModMeta {
            file_name: format!("{id}.jar"),
            id: id.into(),
            name: id.into(),
            version: version.into(),
            provides: vec![(id.into(), version.into())],
            depends: deps(depends),
            breaks: deps(breaks),
        }
    }

    fn env() -> Environment {
        Environment {
            minecraft: "1.21.4".into(),
            loader: Some(("fabricloader".into(), "0.16.9".into())),
            quilt: false,
        }
    }

    #[test]
    fn finds_problems() {
        let mods = vec![
            meta(
                "iris",
                "1.8",
                &[("sodium", ">=0.6"), ("minecraft", "1.21.x")],
                &[],
            ),
            meta("sodium", "0.5.8", &[("fabricloader", ">=0.12")], &[]),
            meta("addon", "1", &[("missing-lib", "*")], &[("iris", "<2")]),
        ];
        let problems = check(&mods, &env());
        assert_eq!(problems.len(), 3, "{problems:?}");
        assert!(
            matches!(&problems[0], Problem::WrongVersion { dep, have, .. } if dep == "sodium" && have == "0.5.8")
        );
        assert!(matches!(&problems[1], Problem::Missing { dep, .. } if dep == "missing-lib"));
        assert!(matches!(&problems[2], Problem::Breaks { other, .. } if other == "iris"));
        assert!(problems[0].describe().contains("0.5.8"));
    }

    #[test]
    fn all_good_has_no_problems() {
        let mods = vec![
            meta("iris", "1.8", &[("sodium", ">=0.6")], &[]),
            meta("sodium", "0.6.1", &[("minecraft", ">=1.21")], &[]),
        ];
        assert!(check(&mods, &env()).is_empty());
    }

    #[test]
    fn copy_without_version_counts_as_missing() {
        let mut host = meta("host", "1", &[], &[]);
        // A nested stub of `lib` with no version in its metadata.
        host.provides.push(("lib".into(), String::new()));
        let mods = vec![host, meta("user", "1", &[("lib", ">=3.15")], &[])];
        let problems = check(&mods, &env());
        assert!(
            matches!(&problems[..], [Problem::Missing { dep, .. }] if dep == "lib"),
            "{problems:?}"
        );
    }

    #[test]
    fn newest_copy_wins() {
        let mut host = meta("a-host", "1", &[], &[]);
        host.provides.push(("lib".into(), "3.0".into()));
        let mods = vec![
            host,
            meta("lib", "3.15.2", &[], &[]),
            meta("user", "1", &[("lib", ">=3.15")], &[]),
        ];
        assert!(check(&mods, &env()).is_empty());
    }

    #[test]
    fn missing_version_parses_as_empty() {
        let json: Value = serde_json::from_str(r#"{"id":"lib"}"#).unwrap();
        let (m, _) = parse_fabric(&json, "lib.jar".into()).unwrap();
        assert_eq!(m.version, "");
    }

    #[test]
    fn parses_fabric_metadata_with_provides_and_nested_jars() {
        let json: Value = serde_json::from_str(
            r#"{"id":"fabric-api","version":"0.169.4","provides":["fabric"],
                "depends":{"fabricloader":">=0.16","minecraft":["1.21.4","1.21.5"]},
                "jars":[{"file":"META-INF/jars/fabric-api-base.jar"}]}"#,
        )
        .unwrap();
        let (m, nested) = parse_fabric(&json, "fabric-api.jar".into()).unwrap();
        assert_eq!(m.provides.len(), 2);
        assert_eq!(m.depends.len(), 2);
        assert_eq!(nested, ["META-INF/jars/fabric-api-base.jar"]);
    }

    #[test]
    fn parses_quilt_metadata() {
        let json: Value = serde_json::from_str(
            r#"{"quilt_loader":{"id":"qsl","version":"7.0","metadata":{"name":"QSL"},
                "depends":["minecraft",{"id":"quilt_loader","versions":">=0.19"},
                {"id":"opt","optional":true}]}}"#,
        )
        .unwrap();
        let (m, _) = parse_quilt(&json, "qsl.jar".into()).unwrap();
        assert_eq!(m.name, "QSL");
        assert_eq!(m.depends.len(), 2);
    }
}
