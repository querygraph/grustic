//! Task 2.2: the phase runner's call counts and records.

#![allow(
    clippy::unwrap_used,
    reason = "test helpers; `allow-unwrap-in-tests` covers only `#[test]` functions"
)]
#![cfg(not(feature = "count-allocations"))]

use std::cell::Cell as Counter;

use spike_harness::record::{Outcome, Record};
use spike_harness::runner::{CellInfo, RunConfig, Runner};

#[test]
fn query_phase_runs_warmups_plus_repetitions_and_build_runs_once() {
    let builds = Counter::new(0);
    let queries = Counter::new(0);
    let mut runner = Runner::new(RunConfig {
        warmups: 2,
        repetitions: 5,
    });

    let built = runner.once("build", || {
        builds.set(builds.get() + 1);
        vec![1u64, 2, 3]
    });
    let sum = runner.repeat("query:sum", &built, |v| {
        queries.set(queries.get() + 1);
        v.iter().sum::<u64>()
    });

    assert_eq!(builds.get(), 1);
    assert_eq!(queries.get(), 7);
    assert_eq!(sum, 6);

    let info = CellInfo {
        workload: "w".into(),
        dataset: "d".into(),
        dataset_identity: "id".into(),
    };
    let Record::Cell(cell) = runner.finish(info, Outcome::Pass, None) else {
        panic!("expected a cell")
    };
    assert_eq!(cell.phases.len(), 2);
    let build = &cell.phases[0];
    assert!(!build.repeated);
    assert_eq!(build.samples.len(), 1);
    let query = &cell.phases[1];
    assert!(query.repeated);
    assert_eq!(query.samples.iter().filter(|s| s.warmup).count(), 2);
    assert_eq!(query.samples.iter().filter(|s| !s.warmup).count(), 5);
    // The first samples are the warmups; the summary covers only measured ones.
    assert!(query.samples[..2].iter().all(|s| s.warmup));
    assert_eq!(query.summary.as_ref().unwrap().n, 5);
    assert_eq!(cell.outcome, Outcome::Pass);
    assert!(cell.build.is_some());
}
