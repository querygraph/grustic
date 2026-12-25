//! Per-phase peak resident set size from Linux `/proc` (design D3).
//!
//! Writing `5` to `/proc/self/clear_refs` resets `VmHWM` to the current RSS
//! without touching the soft-dirty or referenced bits that other values clear.
//! On systems without these files every function returns `None`/`false`.

use std::fs;

use crate::record::PeakRss;

/// Resets the process peak RSS counter. Returns `false` when unsupported.
pub fn reset_peak() -> bool {
    fs::write("/proc/self/clear_refs", "5").is_ok()
}

/// Reads `VmHWM` and `VmRSS` from `/proc/self/status`.
pub fn read() -> Option<PeakRss> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    Some(PeakRss {
        hwm_kib: status_kib(&status, "VmHWM:")?,
        rss_kib: status_kib(&status, "VmRSS:")?,
    })
}

/// Parses a `Key:   1234 kB` line of a `/proc/*/status` file.
pub(crate) fn status_kib(status: &str, key: &str) -> Option<u64> {
    let line = status.lines().find(|l| l.starts_with(key))?;
    line[key.len()..].split_whitespace().next()?.parse().ok()
}
