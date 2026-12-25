# Design

## Context

See `proposal.md` for motivation. The repository has no Rust code yet: no
root `Cargo.toml`, no crates and no CI. Change `014-workspace-and-ci-gates`
creates the product workspace later, so the spike workspace must not depend
on it and must stay out of it.

Grust v2 (`querygraph/grust` at `58c01ed2db7e46e8637d247c9b62d0f4f1b3e086`,
MIT OR Apache-2.0, `grust-algorithms` MIT only) is the prior work. Its review
waves (`docs/reviews/grust-v2/`) and benchmark tooling (`benchmarks/lsqb/`,
`benchmarks/algorithms/`) give the following inputs. No Grust code is copied;
the ideas below are reimplemented by contract.

What Grust established and this design keeps:

- Paired, interleaved runs. `wave-3/live/qualify.py` runs one warmup and then
  an A-B-B-A schedule twice, and reports the ratio of medians with the
  min–max range over the median as dispersion
  (`integration-evidence/native/snb/ratios.json`). On its shared host, the
  same ratios moved by 0.01–0.04 between two gate runs, so differences of a
  few percent were noise.
- Absolute times are omitted from public summaries on shared hosts, and every
  row is shown, including slower ones (`INTEGRATION.md`).
- Datasets are pinned by URL, byte count and SHA-256, plus a manifest hash
  over the extracted files; moving a pin creates a new experiment identity
  (`benchmarks/lsqb/DATASETS.md`, `dataset-integrity.sh`).
- Build or load time is reported separately from query time
  (`benchmarks/lsqb/src/report.rs`: `load_ns`, `setup_ns`, `elapsed_ns`).
- Outcomes stay distinct: pass, mismatch, unsupported, timeout, error.
- Raw output carries host, toolchain, build profile and load average, and
  failed attempts are kept under their own names.

What Grust got wrong or never did, and this design addresses:

- Orphaned busy-loop test workers ran for about 6.5 hours alongside
  benchmarks (`benchmarks/lsqb/PERFORMANCE-INCIDENT-2026-09-05.md`). Low
  dispersion did not reveal it: Grust's `AGENTS.md` records sub-percent
  deviation while a third of the CPU was being stolen.
- No SNB loader exists at SF0.1 or SF1; only a 10k-vertex development dataset
  and the LSQB projected-FK layout were loaded.
- Process RSS was measured once, with macOS `time -l`; no allocation counts
  were ever taken.
- Statistics stopped at min, median and max.
- Generators were private helpers in bench files. A determinism test once sat
  below the parallel threshold and so only exercised the sequential path.
- CSV schema inference picked timestamp units from the number of fractional
  digits (`SAIL-2522-CSV-TIMESTAMPS.md`).

Observed facts about the chosen dataset, from downloading SF0.1 while writing
this design:

- `https://datasets.ldbcouncil.org/bi-pre-audit/bi-sf0.1-composite-merged-fk.tar.zst`
  is 38,105,600 bytes with SHA-256
  `7f3fe8b8ea225f2d671d253429f5d975333dc7df15a405a0e0ce24889ccd9a84`.
  The SF1 archive is 216,780,094 bytes; Grust pins its SHA-256 as
  `a72938e244e6aa9d99632fcd5065e50c669ecf4d00f60bd162b266df4a7aba13`.
- The Interactive v1 CsvComposite and CsvBasic archives and the Interactive
  v2 archives return 404 at their expected URLs.
- Layout:
  `graphs/csv/bi/composite-merged-fk/{initial_snapshot,inserts,deletes}/{static,dynamic}/<Entity>/part-*.csv`,
  plus Spark `_SUCCESS` and `.crc` files. Every part file has a header row,
  `|` delimiter and no quoting.
- `creationDate` looks like `2010-10-07T04:44:31.456+00:00`. Foreign keys are
  merged into entity files (for example `Comment.CreatorPersonId`,
  `ParentPostId`, `ParentCommentId`).
