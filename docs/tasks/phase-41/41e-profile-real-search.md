# 41e — Profile `search` on real repositories (measure first)

Agent: **Sonnet**. Size S–M. No code change unless the profile points at one. Read [README](README.md) first.

## Why (measured 2026-12-14, `docs/performance/phase40-results-2026-12-14.md`)

Clean `search` p50 is 242 ms on Django (7,109 tracked files) and 194 ms on Terraform (5,687), but 34 ms on a 10,000-file synthetic tree and
136 ms at 100,000 files. Neither real repository has content-hiding attributes (checked: no `filter`, `ident` or `working-tree-encoding` in
their `.gitattributes`), so decision 6 is not the cause. The cause is **unknown**. Candidates:
- `git status` cost on a real tree
- the pre-query sync
- many full-text matches for the benchmark's query terms (the harness picks terms from the repository: read how)
- symbol-table size

## Steps

1. Read how `scripts/scale-benchmark.py` picks `search` queries for `--repo` runs. Report the queries used on Django and Terraform.
2. Profile one `barnhouse search` on Django:
   - `BARNHOUSE_DIAG_FILE` with `BARNHOUSE_DIAG_MIN_MS=0` (`crates/barnhouse-shared/src/diag.rs`)
   - plus `/usr/bin/time -l`
   - plus `GIT_TRACE2_PERF=<file>` to time each Git call

   If those are not enough, use the Phase 39a profiling approach (`docs/performance/phase39a-hook-profile-2026-12-12.md`) on a scratch branch.
   Break the time down: Git calls, database open, freshness sync, full-text queries, rendering.
3. Run the same profile on the synthetic 10,000-file tree, for contrast.
4. Write `docs/performance/phase41e-real-search-<date>.md` with the breakdown. Propose at most two changes, each with an estimate marked as an
   estimate, and add them to the report as candidate tasks. **Do not implement** them in this task.

## Rules

- Profile runs only when nothing else is building.
- Never benchmark on the Barnhouse repository itself (no Rust extraction).
- Clones are pinned: Django `56b3b1bf`, Terraform `ff79b3b4` (`<scratchpad>/clones/`).
