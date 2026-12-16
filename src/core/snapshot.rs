//! Instance snapshots: copies of `mods/` and `config/` taken before mods are
//! installed or updated, so a bad change can be undone with one click.
//!
//! Snapshots live in `<instance>/.b1-snapshots/<id>/`. Mod jars are hard
//! links when possible: the launcher never edits a jar in place (it writes a
//! new file and renames or deletes the old one), so a link stays valid and
//! costs no disk space. Config files are copied, the game edits them in place.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::error::{IoContext, LauncherError, Result};
use super::paths::Paths;

/// Snapshots kept per instance; older ones are deleted.
pub const KEEP: usize = 10;
/// Config files larger than this are not copied (caches, not settings).
const MAX_CONFIG_FILE: u64 = 10 * 1024 * 1024;
const DIR: &str = ".b1-snapshots";
const INFO_FILE: &str = "snapshot.json";
/// Folders restored from a snapshot.
const PARTS: [&str; 2] = ["mods", "config"];

/// Why a snapshot was taken.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Reason {
    /// Before installing a mod (with its dependencies).
    Install { title: String },
    /// Before updating `count` mods.
    Update { count: usize },
    /// The state just before another snapshot was restored.
    Restore,
}

impl Reason {
    pub fn describe(&self) -> String {
        match self {
            Self::Install { title } => crate::tr!(
                "Перед установкой «{title}»",
                "Before installing \"{title}\""
            ),
            Self::Update { count } => crate::tr!(
                "Перед обновлением модов ({count})",
                "Before updating mods ({count})"
            ),
            Self::Restore => crate::core::i18n::t("Перед откатом", "Before a rollback").to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotInfo {
    /// Folder name; sorts by creation time.
    #[serde(skip)]
    pub id: String,
    pub created_at: u64,
    pub reason: Reason,
    /// Mod files (enabled and disabled) in the snapshot.
    pub mods: usize,
}

/// A short string unique within this process (and very likely across
/// processes): process id, a counter and the clock's nanoseconds.
pub fn unique_suffix() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos();
    format!(
        "{:x}{:04x}{:08x}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed) & 0xffff,
        nanos
    )
}

fn root(paths: &Paths, instance_id: &str) -> PathBuf {
    paths.instance_dir(instance_id).join(DIR)
}

/// Unfinished downloads and our own temporary files are not part of a state.
fn is_temporary(name: &str) -> bool {
    name.ends_with(".part") || name.starts_with(".b1-")
}

/// Takes a snapshot of the instance's `mods/` and `config/`. Blocking.
pub fn create(paths: &Paths, instance_id: &str, reason: Reason) -> Result<SnapshotInfo> {
    let instance = paths.instance_dir(instance_id);
    let root = root(paths, instance_id);
    std::fs::create_dir_all(&root).ctx(&root)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    // Millisecond time first (sorting), a unique tail against collisions
    // between two installs started at once.
    let id = format!("{:013}-{}", now.as_millis(), unique_suffix());
    let staging = root.join(format!(".{id}.part"));
    let result = (|| -> Result<SnapshotInfo> {
        std::fs::create_dir_all(&staging).ctx(&staging)?;
        let mods = copy_mods(&instance.join("mods"), &staging.join("mods"))?;
        copy_tree(&instance.join("config"), &staging.join("config"), 0)?;
        let info = SnapshotInfo {
            id: id.clone(),
            created_at: now.as_secs(),
            reason,
            mods,
        };
        let json =
            serde_json::to_vec_pretty(&info).map_err(|e| LauncherError::parse(INFO_FILE, e))?;
        let info_path = staging.join(INFO_FILE);
        std::fs::write(&info_path, json).ctx(&info_path)?;
        let dest = root.join(&id);
        std::fs::rename(&staging, &dest).ctx(&dest)?;
        Ok(info)
    })();
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    let info = result?;
    prune(&root, KEEP);
    Ok(info)
}

/// Snapshots of an instance, newest first. Blocking.
pub fn list(paths: &Paths, instance_id: &str) -> Result<Vec<SnapshotInfo>> {
    let root = root(paths, instance_id);
    let entries = match std::fs::read_dir(&root) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).ctx(&root),
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let Ok(raw) = std::fs::read(entry.path().join(INFO_FILE)) else {
            continue;
        };
        let Ok(mut info) = serde_json::from_slice::<SnapshotInfo>(&raw) else {
            continue;
        };
        info.id = name;
        out.push(info);
    }
    out.sort_by(|a, b| b.id.cmp(&a.id));
    Ok(out)
}

