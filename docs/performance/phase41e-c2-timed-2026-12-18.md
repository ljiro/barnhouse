# Phase 41e-C2 timed: `search` without the untracked scan (ADR 0069)

Date 2026-12-18. **Decision rule written before any measurement (this section was committed first).**

## Decision rule

Per repository (Django `56b3b1bf`, Terraform `ff79b3b4`) and per condition, with two runs per arm in the order before, after, after, before:

- `Δ = mean(before) − mean(after)` of the `search` p50 (median of 30 per-word wall times, as `scripts/scale-benchmark.py` `queries()` computes it).
- Spread of an arm = `|run1 − run2|`.
- **A repository passes** if `Δ / mean(before) ≥ 20%` **and** `Δ >` both arms' spread.
- Conditions: (S) stale-stat fresh copy, as the harness leaves it; (R) after one plain `git status` in the copy (untracked-scan part alone).
- **Keep C2** if Django and Terraform both pass, in both conditions, **and** the synthetic 10,000-file `search` p50 does not regress (`after − before ≤ max(both spreads, 2% of before)`).
- Otherwise the report says **"no gain"** for what failed, with the numbers; the user decides whether to revert. Nothing is reverted here.
- A pass in one condition only is reported as that, not rounded up to "keep".
- Side note only, no rule: peak RSS of one `search` per binary (AFTER also contains ADR 0070, the compact path set).

## Result

**The rule says keep C2.** Every Django and Terraform cell passes, in both conditions, and the synthetic tree did not regress (it got faster; see the caveat below).
Whether to keep it is still the user's decision: it changes the freshness of `search` for untracked files (ADR 0069).

`search --json` p50 (median of 30 per-word wall times), order before, after, after, before. Peak RSS is the median of 5 runs of one `search`.

| repo | condition | before1 | after1 | after2 | before2 | before mean | after mean | spread b / a | change | rule | RSS before / after (MB) |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Django | stale-stat fresh copy | 189.9 | 137.9 | 138.3 | 190.4 | 190.2 | 138.1 | 0.5 / 0.4 | **-52.0 ms (-27.4%)** | pass | 16.2 / 16.1 |
| Django | after one `git status` | 78.3 | 28.5 | 28.6 | 76.1 | 77.2 | 28.6 | 2.2 / 0.1 | **-48.6 ms (-63.0%)** | pass | 16.3 / 16.2 |
| Terraform | stale-stat fresh copy | 178.8 | 136.8 | 137.1 | 179.8 | 179.3 | 136.9 | 1.0 / 0.3 | **-42.4 ms (-23.6%)** | pass | 14.2 / 14.2 |
| Terraform | after one `git status` | 63.1 | 22.7 | 23.0 | 63.6 | 63.4 | 22.9 | 0.5 / 0.3 | **-40.5 ms (-63.9%)** | pass | 14.2 / 14.2 |
| Synthetic 10,000 files | as built | 31.6 | 27.1 | 27.3 | 31.7 | 31.6 | 27.2 | 0.1 / 0.2 | -4.4 ms (-14.1%) | no regression | 14.5 / 14.4 |

(milliseconds; the first four columns are the four runs in time order. The table is `results/phase41e-c2/compare.txt`, produced by `compare.py` from the raw JSON.)

- The saving is about **40–52 ms on both real trees whatever the index state**, which is the untracked scan 41e measured (42–52 ms). It is a fixed
  amount, so it is a 24–27% cut while a stale index keeps the ~110 ms `refresh` in both arms, and a 63–64% cut on a refreshed index.
- 41e's estimate (about 45 ms on Django, 35 ms on Terraform after a plain `git status`) was too cautious: measured as `search` runs, Django 77 -> **29 ms**,
  Terraform 63 -> **23 ms**. Both are now below the synthetic tree's old 32 ms.
