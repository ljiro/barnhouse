# ADR 0034: Full-text index of current file versions only

- Status: accepted
- Date: 2026-12-04
- Amends: [ADR 0005](0005-index-storage-and-change-detection.md)

## Context

Phase 26 found that an incrementally updated index ranked differently from
a fresh one. FTS5 computes BM25 statistics over every row of a full-text
table, and Barnhouse kept rows for file versions held only by the previous
snapshot (for `barnhouse changes`). Content search also took its 5,000
candidates before filtering to the current snapshot, and equal scores were
ordered by row id, which depends on indexing history. On the benchmark
repositories, 26 of 42 tasks checked against a fresh index scored
differently.

## Decision

1. **Full-text rows for current file versions only** (migration 0014):
   - `file_terms` stores each file version's search terms, so its row can
     be re-added when the version becomes current again (e.g. after
     checking out an older commit);
   - `search_current` lists the versions that have rows;
   - `symbols_fts` and `files_path_fts` are replaced by contentless
     `symbols_search_fts` and `paths_search_fts` (`contentless_delete`),
     so rows can be removed by id; delete triggers on `files` and
     `symbols` keep them in step;
   - completing a snapshot syncs the rows in the same transaction (rows of
     versions that left the snapshot removed, rows of versions that
     joined added), after the switch and before pruning;
   - unregistering a repository removes its rows; registering it again
     restores them.
   The migration keeps current rows, drops the rest, and bumps the parser
   version so the next index run re-extracts every file and fills
   `file_terms` (earlier body terms cannot be recovered; search works on
   the kept rows until then). It is the first migration that drops tables;
   both are derived and rebuilt in the migration, and the automatic
   pre-migration backup applies.
2. **Candidates before the limit**: content search filters to current
   files in the requested repositories before taking its 5,000 candidates.
3. **History-free tie-breaking**: equal scores are ordered by path, line,
   name and repository, never by row id.

## Consequences

- Incremental and fresh indexes now score identically: 0 of 42 checked
  tasks differ (was 26 of 42), and a store-level test compares exact
  scores across an edit and its revert.
- Fresh-index retrieval is unchanged (360 tasks, both budgets: no change in
  recall@10, MRR, P@5, snippet hit or tokens).
- The database is larger: TypeScript corpus 13.3 MB → 19.4 MB (+46%), the
  stored terms. Cold indexing was faster in this run (0.77 s → 0.49 s,
  bulk inserts at completion instead of per-row triggers); incremental
  runs unchanged (0.07 s). Not measured on large repositories.
- Evaluation keeps indexing each task from scratch by default (ADR 0033);
  `--incremental` is now equivalent and faster.