- `Person.language` and `Person.email` are `;`-separated lists.
- Ids are unique within an entity type, not across types.
- The SF1 archive differs in layout, observed on its first fetch during
  apply: part files are gzip-compressed (`part-*.csv.gz`, 764 files) and
  there is no `graphs/parquet/` tree. Column types and order match SF0.1;
  one header differs: SF1's `Person_hasInterest_Tag` is
  `creationDate|personId|interestId`, which the loader accepts as a declared
  alternative. Both
  archives hold one top-level directory named like the archive.
- The SF0.1 initial snapshot is 84 MB extracted. Line counts per entity
  (including one header per part file): Person 1,640; Person_knows_Person
  14,369; Comment 163,149 in 2 parts; Post 161,075.

## Goals / Non-Goals

**Goals:**

- One spike workspace whose numbers are comparable across spikes: same
  datasets, same timers, same result schema, same paired protocol.
- A protocol in which hypotheses and kill criteria are fixed before the first
  measurement, and negative results are kept.
- Host-contamination checks that run automatically, because dispersion alone
  does not reveal a busy host.
- A measured noise floor (an A/A run) that later spikes cite when they judge
  whether a ratio means anything.

**Non-Goals:**

- Product benchmarks. Change `070-benchmark-harness` owns them and starts
  from this design.
- Reference results for LDBC queries. A spike that claims correctness builds
  its own oracle, computed independently of its candidates.
- Loading the `inserts` and `deletes` microbatches. Update workloads use the
  synthetic generators.
- Portability beyond Linux. Peak RSS per phase uses Linux `/proc`; on other
  systems those fields are null.
- Any product crate, CI job or human-scoped file.

## Decisions

### D1. `spikes/` is a separate Cargo workspace

`spikes/Cargo.toml` declares its own `[workspace]` with
`members = ["0*"]`, its own `Cargo.lock` (committed, so results cite exact
dependency versions), workspace lints, and a release profile with
`lto = "fat"`, `codegen-units = 1` and `debug = "line-tables-only"`.

The workspace builds with the current stable toolchain and has no
`rust-toolchain.toml`; the run header records the exact rustc version.
Lints are limited to ones available on stable:

- rust: `unsafe_code = "deny"`;
- clippy: the default groups (made errors by `-D warnings` in the gate),
  plus `undocumented_unsafe_blocks`, `multiple_unsafe_ops_per_block`,
  `unwrap_used`, `dbg_macro`, `todo` and `unimplemented` at `deny`;
- `spikes/clippy.toml` sets `allow-unwrap-in-tests = true`.

`clippy::pedantic` is not enabled: spike code is throwaway, and its noise
would cost more review time than it saves.

The harness is the crate `spike-harness` in
`spikes/001-spike-protocol-and-harness/`. It is a library plus two binaries,
`spike-data` and `spike-pair`. Each later spike adds
`spikes/<change-id>/` and depends on the harness by path. Large data lives
outside the repository: `$GRUSTIC_SPIKE_DATA`, defaulting to `spikes/.data/`,
which `spikes/.gitignore` ignores.

- *Alternative: harness crates in the future root workspace.* Rejected:
  `014` does not exist yet, and spike code must never be a workspace member
  that product crates could reach.
- *Alternative: one standalone workspace per spike.* Rejected: each spike
  would duplicate lints and the profile and pin different dependency
  versions, which breaks comparability.

`014-workspace-and-ci-gates` must add `exclude = ["spikes"]` to the root
workspace. This change records that in that backlog proposal.

**Scope of the spike manifests.** Everything under `spikes/`, including
`spikes/**/Cargo.toml`, `spikes/Cargo.lock` and `spikes/clippy.toml`, is
agent-scoped. The operator decided this during proposal review: spikes are an
exception to the human-scoped manifest rule and need no code owners.

### D2. Spike protocol: README rules plus a design template

`spikes/README.md` states the rules, and `spikes/TEMPLATE.md` is the skeleton
each spike change copies into its own `design.md`. The template sections are:

