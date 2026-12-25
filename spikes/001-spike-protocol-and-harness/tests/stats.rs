//! Task 2.1: summary statistics on hand-computed inputs.

#![allow(
    clippy::unwrap_used,
    reason = "test helpers; `allow-unwrap-in-tests` covers only `#[test]` functions"
)]

use spike_harness::stats::{Summary, summarize};

#[test]
fn odd_count() {
    // sorted 1,3,5; deviations from 3 are 2,0,2 -> median 2
    let s = summarize(&[5, 1, 3]).unwrap();
    assert_eq!(
        s,
        Summary {
            n: 3,
            min: 1,
            median: 3.0,
            max: 5,
            mad: 2.0,
            range_over_median: 4.0 / 3.0
        }
    );
}

#[test]
fn even_count_averages_the_middle_pair() {
    // sorted 1,2,3,4; median 2.5; deviations 1.5,0.5,0.5,1.5 -> median 1.0
    let s = summarize(&[4, 1, 3, 2]).unwrap();
    assert_eq!(
        s,
        Summary {
            n: 4,
            min: 1,
            median: 2.5,
            max: 4,
            mad: 1.0,
            range_over_median: 1.2
        }
    );
}

#[test]
fn single_sample() {
    let s = summarize(&[7]).unwrap();
    assert_eq!(
        s,
        Summary {
            n: 1,
            min: 7,
            median: 7.0,
            max: 7,
            mad: 0.0,
            range_over_median: 0.0
        }
    );
}

#[test]
fn constant_samples() {
    let s = summarize(&[3, 3, 3]).unwrap();
    assert_eq!(
        s,
        Summary {
            n: 3,
            min: 3,
            median: 3.0,
            max: 3,
            mad: 0.0,
            range_over_median: 0.0
        }
    );
}

#[test]
fn no_samples() {
    assert_eq!(summarize(&[]), None);
}
