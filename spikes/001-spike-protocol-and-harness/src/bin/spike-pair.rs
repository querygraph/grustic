//! Paired runner (design D4).
//!
//! ```text
//! spike-pair --host-class shared|dedicated --out FILE [--rounds N]
//!            [--timeout-secs S] [--allow-busy-host] [--count LABEL=CMD]
//!            --candidate LABEL=CMD [--candidate LABEL=CMD ...]
//! spike-pair --print-header --host-class shared|dedicated
//! ```
//!
//! `CMD` is a program and its arguments separated by spaces (no shell). The
//! first candidate is the baseline. Each command is one cell and prints its
//! records as JSON Lines on stdout. `--count` runs a counting build once after
//! the rounds; its `alloc` records are stored and never enter ratios.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use spike_harness::data::HeavyLock;
use spike_harness::header::{RunParams, run_header};
use spike_harness::host::{self, CpuTicks};
use spike_harness::record::{
    AllocRecord, CandidateSpec, Cell, HostClass, Outcome, Record, ResultsWriter, Steal, from_line,
};
use spike_harness::{Error, Result, pair};

const HOST_CHECK_WINDOW: Duration = Duration::from_secs(1);
const STDERR_TAIL_BYTES: usize = 2000;

struct Args {
    host_class: Option<HostClass>,
    out: Option<PathBuf>,
    rounds: u32,
    timeout: Duration,
    allow_busy_host: bool,
    print_header: bool,
    candidates: Vec<CandidateSpec>,
    count: Option<CandidateSpec>,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("spike-pair: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let args = parse_args(std::env::args().skip(1))?;
    let host_class = args
        .host_class
        .ok_or_else(|| Error::Usage("--host-class shared|dedicated is required".into()))?;
    let own_pid = std::process::id();

    if args.print_header {
        let params = RunParams {
            label: "header".into(),
            host_class,
            candidates: vec![],
            rounds: 0,
            allow_busy_host: false,
        };
        let header = run_header(params, Some(host::check(HOST_CHECK_WINDOW, Some(own_pid))));
        println!("{}", serde_json::to_string_pretty(&Record::Run(header))?);
        return Ok(());
    }

    let out = args
        .out
        .ok_or_else(|| Error::Usage("--out FILE is required".into()))?;
    if args.candidates.is_empty() {
        return Err(Error::Usage(
            "at least one --candidate LABEL=CMD is required".into(),
        ));
    }
    let _lock = HeavyLock::acquire()?;
    // Reserve the results file before measuring, so a name clash fails early.
    let mut writer = ResultsWriter::create(&out)?;
    let label = out
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();

    let preflight = host::check(HOST_CHECK_WINDOW, Some(own_pid));
    let busy = preflight.busy.clone();
    let mut all_candidates = args.candidates.clone();
    all_candidates.extend(args.count.clone());
    let params = RunParams {
        label,
        host_class,
        candidates: all_candidates,
        rounds: args.rounds,
        allow_busy_host: args.allow_busy_host,
    };
    let mut header = run_header(params, Some(preflight));

    if !busy.is_empty() && !args.allow_busy_host {
        // The refusal is kept as a header-only results file.
        writer.write(&Record::Run(header))?;
        writer.finish()?;
        let names: Vec<String> = busy
            .iter()
            .map(|b| format!("{} (pid {}, {:.2} cores)", b.comm, b.pid, b.cores))
            .collect();
        return Err(Error::BusyHost(format!(
            "{}; pass --allow-busy-host to run anyway",
            names.join(", ")
        )));
    }

    let mut cells = Vec::new();
    for (seq, (round, index)) in pair::schedule(args.candidates.len(), args.rounds)
        .into_iter()
        .enumerate()
    {
        let spec = &args.candidates[index];
        eprintln!("spike-pair: round {round} cell {seq}: {}", spec.label);
        let (records, run) = run_child(spec, args.timeout)?;
        let mut cell = into_cell(records, &run);
        cell.candidate = spec.label.clone();
        cell.round = Some(round);
        cell.seq = Some(u32::try_from(seq).unwrap_or(u32::MAX));
        eprintln!(
            "spike-pair:   {} ({:.2}% steal)",
            cell.outcome,
            run.steal.as_ref().map_or(0.0, |s| s.fraction * 100.0)
        );
        cells.push(cell);
    }

    let mut allocs = Vec::new();
    if let Some(spec) = &args.count {
        eprintln!("spike-pair: counting pass: {}", spec.label);
        let (records, run) = run_child(spec, args.timeout)?;
        let (found, failure) = into_allocs(records, &run);
        allocs.extend(found.into_iter().map(|a| AllocRecord {
            candidate: spec.label.clone(),
            ..a
        }));
        if let Some(mut cell) = failure {
            cell.candidate = spec.label.clone();
            cells.push(cell);
        }
    }

    header.postflight = Some(host::check(HOST_CHECK_WINDOW, Some(own_pid)));
    let candidate_labels: Vec<String> = args.candidates.iter().map(|c| c.label.clone()).collect();
    let summaries = pair::summarize(&cells, &candidate_labels[0], &candidate_labels, args.rounds);

    writer.write(&Record::Run(header))?;
    for cell in cells {
        writer.write(&Record::Cell(cell))?;
    }
    for alloc in allocs {
        writer.write(&Record::Alloc(alloc))?;
    }
    for summary in &summaries {
        eprintln!(
            "spike-pair: {}/{}/{} {} vs {}: overall {} rounds {:?}",
            summary.workload,
            summary.dataset,
            summary.phase,
            summary.candidate,
            summary.baseline,
            summary.overall.map_or("n/a".into(), |r| format!("{r:.3}")),
            summary.per_round
        );
        writer.write(&Record::Pair(summary.clone()))?;
    }
    writer.finish()?;
    eprintln!("spike-pair: wrote {}", out.display());
    Ok(())
}

/// What happened to one child process.
struct ChildRun {
    exit_code: Option<i32>,
    timed_out: bool,
    wall_ns: u64,
    steal: Option<Steal>,
    stderr_tail: String,
}

/// Runs one candidate command and parses its stdout records. A line that is
/// not a record ends parsing and is reported in the cell message.
fn run_child(
    spec: &CandidateSpec,
    timeout: Duration,
) -> Result<(std::result::Result<Vec<Record>, String>, ChildRun)> {
    let (program, rest) = spec
        .command
        .split_first()
        .ok_or_else(|| Error::Usage(format!("candidate {} has an empty command", spec.label)))?;
    let ticks_before = CpuTicks::read();
    let start = Instant::now();
    let mut child = Command::new(program)
        .args(rest)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(Error::process(format!("spawn {program}")))?;
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    let (status, timed_out) = wait_with_timeout(&mut child, timeout)?;
    let wall_ns = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);
    let steal = match (ticks_before, CpuTicks::read()) {
        (Some(before), Some(after)) => Some(after.steal_since(before)),
        _ => None,
    };
    let stdout = stdout.join().unwrap_or_default();
    let stderr = stderr.join().unwrap_or_default();
    let records = String::from_utf8_lossy(&stdout)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| from_line(l).map_err(|e| format!("unparsable child output {l:?}: {e}")))
        .collect();
    let stderr = String::from_utf8_lossy(&stderr);
    let tail_start = stderr.len().saturating_sub(STDERR_TAIL_BYTES);
    let stderr_tail = stderr.get(tail_start..).unwrap_or_default().to_owned();
    Ok((
        records,
        ChildRun {
            exit_code: status,
            timed_out,
            wall_ns,
            steal,
            stderr_tail,
        },
    ))
}

