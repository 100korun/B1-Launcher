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
/// "Before a rollback" snapshots kept on top of [`KEEP`].
const KEEP_RESTORE: usize = 3;
/// Installs this close together (with no game start between) share the
/// snapshot taken before the first one, seconds.
const MERGE_WINDOW: u64 = 30 * 60;
const MAX_DEPTH: usize = 16;
/// Config files larger than this are not copied (caches, not settings).
const MAX_CONFIG_FILE: u64 = 10 * 1024 * 1024;
const DIR: &str = ".b1-snapshots";
const INFO_FILE: &str = "snapshot.json";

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
    let info = create_unpruned(paths, instance_id, reason)?;
    prune(&root(paths, instance_id), None);
    Ok(info)
}

/// Like [`create`] for an install, but skipped while mods are being added in
/// a row: if the newest snapshot was taken after the game last started
/// (`last_played`, unix seconds) and less than [`MERGE_WINDOW`] ago, it
/// already holds the state before this series of changes. Blocking.
pub fn create_for_install(
    paths: &Paths,
    instance_id: &str,
    title: String,
    last_played: Option<u64>,
) -> Result<Option<SnapshotInfo>> {
    let now = crate::core::instance::now_unix();
    let recent = list(paths, instance_id)?
        .into_iter()
        .find(|s| s.reason != Reason::Restore)
        .is_some_and(|s| {
            s.created_at >= last_played.unwrap_or(0)
                && now.saturating_sub(s.created_at) < MERGE_WINDOW
        });
    if recent {
        return Ok(None);
    }
    create(paths, instance_id, Reason::Install { title }).map(Some)
}

fn create_unpruned(paths: &Paths, instance_id: &str, reason: Reason) -> Result<SnapshotInfo> {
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
    result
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
///
/// Only what snapshots capture is touched: files directly in `mods/` and
/// small regular files in `config/`. Subfolders of `mods/`, large config
/// files and links stay as they are, so a rollback never loses anything that
/// the "before a rollback" snapshot could not bring back.
/// Blocking; the game must not be running.
pub fn restore(paths: &Paths, instance_id: &str, snapshot_id: &str) -> Result<()> {
    let root = root(paths, instance_id);
    let source = root.join(snapshot_id);
    // The id comes from `list`, but never let it point outside the folder.
    if snapshot_id.is_empty()
        || snapshot_id.starts_with('.')
        || snapshot_id.contains(['/', '\\', ':'])
        || !source.join(INFO_FILE).is_file()
    {
        return Err(LauncherError::Other(
            crate::core::i18n::t("Снимок не найден", "Snapshot not found").into(),
        ));
    }
    // Not pruned yet: the snapshot being restored may be the oldest one.
    create_unpruned(paths, instance_id, Reason::Restore)?;
    let instance = paths.instance_dir(instance_id);
    let result = sync_mods(&source.join("mods"), &instance.join("mods"))
        .and_then(|()| sync_tree(&source.join("config"), &instance.join("config"), 0));
    prune(&root, Some(snapshot_id));
    result
}

/// Makes the files directly in `live` match `snapshot`; subfolders and
/// temporary files are left alone.
fn sync_mods(snapshot: &Path, live: &Path) -> Result<()> {
    std::fs::create_dir_all(live).ctx(live)?;
    for entry in std::fs::read_dir(live).ctx(live)?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type().is_ok_and(|k| k.is_file()) && !is_temporary(&name) {
            let path = entry.path();
            std::fs::remove_file(&path).ctx(&path)?;
        }
    }
    copy_mods(snapshot, live).map(|_| ())
}

/// Makes the captured files of `live` (see [`is_captured`]) match `snapshot`.
fn sync_tree(snapshot: &Path, live: &Path, depth: usize) -> Result<()> {
    if let Ok(entries) = std::fs::read_dir(live) {
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name();
            let path = entry.path();
            let saved = snapshot.join(&name);
            if kind.is_dir() && depth < MAX_DEPTH {
                sync_tree(&saved, &path, depth + 1)?;
                if !saved.is_dir() {
                    // Fails (and stays) when something uncaptured is inside.
                    let _ = std::fs::remove_dir(&path);
                }
            } else if kind.is_file() && is_captured(&entry) && !saved.is_file() {
                std::fs::remove_file(&path).ctx(&path)?;
            }
        }
    }
    copy_tree(snapshot, live, depth)
}

/// A config file a snapshot keeps: regular, small, not temporary.
fn is_captured(entry: &std::fs::DirEntry) -> bool {
    entry.file_type().is_ok_and(|k| k.is_file())
        && !is_temporary(&entry.file_name().to_string_lossy())
        && entry.metadata().is_ok_and(|m| m.len() <= MAX_CONFIG_FILE)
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

/// Copies the captured files of a folder tree (see [`is_captured`]),
/// overwriting existing ones. A missing `from` copies nothing.
fn copy_tree(from: &Path, to: &Path, depth: usize) -> Result<()> {
    let entries = match std::fs::read_dir(from) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e).ctx(from),
    };
    std::fs::create_dir_all(to).ctx(to)?;
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        let dest = to.join(entry.file_name());
        if kind.is_dir() && depth < MAX_DEPTH {
            copy_tree(&path, &dest, depth + 1)?;
        } else if is_captured(&entry) {
            std::fs::copy(&path, &dest).ctx(&dest)?;
        }
    }
    Ok(())
}

