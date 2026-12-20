# 42P2 final re-run under the paired protocol (2026-12-20)

Clerk report. Timing lane only; nothing else was building or benchmarking. Task: `docs/tasks/phase-42/42P2-go-module-rows.md`,
ruling `## Architect ruling on the timing (2026-12-20)`. This re-run is the final one under that ruling.

**Verdict: INVALID-GATE.** The original rule read literally gives DROP, but the validity gate trips for `trace` and
`context compile` (and for `search`). The gate's default is DROP only when it is applied to a valid arm. The brief says the
architect decides when the gate trips, so no DROP is applied here. See "Verdict" below.

## Binaries

| Arm | Path | Commit | sha256 (verified before the run) |
|---|---|---|---|
| BEFORE | `/private/tmp/claude-501/-Users-liammorales-Projects-barnhouse/def94e78-a534-4acb-b936-0a026467328e/scratchpad/bin/barnhouse-p2-before` | 249f20c | `577702a7208f083453afc927f8c9e0f74eac20674024840d16297d517b317f43` |
| AFTER | `/private/tmp/claude-501/-Users-liammorales-Projects-barnhouse/def94e78-a534-4acb-b936-0a026467328e/scratchpad/bin/barnhouse-p2-after` | 8a2cf00 (42P2) | `292590686dc94ea417afeb2bdce5358bf3b21d207f6a73dfd77b358cd816621c` |

Both `shasum -a 256` values matched the brief. Neither binary was rebuilt. The shas differ, so the script's same-binary check did not refuse the run.

## Command

Run once, under `caffeinate -is`, in the background, with stdout and stderr to a log:

```
caffeinate -is python3 -I -B scripts/paired-bench.py --barnhouse $SCRATCH/bin/barnhouse-p2-before --barnhouse $SCRATCH/bin/barnhouse-p2-after --repo $SCRATCH/clones/terraform --target internal/command/meta.go --samples 40 --warmup 5 --runs 5 --out $SCRATCH/timing/p2b --git-state refreshed
```

`$SCRATCH` = `/private/tmp/claude-501/-Users-liammorales-Projects-barnhouse/def94e78-a534-4acb-b936-0a026467328e/scratchpad`.
Clone: `$SCRATCH/clones/terraform` (pinned, not modified). Target: `internal/command/meta.go`. Schema: version 22 (shared by both binaries).
Exit code 0. Log: `$SCRATCH/timing/p2b.log`.

Before the run, the sanity checks were: no `cargo`, `rustc` or `barnhouse` process running; load average 3.26 1-minute; `$SCRATCH/timing/p2b` did not exist.

## Raw results

- `$SCRATCH/timing/p2b/run-1.json` … `run-5.json`, `$SCRATCH/timing/p2b/summary.json`
- Copies in the repository: `docs/performance/results/phase42p2b/run-1.json` … `run-5.json`, `docs/performance/results/phase42p2b/summary.json`
- Per-run paired table computed from the run JSON by `$SCRATCH/timing/p2b-paired.py` (its output is reproduced below).

## Load average at the start of each run (`vm.loadavg`, 1 / 5 / 15 min)

| Run | Order (start binary) | Load average |
|---|---|---|
| 1 | BEFORE | 3.40, 3.40, 3.77 |
| 2 | AFTER | 4.20, 3.60, 3.81 |
| 3 | BEFORE | 3.44, 3.47, 3.76 |
| 4 | AFTER | 4.04, 3.67, 3.81 |
| 5 | BEFORE | 4.77, 3.91, 3.90 |

The 1-minute load rose from 3.4 to 4.8 across the runs. It was never idle, and it is not the cause of the two modes.

## Output identity

`identical` (after the allow-listed volatile packet fields are removed) was true for `trace`, `context_compile` and `search` in all 5 runs.
`context_compile` is the only command whose BEFORE output differs from itself between calls: `$.data.created_at` and `$.data.id` (the
packet id and timestamp). Those paths are allow-listed, and in every run the BEFORE self-check reported `context_compile` as not identical,
with exactly those two paths masked. No other path differed.

## Per-run p50 tables (ms)

Spread = max − min of the BEFORE per-run p50s. %median = spread / median of the BEFORE per-run p50s × 100.

| Command | Arm | Run 1 | Run 2 | Run 3 | Run 4 | Run 5 | Mean | Spread | %median | Gate (20%) |
|---|---|---|---|---|---|---|---|---|---|---|
| trace | BEFORE | 293.30 | 173.39 | 245.58 | 173.49 | 297.47 | 236.65 | 124.08 | 50.5 | **INVALID** |
| trace | AFTER | 258.60 | 138.68 | 211.08 | 139.17 | 262.81 | 202.07 | 124.13 | 58.8 | invalid (not the decision arm) |
| context_compile | BEFORE | 303.18 | 181.63 | 254.42 | 182.31 | 305.49 | 245.41 | 123.86 | 48.7 | **INVALID** |
| context_compile | AFTER | 268.54 | 147.02 | 219.61 | 147.34 | 270.94 | 210.69 | 123.92 | 56.4 | invalid (not the decision arm) |
| search | BEFORE | 153.46 | 34.70 | 105.04 | 34.75 | 154.93 | 96.58 | 120.23 | 114.5 | **INVALID** |
| search | AFTER | 153.41 | 34.71 | 105.18 | 34.73 | 154.84 | 96.57 | 120.13 | 114.2 | invalid (not the decision arm) |

