//! Summary statistics over raw timing samples (design D3).

use serde::{Deserialize, Serialize};

/// Summary of measured samples, in nanoseconds.
///
/// `mad` is the median absolute deviation from the median. `range_over_median`
/// is `(max - min) / median`, the dispersion Grust reported for paired runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    pub n: usize,
    pub min: u64,
    pub median: f64,
    pub max: u64,
    pub mad: f64,
    pub range_over_median: f64,
}

/// Summarizes samples; `None` when there are none.
pub fn summarize(samples: &[u64]) -> Option<Summary> {
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let (&min, &max) = (sorted.first()?, sorted.last()?);
    let median = median_of_sorted(&sorted.iter().map(|&s| s as f64).collect::<Vec<_>>());
    let mut deviations: Vec<f64> = sorted.iter().map(|&s| (s as f64 - median).abs()).collect();
    deviations.sort_unstable_by(f64::total_cmp);
    let mad = median_of_sorted(&deviations);
    let range_over_median = if median > 0.0 {
        (max - min) as f64 / median
    } else {
        0.0
    };
    Some(Summary {
        n: sorted.len(),
        min,
        median,
        max,
        mad,
        range_over_median,
    })
}

/// Median of a sorted slice; the mean of the two middle values when the length
/// is even. Callers pass a non-empty slice.
fn median_of_sorted(sorted: &[f64]) -> f64 {
    let mid = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        sorted[mid]
    } else {
        (sorted[mid - 1] + sorted[mid]) / 2.0
    }
}

/// Median of unsorted samples; `None` when empty.
pub fn median(samples: &[u64]) -> Option<f64> {
    summarize(samples).map(|s| s.median)
}
