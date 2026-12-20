# Phase 42P3 — search timing, freshness from `working_state`

Date: 2026-12-20. Timing lane: exclusive (nothing else built or ran). Uncommitted report.

## Verdict (decision rule, fixed in the brief before measuring)

Rule: KEEP unless `search` p50 is slower beyond the before-runs' spread plus 2%. Metric: `repository.clean.search.p50_ms`
(the brief's `queries.clean.search` is the same measurement in the JSON layout). NEAR-THRESHOLD applies only to a slowdown
within 1.5x of the threshold; neither repository shows a slowdown.

| repository | clean search p50, before (3 runs) | after (3 runs) | change | verdict |
|---|---|---|---|---|
| Django (`.py`) | 176.7, 189.2, 84.0 (mean 150.0, spread 105.2) | 30.6, 33.2, 101.3 (mean 55.0, spread 70.7) | -94.9 ms (-63.3%) | **KEEP** (not slower) |
| Terraform (`.go`) | 152.2, 148.7, 95.1 (mean 132.0, spread 57.1) | 124.4, 146.0, 23.3 (mean 97.9, spread 122.7) | -34.1 ms (-25.8%) | **KEEP** (not slower) |

**Caveat, stated plainly:** the comparer marks every search change as "within noise". The after-arm spread exceeds the
before-arm spread for Terraform, and both repositories show a bimodal pattern (per-run p50 of about 23–33 ms or about 85–200 ms)
in both arms. The means above do not establish a speed-up. The change removes two Git processes per labelled query (brief:
about 0.7–1.6 ms each), which is far below this run-to-run spread, so these runs cannot resolve the expected effect.

## Binaries

| arm | path | commit | sha256 |
|---|---|---|---|
| BEFORE | `/private/tmp/claude-501/-Users-liammorales-Projects-barnhouse/def94e78-a534-4acb-b936-0a026467328e/scratchpad/bin/barnhouse-42P1-main` | 6e0da97 | 7fa39dc8324488e7a614ebf4bfe86d6d5cb4e94b6d89970954805c9fa90824c6 |
| AFTER | `/private/tmp/claude-501/-Users-liammorales-Projects-barnhouse/def94e78-a534-4acb-b936-0a026467328e/scratchpad/bin/barnhouse-p3-after` | 63240fd (42P3) | 04cfb01cd761f16dd925d8ed59fd8d2d7e4903f08e1f49681eb8cfbdd5e78871 |

Both hashes were checked with `shasum -a 256` before any run and matched the brief. They differ, so the comparer's same-binary guard did not trigger.

The JSON `head` field records the Barnhouse repository HEAD, not the binary. The HEAD moved during the lane: Django runs and Terraform B1 recorded `6f75682`; Terraform B2, B3 and all Terraform A runs recorded `b4201f3`. That commit is docs-only (`Brief 42P4: …`, 20:49:03), made by the docs writer while this lane was running. It does not change either binary.

## Commands

Runner (exact, run in order per repository: B1 A1 A2 B2 B3 A3, one at a time, under `caffeinate -is`):
`/bin/bash <scratchpad>/run-p3.sh`, which runs for each arm:

```
caffeinate -is python3 -I -B scripts/scale-benchmark.py --barnhouse <BIN> --out <OUT>.json --sizes "" --repo <CLONE> \
  --work <SCRATCH>/timing/p3/work --samples 30 --edit-ext <EXT> --git-state refreshed
```

- Django: `<CLONE>` = `<SCRATCH>/clones/django`, `<EXT>` = `.py`
- Terraform: `<CLONE>` = `<SCRATCH>/clones/terraform`, `<EXT>` = `.go`
- All 12 runs exited 0 (`<SCRATCH>/timing/p3/status.txt`, 20:46:06–20:52:27).

Comparison (one per repository):

```
caffeinate -is python3 -I -B scripts/phase40-compare-timed.py --before <B1> <B2> <B3> --after <A1> <A2> <A3> --name p3-django
caffeinate -is python3 -I -B scripts/phase40-compare-timed.py --before <B1> <B2> <B3> --after <A1> <A2> <A3> --name p3-terraform
```

## Raw results

Raw run JSONs (copied, six per repository):
- `docs/performance/results/phase42p3/django-B1.json`, `django-B2.json`, `django-B3.json`, `django-A1.json`, `django-A2.json`, `django-A3.json`
- `docs/performance/results/phase42p3/terraform-B1.json`, `terraform-B2.json`, `terraform-B3.json`, `terraform-A1.json`, `terraform-A2.json`, `terraform-A3.json`

Run logs (not copied) are in `<SCRATCH>/timing/p3/<repo>-<arm><n>.log`.

Per-run search p50 (ms):

| run | clean search | dirty search | after-edit hook |
|---|---|---|---|
| django-B1 | 176.7 | 192.7 | 292.3 |
| django-B2 | 189.2 | 201.8 | 296.0 |
| django-B3 | 84.0 | 97.7 | 296.1 |
| django-A1 | 30.6 | 44.7 | 296.0 |
| django-A2 | 33.2 | 46.9 | 296.6 |
| django-A3 | 101.3 | 114.8 | 298.3 |
| terraform-B1 | 152.2 | 163.0 | 177.5 |
| terraform-B2 | 148.7 | 162.6 | 176.6 |
| terraform-B3 | 95.1 | 109.2 | 177.1 |
| terraform-A1 | 124.4 | 136.6 | 177.7 |
| terraform-A2 | 146.0 | 158.2 | 177.3 |
| terraform-A3 | 23.3 | 35.8 | 177.1 |

## Compare output: Django (`--name p3-django`)

| metric | before (mean of 3) | after (mean of 3) | change | verdict |
|---|---|---|---|---|
| repository.after_commit.first_search.p50_ms | 137.7 | 131.6 | -6.1 (-4.4%) | faster/smaller (spread b 4.1, a 2.5) |
| repository.after_commit.first_search.p95_ms | 139.9 | 134 | -5.933 (-4.2%) | within noise (spread b 6.1, a 5.1) |
| repository.after_commit.second_search.p50_ms | 41.83 | 35.97 | -5.867 (-14.0%) | faster/smaller (spread b 1.9, a 1.1) |
| repository.after_commit.second_search.p95_ms | 42.47 | 36.47 | -6 (-14.1%) | faster/smaller (spread b 1.5, a 1) |
| repository.clean.context_compile.p50_ms | 239.7 | 141.7 | -98 (-40.9%) | within noise (spread b 108, a 74.7) |
| repository.clean.context_compile.p95_ms | 263.4 | 164.8 | -98.53 (-37.4%) | within noise (spread b 107, a 74.7) |
| repository.clean.search.p50_ms | 150 | 55.03 | -94.93 (-63.3%) | within noise (spread b 105, a 70.7) |
| repository.clean.search.p95_ms | 159.4 | 63.73 | -95.67 (-60.0%) | within noise (spread b 106, a 68.6) |
| repository.cold_index_rss_bytes | 5.2e+07 | 5.181e+07 | -1.911e+05 (-0.4%) | within noise (spread b 3.11e+05, a 7.86e+05) |
| repository.cold_index_s | 1.86 | 1.743 | -0.1167 (-6.3%) | faster/smaller (spread b 0.1, a 0.03) |
| repository.database_bytes | 8.26e+07 | 8.259e+07 | -6827 (-0.0%) | within noise (spread b 4.51e+04, a 2.87e+04) |
| repository.dirty.context_compile.p50_ms | 253.3 | 154.1 | -99.23 (-39.2%) | within noise (spread b 110, a 74.1) |
| repository.dirty.context_compile.p95_ms | 279.6 | 181.3 | -98.33 (-35.2%) | within noise (spread b 110, a 74.9) |
| repository.dirty.search.p50_ms | 164.1 | 68.8 | -95.27 (-58.1%) | within noise (spread b 104, a 70.1) |
| repository.dirty.search.p95_ms | 182.7 | 84.17 | -98.53 (-53.9%) | within noise (spread b 104, a 71.2) |
| repository.hooks.after_edit.p50_ms | 294.8 | 297 | +2.167 (+0.7%) | within noise (spread b 3.8, a 2.3) |
| repository.hooks.after_edit.p95_ms | 308.8 | 311 | +2.233 (+0.7%) | within noise (spread b 10, a 4.6) |
| repository.hooks.first_after_edit_ms | 308.8 | 311 | +2.233 (+0.7%) | within noise (spread b 10, a 4.6) |
| repository.hooks.pre_edit.p50_ms | 6.367 | 6.367 | +0 (+0.0%) | within noise (spread b 0.1, a 0.2) |
| repository.hooks.pre_edit.p95_ms | 6.8 | 6.667 | -0.1333 (-2.0%) | within noise (spread b 0.2, a 0.2) |
| repository.hooks.read.p50_ms | 5.933 | 6 | +0.06667 (+1.1%) | within noise (spread b 0.4, a 0.2) |
| repository.hooks.read.p95_ms | 6.533 | 6.5 | -0.03333 (-0.5%) | within noise (spread b 0.3, a 0.3) |
| repository.noop_index_p95_s | 0.431 | 0.3307 | -0.1003 (-23.3%) | within noise (spread b 0.118, a 0.078) |
| repository.noop_index_s | 0.3033 | 0.207 | -0.09633 (-31.8%) | within noise (spread b 0.109, a 0.076) |
| repository.rss_bytes.context_compile | 3.429e+07 | 3.418e+07 | -1.092e+05 (-0.3%) | within noise (spread b 3.28e+04, a 1.47e+05) |
| repository.rss_bytes.noop_index | 2.02e+07 | 1.994e+07 | -2.621e+05 (-1.3%) | within noise (spread b 8.19e+04, a 6.55e+04) |
| repository.rss_bytes.pre_edit_hook | 1.203e+07 | 1.197e+07 | -6.554e+04 (-0.5%) | within noise (spread b 8.19e+04, a 1.64e+04) |
| repository.rss_bytes.read_hook | 1.351e+07 | 1.358e+07 | +7.1e+04 (+0.5%) | within noise (spread b 1.8e+05, a 1.31e+05) |
| repository.rss_bytes.search | 1.622e+07 | 1.605e+07 | -1.748e+05 (-1.1%) | within noise (spread b 8.19e+04, a 4.92e+04) |
| repository.rss_bytes.version | 7.821e+06 | 7.832e+06 | +1.092e+04 (+0.1%) | within noise (spread b 1.64e+04, a 6.55e+04) |

## Compare output: Terraform (`--name p3-terraform`)

| metric | before (mean of 3) | after (mean of 3) | change | verdict |
|---|---|---|---|---|
| repository.after_commit.first_search.p50_ms | 126.1 | 125 | -1.067 (-0.8%) | within noise (spread b 3, a 0.5) |
| repository.after_commit.first_search.p95_ms | 132.7 | 126.1 | -6.6 (-5.0%) | faster/smaller (spread b 0.9, a 1.6) |
| repository.after_commit.second_search.p50_ms | 40.27 | 40.13 | -0.1333 (-0.3%) | within noise (spread b 0.1, a 0.4) |
| repository.after_commit.second_search.p95_ms | 46.67 | 40.7 | -5.967 (-12.8%) | faster/smaller (spread b 0.5, a 0.8) |
| repository.clean.context_compile.p50_ms | 297.7 | 257.7 | -40 (-13.4%) | within noise (spread b 59.9, a 128) |
| repository.clean.context_compile.p95_ms | 315 | 274.7 | -40.23 (-12.8%) | within noise (spread b 67.4, a 126) |
| repository.clean.search.p50_ms | 132 | 97.9 | -34.1 (-25.8%) | within noise (spread b 57.1, a 123) |
| repository.clean.search.p95_ms | 140 | 102.1 | -37.97 (-27.1%) | within noise (spread b 58.1, a 122) |
| repository.cold_index_rss_bytes | 5.924e+07 | 5.867e+07 | -5.68e+05 (-1.0%) | within noise (spread b 6.06e+05, a 1.28e+06) |
| repository.cold_index_s | 1.593 | 1.567 | -0.02667 (-1.7%) | within noise (spread b 0.08, a 0.13) |
| repository.database_bytes | 7.367e+07 | 7.367e+07 | +2731 (+0.0%) | within noise (spread b 4.92e+04, a 2.05e+04) |
| repository.dirty.context_compile.p50_ms | 309.4 | 272.7 | -36.7 (-11.9%) | within noise (spread b 56.5, a 129) |
| repository.dirty.context_compile.p95_ms | 325.1 | 289 | -36.1 (-11.1%) | within noise (spread b 55.8, a 123) |
| repository.dirty.search.p50_ms | 144.9 | 110.2 | -34.73 (-24.0%) | within noise (spread b 53.8, a 122) |
| repository.dirty.search.p95_ms | 154.7 | 121.9 | -32.8 (-21.2%) | within noise (spread b 54.3, a 123) |
| repository.hooks.after_edit.p50_ms | 177.1 | 177.4 | +0.3 (+0.2%) | within noise (spread b 0.9, a 0.6) |
| repository.hooks.after_edit.p95_ms | 191.8 | 191.5 | -0.3333 (-0.2%) | within noise (spread b 0.5, a 0.8) |
| repository.hooks.first_after_edit_ms | 191.8 | 191.5 | -0.3333 (-0.2%) | within noise (spread b 0.5, a 0.8) |
| repository.hooks.pre_edit.p50_ms | 6.367 | 6.4 | +0.03333 (+0.5%) | within noise (spread b 0.2, a 0) |
| repository.hooks.pre_edit.p95_ms | 6.833 | 6.633 | -0.2 (-2.9%) | within noise (spread b 0.3, a 0.1) |
| repository.hooks.read.p50_ms | 5.9 | 5.9 | +0 (+0.0%) | within noise (spread b 0, a 0) |
| repository.hooks.read.p95_ms | 6.333 | 6.3 | -0.03333 (-0.5%) | within noise (spread b 0.1, a 0.2) |
| repository.noop_index_p95_s | 0.3603 | 0.333 | -0.02733 (-7.6%) | within noise (spread b 0.062, a 0.119) |
| repository.noop_index_s | 0.263 | 0.241 | -0.022 (-8.4%) | within noise (spread b 0.06, a 0.098) |
| repository.rss_bytes.context_compile | 1.46e+08 | 1.469e+08 | +9.066e+05 (+0.6%) | within noise (spread b 1.47e+05, a 3.28e+04) |
| repository.rss_bytes.noop_index | 1.99e+07 | 1.975e+07 | -1.475e+05 (-0.7%) | within noise (spread b 1.64e+04, a 1.64e+05) |
| repository.rss_bytes.pre_edit_hook | 1.206e+07 | 1.202e+07 | -4.369e+04 (-0.4%) | within noise (spread b 1.64e+04, a 2.13e+05) |
| repository.rss_bytes.read_hook | 1.346e+07 | 1.356e+07 | +1.038e+05 (+0.8%) | within noise (spread b 1.31e+05, a 4.92e+04) |
| repository.rss_bytes.search | 1.434e+07 | 1.413e+07 | -2.13e+05 (-1.5%) | within noise (spread b 9.83e+04, a 9.83e+04) |
| repository.rss_bytes.version | 7.81e+06 | 7.832e+06 | +2.185e+04 (+0.3%) | within noise (spread b 4.92e+04, a 3.28e+04) |

## Not measured

- Linux, and any platform other than this macOS host.
- Cold OS caches (runs used whatever state the host was in between runs).
- Concurrent load: the lane was exclusive, but no load was generated on purpose.
- `context compile` is in the tables for information only; the rule uses search.
- `just concurrency 3` and the gate were not part of this timing task.
- Only 3 runs per arm, and the comparer's noise bands are wide: a real effect smaller than the spread cannot be detected.
- The Barnhouse HEAD moved during the lane (see Binaries); binaries were fixed, so the code measured is unchanged.

## Notes on the procedure

- The brief's scratch path (`def94e78-…`) exists and was used as given.
- My first shell call included a `git -C` (a denied form); it was rejected and nothing ran. Every later call used `workdir`.