- **Question and decision informed.**
- **Hypotheses.** Each has an acceptance criterion and a kill criterion,
  stated as a threshold on a named metric. Hypotheses are written and pushed
  for review before any measurement. A hypothesis changed after measuring
  keeps its original text, struck through, with the reason; this keeps
  "moved the goalposts" visible in review.
- **Time box.** Effort in days. When the time box runs out, the spike
  reports what it has and marks unmeasured candidates as not measured.
- **Candidates.**
- **Workloads and datasets.** Dataset identities as recorded by the harness.
- **Protocol.** Warmups, measured repetitions, A-B-B-A rounds, the noise
  floor cited.
- **Correctness.** How each candidate's answers are checked against an
  independent oracle before its timings count.
- **Results.** Ratios with dispersion, every cell including slower ones,
  refusals and failures, each linking its results file. Every results table
  or cited number names the host it came from: instance type if any, CPU
  model, cores and memory, copied from the run header.
- **Negative results.**
- **Threats to validity.**
- **Recommendation for the decision record.**

Rules in the README:

- Optimized native builds only (`--release` with the workspace profile).
  `RUSTFLAGS` and the profile are recorded, and `target-cpu` stays at its
  default so numbers stay comparable across hosts.
- One heavy job at a time.
- On a shared host, only paired ratios are cited, and the A/A noise floor is
  cited with them.
- Spike numbers are directional and never published as performance claims.
- A candidate whose answer disagrees with the oracle is a mismatch, and its
  timings are not compared.
- Failures, refusals, timeouts and slower results are kept.
- Every cited result names its host (instance type, CPU model, cores,
  memory). Numbers from different hosts are never compared directly; a
  reviewer reproducing on another host compares ratios.
- Keep benchmark-host usage low: start the instance only for a measurement
  session, use the default 2 rounds, and stop it as soon as the session ends.
- Spike code is never imported by product crates, and the decision record
  deletes it.

- *Alternative: the template as an OpenSpec schema artifact.* Rejected:
  `openspec/config.yaml` is human-maintained, and a Markdown template is
  enough for about ten spikes.

### D3. Measurement: per-phase cells in one process, statistics over raw samples

The library API is a small runner. A spike registers named phases (`load`,
`build`, `query:<name>`) as closures. For each phase, the runner:

1. Runs the configured warmups (default 1). Warmup samples are recorded and
   flagged, not dropped, because the first-in-process cost is itself
   information.
2. Runs the measured repetitions (default 10), each timed with
   `std::time::Instant`. A repetition's result goes through
   `std::hint::black_box` so the work cannot be optimized away.
3. Measures peak RSS for the phase. Before the phase it writes `5` to
   `/proc/self/clear_refs`, which resets `VmHWM`; after the phase it reads
   `VmHWM` and `VmRSS` from `/proc/self/status`. This was verified in the
   development container: a 300 MB allocation raised `VmHWM` to 305,680 kB,
   and after the reset it read 12,972 kB.
4. Computes a summary: min, median, max, median absolute deviation, and range
   over median. All raw samples are kept in the record.

Build time and query time are separate phases by construction. A query phase
never rebuilds what the build phase produced, because the closure receives
the built value by reference.

**Allocation counts** come from a separate counting pass, never from timed
runs, because counting adds work to every allocation. The harness feature
`count-allocations` installs `stats_alloc`'s `StatsAlloc<System>` as the
global allocator. The spike binary then runs each phase once more and
records allocation, reallocation and deallocation counts and bytes.
`stats_alloc` counts with process-global atomics, so allocations on worker
threads are included. Records from a counting build are flagged and are
never mixed into timing statistics.

- *Alternative: `allocation-counter` 0.8.* Rejected: it counts in a
  thread-local stack (`ALLOCATIONS.with` in its `lib.rs`), so allocations by
  rayon workers would be missed.
- *Alternative: our own counting `GlobalAlloc`.* Rejected: it needs
  `unsafe impl`, which requires per-site approval for throwaway code.
  `stats_alloc` is about 300 lines, MIT, and unchanged since 0.1.10; its
  unsafe code sits in a dependency.
