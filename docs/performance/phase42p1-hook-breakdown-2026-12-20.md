# 42P1 — after-edit hook breakdown (timing report, 2026-12-20)

Clerk, exclusive timing lane. Uncommitted. Brief: `docs/tasks/phase-42/42P1-hook-breakdown.md`, step 2.

## Binaries

| Role | Path | Commit | sha256 |
|---|---|---|---|
| instrumented | `/private/tmp/claude-501/-Users-liammorales-Projects-barnhouse/def94e78-a534-4acb-b936-0a026467328e/scratchpad/bin/barnhouse-42P1-instrumented` | `6e0da97` + `docs/performance/results/phase42p1/hook-breakdown.patch` | `f2cc8b03b1c37026bc51ae134dc8a2ca272b79df4164dca9310272174c86a92e` |
| plain | `/private/tmp/claude-501/-Users-liammorales-Projects-barnhouse/def94e78-a534-4acb-b936-0a026467328e/scratchpad/bin/barnhouse-42P1-main` | `6e0da97` (no patch) | `7fa39dc8324488e7a614ebf4bfe86d6d5cb4e94b6d89970954805c9fa90824c6` |

Both shas were checked with `shasum -a 256` before the first run and match the values in the brief. The commit is taken from the brief and the phase README; I did not separately verify it from the binary. The JSON field `head` records the main checkout (`0957a0f…`), not the binary, as the rules require.

Clones (pinned, clean, not modified): django `56b3b1bf02099ec86c6a4ef7ed17dd674689cedd`, terraform `ff79b3b490ca06ec4acc0003212f46a0e89c9008`.

## Commands

All run as `caffeinate -is python3 -I -B scripts/scale-benchmark.py …`, one at a time, from the main checkout. The flags match `--help`.

```
# 1, 2 (Django, instrumented)
--barnhouse $SCRATCH/bin/barnhouse-42P1-instrumented --out $SCRATCH/timing/p1/django-instr-{1,2}.json --sizes "" --repo $SCRATCH/clones/django --work $SCRATCH/timing/p1/work --samples 90 --profile --edit-ext .py --git-state refreshed
# 3, 4 (Terraform, instrumented)
--barnhouse $SCRATCH/bin/barnhouse-42P1-instrumented --out $SCRATCH/timing/p1/terraform-instr-{1,2}.json --sizes "" --repo $SCRATCH/clones/terraform --work $SCRATCH/timing/p1/work --samples 90 --profile --edit-ext .go --git-state refreshed
# 5 (Django, plain, no --profile)
--barnhouse $SCRATCH/bin/barnhouse-42P1-main --out $SCRATCH/timing/p1/django-plain.json --sizes "" --repo $SCRATCH/clones/django --work $SCRATCH/timing/p1/work --samples 90 --edit-ext .py --git-state refreshed
# 6 (Terraform, plain, no --profile)
--barnhouse $SCRATCH/bin/barnhouse-42P1-main --out $SCRATCH/timing/p1/terraform-plain.json --sizes "" --repo $SCRATCH/clones/terraform --work $SCRATCH/timing/p1/work --samples 90 --edit-ext .go --git-state refreshed
```

Raw results: `$SCRATCH/timing/p1/{django,terraform}-instr-{1,2}.json`, `$SCRATCH/timing/p1/{django,terraform}-plain.json`; logs alongside as `.log`. `$SCRATCH` is `/private/tmp/claude-501/-Users-liammorales-Projects-barnhouse/def94e78-a534-4acb-b936-0a026467328e/scratchpad`.

Notes on the work directory: a shell command containing `rm -rf` was denied by the clerk guard, so I did not retry it. The `work/` directory was already empty between runs (`scale-benchmark.py` removes its own workspaces), so nothing needed deleting.

## Results

Each step is the mean of the two instrumented runs of its `hooks.after_edit_profile` p50. Shares are of the mean hook p50. Nested spans overlap: `git …` spans sit inside `refresh`, and `call_index.*` / `build_graph` sit inside `impact.total`, so shares do not sum to 100%.

