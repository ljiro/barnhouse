# Phase 42P6: SQLite page cache and `synchronous` (separate-arm sweep, 2026-12-21)

Status: **Closed: measured, no change (architect ruling 2026-12-21).** Django query and no-op rows are invalid (gate tripped) and diagnostic only. CN and the extra A0 pair were not run, by ruling. See "Architect ruling on the gate trip" at the end.

## Binary

- Path: `scratchpad/target-42P6/release/barnhouse`
- sha256: `8a793003ad911d855e2c3718c2e621ddb76ce91dd6ea30e2f476c26ac395054c` (checked before and after each of the 15 runs: all OK)
- Source commit: the results JSON records HEAD `aae9469` (the repository head, not the binary; the binary was built from the 42P6 knob tree in its scratch target).
- Arms differ only in the environment: `BARNHOUSE_SQLITE_CACHE_KIB` (4096 / 8192 / 16384) or `BARNHOUSE_SQLITE_SYNCHRONOUS=NORMAL`. Default arm: no variables.

## Knob pass-through and smoke

- `scripts/scale-benchmark.py` line 92 strips only `GIT_*`, `BARNHOUSE_WORKSPACE` and `BARNHOUSE_LOG`, so the knob variables reach the binary.
- Smoke (throwaway workspace under the scratchpad): with `BARNHOUSE_LOG=warn`, `BARNHOUSE_SQLITE_CACHE_KIB=abc` and `BARNHOUSE_SQLITE_SYNCHRONOUS=bogus` gave the two warnings `ignoring invalid BARNHOUSE_SQLITE_CACHE_KIB "abc"` and `... SYNCHRONOUS "bogus"`. With no knobs there was no warning. So the variables reach the process and the invalid-value path works.
- **Not confirmed from outside the process:** that a valid value is applied as the PRAGMA. Unit test `tuning_set_is_applied_to_read_write_only` (knob commit `243d565`) reads the PRAGMAs back, and the cache arms' RSS scales with size.

## Commands

Each item of the batch ran, under `caffeinate -is`, with `env $E` for the arm:

```
python3 -I -B scripts/scale-benchmark.py --barnhouse BIN --out OUT/rN-ARM-100k.json --sizes 100000 --work WORK
python3 -I -B scripts/scale-benchmark.py --barnhouse BIN --out OUT/rN-ARM-django.json --sizes "" --repo <scratchpad>/bench-cache/django --edit-ext .py --git-state refreshed --samples 90 --work WORK
```

Batch driver: `docs/performance/results/phase42p6/sweep42P6.sh` (invoked as `1:A0 1:C4 1:C8 1:C16 1:N`, then `2:N 2:C16 2:C8 2:C4 2:A0 3:A0 3:C4 3:C8 3:C16 3:N`). Analysis: `results/phase42p6/analyze42P6.py`, output `results/phase42p6/analysis.md`.

Run order: run 1 forward (A0, C4, C8, C16, N), run 2 reversed, run 3 forward. Done: 15 of the planned 21 runs.

## Timing and load

| run | arm | load1 before 100k | load1 before Django | 100k wall s | Django wall s |
|---|---|---|---|---|---|
| 1 | A0 | 4.23 | 5.35 | 106 | 46 |
| 1 | C4 | 3.71 | 4.95 | 108 | 112 |
| 1 | C8 | 3.34 | 4.37 | 107 | 72 |
| 1 | C16 | 5.49 | 4.80 | 104 | 46 |
| 1 | N | 4.73 | 4.84 | 106 | 111 |
| 2 | N | 2.74 | 6.97 | 105 | 69 |
| 2 | C16 | 6.23 | 9.67 | 102 | 112 |
| 2 | C8 | 4.51 | 7.84 | 107 | 46 |
| 2 | C4 | 5.19 | 6.31 | 108 | 91 |
| 2 | A0 | 5.02 | 4.92 | 110 | 85 |
| 3 | A0 | 3.07 | 7.41 | 107 | 112 |
| 3 | C4 | 3.75 | 6.23 | 107 | 98 |
| 3 | C8 | 4.29 | 6.48 | 107 | 112 |
| 3 | C16 | 3.58 | 6.73 | 105 | 98 |
| 3 | N | 4.06 | 7.08 | 108 | 81 |

Load averages are 1-minute values from `uptime` at the start of each workload (10 CPUs). They ranged from 2.7 to 9.7, and the Django starts in runs 2 and 3 were at 5–10. Other processes were active: Spotlight (`mds`, `mdworker`), `fseventsd`, and at the start of the sweep a `git add -A` run under a different identity (pid 97107), which I did not touch. The 100k workload was not affected in a visible way (spreads below); Django was.

The 100k workload took 102–110 s per run and Django 46–112 s, so the 15-minute stop rule did not apply.

## Per-run values (100k, `scale-benchmark --sizes 100000`)

