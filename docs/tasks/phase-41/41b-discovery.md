# 41b — Finish 40m: restricted discovery, then parallel full walk

Agent: **Sonnet**. Size M. No migration. Read [README](README.md) and [40m](../phase-40/40m-discovery.md) first.

## State

The work is secured as **one WIP commit `7f2fc96`** on branch `phase-40m` (based on `02cd6c8`; worktree `<scratchpad>/wt-40m`, recreate it
with `git worktree add <path> phase-40m` if it is gone). Not reviewed, not timed. It changes:
- `crates/barnhouse-indexer/src/discovery.rs` (modified).
- `crates/barnhouse-indexer/src/discovery/restricted.rs` (new).
Replace the WIP commit with the clean commits below (`git reset --soft 02cd6c8`; the branch is local and unpushed).

What exists:
- **Part 2 only:** discovery of requested paths by checking their ancestor directories, plus differential tests against the old filtered walk.
- **Part 1 (parallel full walk) was not started.**

Facts and open questions:
- Per its agent, `cargo test -p barnhouse-indexer` passed (36 passed, 1 ignored).
- One single-sample timing: one requested path at 100,000 files took 53 ms before and 0.46 ms after. That is not a benchmark.
- Its full gate was interrupted, and the partial output showed a failure in `barnhouse-knowledge --lib`. **The orchestrator re-ran the full gate on
  the uncommitted edits on 2026-12-14:** fmt, clippy, `cargo test --workspace` (720 passed, 0 failed) and the concurrency test (5 of 5) all pass.
  The earlier failure came from the interruption.

## Steps

1. Re-run the gate once on your machine state. If it fails, find out whether the change causes it (run the failing test on `main` and on the branch).
2. **Part 2 commit:** "Make restricted discovery check the requested paths' ancestors instead of walking".
   - The differential test must cover:
     - nested `.gitignore` files with negations (`!`)
     - `.ignore` and `.git/info/exclude`
     - the global excludes file
     - configured ignore names
     - symlinks, which are never followed
     - nested repositories, which are skipped
     - secret exclusions
     - requested files inside ignored directories
     - requested paths that are missing
     - requested directories
     - rejected forms such as `..` and absolute paths
   - Where exact equivalence is not proven for a rule, fall back to the old walk for that repository, and list those cases.
3. **Part 1, a separate commit:** use `ignore::WalkBuilder::build_parallel` for **full** walks only.
   - Use the same `filter_entry` rules.
   - Cancel through `WalkState::Quit`.
   - Sort the output, or prove that no consumer depends on order. Check every caller of the walk.
   - Tests: an identical file set compared with the serial walk, plus a cancellation test.
4. Count directory entries visited for a one-path restricted request, old versus new. Do this on the synthetic 100,000-file tree
   (`scripts/scale-benchmark.py` generator) and on the Django clone (`<scratchpad>/clones/django`). Use a test-only counter, not production code.

## Check

- Gate (README) and the concurrency test 5×.
- Fresh and incremental indexes must score identically (ADR 0034). Run `scripts/eval-at-parent.py --incremental` against fresh on `public-ts`
  at 8,000 tokens. Every case field must be identical, except timings and the binary hash.
- Do not time. 41c times both parts.
