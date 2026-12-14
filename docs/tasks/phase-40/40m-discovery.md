# 40m — Parallel full walks; restricted discovery (was 39l)

Agent: **design note by the orchestrator (Opus) first**, then Sonnet.
Size M. No migration. After 40h. Read [README](README.md) first.

File: `crates/barnhouse-indexer/src/discovery.rs` (one serial `ignore`
walk with `sort_by_file_name`, shared by full walks, restricted walks and
`refresh_paths`).

## Measure first (Sonnet may do this part alone)

- 39a measured `paths.discover` at 55 ms at 100,000 files vs 5.7 ms at
  10,000 for **one** path, on the synthetic tree (1,000 directories under
  one `src/`), which may exaggerate it. Time the restricted walk and a full
  walk on two real repositories, one wide (many top-level directories) and
  one narrow, using `BARNHOUSE_DIAG_FILE`/`BARNHOUSE_DIAG_MIN_MS=0` or a
  timing test. Report before anything is built.
- How much of the no-op index (0.62 s at 100k) and the first search after a
  commit (477 ms) is the walk? (39f report profile is the starting point.)

## Part 1 — parallel full walks

- `WalkBuilder::build_parallel` for full walks only, same `filter_entry`
  rules, atomic counters, `WalkState::Quit` on cancellation, results sent
  through the existing channel. Restricted walks stay serial and sorted.
- Ordering: the in-place path sorts before writing (`inplace.rs`); full
  runs already receive parser output in nondeterministic order. Check every
  consumer that might rely on walk order (grep callers of the walk).
- Gate: fresh == incremental (ADR 0034): `eval-at-parent.py --incremental`
  vs fresh on `public-ts` — identical scores; concurrency test 30×.

## Part 2 — restricted discovery by ancestors

- Instead of walking with a filter, check each target's ancestors:
  `lstat` each component (no symlink, not in `ignore_names`, not `.git`, no
  nested repository), build ignore matchers per ancestor level
  (`ignore::gitignore::GitignoreBuilder` for `.gitignore`, `.ignore`,
  `.git/info/exclude`, the global excludes file) and test with
  `matched_path_or_any_parents`.
- **Differential test**: for many random path sets on fixture trees with
  nested ignores, negations and ignored directories, the new function
  returns exactly what the full walk returns for those paths. Extend
  `restricted_walk_reports_only_requested_paths_under_the_same_rules`.
- Adopt only if the real-repository numbers show a gain worth the risk
  (the orchestrator decides from the measurement).

## Check

Gate (README) + concurrency 30×; `scale-benchmark.py` old/new/new/old.