/// Puts `mods/` and `config/` back as they were in the snapshot. The current
/// state is saved as a new snapshot first, so a rollback can be undone.
/// Blocking; the game must not be running.
pub fn restore(paths: &Paths, instance_id: &str, snapshot_id: &str) -> Result<()> {
    let root = root(paths, instance_id);
    let source = root.join(snapshot_id);
    // The id comes from `list`, but never let it point outside the folder.
    if snapshot_id.is_empty()
        || snapshot_id.starts_with('.')
        || snapshot_id.contains(['/', '\\'])
        || !source.join(INFO_FILE).is_file()
    {
        return Err(LauncherError::Other(
            crate::core::i18n::t("Снимок не найден", "Snapshot not found").into(),
        ));
    }
    create(paths, instance_id, Reason::Restore)?;
    // `create` may have pruned old snapshots, the restored one included.
    if !source.join(INFO_FILE).is_file() {
        return Err(LauncherError::Other(
            crate::core::i18n::t("Снимок не найден", "Snapshot not found").into(),
        ));
    }
    let instance = paths.instance_dir(instance_id);
    for part in PARTS {
        restore_part(&source.join(part), &instance.join(part), part == "mods")?;
    }
    Ok(())
}

/// Builds the restored folder next to the live one, then swaps them.
fn restore_part(from: &Path, live: &Path, mods: bool) -> Result<()> {
    let parent = live.parent().unwrap_or(live);
    let name = live
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let fresh = parent.join(format!(".b1-restore-{name}"));
    let old = parent.join(format!(".b1-old-{name}"));
    for leftover in [&fresh, &old] {
        remove_dir_if_exists(leftover)?;
    }
    // Created up front: a folder missing from the snapshot restores empty.
    std::fs::create_dir_all(&fresh).ctx(&fresh)?;
    if mods {
        copy_mods(from, &fresh)?;
    } else {
        copy_tree(from, &fresh, 0)?;
    }
    let had_live = live.exists();
    if had_live {
        std::fs::rename(live, &old).ctx(live)?;
    }
    if let Err(e) = std::fs::rename(&fresh, live) {
        // Put the original back rather than leave the instance without it.
        if had_live {
            let _ = std::fs::rename(&old, live);
        }
        let _ = std::fs::remove_dir_all(&fresh);
        return Err(e).ctx(live);
    }
    if had_live {
        let _ = std::fs::remove_dir_all(&old);
    }
    Ok(())
}

fn remove_dir_if_exists(dir: &Path) -> Result<()> {
    match std::fs::remove_dir_all(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e).ctx(dir),
    }
}

/// Links (or copies) the files directly in `from` into `to`. Returns how
/// many mod files were taken. A missing `from` gives an empty folder.
fn copy_mods(from: &Path, to: &Path) -> Result<usize> {
    std::fs::create_dir_all(to).ctx(to)?;
    let entries = match std::fs::read_dir(from) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e).ctx(from),
    };
    let mut count = 0;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if !kind.is_file() || is_temporary(&name) {
            continue;
        }
        let dest = to.join(&name);
        link_or_copy(&entry.path(), &dest)?;
        if crate::core::mods::manage::is_mod_file(&name) {
            count += 1;
        }
    }
    Ok(count)
}

fn link_or_copy(from: &Path, to: &Path) -> Result<()> {
    if std::fs::hard_link(from, to).is_ok() {
        return Ok(());
    }
    std::fs::copy(from, to).ctx(to).map(|_| ())
}

/// Copies a folder tree (regular files only, no symlinks). A missing `from`
/// copies nothing.
fn copy_tree(from: &Path, to: &Path, depth: usize) -> Result<()> {
    const MAX_DEPTH: usize = 16;
    let entries = match std::fs::read_dir(from) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e).ctx(from),
    };
    std::fs::create_dir_all(to).ctx(to)?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() && depth < MAX_DEPTH {
            copy_tree(&path, &to.join(&name), depth + 1)?;
        } else if kind.is_file() {
            let small = entry.metadata().is_ok_and(|m| m.len() <= MAX_CONFIG_FILE);
            if small && !is_temporary(&name.to_string_lossy()) {
                let dest = to.join(&name);
                std::fs::copy(&path, &dest).ctx(&dest)?;
            }
        }
    }
    Ok(())
}