| metric | A0 r1, r2, r3 (mean) | C4 r1, r2, r3 (mean) | C8 r1, r2, r3 (mean) | C16 r1, r2, r3 (mean) | N r1, r2, r3 (mean) |
|---|---|---|---|---|---|
| cold index s | 20.23, 22.35, 21.44 (21.34) | 20.91, 20.85, 20.54 (20.77) | 19.09, 19.06, 19.18 (19.11) | 18.22, 17.62, 18.90 (18.25) | 21.10, 20.16, 21.33 (20.86) |
| cold index RSS MB | 35.06, 34.91, 35.16 (35.05) | 39.44, 39.39, 39.47 (39.43) | 63.72, 63.93, 63.77 (63.81) | 86.56, 86.49, 86.57 (86.54) | 35.21, 35.13, 33.05 (34.46) |
| no-op index RSS MB | 54.48, 54.41, 54.53 (54.47) | 57.15, 57.18, 57.08 (57.14) | 62.28, 62.36, 62.34 (62.33) | 72.88, 72.68, 72.70 (72.75) | 54.41, 54.44, 54.46 (54.44) |
| after-edit hook p50 ms | 143.6, 143.8, 143.9 (143.8) | 152.7, 148.1, 144.4 (148.4) | 143.9, 150.2, 145.0 (146.4) | 144.1, 144.4, 144.8 (144.4) | 143.3, 145.8, 144.5 (144.5) |
| search clean p50 ms | 88.5, 88.4, 89.3 (88.7) | 88.5, 89.1, 88.8 (88.8) | 89.4, 89.3, 89.4 (89.4) | 88.8, 89.1, 89.3 (89.1) | 88.1, 89.6, 89.0 (88.9) |
| context compile clean p50 ms | 283.6, 284.4, 282.9 (283.6) | 283.4, 285.3, 280.2 (283.0) | 281.4, 282.8, 281.1 (281.8) | 279.0, 279.8, 279.4 (279.4) | 279.1, 282.6, 281.1 (280.9) |

Full set (13 metrics, all runs) in `results/phase42p6/analysis.md`.

## Per-run values (Django, `--repo django --edit-ext .py --samples 90`)

| metric | A0 r1, r2, r3 (mean) | C4 (mean) | C8 (mean) | C16 (mean) | N (mean) |
|---|---|---|---|---|---|
| cold index s | 1.67, 1.84, 1.91 (1.81) | 1.87 | 1.70 | 1.72 | 1.80 |
| cold index RSS MB | 52.71, 52.69, 53.05 (52.82) | 59.33 | 72.29 | 83.26 | 52.53 |
| after-edit hook p50 ms | 111.1, 111.3, 111.5 (111.3) | 111.7 | 111.3 | 111.1 | 110.9 |
| no-op index s | 0.169, 0.273, 0.341 (0.261) | 0.332 | 0.249 | 0.275 | 0.280 |
| search clean p50 ms | **25.1, 123.2, 190.8 (113.0)** | 160.4 | 102.4 | 124.4 | 128.9 |
| context compile clean p50 ms | **108.5, 207.7, 284.5 (200.2)** | 252.4 | 188.3 | 211.1 | 215.0 |

The Django query and no-op index rows are bimodal across runs (e.g. `search` at 25 ms in one run and 190 ms in another). That is the machine-state pattern the protocol describes; it trips the gate below.

## Validity gate (protocol item 6)

The A0 spread (max−min over the A0 runs, as % of the A0 mean) is **above 20% on five Django metrics**: no-op index 65.9%, search clean 146.6%, search dirty 131.6%, context compile clean 87.9%, context compile dirty 80.1%. Per protocol item 6 the run is invalid and the architect rules. The 100k metrics and the hook metric passed (largest A0 spread: cold index 9.9%, cold RSS 0.7%, no-op RSS 0.2%, after-edit p50 0.2%). Django after-edit p50 (0.4%) and Django cold index (13.3%) also passed.

I checked the gate after batch 2 had run through to its last planned item (r3-N). The batch has no automatic gate, so it did not stop when the first Django spread appeared; the data above are all runs that were executed. No runs were repeated.

## Arithmetic against the decision rule

Improvement = (A0 − arm) / A0. Growth = (arm − A0) / A0. Means over the arm's runs; A0 = all three A0 runs.

| arm | cold index (100k), need ≥ 8% | no-op RSS (100k), need ≤ 10% | cold RSS (100k), need ≤ 10% | after-edit p50, need ≥ 5% improvement (100k or Django) | verdict |
|---|---|---|---|---|---|
| C4 4096 KiB | +2.7% (fail) | +4.9% (ok) | +12.5% (fail; within 1.5× = NEAR) | 100k −3.2% (worse), Django −0.4% (worse) | **REJECT** (cold index fails outright) |
| C8 8192 KiB | +10.4% (ok) | +14.4% (fail; NEAR) | +82.1% (fail) | 100k −1.8% (worse), Django 0.0% | **REJECT** (cold RSS fails outright) |
| C16 16384 KiB | +14.5% (ok) | +33.6% (fail) | +146.9% (fail) | 100k −0.5% (worse), Django +0.1% | **REJECT** |
| N synchronous=NORMAL | 100k +2.2%, Django +0.4% (cold index not a rule metric for N) | −0.1% | −1.7% | 100k **−0.5%** (slower), Django **+0.4%** (faster); both below the 5% threshold | **REJECT** (hook threshold not met; the durability question does not arise) |
| CN (best cache + NORMAL) | not run | | | | **NOT RUN** |

