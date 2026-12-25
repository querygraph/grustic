//! In-process phase runner (design D3).
//!
//! A spike binary is one cell: it runs named phases through a [`Runner`] and
//! prints the resulting records as JSON Lines on stdout, where `spike-pair`
//! collects them. `load` and `build` phases run once; query phases run the
//! configured warmups and repetitions and receive the built value by
//! reference, so they never rebuild it.

use std::hint::black_box;
use std::io::Write;
use std::time::Instant;

use crate::error::{Error, Result};
use crate::record::{AllocPhase, AllocRecord, Cell, Outcome, Phase, Record, Sample};
use crate::{alloc, header, rss, stats};

/// Warmups and measured repetitions for repeated phases.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunConfig {
    /// Recorded and flagged, never dropped: first-in-process cost is information.
    pub warmups: u32,
    pub repetitions: u32,
}

impl Default for RunConfig {
    fn default() -> Self {
        RunConfig {
            warmups: 1,
            repetitions: 10,
        }
    }
}

impl RunConfig {
    /// Reads `SPIKE_WARMUPS` and `SPIKE_REPETITIONS`, defaulting to 1 and 10.
    pub fn from_env() -> Result<Self> {
        let default = RunConfig::default();
        let read = |key: &str, fallback: u32| match std::env::var(key) {
            Ok(v) => v
                .parse()
                .map_err(|_| Error::Usage(format!("{key} must be an integer, got {v:?}"))),
            Err(_) => Ok(fallback),
        };
        let config = RunConfig {
            warmups: read("SPIKE_WARMUPS", default.warmups)?,
            repetitions: read("SPIKE_REPETITIONS", default.repetitions)?,
        };
        if config.repetitions == 0 {
            return Err(Error::Usage("SPIKE_REPETITIONS must be at least 1".into()));
        }
        Ok(config)
    }
}

/// Measures the phases of one cell.
///
/// In a `count-allocations` build every phase runs exactly once under the
/// allocation counter and no timings are recorded.
pub struct Runner {
    config: RunConfig,
    phases: Vec<Phase>,
    alloc_phases: Vec<AllocPhase>,
}

impl Runner {
    pub fn new(config: RunConfig) -> Self {
        Runner {
            config: RunConfig {
                repetitions: config.repetitions.max(1),
                ..config
            },
            phases: Vec::new(),
            alloc_phases: Vec::new(),
        }
    }

    /// Runs a phase once, such as `load` or `build`, and returns its value.
    pub fn once<T>(&mut self, name: &str, f: impl FnOnce() -> T) -> T {
        if alloc::ENABLED {
            let (value, counts) = alloc::count(name, f);
            self.alloc_phases.push(counts);
            return value;
        }
        let rss_reset = rss::reset_peak();
        let start = Instant::now();
        let value = black_box(f());
        let ns = elapsed_ns(start);
        self.push_phase(name, false, vec![Sample { ns, warmup: false }], rss_reset);
        value
    }

    /// Runs a query phase `warmups + repetitions` times over `input` and
    /// returns the last result, so the caller can check it against an oracle.
    pub fn repeat<I: ?Sized, R>(&mut self, name: &str, input: &I, mut f: impl FnMut(&I) -> R) -> R {
        if alloc::ENABLED {
            let (value, counts) = alloc::count(name, || f(input));
            self.alloc_phases.push(counts);
            return value;
        }
        let rss_reset = rss::reset_peak();
        let mut samples = Vec::new();
        let mut last = None;
        let total = self.config.warmups + self.config.repetitions;
        for i in 0..total {
            // Drop the previous result outside the timed region.
            drop(last.take());
            let start = Instant::now();
            let value = black_box(f(black_box(input)));
            samples.push(Sample {
                ns: elapsed_ns(start),
                warmup: i < self.config.warmups,
            });
            last = Some(value);
        }
        self.push_phase(name, true, samples, rss_reset);
        // `total >= 1` because repetitions are clamped to at least one.
        last.unwrap_or_else(|| f(input))
    }

    fn push_phase(&mut self, name: &str, repeated: bool, samples: Vec<Sample>, rss_reset: bool) {
        let measured: Vec<u64> = samples.iter().filter(|s| !s.warmup).map(|s| s.ns).collect();
        self.phases.push(Phase {
            name: name.to_owned(),
            repeated,
            summary: stats::summarize(&measured),
            peak_rss: if rss_reset { rss::read() } else { None },
            samples,
        });
    }

    /// Ends the cell. A timing build yields one `cell` record; a counting
    /// build yields one `alloc` record.
    pub fn finish(self, cell: CellInfo, outcome: Outcome, message: Option<String>) -> Record {
        if alloc::ENABLED {
            return Record::Alloc(AllocRecord {
                candidate: String::new(),
                workload: cell.workload,
                dataset: cell.dataset,
                phases: self.alloc_phases,
            });
        }
        Record::Cell(Cell {
            candidate: String::new(),
            round: None,
            seq: None,
            workload: cell.workload,
            dataset: cell.dataset,
            dataset_identity: cell.dataset_identity,
            outcome,
            message,
            phases: self.phases,
            build: Some(header::build_info()),
            steal: None,
            exit_code: None,
            wall_ns: None,
        })
    }
}

/// What a cell measured: workload, dataset and the dataset's identity.
#[derive(Debug, Clone)]
pub struct CellInfo {
    pub workload: String,
    pub dataset: String,
    pub dataset_identity: String,
}

/// Prints a record as one JSON line on stdout for `spike-pair` to collect.
pub fn emit(record: &Record) -> Result<()> {
    let line = crate::record::to_line(record)?;
    let mut out = std::io::stdout().lock();
    writeln!(out, "{line}")
        .and_then(|()| out.flush())
        .map_err(Error::process("stdout"))
}

fn elapsed_ns(start: Instant) -> u64 {
    u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX)
}