- *Alternative: Criterion.* Rejected: it does not separate build from query
  phases with shared state, does not measure RSS or allocations, and its
  statistics assume a quiet host rather than paired runs.

### D4. Paired runs across processes: `spike-pair`

Comparisons between candidates run as separate processes in an interleaved
schedule. Each child process is one cell (one candidate, one workload, one
dataset), so peak RSS, allocator state and caches start fresh for every
cell. `spike-pair` takes two or more labelled commands and a round count
(default 2) and runs A-B-B-A per round, or a rotated order for more than two
candidates. Each child writes JSON Lines records to stdout. `spike-pair`
collects them into one results file and writes a paired summary.

The paired summary is the ratio of each candidate's median to the baseline's
median, per round and over all rounds, with the min–max of the per-round
ratios. It gives no confidence intervals: with 2 to 4 rounds they would
overstate certainty.

Host checks, recorded in the run header:

- **Preflight.**
  - Load average.
  - The number of online CPUs.
  - A 1-second sample of per-process CPU time from `/proc/*/stat`. Any process
    outside the run that uses more than half a core refuses the run, unless
    `--allow-busy-host` is given, in which case it is recorded.
- **During the run.**
  - CPU steal: `/proc/stat` deltas taken before and after each cell, stored
    with that cell.
- **Postflight.**
  - The same busy-process sample, so contamination that started mid-run is
    visible.
- **Lock.** `spike-pair` and `spike-data fetch` hold an exclusive lock on
  `$GRUSTIC_SPIKE_DATA/.heavy.lock` (`std::fs::File::lock`). This enforces one
  heavy job at a time for harness-driven work.

- *Alternative: interleaving inside one process.* Rejected as the default:
  allocator and cache state carry across candidates, and peak RSS cannot be
  attributed to a single candidate. The in-process runner of D3 remains for
  repeated phases within one cell.

### D5. Result files: versioned JSON Lines in the change

Results go to `openspec/changes/<change-id>/results/<label>.jsonl`, written
with create-new semantics so an existing file is never overwritten.

**Header record** (`kind: "run"`):

- Schema version and harness version.
- Source commit and dirty flag, using read-only `git` and recorded as unknown
  if `git` is unavailable. A source fingerprint: SHA-256 over the path and
  content digest of every non-ignored file under `spikes/`, tracked or
  untracked, in path order. It reads working-tree content only, so staging a
  file does not change it. Two runs with the same fingerprint built the same
  spike source.
- rustc version, profile and `RUSTFLAGS`.
- Host class: `shared` or `dedicated`, declared by the operator, with no
  default.
- Host hardware, so a reviewer on a different machine knows what the numbers
  came from: CPU model, online CPUs, threads per core, total memory
  (`MemTotal`), OS release and kernel, and the EC2 instance type read from
  the instance metadata service (IMDSv2, 1-second timeout), recorded as null
  off EC2. A missing hardware field is null, never omitted.
- Preflight, and later postflight, host checks.
- UTC timestamp, generated in the same process that writes the file.

**Cell records** (`kind: "cell"`):

- Candidate, workload and dataset identity.
- Outcome: `pass`, `mismatch`, `refused`, `timeout` or `error`, with a
  message.
- Per-phase raw samples, flagged warmups, summary, peak RSS, and CPU steal.

**Allocation records** (`kind: "alloc"`): per-phase counts from a counting
pass.

**Summary records** (`kind: "pair"`): the paired ratios from D4.

Absolute timings stay in the raw records so that ratios can be recomputed.
When the host class is `shared`, findings in `design.md` cite only ratios.

- *Alternative: CSV.* Rejected: nested raw samples and host checks would need
  side files.
- *Alternative: results outside the repository, referenced by hash* (as `070`
  plans). Rejected for spikes: spike result sets are small, and archived
  changes must be self-contained evidence for the decision record.

### D6. LDBC SNB: BI composite-merged-fk, initial snapshot, typed Arrow tables

