//! Modrinth modpacks (`.mrpack`): `modrinth.index.json` + `overrides/` +
//! `client-overrides/`.

use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::manage::{self, LocalMod};
use super::modrinth;
use crate::core::archive;
use crate::core::error::{IoContext, LauncherError, Result};
use crate::core::instance::{self, Instance, Loader};
use crate::core::net::{self, DownloadItem, Net};
use crate::core::paths::Paths;

pub const INDEX_FILE: &str = "modrinth.index.json";
pub const ALLOWED_HOSTS: [&str; 4] = [
    "cdn.modrinth.com",
    "github.com",
    "raw.githubusercontent.com",
    "gitlab.com",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackIndex {
    pub format_version: u32,
    pub game: String,
    pub version_id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default)]
    pub files: Vec<PackFile>,
    #[serde(default)]
    pub dependencies: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackFile {
    pub path: String,
    pub hashes: PackHashes,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<PackEnv>,
    pub downloads: Vec<String>,
    #[serde(default)]
    pub file_size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackHashes {
    pub sha1: String,
    pub sha512: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackEnv {
    #[serde(default)]
    pub client: String,
    #[serde(default)]
    pub server: String,
}

/// Only HTTPS links to a few well-known hosts may be downloaded.
pub fn url_allowed(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.contains('@') || host.contains(':') {
        return false;
    }
    ALLOWED_HOSTS.iter().any(|h| host.eq_ignore_ascii_case(h))
}

/// What an imported pack needs.
#[derive(Debug, Clone, PartialEq)]
pub struct PackTarget {
    pub mc_version: String,
    pub loader: Loader,
    pub loader_version: Option<String>,
}

pub fn target(index: &PackIndex) -> Result<PackTarget> {
    if index.game != "minecraft" {
        return Err(LauncherError::Unsupported(crate::tr!(
            "Сборка для игры «{}» не поддерживается",
            "Packs for the game \"{}\" are not supported",
            index.game
        )));
    }
    let deps = &index.dependencies;
    let mc_version = deps.get("minecraft").cloned().ok_or_else(|| {
        LauncherError::parse(
            INDEX_FILE,
            crate::core::i18n::t(
                "не указана версия Minecraft",
                "the Minecraft version is not specified",
            ),
        )
    })?;
    let (loader, loader_version) = if let Some(v) = deps.get("neoforge") {
        (Loader::NeoForge, Some(v.clone()))
    } else if let Some(v) = deps.get("forge") {
        (Loader::Forge, Some(v.clone()))
    } else if let Some(v) = deps.get("quilt-loader") {
        (Loader::Quilt, Some(v.clone()))
    } else if let Some(v) = deps.get("fabric-loader") {
        (Loader::Fabric, Some(v.clone()))
    } else {
        (Loader::Vanilla, None)
    };
    Ok(PackTarget {
        mc_version,
        loader,
        loader_version,
    })
}

fn client_needs(file: &PackFile) -> bool {
    file.env.as_ref().is_none_or(|e| e.client != "unsupported")
}

/// Reads the index and extracts overrides. Blocking.
fn unpack_sync(archive_path: &Path, game_dir: &Path) -> Result<PackIndex> {
    let file = std::fs::File::open(archive_path).ctx(archive_path)?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file))?;
    let data = archive::read_zip_entry(&mut zip, INDEX_FILE)?.ok_or_else(|| {
        LauncherError::parse(
            INDEX_FILE,
            crate::core::i18n::t(
                "файл не найден — это не .mrpack",
                "file not found — this is not a .mrpack",
            ),
        )
    })?;
    let index: PackIndex =
        serde_json::from_slice(&data).map_err(|e| LauncherError::parse(INDEX_FILE, e))?;
    target(&index)?;
    // Validate every path before touching the disk.
    for f in &index.files {
        archive::safe_join(game_dir, &f.path)?;
    }
    drop(zip);
    std::fs::create_dir_all(game_dir).ctx(game_dir)?;
    // client-overrides win over overrides, so they go second.
    for prefix in ["overrides/", "client-overrides/"] {
        archive::extract_zip(archive_path, game_dir, |name| {
            name.strip_prefix(prefix)
                .filter(|rest| !rest.is_empty())
                .map(str::to_string)
        })?;
    }
    Ok(index)
}

