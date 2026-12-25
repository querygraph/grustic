//! Versioned JSON Lines result records (design D5).
//!
//! A results file holds one `run` header, the `cell` records, optional
//! `alloc` records from a counting pass, and `pair` summaries. Every record
//! carries `kind`. Absolute timings stay in the raw samples so ratios can be
//! recomputed.

use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::stats::Summary;

/// Version of the record schema. Bump on any incompatible field change.
pub const SCHEMA_VERSION: u32 = 1;

/// One line of a results file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[expect(
    clippy::large_enum_variant,
    reason = "a results file holds a handful of records; boxing buys nothing"
)]
pub enum Record {
    Run(RunHeader),
    Cell(Cell),
    Alloc(AllocRecord),
    Pair(PairSummary),
}

/// Declared by the operator for every run; there is deliberately no default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostClass {
    /// Other workloads may share the CPU: cite only paired ratios.
    Shared,
    /// The run is the only tenant workload on the host.
    Dedicated,
}

impl FromStr for HostClass {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        match s {
            "shared" => Ok(HostClass::Shared),
            "dedicated" => Ok(HostClass::Dedicated),
            other => Err(Error::Usage(format!(
                "host class must be `shared` or `dedicated`, got {other:?}"
            ))),
        }
    }
}

/// The `run` header record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunHeader {
    pub schema_version: u32,
    pub harness_version: String,
    pub label: String,
    pub started_utc: String,
    pub host_class: HostClass,
    pub source: Source,
    pub build: BuildInfo,
    pub hardware: Hardware,
    pub candidates: Vec<CandidateSpec>,
    pub rounds: u32,
    pub allow_busy_host: bool,
    pub preflight: Option<HostCheck>,
    pub postflight: Option<HostCheck>,
}

/// Source the binaries were built from. Fields are null when `git` is
/// unavailable.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub commit: Option<String>,
    pub dirty: Option<bool>,
    /// SHA-256 over the path and content of every non-ignored file under
    /// `spikes/`, tracked or not, independent of what is staged; null when
    /// `git` is unavailable.
    pub fingerprint: Option<String>,
}

/// Compiler and profile the harness was built with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BuildInfo {
    pub rustc: String,
    pub profile: String,
    pub rustflags: String,
    pub count_allocations: bool,
}

/// Host hardware. A field that cannot be read is null, never omitted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hardware {
    pub cpu_model: Option<String>,
    pub online_cpus: Option<u32>,
    pub threads_per_core: Option<u32>,
    pub mem_total_kib: Option<u64>,
    pub os_release: Option<String>,
    pub kernel: Option<String>,
    /// EC2 instance type from the instance metadata service; null off EC2.
    pub instance_type: Option<String>,
}

/// A labelled candidate command.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CandidateSpec {
    pub label: String,
    pub command: Vec<String>,
}

/// Host contamination check (design D4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HostCheck {
    pub load_avg: Option<[f64; 3]>,
    pub online_cpus: Option<u32>,
    pub window_ms: u64,
    /// Processes outside the run that used more than the busy threshold.
    pub busy: Vec<BusyProcess>,
}

/// A process seen using CPU during a host check.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BusyProcess {
    pub pid: u32,
    pub comm: String,
    /// CPU time over the window divided by the window length.
    pub cores: f64,
}

/// CPU steal over one cell, from `/proc/stat` deltas across all CPUs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Steal {
    pub steal_ticks: u64,
    pub total_ticks: u64,
    pub fraction: f64,
}

/// Outcome of a cell. Only `pass` cells enter ratios.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Pass,
    /// The answer disagreed with the oracle; timings are not compared.
    Mismatch,
    /// The candidate declined the workload, such as an unsupported feature.
    Refused,
    Timeout,
    Error,
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Outcome::Pass => "pass",
            Outcome::Mismatch => "mismatch",
            Outcome::Refused => "refused",
            Outcome::Timeout => "timeout",
            Outcome::Error => "error",
        };
        f.write_str(s)
    }
}