Notes:
- "worse" on the after-edit row for the cache arms is a rule-clause check only: the rule's "nothing else worse" clause also fails for C4 (100k pre-edit p50 +5.3%, after-edit +3.2%, both inside the 20% gate but beyond spread + 2%) and C8/C16 (`rss_ctx`, see analysis.md). Those cache verdicts stand on the cold-index and RSS clauses, which are valid.
- For N, the "nothing else worse" clause: no metric on the valid 100k workload is worse beyond spread + 2%. The Django metrics it would be checked against are gate-invalid; they do not matter because the hook threshold is not met.
- C8's no-op RSS (+14.4%) is within 1.5× of the 10% limit, so it is NEAR-THRESHOLD by the rule's wording. It does not change the verdict: its cold RSS (+82%) fails clearly.
- The 100k A0 cold-index spread is 9.9% of the mean, so an 8% cache gain sits inside the noise of the default arm. C8 (+10.4%) and C16 (+14.5%) would pass that clause only narrowly on the mean.

## CN (best cache + NORMAL): not run

Per the brief, the best cache is chosen by the rule's cold-index metric after the first five arms. That metric (100k) picks **C16 (16384 KiB)**: mean cold index 18.25 s against 21.34 s for A0. I did not run CN, the extra A0 pair (CN, A0, A0, CN, CN, A0) or any further runs, because the validity gate tripped. C16 already fails the RSS clauses in the table above, so a CN built on C16 would be expected to fail the same RSS rule. That expectation is not a measurement.

## Verdicts

- C4: REJECT (cold index +2.7%; rule needs ≥ 8%).
- C8: REJECT (cold RSS +82%, no-op RSS +14.4%; cold index +10.4% passes).
- C16: REJECT (no-op RSS +34%, cold RSS +147%).
- N: REJECT (after-edit p50 0.5% slower at 100k, 0.4% faster on Django; rule needs ≥ 5% faster). Not "NEEDS-USER", because the hook threshold is not met.
- CN: NOT RUN (the gate tripped; choice recorded above).
- Run validity: **INVALID under protocol item 6** (Django query and no-op index spreads 66–147%). The architect rules on whether the verdicts above stand. They rest on valid 100k and hook metrics.

## Not measured

- CN (C16 + NORMAL) and the extra A0 pair (6 runs). Not run after the gate tripped.
- That a valid knob value is applied as the PRAGMA (no read-back).
- Durability of `synchronous=NORMAL` (a power-loss test was not in scope and is not measured).
- Peak RSS beyond the single RSS sample per command that scale-benchmark records.
- Any cache size between 4 and 16 MiB, or above 16 MiB.
- Agent task outcomes. This is offline timing only.

## Raw files

`docs/performance/results/phase42p6/`: 30 JSON results (`rN-ARM-100k.json`, `rN-ARM-django.json`), 15 logs (`rN-ARM.log`, with uptime and sha256 lines), `analysis.md`, `analysis-summary.json`, `progress.txt`, `sweep42P6.sh`, `analyze42P6.py`. Total about 280 KB.

## Sign conventions
This report uses improvement = (A0 − arm) / A0. `analysis.md` prints the hook change as (arm − A0) / A0 ("100k +0.5%"). Both describe the same 0.5% slowdown.

## Architect ruling on the gate trip (2026-12-21)
Written by the architect into `docs/tasks/phase-42/42P6-sqlite-settings.md` (its role cannot edit this directory); summary applied here by the orchestrator.
- The four REJECT verdicts stand: each rests on a metric whose A0 spread is far below 20% (C4 cold index +2.7% against 8%, A0 spread 9.9%; C8 cold RSS +82%; C16 cold RSS +147% and no-op RSS +34% against 10%, RSS spreads 0.2–0.7%; N after-edit −0.5% at 100k and +0.4% on Django against 5%). The invalid Django rows can only add failures, never remove one.
- No re-runs and no CN. CN would adopt a cache size that already fails the cache rule; this is an inference from deterministic RSS data, not a CN measurement.
- Corrections applied above: the N column now includes run 3; none changes a verdict.
- Unmeasured: CN; cache sizes between 2 and 4 MiB; the durability of NORMAL (moot); Django query latency under these knobs.
- Outcome: 42P6 closes as measured, no change. The knob branch `phase-42-42P6` (commit `243d565`) is not merged and goes with the other task branches.
