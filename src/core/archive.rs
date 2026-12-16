//! Safe archive extraction (zip-slip protection) for zip and tar.gz.

use std::io::Read;
use std::path::{Component, Path, PathBuf};

use super::error::{IoContext, LauncherError, Result};

/// Upper bound for everything one archive may unpack (zip-bomb guard).
pub const MAX_EXTRACT_BYTES: u64 = 8 * 1024 * 1024 * 1024;

/// Windows device names (`CON`, `NUL.txt`, `COM1`…), case-insensitive.
pub fn is_reserved_windows_name(name: &str) -> bool {
    const RESERVED: [&str; 22] = [
        "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
        "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
    ];
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    RESERVED.contains(&stem.to_ascii_lowercase().as_str())
}

/// Joins an archive entry name onto `base`, rejecting anything that could
/// escape it or that Windows would silently rewrite: absolute paths, drive
/// letters, `..`, device names, trailing dots and spaces.
pub fn safe_join(base: &Path, entry: &str) -> Result<PathBuf> {
    let unsafe_path = || LauncherError::UnsafePath(entry.to_string());
    let normalized = entry.replace('\\', "/");
    if normalized.starts_with('/') || normalized.contains(':') || normalized.contains('\0') {
        return Err(unsafe_path());
    }
    let mut out = base.to_path_buf();
    let mut depth = 0usize;
    for part in normalized.split('/') {
        match part {
            "" | "." => continue,
            ".." => return Err(unsafe_path()),
            p if is_reserved_windows_name(p) || p.ends_with('.') || p.ends_with(' ') => {
                return Err(unsafe_path());
            }
            p => {
                // Re-check with the platform parser (catches prefixes on Windows).
                let mut comps = Path::new(p).components();
                match (comps.next(), comps.next()) {
                    (Some(Component::Normal(_)), None) => {}
                    _ => return Err(unsafe_path()),
                }
                out.push(p);
                depth += 1;
            }
        }
    }
    if depth == 0 {
        return Err(unsafe_path());
    }
    Ok(out)
}

/// Extracts a zip archive into `dest`. `map` gets each file entry name and
/// returns the relative output path, or `None` to skip the entry.
pub fn extract_zip(
    archive: &Path,
    dest: &Path,
    map: impl Fn(&str) -> Option<String>,
) -> Result<usize> {
    extract_zip_ext(archive, dest, map, false)
}

/// Like [`extract_zip`]; with `keep_same_size`, files that already exist with
/// the entry's size are left alone (they may be locked by a running game).
pub fn extract_zip_ext(
    archive: &Path,
    dest: &Path,
    map: impl Fn(&str) -> Option<String>,
    keep_same_size: bool,
) -> Result<usize> {
    let mut total = 0u64;
    let file = std::fs::File::open(archive).ctx(archive)?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file))?;
    let mut count = 0;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name()?.into_owned();
        let Some(rel) = map(&name) else { continue };
        let out = safe_join(dest, &rel)?;
        if keep_same_size && std::fs::metadata(&out).is_ok_and(|m| m.len() == entry.size()) {
            continue;
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent).ctx(parent)?;
        }
        let mut file = std::fs::File::create(&out).ctx(&out)?;
        total += copy_limited(&mut entry, &mut file, MAX_EXTRACT_BYTES - total, &out)?;
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&out, std::fs::Permissions::from_mode(mode & 0o777));
        }
        count += 1;
    }
    Ok(count)
}

