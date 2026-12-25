//! Task 3.3: paired ratios on fixed samples with hand-computed values.

#![allow(
    clippy::unwrap_used,
    reason = "test helpers; `allow-unwrap-in-tests` covers only `#[test]` functions"
)]

use spike_harness::pair::summarize;
use spike_harness::record::{Cell, Outcome, Phase, Sample};

fn cell(candidate: &str, round: u32, outcome: Outcome, samples: &[u64]) -> Cell {
    let mut all = vec![Sample {
        ns: 1_000,
        warmup: true,
    }];
    all.extend(samples.iter().map(|&ns| Sample { ns, warmup: false }));
    Cell {
        candidate: candidate.into(),
        round: Some(round),
        seq: None,
        workload: "w".into(),
        dataset: "d".into(),
        dataset_identity: String::new(),
        outcome,
        message: None,
        phases: vec![Phase {
            name: "query".into(),
            repeated: true,
            samples: all,
            summary: None,
            peak_rss: None,
        }],
        build: None,
        steal: None,
        exit_code: Some(0),
        wall_ns: None,
    }
}

#[test]
fn ratios_of_medians_per_round_and_overall_skip_non_pass_cells() {
    let cells = vec![
        // Round 0, A-B-B-A. a pooled [10,12,14,16] -> 13; b pooled [13 x4] -> 13.
        cell("a", 0, Outcome::Pass, &[10, 12]),
        cell("b", 0, Outcome::Pass, &[13, 13]),
        cell("b", 0, Outcome::Pass, &[13, 13]),
        cell("a", 0, Outcome::Pass, &[14, 16]),
        // Round 1. a pooled [20 x4] -> 20; b: only [22,22] pass -> 22.
        cell("a", 1, Outcome::Pass, &[20, 20]),
        cell("b", 1, Outcome::Pass, &[22, 22]),
        cell("b", 1, Outcome::Mismatch, &[1, 1]),
        cell("a", 1, Outcome::Pass, &[20, 20]),
    ];
    let labels = vec!["a".to_owned(), "b".to_owned()];
    let summaries = summarize(&cells, "a", &labels, 2);
    assert_eq!(summaries.len(), 1);
    let s = &summaries[0];
    assert_eq!(
        (s.baseline.as_str(), s.candidate.as_str(), s.phase.as_str()),
        ("a", "b", "query")
    );

    let close = |x: Option<f64>, y: f64| (x.unwrap() - y).abs() < 1e-12;
    assert!(close(s.per_round[0], 1.0), "{s:?}");
    assert!(close(s.per_round[1], 1.1), "{s:?}");
    // Overall: a pooled [10,12,14,16,20,20,20,20] -> 18; b [13 x4, 22, 22] -> 13.
    assert!(close(s.overall, 13.0 / 18.0), "{s:?}");
    assert!(close(s.round_min, 1.0) && close(s.round_max, 1.1), "{s:?}");
    assert_eq!(s.excluded.len(), 1);
    assert_eq!(
        (
            s.excluded[0].candidate.as_str(),
            s.excluded[0].round,
            s.excluded[0].outcome
        ),
        ("b", Some(1), Outcome::Mismatch)
    );
}

#[test]
fn a_round_without_pass_cells_has_no_ratio() {
    let cells = vec![
        cell("a", 0, Outcome::Pass, &[10]),
        cell("b", 0, Outcome::Timeout, &[]),
        cell("b", 0, Outcome::Error, &[]),
        cell("a", 0, Outcome::Pass, &[10]),
    ];
    let labels = vec!["a".to_owned(), "b".to_owned()];
    let s = &summarize(&cells, "a", &labels, 1)[0];
    assert_eq!(s.per_round, vec![None]);
    assert_eq!(s.overall, None);
    assert_eq!(s.excluded.len(), 2);
}