- The stale-stat cost is **not** removed by C2: the refresh region of one `git status` is 109 ms (Django) and 115 ms (Terraform) in the stale copies, 0.04 ms after
  a plain `git status` (`refresh_region_seconds` in the JSON, Git trace2 `label:refresh`).
- Results are byte-identical between the arms: `result_bytes_total` equals 323,226 (Django), 181,141 (Terraform), 142,574 (synthetic) in all four runs of both conditions. (The trees
  have no untracked files, so this says nothing about the files C2 stops finding.)
- RSS: no difference beyond the 5-sample scatter (0.1 MB). AFTER also contains ADR 0070 (compact path set); this is a side note only, and a one-`search` run on a
  clean tree does not exercise the freshness path-set walk much.

## Method

- Binaries, built one after the other from detached worktrees with their own `CARGO_TARGET_DIR`, `cargo build --release -p barnhouse-cli`, never during timing:
  BEFORE = `354cd72` (parent of C2; includes C1), AFTER = `440e36b` (`main` HEAD: C2 + ADR 0070). `shasum -a 256` differs (`results/phase41e-c2/binaries.txt`).
  No migration between them.
- Pinned clones were **copied** (`cp -R`) into the scratchpad first; the pinned originals were not indexed or touched. Django `56b3b1bf`, Terraform `ff79b3b4`.
- Harness: `scripts/scale-benchmark.py` source loaded unchanged (everything except the final `main()` call), using its own `cloned_repo` (`git clone --no-hardlinks`),
  `synthetic_repo(10000)`, `measure` (init, repo add, cold index, no-op index), `spread`, `run`, `summary` and `peak_rss`; the queries are the harness's words
  (30 per repository: file stems for the real trees, one symbol per module for the synthetic one; `--edit-ext .py` / `.go`). Driver: `results/phase41e-c2/drive.py`.
  It runs only the clean `search` part, not the hooks, `context compile`, dirty or after-commit parts.
- **One workspace per repository, indexed once (with BEFORE), then all four runs in order before, after, after, before on that same workspace.** This differs from running
  the harness once per arm: a harness run clones afresh, and 41e saw the number of stale index entries vary per clone (366 vs 3,501 on two Django clones), which
  would put a different `refresh` cost into each arm. Searches on a clean tree do not write the index or the database, so every arm sees the same state.
- Condition S: the workspace as `git clone` and the cold index leave it (stale stat data; `refresh` 109 / 115 ms). Condition R: after one plain `git status --short` in the repository
  directory, then the same four runs. The synthetic tree was measured once (its index is not stale: `refresh` 0.05 ms).
- `caffeinate -is`, nothing else running (`ps` showed no `cargo`, `rustc`, `barnhouse` or Python processes before the run; the builds had finished).
- The decision rule (top of this file) was committed (`fba57f4`) before the first build.

## Not measured, and limits

- The literal `scale-benchmark.py --repo` run per arm (fresh clone each) was not done; see Method for why. Absolute stale-index numbers are not comparable with 41e
  (Django 190 ms here vs 154 ms there; Terraform 179 vs 76): the stale-entry count of these two clones differs from 41e's, and I did not count entries.
- Only the clean tree: no dirty-tree `search`, no `context compile`, no hooks. The search with untracked files present (where C2 changes the answer) was
  not timed, and **recall of untracked files was not measured**; ADR 0069 states it is intentionally lost until an index.
- The synthetic -4.4 ms (-14%) cannot be attributed to C2 alone: AFTER also contains ADR 0070, and the synthetic tree has only 102 directories (untracked scan 4.5 ms by 41e), so
  C2 alone would be expected to give about 4 ms; I did not separate them.
- Index created by BEFORE, searched by both; fresh == incremental is a code claim of ADR 0034, not re-checked here.
- One machine (arm64, 10 CPUs, macOS 27.2, APFS, Git 2.56.1). Two runs per arm: the spread is a two-point range, not a distribution. Linux and Windows `status` costs differ.
- Not an agent task-success measurement.
