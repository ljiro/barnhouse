# Is 0.2.0 better than 0.1.0? (task 41l, 2026-12-15)

**Verdict, by the rule fixed in [the brief](../tasks/phase-41/41l-release-comparison.md): not better as written.** Rules 1 (retrieval), 2 (hot
paths) and 3 (upgrade path) hold. Rule 4 fails on the letter: two costs are not on the list the rule allows, and one of them is unexplained.
Every other measurement favours 0.2.0, mostly by a wide margin. **Whether to release is the user's decision, on the corrected cost list below.**

Nothing here measures whether agents use Barnhouse or finish tasks faster; no offline measurement can.

## What was compared

- `v0.1.0` = `d5bc06c` (binary sha256 `a602b8e6…270efa`) and `main` = `ead5e99` (sha256 `df158ae5…682f28d`), both release builds from separate
  worktrees. `main` at the time had 41a and 41b Part 2 and not 41b Part 1 (dropped), not 39g (dropped). Later commits change only docs and results.
- Machine: Apple silicon, macOS, nothing else running, `caffeinate -is`. Order v0.1.0, main, main, v0.1.0; **two runs per arm**, so spreads are from
  two samples. Raw results, scripts and logs: `results/release-0.2.0/`. The two binaries accept the same flags for every script used.
- Repositories at their pinned commits (Django `56b3b1bf`, Terraform `ff79b3b4`); the 100,000-file tree is the synthetic generator in
  `scripts/scale-benchmark.py`.

## Rule 1 — retrieval (frozen sets, 2,000 and 8,000 tokens): holds

No metric is significantly worse in any of the six cells (`compare-evals.py`: p < 0.05 and the interval excludes 0). Significantly better:

| Set | Metric | 2,000 tokens | 8,000 tokens |
|---|---|---|---|
| TypeScript (60 tasks) | reciprocal rank | +0.119 | +0.120 |
| TypeScript | precision@5 | +0.020 | no significant change |
| Python (59 tasks) | reciprocal rank | +0.065 | +0.063 |
| Go (59 tasks) | everything | no significant change | no significant change |

Estimated packet tokens are lower in every cell. Raw: `results/release-0.2.0/frozen/`. Paired subsets are used where a task failed on one side.

## Rule 2 — hot paths: holds (one borderline item)

p50, mean of two runs. Every row not marked is "faster" under the script's rule (beyond both arms' spread and 2%).

| Workload | After-edit hook | Clean search | Clean `context compile` | First search after commit |
|---|---|---|---|---|
| 10,000 files | 310.5 → 39.4 ms | 59.4 → 33.0 ms | 205.3 → 58.7 ms | 154.9 → 77.0 ms |
| 100,000 files | 2,880 → 145.1 ms | 413.6 → 140.4 ms | 1,819 → 284.8 ms | 1,378 → 445.9 ms |
| Django (`.py` edits) | 3,619 → 295.2 ms | 486 → 240.6 ms | 3,707 → 275.6 ms | 354.9 → 189.4 ms |
| Terraform (`.go` edits) | 383.9 → 178.1 ms | 236.6 → 195.9 ms (within noise) | 495.9 → 315.8 ms | 315.6 → 162.4 ms |

Also at 100,000 files: dirty `search` 1,200 → 148.9 ms, dirty `context compile` 2,761 → 300.3 ms, no-op index 0.95 → 0.44 s, pre-edit hook
13.2 → 6.1 ms, `context compile` peak memory 460 → 30.7 MB. Full tables: `results/release-0.2.0/timed/compare-timed.md`.

**The one slower search metric: Terraform second search after a commit**, 72.8 → 75.9 ms in the first runs. A rerun with four more runs per arm
(`results/release-0.2.0/timed-terraform-rerun/`) gives, over all six runs, 73.6 → 76.8 ms (+3.2 ms, +4.4%) against a v0.1.0 spread of 3.6 ms, so the
rule's answer is **no, not beyond the spread**; over the four new runs alone the same arithmetic says yes (+3.25 ms against 3.1 ms). Main was
slower in every pair. The Terraform pre-edit hook is also 0.1–0.2 ms slower (6.3 against 6.1–6.2 ms). This is reported as a small cost, neither
confirmed nor dismissed.

## Rule 3 — upgrade path: holds

A 0.1.0 workspace with a 100,000-file index and a version-1 `config.toml`, opened by `main` (full log: `results/release-0.2.0/upgrade/`):

- Schema 15 → 22; migrations 0016–0022 all applied (five fresh copies); about 4 s for the migrations and 11.3 s for the first `barnhouse index`.
- A pre-migration backup exists (`pre-migration-v15-to-v22-<UTC>.db`, 517.9 MB against a 530.9 MB database) and passes `integrity_check`.
- `search` returns the same 20 items in the same order as 0.1.0; `context compile` the same 18 files; `integrity_check` and `foreign_key_check`
  are clean; `doctor` reports healthy.
- `config migrate --dry-run` shows version 1 → 2; the version-1 file loaded, unchanged, until `--yes`.
- Rolling back with `db restore` and the 0.1.0 binary works.

The test found errors in the upgrading guide (wrong migration range, backup name, missing disk and hook notes); they are fixed in `decb56d`.

## Rule 4 — costs: the list needs correcting

| Cost | Listed | Measured (10,000 / 100,000 files; Django; Terraform) | Explained? |
|---|---|---|---|
| Cold index slower | +15–24% | +18.3% / +21.0%; +15.2%; +14.9% | Yes: migration 0021's callee index (Phase 40) |
| Database larger | +2.3% | **+6.9% / +5.7%; +13.0%; +10.4%** (upgrading a 0.1.0 database: +10.2%) | Mostly: the 2.3% is migration 0021 alone; the rest is the indexes added by 0016–0020, by earlier records (not re-measured per migration) |
| Cold-index peak memory | not listed | **+5.3% / +28.3%** (30.6 → 39.3 MB at 100,000 files; +8.7 MB) | **No** |
| Terraform second search | not listed | +3.2 ms (+4.4%), borderline (above) | No |
| Opt-in features removed | listed | `similar_commits` and others (ADR 0063), config version 2 | — |

The rule says an unlisted regression makes the verdict "not better" until explained. The cold-index memory increase is not explained.
Its cause was not investigated.

## Output sizes

| | v0.1.0 | main |
|---|---|---|
| Packet tokens, hono, 2,000 budget (real mean / max) | 1,850 / 2,055 | 1,812 / 2,043 |
| Packet tokens, hono, 8,000 budget | 3,257 / 4,573 | 2,948 / 4,289 |
| MCP tool list | 13,947 chars (3,045 tokens) | 14,802 chars (3,234 tokens, +6.2%) |
| Server instructions | 632 chars | 924 chars |
| After-edit text median (TS / Python) | 258 / 312 chars | 245 / 293 chars |
| Co-change recall (TS / Python) | 0.152 / 0.37 | 0.152 / 0.37 (unchanged) |

## Not measured

Whether agents use Barnhouse or complete tasks faster; Linux and Windows; Claude Code's behaviour with the new hooks; repositories other than
the pinned ones and the synthetic tree; the cause of the cold-index memory increase; more than two runs per arm (except the Terraform rerun).

## Decision for the user

Release 0.2.0 with the corrected cost list (cold index +15–21%, database +6–13%, cold-index peak memory +28% at 100,000 files, one
borderline Terraform search metric), or hold until 41f (cold-index cost) and a look at the memory increase. The rule as written says hold.