`spike-data fetch-ldbc --scale 0.1|1` downloads the pinned archive over
HTTPS (`ureq`) and checks its byte count and SHA-256 before extracting. It
then extracts with the `zstd` and `tar` crates, rejecting absolute paths,
`..` components and any entry that is not a regular file or directory.
`part-*.csv.gz` entries are unpacked with `flate2` to `part-*.csv` during
extraction, so every scale has the same on-disk layout and the `load` phase
measures CSV parsing only, comparably across scales. It
writes a manifest hash over the extracted `initial_snapshot` part files:
relative path, length and content, in path order. Every load recomputes and
records that manifest hash rather than trusting a marker file.

The loader reads `initial_snapshot` part files with `arrow-csv`, using an
explicit schema per entity and no inference:

- ids and foreign keys: `Int64`;
- `creationDate`: `Timestamp(Millisecond, "UTC")`;
- `birthday`: `Date32`;
- `language` and `email`: `List<Utf8>`, split on `;`;
- numeric attributes (`length`, `classYear`, `workFrom`): `Int32`;
- everything else: `Utf8`.

It returns one `RecordBatch` list per vertex type and per edge type. Merged
foreign keys become explicit edge tables (`Comment_hasCreator_Person`,
`Comment_replyOf_Post`, `Comment_replyOf_Comment`,
`Comment_isLocatedIn_Country`, and so on), each with `src`, `dst` and
`creationDate` where the source entity has one. This gives every spike the
same edge-table shape. Vertex identity is `(type, id)`, because ids collide
across types.

- *Alternative: Interactive v1 CsvComposite.* Rejected: the archives are no
  longer at the published URLs. The BI and Interactive schemas match for
  this purpose, and Interactive queries can run on BI data, although without
  official reference results.
- *Alternative: LSQB projected-fk.* Rejected as the primary format: it keeps
  only ids and drops the properties and timestamps that property-filtered
  and time-ordered expansions need. A spike may still use its published
  q1–q9 counts as an independent oracle; adding it is that spike's work.
- *Alternative: converting to Parquet once.* Deferred: SF1 CSV parsing is
  measured as its own `load` phase, and if it dominates spike turnaround a
  spike may cache Arrow IPC files under `$GRUSTIC_SPIKE_DATA`.

### D7. Synthetic generators: seeded, with an independent shape report

All generators use one counter-based SplitMix64 implemented in the harness.
It is about 15 lines, from the public-domain reference, so the output never
changes with a `rand` release. They emit the same edge-table shape as the
LDBC loader (`src`, `dst`, `edge_id` as `Int64`, plus an `Int64` `ts` column
for time-ordered workloads) and a vertex table (`id`).

| Generator | Parameters | Purpose |
| --- | --- | --- |
| R-MAT (Chakrabarti et al., 2004; Graph500 defaults a=0.57, b=0.19, c=0.19) | scale, edge factor, seed | power-law degrees |
| Planted hubs | count, fraction of vertices each hub connects to | known maximum degrees, independent of R-MAT noise |
| Path and 2-D grid | length; width × height | long diameter with a closed-form value |
| Isolates | fraction of extra vertices with no edges | many isolates |
| Self-loops and parallel edges | rate per edge, seed | exact injected counts |

Generators compose as a base shape followed by modifiers. Ids can be laid out
as `dense` (0..n), `shuffled` (a seeded permutation of 0..n) or `sparse`
(a seeded bijective 64-bit mix of 0..n). This lets the identity-mapping spike
reuse the same graphs.

Every generated graph comes with a shape report: vertex and edge counts,
self-loops, parallel edges, isolates, maximum in-degree and out-degree, and,
for path and grid, the diameter. A plain counting pass over the output
computes it, separately from the generator. Tests compare it with the
closed-form values, so the generators are checked by an oracle that is not
the generator itself.

- *Alternative: Barabási–Albert.* Rejected for now: R-MAT plus planted hubs
  covers both skew and known extremes, and R-MAT matches Graphalytics'
  Graph500 datasets if a spike needs to compare against them.

### D8. Harness self-check: smoke and A/A noise floor

This change ends with two measured runs on the benchmark host, stored in
its own `results/`:

