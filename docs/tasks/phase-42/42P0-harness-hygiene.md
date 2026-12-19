# 42P0 — Timing harness hygiene

Model: **Sonnet** (`implementer`). Size S. Scripts only. Read [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first.

## Why
Three problems in the timing scripts make Phase 41's verdicts less sure than they look:
1. **Stale index stat data.** Fresh clones carry stale Git index stat data (Django had 3,501 racy entries, in another clone 366). The first
   `git status` is about 80 ms slower, so `search` and hook timings depend on the clone. `cloned_repo` in `scripts/scale-benchmark.py` clones
   and returns without normalising.
2. **The binary is not recorded.** The results JSON records the checkout's `head` (`"head": git(ROOT, "rev-parse", "HEAD")`), not the
   binary's sha256. This has misled reports before.
3. **Two runs per arm, p50 only.** No p95, and the "spread" is a two-point range.

## Premise check (first)
`grep -n "def cloned_repo\|\"head\"\|p50\|median" scripts/scale-benchmark.py scripts/phase40-compare-timed.py`. Confirm the three points above.

## Task
1. `cloned_repo`: add a `--git-state {fresh,refreshed}` option (default `refreshed`). With `refreshed`, run `git status --porcelain` once after
   cloning, and record its wall time as `git_refresh_ms`. Record the option in the results JSON. `fresh` keeps today's behaviour.
2. Record `binary_sha256` (sha256 of `--barnhouse`) and `binary_path` next to `head` in the results JSON.
3. Wherever a p50 is computed, also store p95 (same sample list, nearest-rank). Do not change how p50 is computed: reports compare against it.
4. `scripts/phase40-compare-timed.py`:
   - print p95 alongside p50;
   - accept any number of result files per arm (not just two);
   - refuse to compare arms whose `binary_sha256` values are equal (exit 2 with a message). Files without the field are allowed, with a warning.
5. Fix the stale help text found by the scout on 2026-12-19. The header of `scale-benchmark.py` tells users to clone with
   `--filter=blob:none`, but `cloned_repo` runs `git clone -q --no-hardlinks` without a filter. Make the header describe what the code does.
6. Do **not** rename `phase40-compare-timed.py` in this task: reports link to it. Add a one-line note at the top that it is the generic comparer.

## Correctness bar
- Run `python3 -I -B scripts/scale-benchmark.py --help` and `phase40-compare-timed.py --help`.
- Run the comparer on two existing result files from `docs/performance/results/phase-41-timed/`. The p50 values printed must equal those in
  the corresponding report; quote both in your report.
- **Do not run a timing benchmark** (timing is a separate lane). A smoke run with `--sizes 200 --samples 3` into the scratchpad is allowed only
  if no other agent is building; otherwise skip it and say so.

## Done when
One commit, board row `committed`, report with the p50 cross-check.
