//! Task 2.3: per-phase peak RSS. Alone in its test binary so no other test
//! allocates concurrently.

#![allow(
    clippy::unwrap_used,
    reason = "test helpers; `allow-unwrap-in-tests` covers only `#[test]` functions"
)]
#![cfg(target_os = "linux")]
#![cfg(not(feature = "count-allocations"))]

use spike_harness::record::{Outcome, Record};
use spike_harness::runner::{CellInfo, RunConfig, Runner};

const MIB: usize = 1024 * 1024;

#[test]
fn peak_rss_is_attributed_to_the_allocating_phase() {
    let mut runner = Runner::new(RunConfig {
        warmups: 0,
        repetitions: 1,
    });
    runner.once("allocate", || {
        // Touch every page so it becomes resident.
        let v = vec![1u8; 256 * MIB];
        v.iter().step_by(4096).map(|&b| u64::from(b)).sum::<u64>()
    });
    runner.once("idle", || 0u64);

    let info = CellInfo {
        workload: "w".into(),
        dataset: "d".into(),
        dataset_identity: "id".into(),
    };
    let Record::Cell(cell) = runner.finish(info, Outcome::Pass, None) else {
        panic!("expected a cell")
    };
    let allocate = cell.phases[0].peak_rss.expect("peak RSS on Linux");
    let idle = cell.phases[1].peak_rss.expect("peak RSS on Linux");
    let threshold_kib = 200 * 1024;
    // The idle phase starts after the 256 MiB buffer is freed, so its peak is
    // the baseline the allocating phase must exceed.
    assert!(
        allocate.hwm_kib - idle.hwm_kib >= threshold_kib,
        "allocate {allocate:?} idle {idle:?}"
    );
}