/// Builds the download list for the client side of a pack.
pub fn pack_downloads(index: &PackIndex, game_dir: &Path) -> Result<Vec<DownloadItem>> {
    let mut items = Vec::new();
    for f in index.files.iter().filter(|f| client_needs(f)) {
        let path = archive::safe_join(game_dir, &f.path)?;
        // Every file must be verifiable: an empty hash would skip the check.
        let sha1_ok =
            f.hashes.sha1.len() == 40 && f.hashes.sha1.chars().all(|c| c.is_ascii_hexdigit());
        if !sha1_ok {
            return Err(LauncherError::parse(
                &f.path,
                crate::core::i18n::t("нет корректного sha1", "no valid sha1"),
            ));
        }
        let url = f.downloads.iter().find(|u| url_allowed(u)).ok_or_else(|| {
            LauncherError::ForbiddenUrl(
                f.downloads
                    .first()
                    .cloned()
                    .unwrap_or_else(|| f.path.clone()),
            )
        })?;
        items.push(
            DownloadItem::new(url, path)
                .sha1(Some(&f.hashes.sha1))
                .size(Some(f.file_size)),
        );
    }
    Ok(items)
}

/// Imports a pack as a new instance. On failure the instance folder is removed.
pub async fn import(
    net: &Net,
    paths: &Paths,
    archive_path: &Path,
    existing_ids: &[String],
    on_progress: impl Fn(u64, u64) + Send + Sync + 'static,
) -> Result<Instance> {
    // Peek at the name first to pick the folder id.
    let peek_path = archive_path.to_path_buf();
    let index: PackIndex = net::run_blocking(move || {
        let file = std::fs::File::open(&peek_path).ctx(&peek_path)?;
        let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file))?;
        let data = archive::read_zip_entry(&mut zip, INDEX_FILE)?.ok_or_else(|| {
            LauncherError::parse(
                INDEX_FILE,
                crate::core::i18n::t(
                    "файл не найден — это не .mrpack",
                    "file not found — this is not a .mrpack",
                ),
            )
        })?;
        serde_json::from_slice(&data).map_err(|e| LauncherError::parse(INDEX_FILE, e))
    })
    .await?;
    let pack = target(&index)?;
    let name = if index.name.trim().is_empty() {
        crate::core::i18n::t("Импортированная сборка", "Imported instance").to_string()
    } else {
        index.name.trim().chars().take(48).collect()
    };
    let reserve_paths = paths.clone();
    let reserve_name = name.clone();
    let taken = existing_ids.to_vec();
    let id =
        net::run_blocking(move || instance::reserve_dir(&reserve_paths, &reserve_name, &taken))
            .await?;
    let game_dir = paths.instance_dir(&id);

    let result = async {
        let src = archive_path.to_path_buf();
        let dir = game_dir.clone();
        let index = net::run_blocking(move || unpack_sync(&src, &dir)).await?;
        let items = pack_downloads(&index, &game_dir)?;
        net.download_all(items, on_progress).await
    }
    .await;
    if let Err(e) = result {
        let _ = tokio::fs::remove_dir_all(&game_dir).await;
        return Err(e);
    }

    let mut inst = Instance::new(id, name, pack.mc_version, pack.loader);
    inst.loader_version = pack.loader_version;
    Ok(inst)
}

/// Builds the index for an export from local mods and their Modrinth versions.
/// Returns the index and the mods that must go to `overrides/mods`.
pub fn build_index(
    instance: &Instance,
    mods: &[LocalMod],
    versions: &HashMap<String, modrinth::Version>,
    sha512: &HashMap<String, String>,
) -> (PackIndex, Vec<LocalMod>) {
    let mut files = Vec::new();
    let mut overrides = Vec::new();
    for m in mods.iter().filter(|m| m.enabled) {
        let file = versions
            .get(&m.sha1)
            .and_then(|v| v.file_with_sha1(&m.sha1))
            .filter(|f| url_allowed(&f.url));
        match (file, sha512.get(&m.sha1)) {
            (Some(f), Some(sha512)) => files.push(PackFile {
                path: format!("mods/{}", m.file_name),
                hashes: PackHashes {
                    sha1: m.sha1.clone(),
                    sha512: sha512.clone(),
                },
                env: None,
                downloads: vec![f.url.clone()],
                file_size: m.size,
            }),
            _ => overrides.push(m.clone()),
        }
    }
    let mut dependencies = BTreeMap::from([("minecraft".to_string(), instance.mc_version.clone())]);
    if let Some(v) = &instance.loader_version {
        match instance.loader {
            Loader::Fabric => {
                dependencies.insert("fabric-loader".into(), v.clone());
            }
            Loader::Quilt => {
                dependencies.insert("quilt-loader".into(), v.clone());
            }
            Loader::Forge => {
                dependencies.insert("forge".into(), v.clone());
            }
            Loader::NeoForge => {
                dependencies.insert("neoforge".into(), v.clone());
            }
            Loader::Vanilla => {}
        }
    }
    let index = PackIndex {
        format_version: 1,
        game: "minecraft".into(),
        version_id: "1.0.0".into(),
        name: instance.name.clone(),
        summary: Some(
            crate::core::i18n::t("Экспортировано из B1 Launcher", "Exported from B1 Launcher")
                .into(),
        ),
        files,
        dependencies,
    };
    (index, overrides)
}

