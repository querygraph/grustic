//! Spike datasets (design D6).
//!
//! ```text
//! spike-data fetch-ldbc --scale 0.1|1
//! spike-data manifest-ldbc --scale 0.1|1
//! spike-data load-ldbc --scale 0.1|1
//! ```
//!
//! `load-ldbc` loads the snapshot once and prints the rows per entity, the
//! load time and the load's peak RSS, for checks against `wc -l`.
//!
//! Data goes to `$GRUSTIC_SPIKE_DATA` (default `spikes/.data/`).

use std::process::ExitCode;

use spike_harness::data::{HeavyLock, data_dir};
use spike_harness::ldbc::fetch::{dataset_dir, fetch, manifest_hash, pin, snapshot_dir};
use spike_harness::ldbc::load::load_snapshot;
use spike_harness::{Error, Result, rss};
use std::time::Instant;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("spike-data: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let scale = match args.as_slice() {
        [_, flag, scale] if flag == "--scale" => scale.as_str(),
        _ => {
            return Err(Error::Usage(
                "usage: spike-data fetch-ldbc|manifest-ldbc --scale 0.1|1".into(),
            ));
        }
    };
    let pin = pin(scale)?;
    let data = data_dir();
    match args[0].as_str() {
        "fetch-ldbc" => {
            let _lock = HeavyLock::acquire()?;
            let dir = fetch(&data, &pin)?;
            println!("dataset {}", dir.display());
            println!("archive_sha256 {}", pin.sha256);
            println!("manifest_sha256 {}", manifest_hash(&snapshot_dir(&dir))?);
        }
        "manifest-ldbc" => println!(
            "manifest_sha256 {}",
            manifest_hash(&snapshot_dir(&dataset_dir(&data, &pin)))?
        ),
        "load-ldbc" => {
            let snapshot = snapshot_dir(&dataset_dir(&data, &pin));
            println!("manifest_sha256 {}", manifest_hash(&snapshot)?);
            rss::reset_peak();
            let start = Instant::now();
            let graph = load_snapshot(&snapshot)?;
            let seconds = start.elapsed().as_secs_f64();
            let peak = rss::read();
            for (entity, rows) in &graph.entity_rows {
                println!("rows {entity} {rows}");
            }
            println!("load_seconds {seconds:.3}");
            println!(
                "load_peak_rss_kib {}",
                peak.map_or("null".into(), |p| p.hwm_kib.to_string())
            );
        }
        other => return Err(Error::Usage(format!("unknown command {other:?}"))),
    }
    Ok(())
}