### Django (`.py`, 2,943 edit candidates)

Hook p50: run 1 **293.9 ms**, run 2 **295.1 ms**, mean **294.50 ms**.

| Step | depth | run 1 ms | run 2 ms | mean ms | share of hook p50 |
|---|---|---|---|---|---|
| `call_index.read_symbols` | 1 | 52.03 | 52.04 | 52.03 | 17.7% |
| `call_index.read_calls` | 1 | 80.15 | 80.17 | 80.16 | 27.2% |
| `call_index.build_calls` | 1 | 37.54 | 37.83 | 37.69 | 12.8% |
| **call-index build (sum of the three)** | | 169.72 | 170.04 | **169.88** | **57.7%** |
| `graph.read_files_imports` | 1 | 10.42 | 10.45 | 10.43 | 3.5% |
| `build_graph` | 1 | 13.05 | 13.18 | 13.12 | 4.5% |
| `refresh` | 0 | 72.37 | 73.25 | 72.81 | 24.7% |
| `git status --porcelain=v2 --branch` | 1 | 62.01 | 62.72 | 62.36 | 21.2% |
| `git var -l` | 1 | 4.84 | 4.90 | 4.87 | 1.7% |
| `git rev-parse --is-bare-repository --show-toplevel` | 1 | 3.27 | 3.37 | 3.32 | 1.1% |
| `impact.total` | 0 | 212.95 | 213.44 | 213.19 | 72.4% |
| `impact.call_trace` / `impact.traverse` / `impact.narrow` | 1 | ≤0.01 | ≤0.01 | ≈0.01 | 0.0% |
| `config.load` (deliver, locate, compute) | 0 | 0.08 | 0.08 | 0.08 | |
| `db.open compute#1` | 0 | 0.43 | 0.43 | 0.43 | |
| `db.open give` (mean 0.31 calls/run) | 0 | 0.00 | 0.00 | 0.00 | 0.0% |
| **config loads plus database opens (sum of spans)** | | 0.51 | 0.51 | **0.51** | **0.17%** |
| `render.*` | 0 | 0.00 | 0.00 | 0.00 | 0.0% |

### Terraform (`.go`, 2,095 edit candidates)

Hook p50: run 1 **178.0 ms**, run 2 **178.7 ms**, mean **178.35 ms**.

| Step | depth | run 1 ms | run 2 ms | mean ms | share of hook p50 |
|---|---|---|---|---|---|
| `call_index.read_symbols` / `read_calls` / `build_calls` | | — | — | **not present** | not measured |
| `graph.read_files_imports` | 1 | 11.86 | 11.96 | 11.91 | 6.7% |
| `build_graph` | 1 | 71.02 | 71.39 | 71.20 | 39.9% |
| `refresh` | 0 | 64.53 | 64.65 | 64.59 | 36.2% |
| `git status --porcelain=v2 --branch` | 1 | 53.16 | 53.19 | 53.17 | 29.8% |
| `git var -l` | 1 | 4.84 | 4.92 | 4.88 | 2.7% |
| `git rev-parse --is-bare-repository --show-toplevel` | 1 | 3.29 | 3.36 | 3.33 | 1.9% |
| `impact.total` | 0 | 104.34 | 105.17 | 104.75 | 58.7% |
| `impact.traverse` / `impact.narrow` | 1 | ≤0.01 | ≤0.01 | ≈0.01 | 0.0% |
| `config.load` (deliver, locate, compute) | 0 | 0.08 | 0.08 | 0.08 | |
| `db.open compute#1` | 0 | 0.42 | 0.43 | 0.42 | |
| `db.open give` (mean 0.6 calls/run) | 0 | 0.55 | 0.57 | 0.56 | 0.3% |
| **config loads plus database opens (sum of spans)** | | 1.05 | 1.08 | **1.07** | **0.60%** |