- **Smoke.** Load SF0.1, count degrees on `Person_knows_Person`, and compare
  the loader's row counts with the line counts recorded above.
- **A/A.** Run the same binary as both A and B through `spike-pair` on SF1
  degree counting and on an R-MAT graph at scale 20.

The A/A ratio range is the noise floor that later spikes cite. Findings go in
a `## Findings` section appended to this file during apply.

### D9. Benchmark host: one on-demand EC2 instance, started per session

Development builds and tests run in the development container. Every
measured run (tasks 5.5 to 6.3) and the SF1 fetch run on a single AWS EC2
instance that the agent starts before a measurement session and stops after
it, using operator-issued credentials limited to start, stop, reboot,
describe and console output for that instance. Its data directory, toolchain
and build cache stay on its EBS volume between sessions, so datasets are
fetched once. Connection details live only in `.local/agents/`.

Measured binaries are built on the instance itself with a rustup-installed
stable toolchain. The instance runs Ubuntu 24.04 (glibc 2.39) and the
development container a newer glibc, so binaries built in the container do
not run there. Building on the host also makes the run header's source,
rustc version and hardware describe one machine.

The source reaches the instance as a copy of the working tree, including
`.git` and uncommitted edits, synced with `rsync --delete`. It excludes
build output, `spikes/.data/`, `.local/` and `.aws-sessions/`, so no
credentials or machine-local notes leave the container. Spike candidates are
often measured and then rejected, and only the operator commits, so measured
runs are expected to come from a dirty tree. The run header's source
fingerprint (D5) identifies exactly what was built.

The operator monitors sessions and stops the instance if an agent session
dies, so no automatic shutdown is scheduled.

The instance is dedicated to this project and disposable. Setup disables
background jobs that would trip the busy-host check of D4
(`unattended-upgrades`, the `apt-daily` timers and `snapd`); the setup steps
are recorded in `## Findings` so a recreated instance can repeat them.

Sizing, from this change's largest workload:

- SF1 initial snapshot as typed Arrow tables plus derived edge tables: about
  1–2 GB.
- R-MAT scale 20 (2^20 vertices, 16.8 M edges, four `Int64` columns): about
  0.5 GB, plus the shape report's parallel-edge set, about 0.6 GB.
- Two candidates never run at the same time, but the A/A peak plus the page
  cache for the extracted CSV should stay well under physical memory, so
  that no run touches swap.

Choice: **`m7a.xlarge`** (4 vCPU AMD EPYC Genoa, 16 GiB, on demand, about
$0.23 per hour in `us-east-1`), with a 60 GiB `gp3` root volume: about 6 GiB
for OS, toolchain and Cargo cache, about 5 GiB of release build output, the
SF1 data, and room for spike 012's DataFusion and Sail build without
resizing.

Provisioned by the operator in `eu-west-1`: `m7a.xlarge`, AMD EPYC 9R14,
4 cores with 1 thread per core, 15 GiB usable memory, Ubuntu 24.04.5 LTS,
60 GiB root volume, fixed public address.

- Not burstable: T-family CPU credits would change speed mid-run, which is
  exactly the contamination D4 tries to detect.
- On 7th-generation AMD instances each vCPU is a physical core (no SMT), so
  a parallel candidate never shares a core with its own sibling thread.
- 4 cores give later spikes (execution model, parallel traversal) a
  minimal parallel-scaling axis, and keep fat-LTO release builds tolerable.
- 16 GiB costs about 13 % more than `c7a.xlarge` (8 GiB) and leaves room for
  counting builds and later spikes up to SF3.
- *Alternative: `c7a.xlarge`*, about $0.21 per hour. Acceptable for this
  change alone; rejected for the memory margin.
- *Alternative: Graviton `c8g`/`m8g`.* Cheaper, but the expected consumers
  run on x86-64, and SIMD results would not transfer.
- *Alternative: spot.* Rejected: an interruption mid-round breaks the A-B-B-A
  pairing, and spot instances cannot be stopped and resumed with the same
  volume as simply.
