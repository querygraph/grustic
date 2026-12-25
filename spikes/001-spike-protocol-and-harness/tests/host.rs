//! Task 3.1: host checks see busy processes outside the run and nothing on
//! an idle sample; CPU steal is computed from `/proc/stat` deltas.

#![allow(
    clippy::unwrap_used,
    reason = "test helpers; `allow-unwrap-in-tests` covers only `#[test]` functions"
)]
#![cfg(target_os = "linux")]

use std::collections::{HashMap, HashSet};
use std::process::{Child, Command};
use std::time::Duration;

use spike_harness::host::{CpuTicks, ProcSnapshot, busy_between, check};

struct KillOnDrop(Child);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn busy_loop() -> KillOnDrop {
    KillOnDrop(
        Command::new("sh")
            .args(["-c", "while :; do :; done"])
            .spawn()
            .unwrap(),
    )
}

#[test]
fn busy_process_outside_the_run_is_reported() {
    let child = busy_loop();
    let pid = child.0.id();
    // Excluding nothing makes the loop a process outside the run.
    let report = check(Duration::from_secs(1), None);
    let found = report
        .busy
        .iter()
        .find(|b| b.pid == pid)
        .unwrap_or_else(|| panic!("{report:?}"));
    assert!(found.cores > 0.5, "{found:?}");
    assert!((1000..3000).contains(&report.window_ms), "{report:?}");
}

#[test]
fn the_runs_own_process_tree_is_excluded() {
    let child = busy_loop();
    let pid = child.0.id();
    let report = check(Duration::from_secs(1), Some(std::process::id()));
    assert!(report.busy.iter().all(|b| b.pid != pid), "{report:?}");
}

#[test]
fn a_sleeping_process_is_not_busy() {
    let child = KillOnDrop(Command::new("sleep").arg("5").spawn().unwrap());
    let report = check(Duration::from_secs(1), None);
    assert!(
        report.busy.iter().all(|b| b.pid != child.0.id()),
        "{report:?}"
    );
}

#[test]
fn an_idle_sample_reports_no_busy_process() {
    let snapshot = ProcSnapshot {
        procs: HashMap::from([
            (10, ("idle".to_owned(), 500, 1)),
            (11, ("light".to_owned(), 40, 1)),
        ]),
    };
    let mut later = snapshot.clone();
    // 40 ticks over one second is 0.4 cores, under the 0.5 threshold.
    later.procs.insert(11, ("light".to_owned(), 80, 1));
    assert!(busy_between(&snapshot, &later, Duration::from_secs(1), &HashSet::new()).is_empty());

    // 60 more ticks in a second is 0.6 cores: busy.
    later.procs.insert(10, ("idle".to_owned(), 560, 1));
    let busy = busy_between(&snapshot, &later, Duration::from_secs(1), &HashSet::new());
    assert_eq!(busy.len(), 1);
    assert_eq!(busy[0].pid, 10);
    assert!((busy[0].cores - 0.6).abs() < 1e-9);
}

#[test]
fn process_tree_includes_descendants_only() {
    let snapshot = ProcSnapshot {
        procs: HashMap::from([
            (1, ("init".to_owned(), 0, 0)),
            (10, ("run".to_owned(), 0, 1)),
            (11, ("child".to_owned(), 0, 10)),
            (12, ("grandchild".to_owned(), 0, 11)),
            (20, ("other".to_owned(), 0, 1)),
        ]),
    };
    assert_eq!(snapshot.tree_of(10), HashSet::from([10, 11, 12]));
}

#[test]
fn steal_is_a_fraction_of_all_cpu_ticks() {
    let before = CpuTicks::parse("cpu  100 0 50 800 10 0 0 40 0 0").unwrap();
    let after = CpuTicks::parse("cpu  200 0 100 1600 20 0 0 80 0 0").unwrap();
    let steal = after.steal_since(before);
    assert_eq!(steal.steal_ticks, 40);
    assert_eq!(steal.total_ticks, 1000);
    assert!((steal.fraction - 0.04).abs() < 1e-12);
    assert!(CpuTicks::read().is_some());
}
