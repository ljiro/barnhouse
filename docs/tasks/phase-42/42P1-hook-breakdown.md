# 42P1 — Break down the Python/Go after-edit hook

Models: **Sonnet** (`implementer`) writes the timing patch; **Haiku** (`clerk`) times it in the timing lane. Size S. Depends on 42P0 merged.
Read [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first. Nothing from this task is merged into the code: the patch is a result
file.

## Why
On Django (`.py` edits), the after-edit hook's p50 is about 295 ms. On Terraform (`.go`) it is about 176 ms. 41d measured `build_graph`
at 13 ms and 70 ms of that. **The rest has never been broken down.** The reading of the code (findings V5) is:
- `import_needles` returns `None` for Python and Go, so `narrow` gives up.
- The impact query then builds the whole call index: every symbol and every call in the repository, sorted.

  See `crates/barnhouse-knowledge/src/native.rs` (the call-index build) and `crates/barnhouse-database/src/search_store.rs`
  (`current_calls` / symbol reads). Git's share is known from 39a/41e.

## Step 1 — the patch (implementer)
1. Start from the existing patches:
   - `docs/performance/results/2026-12-12-phase39a-profiling.patch`
   - `docs/performance/results/phase41d/instrument-build-graph.patch`

   Read how `scripts/scale-benchmark.py --profile` reads per-step times, and emit them **in that format**.
2. Add spans for:
   - config loads
   - database opens
   - each Git process (by subcommand)
   - the refresh
   - `build_graph`
   - the call-index build, split into reading symbols, reading calls, and sorting/indexing
   - the impact traversal
   - rendering
3. Commit the patch to a branch for the record, and write it to `docs/performance/results/phase42p1/hook-breakdown.patch`.
   Do not merge any code.

## Step 2 — timing (clerk, timing lane, nothing else building)
- Build the patched binary from the branch in a scratch worktree with its own `CARGO_TARGET_DIR`. Record its sha256.
- Run `scripts/scale-benchmark.py --profile --git-state refreshed --samples 90` with `--repo <django clone> --edit-ext .py`, and again with
  `--repo <terraform clone> --edit-ext .go`. Use the pinned clones from `scripts/benchmark.sh`, copied to the scratchpad; never the pinned
  clones themselves. Run each twice.
- Table: per step, p50 ms and share of the hook p50, for Django and Terraform.

## Decision rule (written 2026-12-19, before measuring)
- If **the call-index build (symbols + calls + sort) is ≥ 30% of the hook p50** on Django **or** Terraform: open 42P4. The architect writes
  the half-narrow design, which keeps the import graph whole but reads only the named calls and symbols, with byte-identical results.
- If **config loads plus database opens are ≥ 10%**: propose a follow-up task to load config once per hook.
- If neither: record the breakdown, close 42P4 as "dropped by 42P1's rule", and report the largest step for the user.
- Near the threshold (within 1.5×, i.e. 20–30% or 6.7–10%): escalate to the architect with the numbers.

## Done when
Report `docs/performance/phase42p1-hook-breakdown-<date>.md` with the binary (path, commit, sha256), the commands, the raw JSON paths,
the table, the rule's outcome, and what was **not** measured (e.g. Linux, cold caches). Board row `measured`.