- *Alternative: `.metal` or dedicated tenancy.* Rejected as too expensive
  for directional spike numbers. CPU steal is recorded per cell instead.

The instance is the only tenant workload during a session, so runs on it
declare host class `dedicated`. Any recorded steal or busy process is
reported with the results, and a run in which any cell's steal exceeds 1 %
of its CPU time falls back to the `shared` rules (cite only ratios). Prices
are on-demand list prices at the time of writing and only inform the choice.

## Risks / Trade-offs

- **[Risk]** A ratio smaller than the host's noise is cited as a win.
  → The A/A floor is measured here, and the template requires citing it next
  to every ratio.
- **[Risk]** Clearing `VmHWM` per phase also clears other soft-dirty and
  reference bits.
  → Only value `5` is written, which resets the peak RSS counter alone.
  Phases are attributed only within one process.
- **[Risk]** `stats_alloc` is unmaintained.
  → It is used only in counting builds of throwaway code; if it breaks on a
  new toolchain, the counting pass is reported as not run rather than
  replaced silently.
- **[Risk]** A busy-process check that refuses too eagerly blocks work on a
  developer laptop.
  → `--allow-busy-host` proceeds and records the offenders, and the host
  class must then be `shared`.
- **[Risk]** The SF1 SHA-256 comes from Grust's notes, not from our own
  download.
  → The first SF1 fetch verifies it. A mismatch stops the task and goes to
  the operator, without re-pinning.
- **[Risk]** LDBC dataset licence terms.
  → Archives are never committed. The README records LDBC attribution, and
  that results "are not LDBC Benchmark Results", following LDBC fair-use
  guidance.
- **[Trade-off]** Interactive queries on BI data have no official reference
  answers.
  → Spikes compute independent oracles, as the protocol already requires.
- **[Trade-off]** Linux-only RSS and steal.
  → Recorded as null elsewhere. Spikes cite peak memory only from Linux runs.
- **[Risk]** Benchmark-host credentials reach a tracked file. The agent
  reads them during a session, and agent session transcripts in the working
  tree contain their values.
  → `.gitignore` lists `/.aws-sessions/` and the transcript directories, and
  a `pre-commit` hook runs gitleaks on every staged diff, together with
  `cargo fmt --check` and clippy for `spikes/`. The operator installs the
  hook once per clone with `pre-commit install`.

## Findings

All measured runs below ran on one host, recorded in every run header:
**AWS `m7a.xlarge`, AMD EPYC 9R14, 4 vCPU (1 thread per core), 15.2 GiB
(`MemTotal` 15,990,268 kB), Ubuntu 24.04.5 LTS, kernel 7.0.0-1021-aws**,
host class `dedicated`, `rustc 1.101.0` release build with the workspace
profile and empty `RUSTFLAGS`, source fingerprint `ba0e8ad89703…` on commit
`5c28f1f` plus the uncommitted change. Runs on 2026-12-25.

### Benchmark host setup

Repeatable on a recreated instance:

1. `sudo systemctl disable --now unattended-upgrades.service apt-daily.timer
   apt-daily-upgrade.timer apt-daily.service apt-daily-upgrade.service
   snapd.service snapd.socket snapd.seeded.service`.
2. `apt-get install build-essential pkg-config rsync`; rustup with the
   `minimal` profile and the stable toolchain.
3. Sync the working tree with `.git` (design D9), then build twice:
   `CARGO_TARGET_DIR=~/target cargo build --release` for timings and
   `CARGO_TARGET_DIR=~/target-count cargo build --release --features
   spike-harness/count-allocations --bin spike-smoke` for counting. Each
   build takes about 100 s on this host. Separate target directories keep
   the counting binary from replacing the timing binary.

After setup, every preflight and postflight check found no busy process, and
the 1-minute load average was at most 1.08.

### Datasets

