# ADR 0041: One `git status` per edit hook

- Status: accepted (after-edit target not met)
- Date: 2026-12-08
- Phase: 34a

## Context

After Phase 28 the after-edit hook took ~0.7 s at 100,000 files. It ran
`git status` twice (~115 ms each): once to refresh the edited file, once to
check the working tree before the dependents query.

## Decisions

1. **The hook reuses a status once** (`GitCli::reusing_status`). The second
   look takes the first one's output; any later call runs Git again. Only
   the hook process opts in. A change made by something else in the
   milliseconds between the two looks is seen by the next query instead.
2. **Checkpoints are not deferred.** Letting hook processes leave the WAL
   saved ~20 ms on an edit at 100,000 files but made every hook that opens
   the database slower, and edits at 10,000 files slower overall
   ([measurements](../performance/hook-latency-2026-12-08.md)).

## Results

After-edit p50/p95: 103/109 → 87/93 ms at 10,000 files and 668/679 →
548/563 ms at 100,000. Pre-edit, queries and indexing unchanged. The target
of p95 under 500 ms at 100,000 files is not met.

## Not done

- Refresh writes that scale with the repository (snapshot row copies); this
  needs a different snapshot layout.
