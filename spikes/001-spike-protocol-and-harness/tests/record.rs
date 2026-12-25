//! Task 2.5: result records round-trip, files are never overwritten, and the
//! host class has no default.

#![allow(
    clippy::unwrap_used,
    reason = "test helpers; `allow-unwrap-in-tests` covers only `#[test]` functions"
)]

use spike_harness::Error;
use spike_harness::header::{RunParams, run_header};
use spike_harness::record::{
    AllocPhase, AllocRecord, Cell, ExcludedCell, HostClass, Outcome, PairSummary, PeakRss, Phase,
    Record, ResultsWriter, Sample, Steal, from_line, read_records, to_line,
};
use spike_harness::stats::summarize;

fn sample_records() -> Vec<Record> {
    let header = run_header(
        RunParams {
            label: "test".into(),
            host_class: HostClass::Shared,
            candidates: vec![],
            rounds: 2,
            allow_busy_host: false,
        },
        None,
    );
    let cell = Cell {
        candidate: "a".into(),
        round: Some(0),
        seq: Some(1),
        workload: "degrees".into(),
        dataset: "sf0.1".into(),
        dataset_identity: "manifest:abc".into(),
        outcome: Outcome::Mismatch,
        message: Some("wrong count".into()),
        phases: vec![Phase {
            name: "query:degrees".into(),
            repeated: true,
            samples: vec![
                Sample {
                    ns: 10,
                    warmup: true,
                },
                Sample {
                    ns: 7,
                    warmup: false,
                },
            ],
            summary: summarize(&[7]),
            peak_rss: Some(PeakRss {
                hwm_kib: 2,
                rss_kib: 1,
            }),
        }],
        build: None,
        steal: Some(Steal {
            steal_ticks: 1,
            total_ticks: 400,
            fraction: 0.0025,
        }),
        exit_code: Some(0),
        wall_ns: Some(99),
    };
    let alloc = AllocRecord {
        candidate: "a".into(),
        workload: "degrees".into(),
        dataset: "sf0.1".into(),
        phases: vec![AllocPhase {
            name: "load".into(),
            allocations: 3,
            deallocations: 2,
            reallocations: 1,
            bytes_allocated: 300,
            bytes_deallocated: 200,
            bytes_reallocated: -4,
        }],
    };
    let pair = PairSummary {
        workload: "degrees".into(),
        dataset: "sf0.1".into(),
        phase: "query:degrees".into(),
        baseline: "a".into(),
        candidate: "b".into(),
        per_round: vec![Some(1.01), None],
        overall: Some(1.01),
        round_min: Some(1.01),
        round_max: Some(1.01),
        excluded: vec![ExcludedCell {
            candidate: "a".into(),
            round: Some(1),
            outcome: Outcome::Timeout,
        }],
    };
    vec![
        Record::Run(header),
        Record::Cell(cell),
        Record::Alloc(alloc),
        Record::Pair(pair),
    ]
}

#[test]
fn every_record_kind_round_trips_through_json() {
    for record in sample_records() {
        let line = to_line(&record).unwrap();
        assert!(!line.contains('\n'));
        assert_eq!(from_line(&line).unwrap(), record, "{line}");
    }
}

#[test]
fn every_outcome_has_its_own_name() {
    let names: Vec<String> = [
        Outcome::Pass,
        Outcome::Mismatch,
        Outcome::Refused,
        Outcome::Timeout,
        Outcome::Error,
    ]
    .iter()
    .map(|o| serde_json::to_string(o).unwrap())
    .collect();
    assert_eq!(
        names,
        [
            "\"pass\"",
            "\"mismatch\"",
            "\"refused\"",
            "\"timeout\"",
            "\"error\""
        ]
    );
}

#[test]
fn records_have_a_kind_tag_and_schema_version() {
    let line = to_line(&sample_records()[0]).unwrap();
    let value: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(value["kind"], "run");
    assert_eq!(value["schema_version"], 1);
    assert_eq!(value["host_class"], "shared");
}

#[test]
fn writer_refuses_to_overwrite_an_existing_file() {
    let dir = std::env::temp_dir().join(format!("spike-record-{}", std::process::id()));
    let path = dir.join("results.jsonl");
    let _ = std::fs::remove_dir_all(&dir);

    let mut writer = ResultsWriter::create(&path).unwrap();
    for record in sample_records() {
        writer.write(&record).unwrap();
    }
    writer.finish().unwrap();
    assert_eq!(read_records(&path).unwrap(), sample_records());

    assert!(matches!(
        ResultsWriter::create(&path),
        Err(Error::ResultsExist(_))
    ));
    // The existing results are untouched.
    assert_eq!(read_records(&path).unwrap(), sample_records());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn host_class_has_no_default() {
    let line = to_line(&sample_records()[0]).unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&line).unwrap();
    value.as_object_mut().unwrap().remove("host_class");
    let missing = serde_json::to_string(&value).unwrap();
    assert!(
        from_line(&missing).is_err(),
        "a run header without host_class must not decode"
    );

    assert!("".parse::<HostClass>().is_err());
    assert_eq!(
        "dedicated".parse::<HostClass>().unwrap(),
        HostClass::Dedicated
    );
    assert_eq!("shared".parse::<HostClass>().unwrap(), HostClass::Shared);
}