The Terraform profile contains no `call_index.*` label in either run. `impact.total` (104.75 ms) is 58.7% of the hook and `build_graph` (71.20 ms) is 39.9%. The call-index build is therefore **0 ms measured** on this path; see "Open question" below.

Django's `db.open give` p50 is 0.00 ms, but the span runs in 28 of 90 samples (mean 0.31 calls per run). Its p50 understates it, and the config+db sum is therefore a lower bound on the mean cost.

## Instrumentation overhead (plain vs instrumented hook p50)

| Repository | plain p50 ms | instrumented p50 ms (run 1, run 2) | difference vs instrumented mean |
|---|---|---|---|
| Django | 294.5 | 293.9, 295.1 | 0.00 ms (0.00%) |
| Terraform | 177.8 | 178.0, 178.7 | +0.55 ms (+0.31%) |

The instrumentation adds no measurable cost at this resolution.

## Spread between the two runs

| Repository | hook p50 run 1 vs run 2 | spread | largest per-step spread |
|---|---|---|---|
| Django | 293.9 vs 295.1 | 1.20 ms (0.41%) | `git status` 0.71 ms; `call_index.build_calls` 0.29 ms; `call_index.read_symbols` 0.01 ms; `call_index.read_calls` 0.02 ms |
| Terraform | 178.0 vs 178.7 | 0.70 ms (0.39%) | `impact.total` 0.83 ms; `build_graph` 0.37 ms |

## Decision rule (applied mechanically, as written in the brief)

Rule: call-index build ≥ 30% of the hook p50 on Django **or** Terraform → open 42P4. Config loads plus database opens ≥ 10% → follow-up task. Neither → drop 42P4. Within 1.5× of a threshold (20–30% or 6.7–10%) → NEAR-THRESHOLD, escalate.

- Django call-index build: **57.7%** ≥ 30% → triggers.
- Terraform call-index build: **not measured** (no spans). It cannot trigger or be near threshold from this run.
- Config loads plus database opens: Django **0.17%**, Terraform **0.60%**. Both are far below 10% and outside the 6.7–10% band.
- NEAR-THRESHOLD: none of the rule's metrics is in the 20–30% or 6.7–10% bands. (For information only, not a rule metric: Terraform `graph.read_files_imports` is 6.7%, on the band's lower edge; the rule does not use it.)

**Branch that applies: open 42P4** (the Django call-index build is 57.7%, over the 30% threshold). No follow-up task for config/db opens. Not "dropped".

## Open question for the architect (not decided here)

The Terraform after-edit profile has no `call_index` spans in either run, while Django has all three. `impact.narrow` shows 0.00 ms and `impact.traverse` 0.01 ms. In the source the call index is reached from `native.rs` at lines 752, 906 and 922, but the patch is applied only in the instrumented binary, so I could not verify from the main checkout whether the Go path bypasses it or whether the spans miss it. The rule is satisfied by Django alone, so this does not change the branch, but the brief's premise ("the impact query builds the whole call index") is shown here only for Python. The architect should settle whether 42P4's design applies to Go before anything relies on a Terraform call-index number.

## Largest step

Leaf step on Django: `call_index.read_calls` (80.16 ms, 27.2%). On Terraform: `build_graph` (71.20 ms, 39.9%). `refresh` (Git, 24.7% and 36.2%) is the largest container outside `impact.total`.

## Not measured

- Linux, and any other OS.
- Cold caches: all samples are warm (after a fresh index in the benchmark's workspace).
- Other repositories or languages (only Django `.py` and Terraform `.go`).
- The call-index build on Terraform (no spans; see above).
- The `compaction_notes`, `file_context` and gather-session-end config/db sites: not on the after-edit path, so they do not appear in this profile.
- Shares are of p50s per step (the profile's p50 is over the summed time per label per sample). Sums of step p50s are approximations of the mean, not exact decompositions of the hook p50.
- The binary's commit is taken from the brief and README; not re-verified from the binary.
