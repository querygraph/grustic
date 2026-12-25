//! Task 2.4: the counting pass sees allocations on spawned threads.

#![allow(
    clippy::unwrap_used,
    reason = "test helpers; `allow-unwrap-in-tests` covers only `#[test]` functions"
)]
#![cfg(feature = "count-allocations")]

use spike_harness::record::{Outcome, Record};
use spike_harness::runner::{CellInfo, RunConfig, Runner};

#[test]
fn counting_build_counts_allocations_on_spawned_threads() {
    let mut runner = Runner::new(RunConfig::default());
    runner.once("spawned", || {
        std::thread::spawn(|| std::hint::black_box(Vec::<u8>::with_capacity(1 << 20)).capacity())
            .join()
            .unwrap()
    });
    let info = CellInfo {
        workload: "w".into(),
        dataset: "d".into(),
        dataset_identity: "id".into(),
    };
    let Record::Alloc(alloc) = runner.finish(info, Outcome::Pass, None) else {
        panic!("a counting build must emit an alloc record, not timings")
    };
    let phase = &alloc.phases[0];
    assert_eq!(phase.name, "spawned");
    assert!(phase.allocations >= 1, "{phase:?}");
    assert!(phase.bytes_allocated >= 1 << 20, "{phase:?}");
}
