//! Host contamination checks (design D4).
//!
//! Low dispersion does not reveal a busy host, so the paired runner samples
//! per-process CPU time before and after a run and CPU steal around every
//! cell.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::time::{Duration, Instant};

use crate::record::{BusyProcess, HostCheck, Steal};

/// A process outside the run using more than this many cores is "busy".
pub const BUSY_CORES: f64 = 0.5;

/// Linux reports `/proc` CPU times in `USER_HZ` ticks, which is 100 on every
/// architecture Rust targets (it is part of the user-space ABI).
const TICKS_PER_SECOND: f64 = 100.0;

/// CPU time and parent of every process at one instant.
#[derive(Debug, Clone, Default)]
pub struct ProcSnapshot {
    /// pid -> (comm, utime + stime in ticks, parent pid)
    pub procs: HashMap<u32, (String, u64, u32)>,
}

impl ProcSnapshot {
    /// Reads `/proc/*/stat`. Processes that exit while being read are skipped.
    pub fn read() -> Self {
        let mut procs = HashMap::new();
        if let Ok(entries) = fs::read_dir("/proc") {
            for entry in entries.flatten() {
                let Some(pid) = entry
                    .file_name()
                    .to_str()
                    .and_then(|s| s.parse::<u32>().ok())
                else {
                    continue;
                };
                if let Some(stat) = fs::read_to_string(entry.path().join("stat"))
                    .ok()
                    .and_then(|s| parse_stat(&s))
                {
                    procs.insert(pid, stat);
                }
            }
        }
        ProcSnapshot { procs }
    }

    /// `root` and all its descendants.
    pub fn tree_of(&self, root: u32) -> HashSet<u32> {
        let mut tree = HashSet::from([root]);
        loop {
            let before = tree.len();
            for (&pid, &(_, _, ppid)) in &self.procs {
                if tree.contains(&ppid) {
                    tree.insert(pid);
                }
            }
            if tree.len() == before {
                return tree;
            }
        }
    }
}

/// Parses `pid (comm) state ppid ... utime stime ...`. `comm` may contain
/// spaces and parentheses, so fields are counted after the last `)`.
fn parse_stat(stat: &str) -> Option<(String, u64, u32)> {
    let open = stat.find('(')?;
    let close = stat.rfind(')')?;
    let comm = stat.get(open + 1..close)?.to_owned();
    let fields: Vec<&str> = stat.get(close + 1..)?.split_whitespace().collect();
    // After `)`: index 0 is field 3 (state); ppid is field 4, utime 14, stime 15.
    let ppid = fields.get(1)?.parse().ok()?;
    let utime: u64 = fields.get(11)?.parse().ok()?;
    let stime: u64 = fields.get(12)?.parse().ok()?;
    Some((comm, utime + stime, ppid))
}

/// Processes not in `excluded` whose CPU use between the snapshots exceeded
/// [`BUSY_CORES`], busiest first.
pub fn busy_between(
    before: &ProcSnapshot,
    after: &ProcSnapshot,
    window: Duration,
    excluded: &HashSet<u32>,
) -> Vec<BusyProcess> {
    let seconds = window.as_secs_f64().max(f64::EPSILON);
    let mut busy: Vec<BusyProcess> = after
        .procs
        .iter()
        .filter(|(pid, _)| !excluded.contains(pid))
        .filter_map(|(&pid, (comm, ticks, _))| {
            let start = before.procs.get(&pid).map_or(0, |p| p.1);
            let cores = ticks.saturating_sub(start) as f64 / TICKS_PER_SECOND / seconds;
            (cores > BUSY_CORES).then(|| BusyProcess {
                pid,
                comm: comm.clone(),
                cores,
            })
        })
        .collect();
    busy.sort_by(|a, b| b.cores.total_cmp(&a.cores));
    busy
}

/// Samples per-process CPU over `window`, excluding `exclude_root` and its
/// descendants (the run's own process tree), and records load and CPUs.
pub fn check(window: Duration, exclude_root: Option<u32>) -> HostCheck {
    let before = ProcSnapshot::read();
    let start = Instant::now();
    std::thread::sleep(window);
    let after = ProcSnapshot::read();
    let elapsed = start.elapsed();
    let excluded = match exclude_root {
        Some(root) => before
            .tree_of(root)
            .union(&after.tree_of(root))
            .copied()
            .collect(),
        None => HashSet::new(),
    };
    HostCheck {
        load_avg: load_avg(),
        online_cpus: crate::header::online_cpus(),
        window_ms: u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
        busy: busy_between(&before, &after, elapsed, &excluded),
    }
}

/// 1, 5 and 15-minute load averages from `/proc/loadavg`.
pub fn load_avg() -> Option<[f64; 3]> {
    let text = fs::read_to_string("/proc/loadavg").ok()?;
    let mut it = text.split_whitespace().map(|s| s.parse::<f64>().ok());
    Some([it.next()??, it.next()??, it.next()??])
}

/// Aggregate CPU ticks from the `cpu` line of `/proc/stat`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuTicks {
    pub steal: u64,
    /// user + nice + system + idle + iowait + irq + softirq + steal; guest
    /// time is already included in user.
    pub total: u64,
}

impl CpuTicks {
    pub fn read() -> Option<Self> {
        let text = fs::read_to_string("/proc/stat").ok()?;
        Self::parse(text.lines().find(|l| l.starts_with("cpu "))?)
    }

    pub fn parse(line: &str) -> Option<Self> {
        let values: Vec<u64> = line
            .split_whitespace()
            .skip(1)
            .take(8)
            .map(|v| v.parse().ok())
            .collect::<Option<_>>()?;
        (values.len() == 8).then(|| CpuTicks {
            steal: values[7],
            total: values.iter().sum(),
        })
    }

    /// Steal between two readings, as ticks and as a fraction of all CPU time.
    pub fn steal_since(self, before: CpuTicks) -> Steal {
        let steal_ticks = self.steal.saturating_sub(before.steal);
        let total_ticks = self.total.saturating_sub(before.total);
        let fraction = if total_ticks == 0 {
            0.0
        } else {
            steal_ticks as f64 / total_ticks as f64
        };
        Steal {
            steal_ticks,
            total_ticks,
            fraction,
        }
    }
}
