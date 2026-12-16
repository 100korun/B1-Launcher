//! Facts about the computer the launcher runs on.

use super::config::{MAX_MEMORY_MB, MEMORY_STEP_MB, MIN_MEMORY_MB};

/// Memory left for the OS and the launcher when picking the slider limit.
const OS_RESERVE_MB: u64 = 2048;

/// Installed physical memory in MiB, if the OS tells us.
pub fn total_memory_mb() -> Option<u64> {
    total_memory_bytes().map(|b| b / (1024 * 1024))
}

/// The largest heap size worth offering for the game: installed memory minus
/// a reserve for the system, on the slider's step, within the global bounds.
pub fn max_memory_mb() -> u32 {
    max_for_total(total_memory_mb())
}

fn max_for_total(total_mb: Option<u64>) -> u32 {
    let Some(total) = total_mb else {
        return MAX_MEMORY_MB;
    };
    let usable = total.saturating_sub(OS_RESERVE_MB);
    let stepped = usable - usable % u64::from(MEMORY_STEP_MB);
    u32::try_from(stepped)
        .unwrap_or(MAX_MEMORY_MB)
        .clamp(MIN_MEMORY_MB, MAX_MEMORY_MB)
}

#[cfg(windows)]
fn total_memory_bytes() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `status` is a properly sized, initialised MEMORYSTATUSEX with
    // `dwLength` set, as the API requires.
    let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
    (ok != 0).then_some(status.ullTotalPhys)
}

#[cfg(target_os = "linux")]
fn total_memory_bytes() -> Option<u64> {
    let info = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kb = info
        .lines()
        .find_map(|l| l.strip_prefix("MemTotal:"))?
        .trim()
        .trim_end_matches("kB")
        .trim()
        .parse::<u64>()
        .ok()?;
    Some(kb * 1024)
}

#[cfg(target_os = "macos")]
fn total_memory_bytes() -> Option<u64> {
    let out = std::process::Command::new("sysctl")
        .args(["-n", "hw.memsize"])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn total_memory_bytes() -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limit_follows_installed_memory() {
        assert_eq!(max_for_total(Some(16 * 1024)), 14 * 1024);
        assert_eq!(max_for_total(Some(8 * 1024 + 300)), 6 * 1024);
        assert_eq!(max_for_total(Some(2048)), MIN_MEMORY_MB);
        assert_eq!(max_for_total(Some(128 * 1024)), MAX_MEMORY_MB);
        assert_eq!(max_for_total(None), MAX_MEMORY_MB);
    }

    #[test]
    fn detects_some_memory() {
        assert!(total_memory_mb().is_some_and(|mb| mb > 512));
    }
}
