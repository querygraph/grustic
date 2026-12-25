//! Paired schedule and paired ratios (design D4).

use std::collections::BTreeSet;

use crate::record::{Cell, ExcludedCell, Outcome, PairSummary};
use crate::stats::median;

/// Execution order as `(round, candidate index)`.
///
/// Each round runs the candidates forward and then in reverse (A-B-B-A), so
/// drift within a round affects both sides equally. With more than two
/// candidates, round `r` starts from candidate `r mod n`, so each candidate
/// takes every position over enough rounds.
pub fn schedule(candidates: usize, rounds: u32) -> Vec<(u32, usize)> {
    let mut order = Vec::new();
    for round in 0..rounds {
        let shift = if candidates > 2 {
            round as usize % candidates
        } else {
            0
        };
        let forward: Vec<usize> = (0..candidates).map(|i| (i + shift) % candidates).collect();
        order.extend(forward.iter().map(|&c| (round, c)));
        order.extend(forward.iter().rev().map(|&c| (round, c)));
    }
    order
}

/// Ratios of each candidate's median to the baseline's, per round and over
/// all rounds, for every (workload, dataset, phase) the baseline measured.
///
/// Only `pass` cells enter ratios; every other cell of the two candidates is
/// listed in `excluded`. A ratio is null when either side has no `pass`
/// samples for it.
pub fn summarize(
    cells: &[Cell],
    baseline: &str,
    candidates: &[String],
    rounds: u32,
) -> Vec<PairSummary> {
    let keys: BTreeSet<(String, String, String)> = cells
        .iter()
        .filter(|c| c.candidate == baseline)
        .flat_map(|c| {
            c.phases
                .iter()
                .map(|p| (c.workload.clone(), c.dataset.clone(), p.name.clone()))
        })
        .collect();
    let mut out = Vec::new();
    for candidate in candidates.iter().filter(|c| c.as_str() != baseline) {
        for (workload, dataset, phase) in &keys {
            let samples = |who: &str, round: Option<u32>| -> Vec<u64> {
                cells
                    .iter()
                    .filter(|c| c.candidate == who && c.outcome == Outcome::Pass)
                    .filter(|c| &c.workload == workload && &c.dataset == dataset)
                    .filter(|c| round.is_none() || c.round == round)
                    .flat_map(|c| c.phases.iter().filter(|p| &p.name == phase))
                    .flat_map(|p| p.samples.iter().filter(|s| !s.warmup).map(|s| s.ns))
                    .collect()
            };
            let ratio = |round: Option<u32>| -> Option<f64> {
                let base = median(&samples(baseline, round))?;
                let cand = median(&samples(candidate, round))?;
                (base > 0.0).then(|| cand / base)
            };
            let per_round: Vec<Option<f64>> = (0..rounds).map(|r| ratio(Some(r))).collect();
            let present: Vec<f64> = per_round.iter().flatten().copied().collect();
            let excluded = cells
                .iter()
                .filter(|c| c.candidate == baseline || &c.candidate == candidate)
                .filter(|c| c.outcome != Outcome::Pass)
                // A child that produced no cell record has an empty workload;
                // it is listed under every workload of its candidate.
                .filter(|c| {
                    c.workload.is_empty() || (&c.workload == workload && &c.dataset == dataset)
                })
                .map(|c| ExcludedCell {
                    candidate: c.candidate.clone(),
                    round: c.round,
                    outcome: c.outcome,
                })
                .collect();
            out.push(PairSummary {
                workload: workload.clone(),
                dataset: dataset.clone(),
                phase: phase.clone(),
                baseline: baseline.to_owned(),
                candidate: candidate.clone(),
                overall: ratio(None),
                round_min: present.iter().copied().reduce(f64::min),
                round_max: present.iter().copied().reduce(f64::max),
                per_round,
                excluded,
            });
        }
    }
    out
}