/// Keeps the newest [`KEEP`] snapshots plus the newest [`KEEP_RESTORE`]
/// "before a rollback" ones (so rollbacks do not push out real restore
/// points), never deletes `protect`, and removes stale unfinished copies.
fn prune(root: &Path, protect: Option<&str>) {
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
            let is_restore = std::fs::read(entry.path().join(INFO_FILE))
                .ok()
                .and_then(|raw| serde_json::from_slice::<SnapshotInfo>(&raw).ok())
                .is_some_and(|i| i.reason == Reason::Restore);
            done.push((name, is_restore));
        }
    }
    done.sort_by(|a, b| b.0.cmp(&a.0));
    let (mut kept, mut kept_restore) = (0, 0);
    for (name, is_restore) in done {
        let keep = if is_restore {
            kept_restore += 1;
            kept_restore <= KEEP_RESTORE
        } else {
            kept += 1;
            kept <= KEEP
        };
        if !keep && protect != Some(name.as_str()) {
            let _ = std::fs::remove_dir_all(root.join(&name));
        }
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
        // The unfinished download is not part of any state and stays.
        assert_eq!(mods, ["a.jar", "b.jar.disabled", "c.jar.part"]);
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

        for bad in ["", "..", "../pack", ".x.part", "nope", "D:x"] {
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
    fn restoring_the_oldest_of_a_full_history_works() {
        let (paths, dir) = setup("oldest");
        let inst = paths.instance_dir("pack");
        std::fs::write(inst.join("mods/first.jar"), "1").unwrap();
        create(&paths, "pack", Reason::Update { count: 1 }).unwrap();
        std::fs::remove_file(inst.join("mods/first.jar")).unwrap();
        for _ in 1..KEEP {
            create(&paths, "pack", Reason::Update { count: 1 }).unwrap();
        }
        let all = list(&paths, "pack").unwrap();
        assert_eq!(all.len(), KEEP);
        let oldest = all.last().unwrap().id.clone();
        restore(&paths, "pack", &oldest).unwrap();
        assert!(inst.join("mods/first.jar").exists());
        // Rollbacks do not push real restore points out.
        let after = list(&paths, "pack").unwrap();
        let real = after.iter().filter(|s| s.reason != Reason::Restore).count();
        assert_eq!(real, KEEP);
        for _ in 0..KEEP_RESTORE + 2 {
            restore(&paths, "pack", &oldest).unwrap();
        }
        let restores = list(&paths, "pack")
            .unwrap()
            .into_iter()
            .filter(|s| s.reason == Reason::Restore)
            .count();
        assert_eq!(restores, KEEP_RESTORE);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn rollback_keeps_what_snapshots_do_not_capture() {
        let (paths, dir) = setup("uncaptured");
        let inst = paths.instance_dir("pack");
        create(&paths, "pack", Reason::Update { count: 0 }).unwrap();
        // Added after the snapshot, none of it captured by snapshots.
        std::fs::create_dir_all(inst.join("mods/.connector")).unwrap();
        std::fs::write(inst.join("mods/.connector/cache.bin"), "c").unwrap();
        std::fs::write(inst.join("mods/x.jar.part"), "partial").unwrap();
        let big = vec![b'x'; (MAX_CONFIG_FILE + 1) as usize];
        std::fs::write(inst.join("config/sub/huge.dat"), &big).unwrap();
        // Captured, so it goes away and comes back with the undo.
        std::fs::write(inst.join("config/sub/new.json"), "n").unwrap();
        std::fs::write(inst.join("mods/new.jar"), "n").unwrap();

        let id = list(&paths, "pack").unwrap()[0].id.clone();
        restore(&paths, "pack", &id).unwrap();
        assert!(inst.join("mods/.connector/cache.bin").exists());
        assert!(inst.join("mods/x.jar.part").exists());
        assert!(inst.join("config/sub/huge.dat").exists());
        assert!(!inst.join("config/sub/new.json").exists());
        assert!(!inst.join("mods/new.jar").exists());

        let undo = list(&paths, "pack").unwrap()[0].id.clone();
        restore(&paths, "pack", &undo).unwrap();
        assert!(inst.join("config/sub/new.json").exists());
        assert!(inst.join("mods/new.jar").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn installs_in_a_row_share_one_snapshot() {
        let (paths, dir) = setup("merge");
        let title = || "Mod".to_string();
        assert!(
            create_for_install(&paths, "pack", title(), None)
                .unwrap()
                .is_some()
        );
        assert!(
            create_for_install(&paths, "pack", title(), None)
                .unwrap()
                .is_none()
        );
        // The game started after the snapshot: a new series of changes.
        let later = crate::core::instance::now_unix() + 1;
        assert!(
            create_for_install(&paths, "pack", title(), Some(later))
                .unwrap()
                .is_some()
        );
        // Updates always get their own snapshot.
        create(&paths, "pack", Reason::Update { count: 2 }).unwrap();
        assert_eq!(list(&paths, "pack").unwrap().len(), 3);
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
