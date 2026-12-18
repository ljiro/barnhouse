# Task 41f — cold-index cost of migration 0021's indexes, and the cold-index memory (2026-12-18)

**Result: adopt option 2 (build the two hook lookup indexes after a workspace's first index).** At 100,000 files `cold_index_s` falls from
23.6 s to 19.4 s (−18%, back to the 0.1.0 level of 18.5–19.8 s), and no other metric moves beyond noise. Option 3 (drop the callee index) is
rejected: the after-edit hook is 6.4% slower. Option 4 was not built. The +28% cold-index memory is **not** the indexes: it is the freshness
set of tracked paths (`verifiable`), a fixed 8.8 MB at 100,000 files; it is documented, not changed.

The decision rule was written and committed before any option was timed (`docs/tasks/phase-41/41f-cold-index-cost.md`, "Tightened rule").

## Method

- Machine: Apple silicon, macOS, nothing else running, `caffeinate -is`. Synthetic trees from `scripts/scale-benchmark.py --sizes 10000,100000`
  (30 samples). Never run on the Barnhouse repository. Raw JSON, logs and the runner: `results/phase-41f/timed/`; binary hashes: `results/phase-41f/binaries.txt`.
- Binaries: `opt1` = main at `7d7aa5d` plus the docs commit (option 1, the baseline); `opt2` = branch `phase-41f-opt2`; `opt3` = branch
  `phase-41f-opt3` (migration 0023 drops `idx_symbol_calls_callee`). Three distinct `sha256` values.
- Order **opt1, opt2, opt3, opt3, opt2, opt1** (the brief's before-after-after-before, extended so both options share the same two baseline runs).
  Two runs per arm; "noise" is the rule of `scripts/phase40-compare-timed.py` (beyond both arms' spread and 2%). Tables: `results/phase-41f/timed/o2.md`, `o3.md`.

## Numbers (p50 ms unless marked; mean of two runs, runs in brackets)

100,000 files:

| Metric | opt1 (baseline) | opt2 defer | opt3 drop callee |
|---|---|---|---|
| `cold_index_s` | **23.63** [23.96, 23.30] | **19.38** [19.49, 19.28] (−18.0%) | **20.51** [20.51, 20.51] (−13.2%) |
| `hooks.after_edit` | 144.2 [143.2, 145.2] | 144.25 [144.4, 144.1] (noise) | **153.5** [153.6, 153.4] (**+6.4%, slower**) |
| `dirty.search` | 148.2 | 147.85 (noise) | 146.35 (noise) |
| `clean.context_compile` | 285.2 | 283.6 (noise) | 283.35 (noise) |
| `clean.search` | 138.2 | 137.7 (noise) | 136.2 (noise) |
| `database_bytes` | 584.7 MB | 582.7 MB (−0.4%, noise) | 576.4 MB (−1.4%) |
| `cold_index_rss_bytes` | 39.3 MB | 39.3 MB (noise) | 39.6 MB (noise) |
| `noop_index_s` | 0.434 | 0.436 (noise) | 0.438 (noise) |
| `hooks.pre_edit` | 6.15 | 6.35 (noise) | 6.20 (noise) |
| `hooks.first_after_edit_ms` | 182.3 | 178.8 (noise) | 188.1 (noise) |

10,000 files: `cold_index_s` 1.31 → 1.18 (opt2, −9.9%) and 1.195 (opt3, −8.8%); `hooks.after_edit` 39.35 → 39.4 (opt2, noise) and 40.2 (opt3, +2.2%, slower);
`dirty.search` 43.05 → 43.0 / 42.85; `clean.context_compile` 59.5 → 59.3 / 59.3: all other rows within noise.

## Decision by the rule

| Condition | opt2 | opt3 |
|---|---|---|
| 1. `cold_index_s` lower beyond noise, ≥ 1.0 s, at 100,000 files | yes, −4.25 s | yes, −3.12 s |
| 2. `hooks.after_edit`, `dirty.search`, `clean.context_compile` not slower beyond noise | yes | **no: after-edit +9.3 ms (+6.4%) at 100,000 files and +0.85 ms (+2.2%) at 10,000** |
| 3. database, cold RSS, no-op index, pre-edit hook not worse | yes | yes |

Only option 2 qualifies. **Option 4 was not built**: the rule built it only if option 3 showed the callee index matters (it does, +9 ms) *and*
a narrower index was plausible. A narrower callee index would at best recover option 3's cold-index gain (3.1 s), which option 2 already
exceeds (4.25 s) with the full index; and the hook looks up arbitrary callee names, so no partial predicate keeps the lookup. It is dominated, so no time was spent on it.

## What option 2 costs and does not cover

- It applies only when **no repository has any data** (no `files`, `symbol_calls` or `file_imports` row). The first repository of a new workspace
  loads without the two indexes; the second repository's first index, a `--full-rebuild`, and an upgraded workspace pay index maintenance as before.
- The `CREATE INDEX` time is inside `cold_index_s` (same process, under the repository's index lock), so the −4.25 s is net of it. The two
  creations were not timed separately.
- Queries and hooks that run while the load is in progress (another process) still return the same rows, but without the indexes. Not measured.
- A run killed between dropping and rebuilding leaves the indexes missing until the next `barnhouse index` on a populated database, which
  recreates them (`CREATE INDEX IF NOT EXISTS`). A second repository's first index that starts while another is dropping them is correct and
  merely builds them at its end. Not exercised under load beyond the concurrency test (below).

## The cold-index memory (+28% at 100,000 files, 30.6 → 39.3 MB)

**Cause: the freshness set `verifiable`** (ADR 0066's neighbour, `verifiable()` in `crates/barnhouse-application/src/index.rs`): every full index
reads all tracked paths from Git into a `HashSet<String>` (`git.tracked_paths(root, false)…collect()`) so the walk can mark files Git vouches for. At 100,000
files that set is about 8.8 MB. It is not the migration's indexes (`opt2` has none during the load and still peaks at 39.3 MB).

Isolation (`results/phase-41f/memory/`, 10,000 and 100,000 files, 3 samples; the "mem" binary is main with `verifiable()` returning `None` when
`BH_NO_VERIFIABLE` is set, a throw-away experiment build on branch `phase-41f-mem`, not adopted):

| Build | cold RSS, 10,000 | cold RSS, 100,000 | `cold_index_s`, 100,000 |
|---|---|---|---|
| v0.1.0 | 26.0 MB | 30.6 MB | 18.5 |
| main, `verifiable` on | 27.1 MB | **39.5 MB** | 23.6 |
| main, `verifiable` off (two runs) | 26.2 / 26.1 MB | **30.65 / 30.67 MB** | 23.3 / 23.2 |

With the set off, memory returns to the 0.1.0 value (30.6 MB, within 0.05 MB), and the cold index time does not change (23.3 s), so the memory
and the time have different causes: time is the indexes (fixed by option 2), memory is the path set.

Not changed: a smaller representation (one string arena plus sorted offsets, about 5.4 MB instead of about 11 MB at the peak) touches freshness
verification, which needs a design note first (TEMPLATE.md routing). It is an option for a later task; 8.8 MB at 100,000 files is a peak only during a full index.

## Not measured

- Windows and Linux; repositories other than the synthetic tree (Django and Terraform cold-index times, where indexes are small).
- Two runs per arm, so the spreads are from two samples.
- `CREATE INDEX` time on its own; the first index of a second repository; an upgraded 0.1.0 workspace (unchanged by option 2: indexes exist there).
- Behaviour of option 2 while another process queries the database during a load.
- The size of the potential memory fix.