/// Deletes all but the newest `keep` snapshots and stale unfinished ones.
fn prune(root: &Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    let mut done = Vec::new();
    let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            // A crash while copying leaves `.<id>.part`; another snapshot
            // may be copying right now, so only remove old ones.
            let stale = entry
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| t < hour_ago);
            if stale {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        } else {
            done.push(name);
        }
    }
    done.sort_by(|a, b| b.cmp(a));
    for name in done.iter().skip(keep) {
        let _ = std::fs::remove_dir_all(root.join(name));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(name: &str) -> (Paths, PathBuf) {
        let dir = std::env::temp_dir().join(format!("b1-snapshot-{name}-{}", unique_suffix()));
        let paths = Paths {
            config_dir: dir.clone(),
            data_dir: dir.clone(),
        };
        let inst = paths.instance_dir("pack");
        std::fs::create_dir_all(inst.join("mods")).unwrap();
        std::fs::create_dir_all(inst.join("config/sub")).unwrap();
        (paths, dir)
    }

    fn read(path: PathBuf) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn create_and_restore_round_trip() {
        let (paths, dir) = setup("roundtrip");
        let inst = paths.instance_dir("pack");
        std::fs::write(inst.join("mods/a.jar"), "a1").unwrap();
        std::fs::write(inst.join("mods/b.jar.disabled"), "b").unwrap();
        std::fs::write(inst.join("mods/c.jar.part"), "partial").unwrap();
        std::fs::write(inst.join("config/sub/x.json"), "old").unwrap();

        let info = create(&paths, "pack", Reason::Update { count: 1 }).unwrap();
        assert_eq!(info.mods, 2);

        // Change everything: replace a jar the way updates do, add a mod,
        // edit a config in place, add a config.
        std::fs::remove_file(inst.join("mods/a.jar")).unwrap();
        std::fs::write(inst.join("mods/a2.jar"), "a2").unwrap();
        std::fs::write(inst.join("mods/new.jar"), "n").unwrap();
        std::fs::write(inst.join("config/sub/x.json"), "new").unwrap();
        std::fs::write(inst.join("config/y.json"), "y").unwrap();

        let list = list(&paths, "pack").unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].reason, Reason::Update { count: 1 });
        restore(&paths, "pack", &list[0].id).unwrap();

        let mut mods: Vec<String> = std::fs::read_dir(inst.join("mods"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        mods.sort();
        assert_eq!(mods, ["a.jar", "b.jar.disabled"]);
        assert_eq!(read(inst.join("mods/a.jar")), "a1");
        assert_eq!(read(inst.join("config/sub/x.json")), "old");
        assert!(!inst.join("config/y.json").exists());

        // The rollback itself can be undone.
        let after = super::list(&paths, "pack").unwrap();
        assert_eq!(after.len(), 2);
        assert_eq!(after[0].reason, Reason::Restore);
        restore(&paths, "pack", &after[0].id).unwrap();
        assert_eq!(read(inst.join("config/sub/x.json")), "new");
        assert!(inst.join("mods/new.jar").exists());
        assert!(!inst.join("mods/a.jar").exists());

        // No temporary folders are left behind.
        let leftovers: Vec<_> = std::fs::read_dir(&inst)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with(".b1-") && n != DIR)
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_folders_and_bad_ids() {
        let (paths, dir) = setup("missing");
        let inst = paths.instance_dir("pack");
        std::fs::remove_dir_all(inst.join("config")).unwrap();
        let info = create(&paths, "pack", Reason::Install { title: "X".into() }).unwrap();
        assert_eq!(info.mods, 0);
        std::fs::write(inst.join("mods/a.jar"), "a").unwrap();
        std::fs::create_dir_all(inst.join("config")).unwrap();
        std::fs::write(inst.join("config/c.txt"), "c").unwrap();
        let id = list(&paths, "pack").unwrap()[0].id.clone();
        restore(&paths, "pack", &id).unwrap();
        assert!(!inst.join("mods/a.jar").exists());
        assert!(!inst.join("config/c.txt").exists());

        for bad in ["", "..", "../pack", ".x.part", "nope"] {
            assert!(restore(&paths, "pack", bad).is_err(), "{bad}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn keeps_only_the_newest() {
        let (paths, dir) = setup("prune");
        for _ in 0..KEEP + 3 {
            create(&paths, "pack", Reason::Update { count: 1 }).unwrap();
        }
        assert_eq!(list(&paths, "pack").unwrap().len(), KEEP);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn reason_round_trips_through_json() {
        let r = Reason::Install {
            title: "Sodium".into(),
        };
        let json = serde_json::to_string(&r).unwrap();
        assert_eq!(serde_json::from_str::<Reason>(&json).unwrap(), r);
        assert!(r.describe().contains("Sodium"));
    }
}