/// Exports an instance to `dest`.
pub async fn export(net: &Net, paths: &Paths, instance: &Instance, dest: &Path) -> Result<()> {
    let mods = manage::scan(paths, &instance.id).await?;
    let hashes: Vec<String> = mods.iter().map(|m| m.sha1.clone()).collect();
    // Unidentified mods are fine: they end up in overrides.
    let versions = modrinth::versions_from_hashes(net, &hashes)
        .await
        .unwrap_or_default();
    let mut sha512 = HashMap::new();
    for m in mods.iter().filter(|m| versions.contains_key(&m.sha1)) {
        sha512.insert(m.sha1.clone(), net::sha512_file(&m.path).await?);
    }
    let (index, override_mods) = build_index(instance, &mods, &versions, &sha512);
    let game_dir = paths.instance_dir(&instance.id);
    let dest = dest.to_path_buf();
    net::run_blocking(move || write_pack(&dest, &index, &override_mods, &game_dir)).await
}

fn write_pack(
    dest: &Path,
    index: &PackIndex,
    override_mods: &[LocalMod],
    game_dir: &Path,
) -> Result<()> {
    let tmp = crate::core::config::part_path(dest);
    let result = (|| {
        let file = std::fs::File::create(&tmp).ctx(&tmp)?;
        let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let json =
            serde_json::to_vec_pretty(index).map_err(|e| LauncherError::parse(INDEX_FILE, e))?;
        zip.start_file(INDEX_FILE, opts)?;
        zip.write_all(&json).ctx(&tmp)?;
        for m in override_mods {
            add_file(
                &mut zip,
                &m.path,
                &format!("overrides/mods/{}", m.file_name),
                opts,
            )?;
        }
        let config = game_dir.join("config");
        if config.is_dir() {
            add_dir(&mut zip, &config, "overrides/config", opts)?;
        }
        zip.finish()?;
        Ok(())
    })();
    if let Err(e) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    std::fs::rename(&tmp, dest).ctx(dest)
}

fn add_file<W: Write + std::io::Seek>(
    zip: &mut zip::ZipWriter<W>,
    path: &Path,
    name: &str,
    opts: zip::write::SimpleFileOptions,
) -> Result<()> {
    zip.start_file(name, opts)?;
    let mut f = std::fs::File::open(path).ctx(path)?;
    std::io::copy(&mut f, zip).ctx(path)?;
    Ok(())
}

