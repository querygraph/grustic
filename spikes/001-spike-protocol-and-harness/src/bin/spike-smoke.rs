//! Harness self-check cells (design D8).
//!
//! ```text
//! spike-smoke ldbc-degrees --scale 0.1|1
//! spike-smoke rmat-degrees --scale N
//! ```
//!
//! Each run is one cell: it counts in- and out-degrees and prints one record
//! on stdout. The answer is checked against an oracle computed without the
//! code under test: raw line counts of the LDBC part files, or the
//! independent shape report of the generated graph.

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::ExitCode;

use arrow_array::{Array, Int64Array, RecordBatch};
use spike_harness::data::data_dir;
use spike_harness::generate::rmat;
use spike_harness::generate::shape::shape_report;
use spike_harness::ldbc::fetch::{
    collect_part_files, dataset_dir, manifest_hash, pin, snapshot_dir,
};
use spike_harness::ldbc::load::load_snapshot;
use spike_harness::record::Outcome;
use spike_harness::runner::{CellInfo, RunConfig, Runner, emit};
use spike_harness::{Error, Result};

const RMAT_EDGE_FACTOR: u64 = 16;
const RMAT_SEED: u64 = 1;

/// Degree counts: maximum out-degree, maximum in-degree and edge count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Degrees {
    max_out: u64,
    max_in: u64,
    edges: u64,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("spike-smoke: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (command, scale) = match args.as_slice() {
        [command, flag, scale] if flag == "--scale" => (command.as_str(), scale.as_str()),
        _ => {
            return Err(Error::Usage(
                "usage: spike-smoke ldbc-degrees|rmat-degrees --scale S".into(),
            ));
        }
    };
    let runner = Runner::new(RunConfig::from_env()?);
    let record = match command {
        "ldbc-degrees" => ldbc_degrees(runner, scale)?,
        "rmat-degrees" => rmat_degrees(runner, scale)?,
        other => return Err(Error::Usage(format!("unknown command {other:?}"))),
    };
    emit(&record)
}

fn ldbc_degrees(mut runner: Runner, scale: &str) -> Result<spike_harness::record::Record> {
    let pin = pin(scale)?;
    let snapshot = snapshot_dir(&dataset_dir(&data_dir(), &pin));
    let knows_dir = snapshot.join("dynamic/Person_knows_Person");
    let info = CellInfo {
        workload: "degrees:Person_knows_Person".into(),
        dataset: format!("ldbc-bi-sf{scale}"),
        dataset_identity: format!(
            "archive_sha256={};manifest_sha256={}",
            pin.sha256,
            manifest_hash(&snapshot)?
        ),
    };
    let expected_edges = data_lines(&knows_dir)?;

    let graph = runner.once("load", || load_snapshot(&snapshot));
    let graph = graph?;
    let knows = graph
        .edges
        .get("Person_knows_Person")
        .map(Vec::as_slice)
        .unwrap_or_default();
    let degrees = runner.repeat("query:degrees", knows, count_sparse);
    let degrees = degrees?;

    let (outcome, message) = if degrees.edges == expected_edges {
        (Outcome::Pass, None)
    } else {
        (
            Outcome::Mismatch,
            Some(format!(
                "{} edges counted, {expected_edges} data lines in part files",
                degrees.edges
            )),
        )
    };
    eprintln!("spike-smoke: {degrees:?}");
    Ok(runner.finish(info, outcome, message))
}

/// Data lines (all lines minus one header per part file), read without the
/// loader.
fn data_lines(dir: &Path) -> Result<u64> {
    let mut parts = Vec::new();
    collect_part_files(dir, &mut parts)?;
    let mut lines = 0u64;
    for part in &parts {
        let file = std::fs::File::open(part).map_err(Error::io(part))?;
        lines += BufReader::new(file).lines().count() as u64 - 1;
    }
    Ok(lines)
}

/// Degree counts over edge tables with sparse ids, via hash maps.
fn count_sparse(tables: &[RecordBatch]) -> Result<Degrees> {
    let mut out: HashMap<i64, u64> = HashMap::new();
    let mut inc: HashMap<i64, u64> = HashMap::new();
    let mut edges = 0;
    for batch in tables {
        let (src, dst) = (int64(batch, "src")?, int64(batch, "dst")?);
        for (s, d) in src.values().iter().zip(dst.values().iter()) {
            *out.entry(*s).or_default() += 1;
            *inc.entry(*d).or_default() += 1;
        }
        edges += batch.num_rows() as u64;
    }
    Ok(Degrees {
        max_out: out.values().copied().max().unwrap_or(0),
        max_in: inc.values().copied().max().unwrap_or(0),
        edges,
    })
}

fn rmat_degrees(mut runner: Runner, scale: &str) -> Result<spike_harness::record::Record> {
    let scale: u32 = scale
        .parse()
        .map_err(|_| Error::Usage(format!("R-MAT scale must be an integer, got {scale:?}")))?;
    let graph = runner.once("build", || rmat(scale, RMAT_EDGE_FACTOR, RMAT_SEED))?;
    let info = CellInfo {
        workload: "degrees:rmat".into(),
        dataset: format!("rmat-{scale}"),
        dataset_identity: graph.identity.clone(),
    };
    let n = graph.vertices.len();
    let degrees = runner.repeat("query:degrees", &graph, |g| count_dense(&g.src, &g.dst, n));

    // Oracle: the independent shape report, outside every timed phase.
    let report = shape_report(&graph.vertex_table()?, &graph.edge_table()?, false)?;
    let expected = Degrees {
        max_out: report.max_out_degree,
        max_in: report.max_in_degree,
        edges: report.edges,
    };
    let (outcome, message) = if degrees == expected {
        (Outcome::Pass, None)
    } else {
        (
            Outcome::Mismatch,
            Some(format!("counted {degrees:?}, shape report {expected:?}")),
        )
    };
    eprintln!("spike-smoke: {degrees:?}");
    Ok(runner.finish(info, outcome, message))
}

/// Degree counts over dense ids `0..n`, via arrays.
fn count_dense(src: &[i64], dst: &[i64], n: usize) -> Degrees {
    let mut out = vec![0u64; n];
    let mut inc = vec![0u64; n];
    for (&s, &d) in src.iter().zip(dst) {
        out[s as usize] += 1;
        inc[d as usize] += 1;
    }
    Degrees {
        max_out: out.iter().copied().max().unwrap_or(0),
        max_in: inc.iter().copied().max().unwrap_or(0),
        edges: src.len() as u64,
    }
}

fn int64<'a>(batch: &'a RecordBatch, name: &str) -> Result<&'a Int64Array> {
    let column = batch
        .column_by_name(name)
        .ok_or_else(|| Error::Layout(format!("missing column {name}")))?;
    if column.null_count() > 0 {
        return Err(Error::Layout(format!("{name} has nulls")));
    }
    column
        .as_any()
        .downcast_ref::<Int64Array>()
        .ok_or_else(|| Error::Layout(format!("{name} is not Int64")))
}
