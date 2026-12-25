# Tasks

## 1. Spike workspace and protocol

- [x] 1.1 Create `spikes/Cargo.toml` as a standalone workspace (`members = ["0*"]`, stable-toolchain lints and release profile from design D1, `spikes/clippy.toml`) and `spikes/.gitignore` ignoring `.data/`; verify `cargo metadata --manifest-path spikes/Cargo.toml` succeeds and lists only `spike-harness`
- [x] 1.2 Create the `spike-harness` crate in `spikes/001-spike-protocol-and-harness/` with the library and the `spike-data` and `spike-pair` binary targets as stubs, and commit-ready `spikes/Cargo.lock`; verify `cargo build --release --manifest-path spikes/Cargo.toml` succeeds
- [x] 1.3 Write `spikes/README.md` with the protocol rules from design D2, the data directory (`$GRUSTIC_SPIKE_DATA`), LDBC attribution and the "not LDBC Benchmark Results" notice; verify every rule in D2 appears
- [x] 1.4 Write `spikes/TEMPLATE.md` with the sections from design D2, including acceptance and kill criteria per hypothesis and the struck-through amendment rule; verify by filling it in for one hypothesis from `openspec/backlog/003-spike-adjacency-representation/proposal.md` as a worked example in the template's comments

## 2. Measurement

- [x] 2.1 Implement summary statistics over raw samples (min, median, max, median absolute deviation, range over median); verify with unit tests on hand-computed odd, even, single-sample and constant inputs
- [x] 2.2 Implement the phase runner (warmups flagged and kept, measured repetitions, `black_box` on results, query phases receiving the built value by reference); verify with a test that a phase closure runs exactly warmups + repetitions times and that build runs once
- [x] 2.3 Implement per-phase peak RSS via `/proc/self/clear_refs` and `VmHWM`/`VmRSS`, null on non-Linux; verify with a test that allocating and touching 256 MiB in one phase raises its peak by at least 200 MiB and a following phase that allocates nothing reports a peak below that
- [x] 2.4 Implement the `count-allocations` feature with `stats_alloc` as the global allocator and a counting pass that emits `alloc` records; verify with a feature-gated test that a phase allocating a known `Vec` on a spawned thread is counted, and that `cargo build` without the feature does not link `stats_alloc`
- [x] 2.5 Implement the result schema from design D5 (`run`, `cell`, `alloc`, `pair` records, schema version, outcomes `pass`/`mismatch`/`refused`/`timeout`/`error`) and create-new file writing; verify with tests that records round-trip through JSON, that writing to an existing path fails, and that the host class has no default
- [x] 2.6 Implement the run header (commit, dirty flag and source fingerprint from design D5 via read-only `git`, rustc version, profile, `RUSTFLAGS`, host hardware from design D5: CPU model, online CPUs, threads per core, `MemTotal`, OS release, kernel, EC2 instance type via IMDSv2 or null, UTC timestamp); verify by printing a header in the container and on the benchmark host and checking each field against `git rev-parse HEAD`, a fingerprint that changes after editing one tracked file and after adding one untracked file under `spikes/`, `rustc -V`, `nproc`, `lscpu`, `/proc/meminfo`, `uname -r` and the instance type `m7a.xlarge`, and that the container header has a null instance type

## 3. Paired runner

- [x] 3.1 Implement host checks: load average, per-process CPU sampling from `/proc/*/stat` over one second excluding the run's own process tree, and CPU steal deltas from `/proc/stat`; verify with a test that a spawned busy-loop child outside the run is reported as busy and that an idle sample reports none
- [x] 3.2 Implement `spike-pair`: labelled commands, A-B-B-A rounds (rotation for more than two candidates), preflight refusal unless `--allow-busy-host`, per-cell steal, postflight check, heavy-job lock on `$GRUSTIC_SPIKE_DATA/.heavy.lock`, collection of child JSON Lines into one results file; verify with an integration test using a toy child binary that the recorded execution order is A,B,B,A,A,B,B,A for two rounds and that a second concurrent `spike-pair` refuses on the lock
- [x] 3.3 Implement the paired summary (per-round and overall ratio of medians to the baseline, min–max of per-round ratios, cells with non-`pass` outcomes listed and excluded from ratios); verify with a unit test on fixed sample sets with hand-computed ratios, including one `mismatch` cell

## 4. Synthetic generators

- [x] 4.1 Implement SplitMix64 and the id layouts `dense`, `shuffled` and `sparse`; verify with tests against the published SplitMix64 reference outputs for seed 0 and that `shuffled` and `sparse` are bijective on 0..10,000
- [x] 4.2 Implement the independent shape report (counts, self-loops, parallel edges, isolates, max in/out degree, BFS diameter for connected undirected inputs); verify with tests on hand-written five-edge graphs
- [x] 4.3 Implement R-MAT and planted hubs emitting Arrow vertex and edge tables (`src`, `dst`, `edge_id`, `ts`); verify that the same seed gives identical output, a different seed gives different output, edge count equals 2^scale × edge factor, and each planted hub's degree in the shape report is at least its requested fraction of vertices
- [x] 4.4 Implement path and 2-D grid generators; verify with tests that the shape report's diameter equals n − 1 for a path and (w − 1) + (h − 1) for a grid, at a size above any parallel threshold the generator uses
- [x] 4.5 Implement the isolates, self-loop and parallel-edge modifiers; verify with tests that the shape report counts exactly the requested isolates and exactly the injected self-loops and parallel edges on a base graph that has none