fn add_dir<W: Write + std::io::Seek>(
    zip: &mut zip::ZipWriter<W>,
    dir: &Path,
    prefix: &str,
    opts: zip::write::SimpleFileOptions,
) -> Result<()> {
    let mut stack: Vec<(PathBuf, String)> = vec![(dir.to_path_buf(), prefix.to_string())];
    while let Some((path, name)) = stack.pop() {
        for entry in std::fs::read_dir(&path).ctx(&path)?.flatten() {
            let child = entry.path();
            let child_name = format!("{name}/{}", entry.file_name().to_string_lossy());
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                stack.push((child, child_name));
            } else if kind.is_file() {
                add_file(zip, &child, &child_name, opts)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index(deps: &[(&str, &str)]) -> PackIndex {
        PackIndex {
            format_version: 1,
            game: "minecraft".into(),
            version_id: "1".into(),
            name: "Test".into(),
            summary: None,
            files: Vec::new(),
            dependencies: deps
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }
    }

    #[test]
    fn allowed_hosts() {
        assert!(url_allowed("https://cdn.modrinth.com/data/x/y.jar"));
        assert!(url_allowed(
            "https://github.com/a/b/releases/download/1/x.jar"
        ));
        assert!(url_allowed("https://raw.githubusercontent.com/a/b/c.jar"));
        assert!(url_allowed("https://gitlab.com/a/b.jar"));
        assert!(!url_allowed("http://cdn.modrinth.com/x.jar"));
        assert!(!url_allowed("https://cdn.modrinth.com.evil.com/x.jar"));
        assert!(!url_allowed("https://evil.com/cdn.modrinth.com/x.jar"));
        assert!(!url_allowed("https://user@cdn.modrinth.com/x.jar"));
        assert!(!url_allowed("https://cdn.modrinth.com:8443/x.jar"));
        assert!(!url_allowed("file:///etc/passwd"));
    }

    #[test]
    fn targets() {
        let t = target(&index(&[
            ("minecraft", "1.21.4"),
            ("fabric-loader", "0.16.9"),
        ]))
        .unwrap();
        assert_eq!(t.loader, Loader::Fabric);
        assert_eq!(t.loader_version.as_deref(), Some("0.16.9"));
        let t = target(&index(&[
            ("minecraft", "1.20.1"),
            ("quilt-loader", "0.26.0"),
        ]))
        .unwrap();
        assert_eq!(t.loader, Loader::Quilt);
        let t = target(&index(&[("minecraft", "1.20.1")])).unwrap();
        assert_eq!(t.loader, Loader::Vanilla);
        let t = target(&index(&[("minecraft", "1.20.1"), ("forge", "47.2.0")])).unwrap();
        assert_eq!(
            (t.loader, t.loader_version.as_deref()),
            (Loader::Forge, Some("47.2.0"))
        );
        let t = target(&index(&[("minecraft", "1.21.4"), ("neoforge", "21.4.75")])).unwrap();
        assert_eq!(t.loader, Loader::NeoForge);
        assert!(target(&index(&[("fabric-loader", "1")])).is_err());
    }

    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let file = std::fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        for (name, data) in entries {
            zip.start_file(*name, opts).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn unpack_overrides_and_reject_evil_paths() {
        let dir = std::env::temp_dir().join(format!("b1-mrpack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mut idx = index(&[("minecraft", "1.21.4"), ("fabric-loader", "0.16.9")]);
        idx.files.push(PackFile {
            path: "mods/a.jar".into(),
            hashes: PackHashes {
                sha1: "0".repeat(40),
                sha512: "00".into(),
            },
            env: Some(PackEnv {
                client: "required".into(),
                server: "required".into(),
            }),
            downloads: vec!["https://cdn.modrinth.com/a.jar".into()],
            file_size: 1,
        });
        idx.files.push(PackFile {
            path: "mods/server-only.jar".into(),
            hashes: PackHashes {
                sha1: "1".repeat(40),
                sha512: "11".into(),
            },
            env: Some(PackEnv {
                client: "unsupported".into(),
                server: "required".into(),
            }),
            downloads: vec!["https://evil.com/x.jar".into()],
            file_size: 1,
        });
        let json = serde_json::to_vec(&idx).unwrap();
        let pack = dir.join("ok.mrpack");
        write_zip(
            &pack,
            &[
                (INDEX_FILE, &json),
                ("overrides/config/a.txt", b"base"),
                ("overrides/options.txt", b"opt"),
                ("client-overrides/config/a.txt", b"client"),
                ("server-overrides/x.txt", b"server"),
            ],
        );
        let game = dir.join("game");
        let read = unpack_sync(&pack, &game).unwrap();
        assert_eq!(std::fs::read(game.join("config/a.txt")).unwrap(), b"client");
        assert_eq!(std::fs::read(game.join("options.txt")).unwrap(), b"opt");
        assert!(!game.join("x.txt").exists());
        let items = pack_downloads(&read, &game).unwrap();
        assert_eq!(items.len(), 1, "server-only file is skipped");

        // A path escaping the instance aborts before extraction.
        idx.files[0].path = "../../evil.jar".into();
        let json = serde_json::to_vec(&idx).unwrap();
        let evil = dir.join("evil.mrpack");
        write_zip(&evil, &[(INDEX_FILE, &json)]);
        assert!(matches!(
            unpack_sync(&evil, &dir.join("game2")),
            Err(LauncherError::UnsafePath(_))
        ));

        // A zip-slip override is rejected too.
        idx.files.clear();
        let json = serde_json::to_vec(&idx).unwrap();
        let slip = dir.join("slip.mrpack");
        write_zip(
            &slip,
            &[(INDEX_FILE, &json), ("overrides/../../evil.txt", b"x")],
        );
        assert!(unpack_sync(&slip, &dir.join("game3")).is_err());
        assert!(!dir.join("evil.txt").exists());

        // Disallowed download host.
        let mut bad = index(&[("minecraft", "1.21.4")]);
        bad.files.push(PackFile {
            path: "mods/b.jar".into(),
            hashes: PackHashes {
                sha1: "0".repeat(40),
                sha512: "00".into(),
            },
            env: None,
            downloads: vec!["https://evil.com/b.jar".into()],
            file_size: 1,
        });
        assert!(matches!(
            pack_downloads(&bad, &game),
            Err(LauncherError::ForbiddenUrl(_))
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_index() {
        let versions: HashMap<String, modrinth::Version> = serde_json::from_str(
            &crate::core::version::manifest::fixture("modrinth_version_files.json"),
        )
        .unwrap();
        let (known_sha1, v) = versions.iter().next().unwrap();
        let file = v.file_with_sha1(known_sha1).unwrap().clone();
        let local = |name: &str, sha1: &str, enabled: bool| LocalMod {
            path: PathBuf::from(format!("mods/{name}")),
            file_name: name.into(),
            enabled,
            size: 10,
            sha1: sha1.into(),
        };
        let mods = vec![
            local(&file.filename, known_sha1, true),
            local("custom.jar", "abcd", true),
            local("off.jar.disabled", "ef01", false),
        ];
        let sha512 = HashMap::from([(known_sha1.clone(), "f".repeat(128))]);
        let mut inst = Instance::new("x".into(), "Pack".into(), "1.21.4".into(), Loader::Fabric);
        inst.loader_version = Some("0.16.9".into());
        let (idx, overrides) = build_index(&inst, &mods, &versions, &sha512);
        assert_eq!(idx.files.len(), 1);
        assert_eq!(idx.files[0].path, format!("mods/{}", file.filename));
        assert_eq!(idx.files[0].downloads, vec![file.url.clone()]);
        assert_eq!(overrides.len(), 1);
        assert_eq!(overrides[0].file_name, "custom.jar");
        assert_eq!(idx.dependencies["fabric-loader"], "0.16.9");
        assert_eq!(target(&idx).unwrap().loader, Loader::Fabric);
    }
}

#[cfg(test)]
mod roundtrip {
    //! Needs network: `B1_TEST_DATA=<dir> cargo test mrpack_roundtrip -- --ignored --nocapture`
    //! with an instance `survival` that has mods.

    use super::*;

    /// `B1_TEST_DATA=<dir> B1_TEST_PACK=<file> cargo test mrpack_import_file -- --ignored`
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn mrpack_import_file() {
        let data = PathBuf::from(std::env::var("B1_TEST_DATA").expect("B1_TEST_DATA"));
        let pack = PathBuf::from(std::env::var("B1_TEST_PACK").expect("B1_TEST_PACK"));
        let paths = Paths {
            config_dir: data.clone(),
            data_dir: data,
        };
        let net = Net::new().unwrap();
        let inst = import(&net, &paths, &pack, &[], |_, _| {}).await.unwrap();
        let mods = std::fs::read_dir(paths.instance_dir(&inst.id).join("mods"))
            .unwrap()
            .count();
        println!("imported {} with {mods} entries in mods/", inst.id);
        assert!(mods > 0);
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn mrpack_roundtrip() {
        let data = PathBuf::from(std::env::var("B1_TEST_DATA").expect("B1_TEST_DATA"));
        let paths = Paths {
            config_dir: data.clone(),
            data_dir: data.clone(),
        };
        let net = Net::new().unwrap();
        let mut inst = Instance::new(
            "survival".into(),
            "Roundtrip".into(),
            "1.21.4".into(),
            Loader::Fabric,
        );
        inst.loader_version = Some("0.16.9".into());
        std::fs::create_dir_all(paths.instance_dir("survival").join("config")).unwrap();
        std::fs::write(
            paths.instance_dir("survival").join("config/test.json"),
            b"{}",
        )
        .unwrap();
        std::fs::write(
            paths.instance_dir("survival").join("mods/my-local.jar"),
            b"local",
        )
        .unwrap();

        let out = data.join("roundtrip.mrpack");
        export(&net, &paths, &inst, &out).await.unwrap();
        println!("exported {} bytes", std::fs::metadata(&out).unwrap().len());

        let imported = import(&net, &paths, &out, &["survival".into()], |d, t| {
            println!("{d}/{t}")
        })
        .await
        .unwrap();
        println!("imported as {}", imported.id);
        let dir = paths.instance_dir(&imported.id);
        let mods: Vec<String> = std::fs::read_dir(dir.join("mods"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        println!("mods: {mods:?}");
        assert!(mods.iter().any(|m| m.starts_with("sodium")));
        assert!(mods.contains(&"my-local.jar".to_string()));
        assert!(!mods.iter().any(|m| m.ends_with(".disabled")));
        assert!(dir.join("config/test.json").exists());
        assert_eq!(imported.loader, Loader::Fabric);
        assert_eq!(imported.loader_version.as_deref(), Some("0.16.9"));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_file(paths.instance_dir("survival").join("mods/my-local.jar"));
    }
}