The gate is computed for every arm, but the decision uses the BEFORE arm's gate. The AFTER arm's gate is reported for completeness.

## Median per-sample A/B ratio (diagnostic only, from `summary.json`)

| Command | AFTER / BEFORE, median per-sample ratio |
|---|---|
| trace | 0.858 |
| context_compile | 0.864 |
| search | 1.000 |

## Per-run paired difference (supporting only; not the rule)

Paired difference = AFTER p50 − BEFORE p50 within the same run. Percent is relative to that run's BEFORE p50.

| Command | Run 1 | Run 2 | Run 3 | Run 4 | Run 5 | Mean | Sign consistent across 5 runs |
|---|---|---|---|---|---|---|---|
| trace | −34.70 ms (−11.8%) | −34.71 ms (−20.0%) | −34.50 ms (−14.0%) | −34.32 ms (−19.8%) | −34.66 ms (−11.7%) | −34.58 ms | **yes (all negative)** |
| context_compile | −34.64 ms (−11.4%) | −34.61 ms (−19.1%) | −34.81 ms (−13.7%) | −34.97 ms (−19.2%) | −34.55 ms (−11.3%) | −34.72 ms | **yes (all negative)** |
| search | −0.05 ms (−0.0%) | +0.01 ms (+0.0%) | +0.14 ms (+0.1%) | −0.02 ms (−0.0%) | −0.09 ms (−0.1%) | −0.00 ms | no (mixed, all within ±0.15 ms) |

The paired difference is stable at about −34.6 ms for `trace` and `context_compile` in every run, although the relative figure
moves between −11% and −20% with the machine-state mode. `search` is unchanged, as expected for a change that does not touch it.

## Verdict

**Rule applied as written** (per the brief, the original rule unchanged): KEEP needs an improvement that is larger than the BEFORE spread
(124.08 ms for `trace`, 123.86 ms for `context_compile`) and larger than 2%, with nothing worse than its spread and 2%.

- `trace`: mean improvement 34.58 ms, which is below the spread of 124.08 ms. The KEEP condition fails. The literal rule gives DROP.
- `context_compile`: mean improvement 34.72 ms, below the spread of 123.86 ms. The KEEP condition fails. The literal rule gives DROP.
- `search`: no change (mean diff 0.00 ms). Nothing worsens.

The rule's result is DROP for both candidate metrics. The same holds if the improvement is measured as a median of per-run paired
differences (−34.6 ms), because the paired difference is far below every spread.

**Gate:** the BEFORE arm's per-run p50s exceed 20% of their median for all three commands (50.5%, 48.7%, 114.5%). The gate therefore
trips for `trace` and `context_compile`, which are the rule's metrics. Under the ruling's default, a tripped gate means DROP.

**Status: INVALID-GATE.** Not NEAR-THRESHOLD: the 34.6 ms improvement is about 0.28× the 124 ms spread, and about 14% of the mean, against
a 2% floor. The gate is the open question, not the rule's threshold. The brief says the architect decides whether the gate was
mis-specified for run-level machine-state shifts. The clerk does not apply DROP.

Observations for the architect (not criteria):
- The BEFORE per-run p50s fall near 173–182 ms (runs 2 and 4) or near 293–305 ms (runs 1 and 5). Run 3 sits between them at 245 ms
  (`trace`) and 254 ms (`context_compile`), so the modes are not cleanly two. The AFTER arm follows the same pattern in the same runs.
  That is why the paired difference is stable while the spread is large.
- Within a run, the AFTER arm is consistently about 34.6 ms faster for `trace` and `context_compile`, and the `search` control is flat.
  Whether that paired effect counts as a benefit under the protocol is the architect's call.
- The `search` gate trips too (114.5%), so `search` cannot serve as a clean control either.

## What was NOT measured

- The after-edit hook was not re-timed in this run. The hook is a separate-arm measurement (ruling, item 6). The earlier hook figure (175.3 → 142.1 ms) is not re-checked here.
- Nothing about the `trace` or `context compile` output beyond byte identity of stdout was checked. Output identity says nothing about correctness; the differential test in 42P2 covers that.
- No Terraform graph-only timing (`build_graph` alone) was measured.
- Only one target file (`internal/command/meta.go`) was used, and only the Terraform clone at its pinned commit.
- Cold-cache and fresh-clone (`--git-state fresh`) states were not measured; the run used `--git-state refreshed`.
- No agent task success was measured. These are offline latency numbers.
- Board row status (42P2 `measured`) was not changed. The clerk does not edit the board.
