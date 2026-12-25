//! Task 3.2: `spike-pair` runs A-B-B-A rounds, refuses on a busy host and on
//! a held heavy-job lock. Child commands are `cat` over prepared cell files.

#![allow(
    clippy::unwrap_used,
    reason = "test helpers; `allow-unwrap-in-tests` covers only `#[test]` functions"
)]
#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use spike_harness::record::{Cell, Outcome, Record, read_records, to_line};

const SPIKE_PAIR: &str = env!("CARGO_BIN_EXE_spike-pair");

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("spike-pair-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_cell(dir: &Path, name: &str, ns: u64) -> PathBuf {
    let cell = Cell {
        candidate: String::new(),
        round: None,
        seq: None,
        workload: "toy".into(),
        dataset: "none".into(),
        dataset_identity: "none".into(),
        outcome: Outcome::Pass,
        message: None,
        phases: vec![spike_harness::record::Phase {
            name: "query".into(),
            repeated: true,
            samples: vec![spike_harness::record::Sample { ns, warmup: false }],
            summary: None,
            peak_rss: None,
        }],
        build: None,
        steal: None,
        exit_code: None,
        wall_ns: None,
    };
    let path = dir.join(format!("{name}.json"));
    std::fs::write(&path, to_line(&Record::Cell(cell)).unwrap() + "\n").unwrap();
    path
}

fn spike_pair(data: &Path, args: &[String]) -> Command {
    let mut cmd = Command::new(SPIKE_PAIR);
    cmd.env("GRUSTIC_SPIKE_DATA", data).args(args);
    cmd
}

fn run(cmd: &mut Command) -> Output {
    cmd.output().unwrap()
}

#[test]
fn two_rounds_run_in_abba_order_and_ratios_are_written() {
    let dir = temp_dir("order");
    let a = write_cell(&dir, "a", 100);
    let b = write_cell(&dir, "b", 110);
    let out = dir.join("results/order.jsonl");
    let args: Vec<String> = vec![
        "--host-class".into(),
        "shared".into(),
        "--allow-busy-host".into(),
        "--out".into(),
        out.display().to_string(),
        "--candidate".into(),
        format!("a=cat {}", a.display()),
        "--candidate".into(),
        format!("b=cat {}", b.display()),
    ];
    let output = run(&mut spike_pair(&dir, &args));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let records = read_records(&out).unwrap();
    assert!(matches!(records[0], Record::Run(_)));
    let mut cells: Vec<&Cell> = records
        .iter()
        .filter_map(|r| {
            if let Record::Cell(c) = r {
                Some(c)
            } else {
                None
            }
        })
        .collect();
    cells.sort_by_key(|c| c.seq);
    let order: String = cells.iter().map(|c| c.candidate.as_str()).collect();
    assert_eq!(order, "abbaabba");
    assert_eq!(
        cells.iter().map(|c| c.round.unwrap()).collect::<Vec<_>>(),
        [0, 0, 0, 0, 1, 1, 1, 1]
    );
    assert!(
        cells
            .iter()
            .all(|c| c.outcome == Outcome::Pass && c.steal.is_some())
    );

    let pairs: Vec<_> = records
        .iter()
        .filter_map(|r| {
            if let Record::Pair(p) = r {
                Some(p)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(pairs.len(), 1);
    assert!((pairs[0].overall.unwrap() - 1.1).abs() < 1e-12);
    let Record::Run(header) = &records[0] else {
        unreachable!()
    };
    assert!(header.preflight.is_some() && header.postflight.is_some());

    // Results are never overwritten.
    let again = run(&mut spike_pair(&dir, &args));
    assert!(!again.status.success());
    assert!(String::from_utf8_lossy(&again.stderr).contains("never overwritten"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_second_concurrent_run_refuses_on_the_lock() {
    let dir = temp_dir("lock");
    let first_args: Vec<String> = vec![
        "--host-class".into(),
        "shared".into(),
        "--allow-busy-host".into(),
        "--rounds".into(),
        "1".into(),
        "--out".into(),
        dir.join("first.jsonl").display().to_string(),
        "--candidate".into(),
        "slow=sleep 3".into(),
    ];
    let mut first = spike_pair(&dir, &first_args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    // The first run takes the lock before its 1-second preflight.
    std::thread::sleep(Duration::from_millis(500));
    let mut second_args = first_args.clone();
    second_args[6] = dir.join("second.jsonl").display().to_string();
    let second = run(&mut spike_pair(&dir, &second_args));
    let _ = first.kill();
    let _ = first.wait();

    assert!(!second.status.success());
    assert!(
        String::from_utf8_lossy(&second.stderr).contains("another heavy job holds"),
        "{second:?}"
    );
    assert!(!dir.join("second.jsonl").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn preflight_refuses_a_busy_host_and_keeps_the_refusal() {
    let dir = temp_dir("busy");
    let mut busy = Command::new("sh")
        .args(["-c", "while :; do :; done"])
        .spawn()
        .unwrap();
    let a = write_cell(&dir, "a", 100);
    let out = dir.join("busy.jsonl");
    let args: Vec<String> = vec![
        "--host-class".into(),
        "dedicated".into(),
        "--out".into(),
        out.display().to_string(),
        "--candidate".into(),
        format!("a=cat {}", a.display()),
    ];
    let output = run(&mut spike_pair(&dir, &args));
    let busy_pid = busy.id();
    let _ = busy.kill();
    let _ = busy.wait();

    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("host is busy"));
    let records = read_records(&out).unwrap();
    assert_eq!(records.len(), 1, "a refusal stores only the header");
    let Record::Run(header) = &records[0] else {
        panic!("expected a run header")
    };
    assert!(
        header
            .preflight
            .as_ref()
            .unwrap()
            .busy
            .iter()
            .any(|b| b.pid == busy_pid)
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_failing_child_is_recorded_as_an_error_cell() {
    let dir = temp_dir("fail");
    let out = dir.join("fail.jsonl");
    let args: Vec<String> = vec![
        "--host-class".into(),
        "shared".into(),
        "--allow-busy-host".into(),
        "--rounds".into(),
        "1".into(),
        "--out".into(),
        out.display().to_string(),
        "--candidate".into(),
        "broken=false".into(),
    ];
    let output = run(&mut spike_pair(&dir, &args));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let records = read_records(&out).unwrap();
    let cells: Vec<&Cell> = records
        .iter()
        .filter_map(|r| {
            if let Record::Cell(c) = r {
                Some(c)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(cells.len(), 2);
    assert!(
        cells
            .iter()
            .all(|c| c.outcome == Outcome::Error && c.exit_code == Some(1))
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn host_class_is_required() {
    let dir = temp_dir("class");
    let output = run(&mut spike_pair(&dir, &["--print-header".to_owned()]));
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--host-class"));
    std::fs::remove_dir_all(&dir).unwrap();
}