fn drain(pipe: Option<impl Read + Send + 'static>) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    })
}

/// Waits for the child, killing it after `timeout`. Returns the exit code
/// (null when killed by a signal) and whether it timed out.
fn wait_with_timeout(child: &mut Child, timeout: Duration) -> Result<(Option<i32>, bool)> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait().map_err(Error::process("wait for child"))? {
            return Ok((status.code(), false));
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let status = child
                .wait()
                .map_err(Error::process("wait for killed child"))?;
            return Ok((status.code(), true));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Turns a child's output into exactly one cell. A child that timed out,
/// failed, or did not print exactly one cell record yields a non-`pass` cell.
fn into_cell(records: std::result::Result<Vec<Record>, String>, run: &ChildRun) -> Cell {
    let (mut cells, problem): (Vec<Cell>, Option<String>) = match records {
        Ok(records) => {
            let cells: Vec<Cell> = records
                .into_iter()
                .filter_map(|r| {
                    if let Record::Cell(c) = r {
                        Some(c)
                    } else {
                        None
                    }
                })
                .collect();
            let problem = (cells.len() != 1)
                .then(|| format!("child printed {} cell records, expected 1", cells.len()));
            (cells, problem)
        }
        Err(e) => (Vec::new(), Some(e)),
    };
    let mut cell = match (problem.is_none(), cells.pop()) {
        (true, Some(cell)) => cell,
        _ => empty_cell(),
    };
    let failure = if run.timed_out {
        Some((Outcome::Timeout, "timed out".to_owned()))
    } else if let Some(problem) = problem {
        Some((Outcome::Error, problem))
    } else if run.exit_code != Some(0) && cell.outcome == Outcome::Pass {
        Some((Outcome::Error, format!("exit code {:?}", run.exit_code)))
    } else {
        None
    };
    if let Some((outcome, why)) = failure {
        cell.outcome = outcome;
        cell.message = Some(format!("{why}; stderr tail: {}", run.stderr_tail.trim()));
    }
    cell.exit_code = run.exit_code;
    cell.wall_ns = Some(run.wall_ns);
    cell.steal = run.steal.clone();
    cell
}

/// Splits a counting child's output into `alloc` records, plus an error cell
/// when the child failed or printed no `alloc` record.
fn into_allocs(
    records: std::result::Result<Vec<Record>, String>,
    run: &ChildRun,
) -> (Vec<AllocRecord>, Option<Cell>) {
    let (allocs, problem) = match records {
        Ok(records) => {
            let allocs: Vec<AllocRecord> = records
                .into_iter()
                .filter_map(|r| {
                    if let Record::Alloc(a) = r {
                        Some(a)
                    } else {
                        None
                    }
                })
                .collect();
            let problem = allocs.is_empty().then(|| {
                "counting pass printed no alloc record (is it a count-allocations build?)"
                    .to_owned()
            });
            (allocs, problem)
        }
        Err(e) => (Vec::new(), Some(e)),
    };
    let problem = problem.or_else(|| {
        (run.timed_out || run.exit_code != Some(0))
            .then(|| format!("exit code {:?}, timed out {}", run.exit_code, run.timed_out))
    });
    let failure = problem.map(|why| {
        let mut cell = empty_cell();
        cell.outcome = if run.timed_out {
            Outcome::Timeout
        } else {
            Outcome::Error
        };
        cell.message = Some(format!("{why}; stderr tail: {}", run.stderr_tail.trim()));
        cell.exit_code = run.exit_code;
        cell
    });
    (allocs, failure)
}

fn empty_cell() -> Cell {
    Cell {
        candidate: String::new(),
        round: None,
        seq: None,
        workload: String::new(),
        dataset: String::new(),
        dataset_identity: String::new(),
        outcome: Outcome::Error,
        message: None,
        phases: Vec::new(),
        build: None,
        steal: None,
        exit_code: None,
        wall_ns: None,
    }
}

fn parse_args(mut it: impl Iterator<Item = String>) -> Result<Args> {
    let mut args = Args {
        host_class: None,
        out: None,
        rounds: 2,
        timeout: Duration::from_secs(3600),
        allow_busy_host: false,
        print_header: false,
        candidates: Vec::new(),
        count: None,
    };
    while let Some(flag) = it.next() {
        let mut value = || {
            it.next()
                .ok_or_else(|| Error::Usage(format!("{flag} needs a value")))
        };
        match flag.as_str() {
            "--host-class" => args.host_class = Some(value()?.parse()?),
            "--out" => args.out = Some(PathBuf::from(value()?)),
            "--rounds" => args.rounds = parse_number(&flag, &value()?)?,
            "--timeout-secs" => {
                args.timeout = Duration::from_secs(parse_number(&flag, &value()?)?.into())
            }
            "--allow-busy-host" => args.allow_busy_host = true,
            "--print-header" => args.print_header = true,
            "--candidate" => args.candidates.push(parse_candidate(&value()?)?),
            "--count" => args.count = Some(parse_candidate(&value()?)?),
            other => return Err(Error::Usage(format!("unknown argument {other:?}"))),
        }
    }
    let mut labels: Vec<&str> = args
        .candidates
        .iter()
        .chain(&args.count)
        .map(|c| c.label.as_str())
        .collect();
    labels.sort_unstable();
    if labels.windows(2).any(|w| w[0] == w[1]) {
        return Err(Error::Usage("candidate labels must be unique".into()));
    }
    Ok(args)
}

fn parse_number(flag: &str, value: &str) -> Result<u32> {
    match value.parse() {
        Ok(n) if n > 0 => Ok(n),
        _ => Err(Error::Usage(format!(
            "{flag} needs a positive integer, got {value:?}"
        ))),
    }
}

fn parse_candidate(value: &str) -> Result<CandidateSpec> {
    let (label, command) = value
        .split_once('=')
        .filter(|(l, c)| !l.is_empty() && !c.trim().is_empty())
        .ok_or_else(|| Error::Usage(format!("expected LABEL=CMD, got {value:?}")))?;
    Ok(CandidateSpec {
        label: label.to_owned(),
        command: command.split_whitespace().map(str::to_owned).collect(),
    })
}
