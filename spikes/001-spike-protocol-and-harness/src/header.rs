//! Run header facts: build, source, hardware and time (design D5).

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use crate::record::{
    BuildInfo, CandidateSpec, Hardware, HostCheck, HostClass, RunHeader, SCHEMA_VERSION, Source,
};

/// Parameters of a run that the header records verbatim.
pub struct RunParams {
    pub label: String,
    pub host_class: HostClass,
    pub candidates: Vec<CandidateSpec>,
    pub rounds: u32,
    pub allow_busy_host: bool,
}

/// Collects a run header; host checks are filled in by the caller.
pub fn run_header(params: RunParams, preflight: Option<HostCheck>) -> RunHeader {
    RunHeader {
        schema_version: SCHEMA_VERSION,
        harness_version: env!("CARGO_PKG_VERSION").to_owned(),
        label: params.label,
        started_utc: utc_now(),
        host_class: params.host_class,
        source: source(Path::new(env!("CARGO_MANIFEST_DIR"))),
        build: build_info(),
        hardware: hardware(),
        candidates: params.candidates,
        rounds: params.rounds,
        allow_busy_host: params.allow_busy_host,
        preflight,
        postflight: None,
    }
}

/// Compiler, profile and flags of this build, captured by `build.rs`.
pub fn build_info() -> BuildInfo {
    BuildInfo {
        rustc: env!("SPIKE_BUILD_RUSTC").to_owned(),
        profile: env!("SPIKE_BUILD_PROFILE").to_owned(),
        rustflags: env!("SPIKE_BUILD_RUSTFLAGS").to_owned(),
        count_allocations: crate::alloc::ENABLED,
    }
}

/// Commit, dirty flag and source fingerprint of the checkout containing
/// `dir`, read with read-only `git`. Every field is null without `git`.
pub fn source(dir: &Path) -> Source {
    let unknown = Source {
        commit: None,
        dirty: None,
        fingerprint: None,
    };
    let Some(top) = git_text(dir, &["rev-parse", "--show-toplevel"]) else {
        return unknown;
    };
    let top = Path::new(&top);
    Source {
        commit: git_text(top, &["rev-parse", "HEAD"]),
        dirty: git_output(top, &["status", "--porcelain"]).map(|s| !s.is_empty()),
        fingerprint: fingerprint(top),
    }
}

/// Reads every non-ignored file under `spikes/`, tracked or not, and hashes
/// them with [`fingerprint_of`]. What is staged does not matter: only the
/// working-tree content does.
fn fingerprint(top: &Path) -> Option<String> {
    let listing = git_output(
        top,
        &[
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "--deduplicate",
            "-z",
            "--",
            "spikes",
        ],
    )?;
    let mut files = Vec::new();
    for path in listing.split(|&b| b == 0).filter(|p| !p.is_empty()) {
        // A tracked file deleted from the working tree is hashed as absent.
        let content = fs::read(top.join(String::from_utf8_lossy(path).as_ref())).ok();
        files.push((path.to_vec(), content));
    }
    Some(fingerprint_of(files))
}

/// SHA-256 over files in path order: each path, then its content digest or
/// an absence marker.
pub fn fingerprint_of(mut files: Vec<(Vec<u8>, Option<Vec<u8>>)>) -> String {
    files.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    files.dedup_by(|a, b| a.0 == b.0);
    let mut hasher = Sha256::new();
    for (path, content) in files {
        hasher.update(&path);
        hasher.update(b"\0");
        match content {
            Some(content) => hasher.update(Sha256::digest(&content)),
            None => hasher.update(b"absent"),
        }
    }
    hex(&hasher.finalize())
}

fn git_output(dir: &Path, args: &[&str]) -> Option<Vec<u8>> {
    // `--no-optional-locks` keeps `git status` from writing the index, so it
    // works on a read-only `.git`.
    let out = Command::new("git")
        .arg("--no-optional-locks")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .ok()?;
    out.status.success().then_some(out.stdout)
}

fn git_text(dir: &Path, args: &[&str]) -> Option<String> {
    let out = git_output(dir, args)?;
    Some(String::from_utf8(out).ok()?.trim().to_owned())
}

/// Host hardware from `/proc`, `/sys`, `/etc/os-release` and, on EC2, the
/// instance metadata service.
pub fn hardware() -> Hardware {
    let cpuinfo = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let meminfo = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    Hardware {
        cpu_model: cpuinfo
            .lines()
            .find(|l| l.starts_with("model name"))
            .and_then(|l| l.split_once(':'))
            .map(|(_, v)| v.trim().to_owned()),
        online_cpus: online_cpus(),
        threads_per_core: fs::read_to_string(
            "/sys/devices/system/cpu/cpu0/topology/thread_siblings_list",
        )
        .ok()
        .and_then(|s| cpu_list_len(s.trim())),
        mem_total_kib: crate::rss::status_kib(&meminfo, "MemTotal:"),
        os_release: fs::read_to_string("/etc/os-release").ok().and_then(|s| {
            s.lines()
                .find_map(|l| l.strip_prefix("PRETTY_NAME="))
                .map(|v| v.trim_matches('"').to_owned())
        }),
        kernel: fs::read_to_string("/proc/sys/kernel/osrelease")
            .ok()
            .map(|s| s.trim().to_owned()),
        instance_type: ec2_instance_type(),
    }
}

/// Number of online CPUs from `/sys/devices/system/cpu/online`.
pub fn online_cpus() -> Option<u32> {
    cpu_list_len(
        fs::read_to_string("/sys/devices/system/cpu/online")
            .ok()?
            .trim(),
    )
}

/// Counts the CPUs in a kernel CPU list such as `0-3,8,10-11`.
pub fn cpu_list_len(list: &str) -> Option<u32> {
    let mut n = 0;
    for part in list.split(',').filter(|p| !p.is_empty()) {
        n += match part.split_once('-') {
            Some((a, b)) => b.parse::<u32>().ok()?.checked_sub(a.parse::<u32>().ok()?)? + 1,
            None => {
                part.parse::<u32>().ok()?;
                1
            }
        };
    }
    Some(n)
}

/// EC2 instance type via IMDSv2, with a 1-second timeout; `None` off EC2.
fn ec2_instance_type() -> Option<String> {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(1)))
        .build();
    let agent: ureq::Agent = config.into();
    let base = "http://169.254.169.254/latest";
    let token = agent
        .put(format!("{base}/api/token"))
        .header("X-aws-ec2-metadata-token-ttl-seconds", "60")
        .send_empty()
        .ok()?
        .into_body()
        .read_to_string()
        .ok()?;
    let instance_type = agent
        .get(format!("{base}/meta-data/instance-type"))
        .header("X-aws-ec2-metadata-token", &token)
        .call()
        .ok()?
        .into_body()
        .read_to_string()
        .ok()?;
    Some(instance_type.trim().to_owned()).filter(|s| !s.is_empty())
}

/// Current UTC time as RFC 3339 with seconds, such as `2026-12-25T09:27:32Z`.
pub fn utc_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format_utc(secs)
}

/// Formats seconds since the Unix epoch as RFC 3339 UTC.
pub fn format_utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Civil-from-days, H. Hinnant, "chrono-Compatible Low-Level Date Algorithms".
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// Lowercase hexadecimal encoding.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
