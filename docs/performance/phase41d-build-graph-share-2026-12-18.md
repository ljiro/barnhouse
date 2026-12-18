# Phase 41d step 1: how much of the Python and Go after-edit hook is `build_graph`? (2026-12-18)

**Decision rule, written before any measurement.** For Python edits on Django (`56b3b1bf`, `.py`) and Go edits on Terraform (`ff79b3b4`, `.go`),
take the p50 of the after-edit hook's whole-process time (the `scale-benchmark.py --repo ... --edit-ext` workload) and the p50 of the time spent
inside `NativeBackend::build_graph` during those same hooks (paired per hook, summed if called more than once). If the ratio
`build_graph p50 / hook p50` is **under 0.5 on either repository, 41d is dropped** (the brief's premise, that building the whole graph is the
main cost, is wrong). Only if it is 0.5 or more on both is a narrowing design worth writing. As a secondary number, the whole graph load
(`graph_reading`: `current_files` + `current_imports` + `build_graph`) is reported too, but the rule uses `build_graph` alone because that is what
the brief names; if the two sides of the rule disagree, the report says so and the user decides.


## Verdict by the rule: **41d is dropped (premise wrong for Python; not met for Go either)**

| Repository | After-edit hook p50 (whole process) | `build_graph` p50 | Ratio | Whole graph load (`graph_reading`) p50 | Ratio |
|---|---|---|---|---|---|
| Django, `.py` (2,943 candidates) | 281 / 290 ms | 12.9 / 13.0 ms | **0.046 / 0.045** | 22.8 / 23.3 ms | 0.081 / 0.080 |
| Terraform, `.go` (2,095 candidates) | 173 / 173 ms | 69.9 / 70.1 ms | **0.403 / 0.404** | 81.3 / 81.8 ms | 0.469 / 0.472 |

Both ratios are under 0.5, so by the rule written first the brief's premise ("a whole-graph build is the main cost of Python and Go edits") is
wrong and 41d is dropped. Even the broader `graph_reading` number is under 0.5 on both. Terraform is the close one: `build_graph` is 40% of its
hook, and an ideal narrowing that removed it entirely would save at most about 70 ms of 173 (it would also save most of the roughly 11 ms of
`current_files` + `current_imports` reads). A real narrowing saves less, because it must still read and resolve the candidate rows. For Django
the ceiling is about 13 ms of 285.

## What was measured, and how

- Machine: Apple M5, 10 CPUs, macOS 27.2.1, Git 2.56.1, `caffeinate -is`. Nothing was building during the timed runs. One macOS `XProtectRemediatorDolittle`
  scan was using one core while the first runs were taken (load average 3–4); the final paired runs ran at lower load (1.5–3). Not an idle machine.
- Binary: `main` at `1ad7996` plus a temporary timing patch (`results/phase41d/instrument-build-graph.patch`, **not committed to the code**): in
  `graph_reading` (`native/graph.rs`) it times `build_graph` alone and the whole load (`current_files` + `current_imports` + `build_graph`) and, with
  `BH_BGRAPH` set, prints `BGRAPH build_ms=.. reading_ms=..` to stderr. `graph_reading` is the only caller that reaches `build_graph` for Python
  and Go (`narrow_graph` is TypeScript only). `shasum` of the binary: `b90efe10…`.
- Clones: copies of the pinned clones (Django `56b3b1bf`, Terraform `ff79b3b4`, `git status` clean) under the scratchpad. The harness clones
  each again into a scratch workspace. The Barnhouse repository was not used.
- **Paired per-hook** (`results/phase41d/bgraph_driver.py`, two runs per repository, 30 samples each, `bg-dj-3/4.json`, `bg-tf-3/4.json`): the harness's own
  functions (`measure`, `Editor`, `spread`, loaded from `scripts/scale-benchmark.py` unchanged), the same sampled files and the same event shapes as
  its `hooks()`, one workspace per run, each after-edit hook's whole-process time paired with the `BGRAPH` lines it printed. Every after-edit hook
  built the whole graph exactly once (`mean_calls` 1.0); the pre-edit hook never built it (0 calls, 6 ms p50).
- **Canonical workload** (`scale-benchmark.py --repo ... --edit-ext`, no instrument variable set, two runs each, `sb-py-*.json`, `sb-go-*.json`):
  after-edit p50 **296.9 and 292.8 ms** (Django), **174.9 and 176.4 ms** (Terraform); pre-edit p50 6.0 ms and 6.0–6.1 ms. The paired runs' hook p50
  agrees with these (281–290 and 173), so the ratios above use the same hook time as the harness.

## Two things that changed the picture, in the open

1. **The brief's hook times (434 ms and 178 ms) were not reproduced for Django.** My first Django driver runs (`stale-index-*.json`, before I
   refreshed the clone's Git index with one plain `git status`) gave 446 ms for the hook, and `build_graph` was still 13 ms (3%). The 41e profile found
   that a fresh clone's stale index stat data makes `git status` re-compare thousands of entries on every call (about 80 ms on Django). The
   canonical harness avoids that because its `git checkout` of the dirty files refreshes the index before the hooks run; a driver that does
   not does not. So the 434 ms of Phase 40 is consistent with, but not proven to be, the same effect. Terraform was 269–304 ms in the stale-index runs and
   173 ms after the refresh, with `build_graph` unchanged at about 70 ms (ratio 0.24–0.26 on the larger denominator, 0.40 on the real one).
   The ratio depends on the denominator, so the table uses the runs whose hook time matches the canonical workload.
2. **Terraform's 70 ms is the only part of the premise that held**, and only partly: Go resolution builds a package map over all files and reads the
   `go.mod` symbols, which costs more than Python's suffix tables. The rule is not met, so no design was written. If the user decides to pursue
   Go alone (a possible 41d-go, ceiling about 40% of the hook on a 2,095-file Go repository), the new store methods in the brief's banner would
   still be needed; that is a decision for the user, not part of this task.

## What was not measured

- Where the other ~270 ms of the Django hook and ~100 ms of the Terraform hook go. Per 41e, `git status` is the likely large part for the freshness
  sync, but this task did not time it inside the hook.
- Narrowing itself (none was implemented), so no saving is claimed beyond the ceilings above.
- Other repositories or sizes, other Git versions, an idle machine, memory use, p95 (the JSON has per-hook rows; p95 was not analysed), and agent
  outcomes.
- The `PreToolUse` and async `Read` hooks beyond the pre-edit time quoted above.

## Raw files and reproduction

Raw: `results/phase41d/` (`bg-dj-3/4`, `bg-tf-3/4`: the paired runs; `stale-index-*`: the first runs before the index refresh; `sb-*`: the canonical
harness). Reproduce: apply `instrument-build-graph.patch`, `cargo build --release -p barnhouse-cli`, then
`TMPDIR_41D=<dir> python3 -I -B results/phase41d/bgraph_driver.py <binary> scripts/scale-benchmark.py <clone> .py|.go <out.json> 30`.
The driver expects a clean copy of the pinned clone.
