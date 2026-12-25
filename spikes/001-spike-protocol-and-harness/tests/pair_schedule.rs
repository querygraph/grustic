//! Task 3.2: the paired schedule.

#![allow(
    clippy::unwrap_used,
    reason = "test helpers; `allow-unwrap-in-tests` covers only `#[test]` functions"
)]

use spike_harness::pair::schedule;

fn letters(order: &[(u32, usize)]) -> String {
    order
        .iter()
        .map(|&(_, c)| char::from(b'A' + c as u8))
        .collect()
}

#[test]
fn two_candidates_run_abba_every_round() {
    assert_eq!(letters(&schedule(2, 2)), "ABBAABBA");
}

#[test]
fn more_than_two_candidates_rotate_the_starting_candidate() {
    assert_eq!(letters(&schedule(3, 3)), "ABCCBABCAACBCABBAC");
}

#[test]
fn one_candidate_runs_twice_per_round() {
    assert_eq!(schedule(1, 2), vec![(0, 0), (0, 0), (1, 0), (1, 0)]);
}