/// Extracts a `.tar.gz` archive into `dest`. Links are skipped.
pub fn extract_tar_gz(archive: &Path, dest: &Path) -> Result<usize> {
    let file = std::fs::File::open(archive).ctx(archive)?;
    let gz = flate2::read::GzDecoder::new(std::io::BufReader::new(file));
    let mut tar = tar::Archive::new(gz);
    let mut count = 0;
    let mut total = 0u64;
    for entry in tar.entries().ctx(archive)? {
        let mut entry = entry.ctx(archive)?;
        let kind = entry.header().entry_type();
        if !kind.is_file() {
            continue;
        }
        let name = entry.path().ctx(archive)?.to_string_lossy().into_owned();
        let out = safe_join(dest, &name)?;
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent).ctx(parent)?;
        }
        let mut file = std::fs::File::create(&out).ctx(&out)?;
        total += copy_limited(&mut entry, &mut file, MAX_EXTRACT_BYTES - total, &out)?;
        #[cfg(unix)]
        if let Ok(mode) = entry.header().mode() {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&out, std::fs::Permissions::from_mode(mode & 0o777));
        }
        count += 1;
    }
    Ok(count)
}

/// Copies at most `limit` bytes; more data means the archive is too large.
fn copy_limited(
    src: &mut impl Read,
    dst: &mut impl std::io::Write,
    limit: u64,
    path: &Path,
) -> Result<u64> {
    let copied = std::io::copy(&mut src.take(limit.saturating_add(1)), dst).ctx(path)?;
    if copied > limit {
        let _ = std::fs::remove_file(path);
        return Err(LauncherError::Archive(
            crate::core::i18n::t(
                "архив распаковывается в слишком большой объём",
                "the archive unpacks to too much data",
            )
            .into(),
        ));
    }
    Ok(copied)
}

/// Reads one file from a zip archive into memory.
pub fn read_zip_entry(
    zip: &mut zip::ZipArchive<impl Read + std::io::Seek>,
    name: &str,
) -> Result<Option<Vec<u8>>> {
    match zip.by_name(name) {
        Ok(mut entry) => {
            let mut buf = Vec::with_capacity(entry.size() as usize);
            entry
                .read_to_end(&mut buf)
                .map_err(|e| LauncherError::io(name, e))?;
            Ok(Some(buf))
        }
        Err(zip::result::ZipError::FileNotFound) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn safe_join_accepts_normal_paths() {
        let base = Path::new("base");
        assert_eq!(
            safe_join(base, "a/b.txt").unwrap(),
            base.join("a").join("b.txt")
        );
        assert_eq!(safe_join(base, "./a//b").unwrap(), base.join("a").join("b"));
        assert_eq!(safe_join(base, "a\\b").unwrap(), base.join("a").join("b"));
    }

    #[test]
    fn safe_join_rejects_escapes() {
        let base = Path::new("base");
        for bad in [
            "../evil",
            "a/../../evil",
            "a/..",
            "/etc/passwd",
            "\\windows\\system32",
            "C:/evil",
            "C:evil",
            "..\\evil",
            "",
            ".",
            "a/\0b",
            "CON",
            "overrides/nul.txt",
            "config/Com1",
            "a/file.",
            "a/file ",
        ] {
            assert!(safe_join(base, bad).is_err(), "{bad:?} must be rejected");
        }
    }

    #[test]
    fn zip_slip_is_blocked() {
        let dir = std::env::temp_dir().join(format!("b1-zip-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let archive = dir.join("evil.zip");
        {
            let file = std::fs::File::create(&archive).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            let opts = zip::write::SimpleFileOptions::default();
            zip.start_file("ok/file.txt", opts).unwrap();
            zip.write_all(b"ok").unwrap();
            zip.start_file("../escape.txt", opts).unwrap();
            zip.write_all(b"evil").unwrap();
            zip.finish().unwrap();
        }
        let dest = dir.join("out");
        let result = extract_zip(&archive, &dest, |n| Some(n.to_string()));
        assert!(matches!(result, Err(LauncherError::UnsafePath(_))));
        assert!(!dir.join("escape.txt").exists());

        // With a filter the good entry is extracted.
        let n = extract_zip(&archive, &dest, |n| {
            n.starts_with("ok/").then(|| n.to_string())
        })
        .unwrap();
        assert_eq!(n, 1);
        assert_eq!(std::fs::read(dest.join("ok/file.txt")).unwrap(), b"ok");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