/// One candidate on one workload and dataset, measured in one process.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cell {
    /// Candidate label; `spike-pair` sets it from its command line.
    pub candidate: String,
    /// Round and position in the run, set by `spike-pair`.
    pub round: Option<u32>,
    pub seq: Option<u32>,
    pub workload: String,
    pub dataset: String,
    /// Archive pin and manifest hash, or generator parameters and seed.
    pub dataset_identity: String,
    pub outcome: Outcome,
    pub message: Option<String>,
    pub phases: Vec<Phase>,
    /// Build of the child binary; null when the child produced no record.
    pub build: Option<BuildInfo>,
    pub steal: Option<Steal>,
    pub exit_code: Option<i32>,
    pub wall_ns: Option<u64>,
}

/// One named phase within a cell.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Phase {
    pub name: String,
    /// `false` for `load` and `build` phases, which run once.
    pub repeated: bool,
    pub samples: Vec<Sample>,
    /// Summary over the measured (non-warmup) samples.
    pub summary: Option<Summary>,
    pub peak_rss: Option<PeakRss>,
}

/// One timing sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sample {
    pub ns: u64,
    /// Warmup samples are kept but excluded from summaries and ratios.
    pub warmup: bool,
}

/// Peak and final resident set size of a phase, in KiB, from `/proc`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeakRss {
    pub hwm_kib: u64,
    pub rss_kib: u64,
}

/// Allocation counts from a counting build. Never mixed into timings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AllocRecord {
    pub candidate: String,
    pub workload: String,
    pub dataset: String,
    pub phases: Vec<AllocPhase>,
}

/// Allocation counts of one phase run once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AllocPhase {
    pub name: String,
    pub allocations: u64,
    pub deallocations: u64,
    pub reallocations: u64,
    pub bytes_allocated: u64,
    pub bytes_deallocated: u64,
    pub bytes_reallocated: i64,
}

/// Paired ratios of one candidate against the baseline for one phase.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PairSummary {
    pub workload: String,
    pub dataset: String,
    pub phase: String,
    pub baseline: String,
    pub candidate: String,
    /// Candidate median over baseline median, per round; null when either
    /// side has no `pass` cell in that round.
    pub per_round: Vec<Option<f64>>,
    /// Ratio of medians over all rounds' measured samples.
    pub overall: Option<f64>,
    pub round_min: Option<f64>,
    pub round_max: Option<f64>,
    /// Cells left out of the ratios because their outcome was not `pass`.
    pub excluded: Vec<ExcludedCell>,
}

/// A non-`pass` cell listed in a pair summary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExcludedCell {
    pub candidate: String,
    pub round: Option<u32>,
    pub outcome: Outcome,
}

/// Writes records to a new results file; an existing file is never
/// overwritten.
pub struct ResultsWriter {
    path: PathBuf,
    out: BufWriter<File>,
}

impl ResultsWriter {
    /// Creates `path` (and its parent directories); fails if it exists.
    pub fn create(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(Error::io(parent))?;
        }
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::AlreadyExists {
                    Error::ResultsExist(path.to_path_buf())
                } else {
                    Error::Io {
                        path: path.to_path_buf(),
                        source: e,
                    }
                }
            })?;
        Ok(ResultsWriter {
            path: path.to_path_buf(),
            out: BufWriter::new(file),
        })
    }

    pub fn write(&mut self, record: &Record) -> Result<()> {
        serde_json::to_writer(&mut self.out, record)?;
        self.out.write_all(b"\n").map_err(Error::io(&self.path))
    }

    pub fn finish(mut self) -> Result<()> {
        self.out.flush().map_err(Error::io(&self.path))?;
        self.out.get_ref().sync_all().map_err(Error::io(&self.path))
    }
}

/// Encodes one record as a JSON line without the trailing newline.
pub fn to_line(record: &Record) -> Result<String> {
    Ok(serde_json::to_string(record)?)
}

/// Decodes one JSON line.
pub fn from_line(line: &str) -> Result<Record> {
    Ok(serde_json::from_str(line)?)
}

/// Reads every record of a results file.
pub fn read_records(path: &Path) -> Result<Vec<Record>> {
    let file = File::open(path).map_err(Error::io(path))?;
    let mut records = Vec::new();
    for line in BufReader::new(file).lines() {
        let line = line.map_err(Error::io(path))?;
        if !line.trim().is_empty() {
            records.push(from_line(&line)?);
        }
    }
    Ok(records)
}
