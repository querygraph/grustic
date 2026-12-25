# Grustic spikes

Spikes are time-boxed experiments that inform Grustic's foundation decisions.
Each spike is an OpenSpec change; its code lives in `spikes/<change-id>/` and
its evidence in the change's `results/` and `design.md`.

This directory is a separate Cargo workspace. It is not a member of the
product workspace, product crates never depend on it, and the decision record
(`013-foundation-decision-record`) deletes it. Everything under `spikes/`,
including the manifests, is agent-scoped. It builds with the current stable
toolchain; the run header records the exact `rustc` version.

The shared harness is the crate `spike-harness` in
`001-spike-protocol-and-harness/`. A spike depends on it by path and copies
[`TEMPLATE.md`](TEMPLATE.md) into its change's `design.md`.

## Rules

1. **Optimized native builds only.** Measure `--release` builds with the
   workspace profile. `RUSTFLAGS` and the profile are recorded; `target-cpu`
   stays at its default so numbers stay comparable across hosts.
2. **One heavy job at a time.** `spike-pair` and `spike-data fetch-ldbc` hold
   `$GRUSTIC_SPIKE_DATA/.heavy.lock` and refuse to start while another holds
   it. Do not run builds or other benchmarks beside a measured run.
3. **Shared hosts cite only paired ratios.** On a host with class `shared`,
   cite ratios from `spike-pair`, never absolute times, and cite the A/A noise
   floor (change 001, `design.md`, `## Findings`) next to every ratio.
4. **Spike numbers are directional.** They are never published as
   performance claims.
5. **Correctness before timing.** A candidate whose answer disagrees with an
   independent oracle is a `mismatch`, and its timings are not compared.
6. **Keep every outcome.** Failures, refusals, timeouts and slower results
   are kept and reported.
7. **Name the host.** Every cited result names the host it came from:
   instance type if any, CPU model, cores and memory, as recorded in the run
   header. Numbers from different hosts are never compared directly; a
   reviewer reproducing on another host compares ratios.
8. **Keep benchmark-host usage low.** Start the benchmark instance only for a
   measurement session, use the default 2 rounds, and stop it as soon as the
   session ends.
9. **Spike code stays out of the product.** It is never imported by product
   crates, and the decision record deletes it.

## Running a comparison

```sh
cargo build --release --manifest-path spikes/Cargo.toml
# The counting build gets its own target directory so it never replaces the
# timing binaries.
CARGO_TARGET_DIR=/target-count cargo build --release --manifest-path spikes/Cargo.toml \
    --features spike-harness/count-allocations --bin <bin>
spike-pair --host-class dedicated \
    --out openspec/changes/<id>/results/<label>.jsonl \
    --candidate "a=/target/release/<bin> <args>" \
    --candidate "b=/target/release/<bin> <args>" \
    --count "count=/target-count/release/<bin> <args>"
```

Each candidate command is one cell: it runs its phases through
`spike_harness::runner` and prints one JSON Lines `cell` record on stdout.
The command is split on spaces and run without a shell. `spike-pair` runs
A-B-B-A rounds (default 2), checks the host before, during and after, and
writes the header, cells, `alloc` records of the optional counting pass and
paired ratios to a new results file. Results files are never overwritten.
`SPIKE_WARMUPS` and `SPIKE_REPETITIONS` (default 1 and 10) set the
repetitions of query phases.

`spike-smoke` is the harness self-check of change 001 and an example of a
spike binary.

## Data directory

Large data lives in `$GRUSTIC_SPIKE_DATA`, which defaults to `spikes/.data/`
(ignored by git). `spike-data fetch-ldbc --scale 0.1|1` downloads, verifies
and extracts the pinned LDBC SNB archives there.

## LDBC data

The LDBC Social Network Benchmark datasets are produced by the Linked Data
Benchmark Council (LDBC, <https://ldbcouncil.org>) and downloaded from
<https://datasets.ldbcouncil.org>. Archives are never committed to this
repository.

Spike results computed on these datasets **are not LDBC Benchmark Results**.
They are not audited, do not follow the LDBC benchmark specifications'
reporting rules, and must not be presented as LDBC results.