| Dataset | Archive SHA-256 | Manifest SHA-256 (`initial_snapshot`) |
| --- | --- | --- |
| BI SF0.1 composite-merged-fk | `7f3fe8b8…9a84` (pin confirmed) | `30e6595cb1aab3470cc4e3379e7f3045ec91704f9298fe2bdb825031470540b6` |
| BI SF1 composite-merged-fk | `a72938e2…ba13` (Grust's pin confirmed by our download) | `f2ddf6ca2f1d513850216590a7bcb08f4107f94e991679bad42b103885b48fe9` |

The SF0.1 manifest hash is the same in the development container and on the
benchmark host. For both scales, the loader's row count equals `wc -l` minus
one header per part file for all 18 entities, computed by a shell script
independent of the loader (task 5.5, 5.6). SF1 examples: Person 10,295;
Person_knows_Person 173,014; Comment 1,739,438; Post 1,121,226.

SF1 `load` (`spike-data load-ldbc`, single run): 2.66 s, peak RSS 782,668
KiB. SF0.1: 0.30 s, 95,656 KiB. Unpacked SF1 `initial_snapshot` CSV: about
830 MB.

### Smoke (task 6.1)

`results/smoke-sf0.1.jsonl`: one candidate, 2 rounds, 4 cells, all `pass`
(edge count 14,368 equals the part files' data lines). `load` median
289 ms, `query:degrees` median 0.33 ms (10 repetitions, range over median
0.049).

### A/A noise floor (task 6.2)

Same binary as A and B, 2 rounds of A-B-B-A, 10 measured repetitions per
cell after 1 warmup. Ratio is B's median over A's.

| Run | Phase | Per-round ratios | Overall | Max CPU steal per cell |
| --- | --- | --- | --- | --- |
| `results/aa-sf1.jsonl` | `load` | 0.9971, 0.9967 | 0.9964 | 0 |
| `results/aa-sf1.jsonl` | `query:degrees` | 1.0002, 0.9988 | 1.0004 | 0 |
| `results/aa-rmat20.jsonl` | `build` | 1.0029, 1.0008 | 1.0027 | 0.023 % |
| `results/aa-rmat20.jsonl` | `query:degrees` | 1.0043, 1.0061 | 1.0034 | 0.023 % |

All per-round A/A ratios lie in [0.9967, 1.0061]. **Noise floor for later
spikes on this host: ±0.007 for these workloads at 2 rounds**; a ratio
within 1.00 ± 0.01 does not distinguish candidates. Steal stayed far below
the 1 % rule of D9, so `dedicated` holds. Caveats: two rounds give only two
ratios per phase, and the floor is workload-dependent; the R-MAT
`query:degrees` cells had a within-cell range over median of about 0.12
(random access into 8 MiB degree arrays) against 0.009 for SF1. The
overall ratio pools all samples and can fall outside the per-round range,
as for R-MAT `query:degrees`.

### Counting pass (task 6.3)

`results/aa-sf1.jsonl` holds one `alloc` record from the counting build
(`count`): `load` 15,064 allocations, 1,434,887,597 bytes;
`query:degrees` 26 allocations, 1,114,392 bytes. The counting run produced
no `cell` record and appears in no `pair` summary.

### Deviations found during apply

- SF1 ships gzip-compressed part files and one renamed header (see Context
  and D6); handled by unpacking at extraction with `flate2`, approved by the
  operator, and by a declared alternative header.
- `arrow-csv` parses `Timestamp(Millisecond, "UTC")` only with `chrono-tz`;
  the loader parses with the offset zone `+00:00` and relabels to "UTC",
  which changes no value.
- The source fingerprint first hashed `git diff HEAD`, which changed when
  files were staged without changing content; it now hashes working-tree
  content under `spikes/` (D5).
- The benchmark host's stable toolchain (1.101.0) is newer than the
  container's (1.100.1); the run header records it, and results cite it.
- The measured runs were built at source fingerprint `ba0e8ad89703…`. The
  final spike source (`41314a59ef52…`) differs only by `cargo fmt`, a
  redundant closure replaced by the function it wrapped in `spike-smoke`, a
  `large_enum_variant` lint expectation and `unwrap_used` allowances in test
  files, all made for the gates of task 7.1. No measured code path changed,
  so the runs were not repeated, to keep benchmark-host usage low.
