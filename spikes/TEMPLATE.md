# Design

<!--
Spike design template (change 001, design D2). Copy this file into the spike
change's design.md and fill every section. Sections marked "before measuring"
are written and pushed for review before the first measured run.

Amendment rule: a hypothesis, criterion or time box changed after measuring
keeps its original text struck through (~~like this~~), followed by the new
text and the reason. Never delete or silently rewrite it.
-->

## Question and decision informed

<!-- Before measuring. The question, and which decision record entry it feeds. -->

## Hypotheses

<!--
Before measuring. Each hypothesis has an acceptance criterion and a kill
criterion, each a threshold on a named metric, with the noise floor in mind.

Worked example, from openspec/backlog/003-spike-adjacency-representation:

### H1. Immutable CSR is close to the best traversal layout

- Statement: immutable CSR (forward plus reverse) is close to the best
  candidate on every traversal workload and uses the least memory per edge.
- Metric: per workload, ratio of CSR's median `query:*` time to the best
  candidate's median, from `spike-pair` on the benchmark host; bytes per edge
  from the `build` phase's peak RSS.
- Acceptance: on every traversal workload on SF1 and R-MAT scale 20, the
  ratio is at most 1.10 plus the A/A noise floor, and CSR has the lowest bytes
  per edge of all candidates.
- Kill: on any traversal workload the ratio exceeds 1.25 plus the noise
  floor, or another candidate uses at least 20 % fewer bytes per edge.
- Amendment example: ~~ratio at most 1.05~~ ratio at most 1.10, because the
  measured A/A floor was 0.04, which left no room for a real 5 % margin.
-->

## Time box

<!-- Before measuring. Effort in days. When it runs out, report what exists
and mark unmeasured candidates as "not measured". -->

## Candidates

## Workloads and datasets

<!-- Dataset identities exactly as recorded by the harness (archive pin and
manifest hash, or generator, parameters and seed). -->

## Protocol

<!-- Warmups, measured repetitions, rounds (default 2, A-B-B-A), host and
host class, and the A/A noise floor cited (change 001, design.md, Findings). -->

## Correctness

<!-- How each candidate's answers are checked against an oracle computed
independently of the candidates, before its timings count. Disagreement is
a `mismatch` and its timings are not compared. -->

## Results

<!-- Ratios with dispersion (min–max of per-round ratios) for every cell,
including slower ones, refusals, timeouts and failures. Each row links its
results file. Every table names its host: instance type if any, CPU model,
cores and memory, copied from the run header. On a `shared` host, cite only
ratios. -->

## Negative results

## Threats to validity

## Recommendation for the decision record