## 5. LDBC SNB data

- [x] 5.1 Implement `spike-data fetch-ldbc --scale 0.1|1` with the pins from design (SF0.1: 38,105,600 bytes, SHA-256 `7f3fe8b8…9a84`; SF1: 216,780,094 bytes, SHA-256 `a72938e2…ba13`), heavy-job lock, safe extraction, and manifest hash; verify with tests on a locally built archive that a wrong digest, an absolute path, a `..` entry and a symlink entry are each refused
- [x] 5.2 Add a tiny hand-written fixture in composite-merged-fk layout (two part files for one entity, one row per foreign-key kind, a `;` list, a `+00:00` timestamp); verify it is under 10 KB and contains no LDBC-generated rows
- [x] 5.3 Implement the loader with explicit per-entity Arrow schemas from design D6 and explicit edge tables derived from merged foreign keys; verify with tests on the fixture that each column has the declared type, timestamps equal the expected epoch milliseconds, list columns split correctly, and every merged foreign key yields its edge table
- [x] 5.4 Set up the benchmark host (design D9): record the instance id, region and credential location in `.local/agents/` (never in tracked files), disable background jobs that would trip the busy-host check (`unattended-upgrades`, `apt-daily` timers, `snapd`), install the stable toolchain with rustup and the build packages, and sync the working tree as in design D9; verify that the synced tree contains no `.aws-sessions/` or `.local/`, that start, SSH login, `nproc` = 4, `free -g` ≈ 15 GiB, `cargo build --release --manifest-path spikes/Cargo.toml` on the host, and stop all work, and that the instance is stopped at the end
- [x] 5.5 Fetch and load SF0.1 in the container and on the benchmark host (design D9); verify that the loader's row counts equal the part-file line counts minus one header per part (computed with `wc -l` independently of the loader), and record the manifest hash in this change's `design.md`
- [x] 5.6 Fetch and load SF1 on the benchmark host; verify that the archive digest matches the pin (stop and report to the operator on mismatch), that row counts match the `wc -l` check, and record the load time and peak RSS of the `load` phase

## 6. Harness self-check

All runs in this section happen on the benchmark host from design D9, which the agent starts before the session and stops after it, with host class `dedicated` unless D9's steal rule applies.

- [x] 6.1 Write the smoke binary (load SF0.1, count `Person_knows_Person` degrees, check the edge count against task 5.5) and run it through `spike-pair` with one candidate; verify `results/smoke-sf0.1.jsonl` exists in this change with outcome `pass` and a complete run header, including the host hardware fields
- [x] 6.2 Run the A/A noise-floor experiment (same binary as A and B, two rounds) on SF1 degree counting and on R-MAT scale 20; verify `results/aa-sf1.jsonl` and `results/aa-rmat20.jsonl` exist, and record the per-round ratio ranges, host class, steal and host hardware (instance type, CPU model, cores, memory) in a `## Findings` section of this change's `design.md`
- [x] 6.3 Run the counting pass for the smoke binary; verify an `alloc` record exists and that the counting run's timings are absent from every `pair` summary

## 7. Gates, plan and project memory

- [x] 7.1 Run `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (with and without `count-allocations`) and `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps` in `spikes/`; verify all pass and record exactly what ran
- [x] 7.2 Add to `openspec/backlog/014-workspace-and-ci-gates/proposal.md` that the root workspace excludes `spikes/`; verify `openspec validate --all --strict` still passes
- [x] 7.3 Update project memory: add "spike", "paired ratio", "A/A noise floor" and "host class" to `glossary.md`, and note in `architecture-map.md` that `spikes/` is a separate, temporary workspace outside the product crates, agent-scoped including its manifests, built on stable with no toolchain pin; verify the index in `.agents/project-memory/README.md` is still accurate
- [x] 7.4 Add `.pre-commit-config.yaml` with gitleaks (pinned release) on the staged diff, and `cargo fmt --check` and clippy `-D warnings` for `spikes/`; add `/.aws-sessions/` and `/.agent-shell/` to `.gitignore`; verify `pre-commit run --all-files` passes, that gitleaks flags a planted fake AWS key, and that no tracked or staged file contains a credential value from the session file

## Workflow follow-up

- Stop for operator review of `proposal.md`, `design.md` and `tasks.md` before task 1.1, including the benchmark instance choice (design D9).
- Archive with `openspec archive 001-spike-protocol-and-harness`, then run `openspec validate --all --strict`.
