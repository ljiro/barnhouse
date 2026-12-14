# ADR 0064: Foreign key child columns need indexes

- Status: implemented (0.2.0, unreleased); migration 0022
- Date: 2026-12-14
- Phase: 40 (correction to 40j)

## The error

Migration 0021 (task 40j) dropped `idx_symbols_snapshot` on the premise that
it served only two `NOT EXISTS` checks, which 40j removed. The premise was
wrong. `symbols.snapshot_id` is a foreign key to `index_snapshots (id)`.
SQLite enforces a foreign key on every `DELETE FROM index_snapshots` by
looking up child rows by `snapshot_id`. Without an index each deleted
snapshot scans the whole `symbols` table (about 600,000 rows at 100,000
files). Snapshot pruning runs in `prune_history` and in maintenance, so
refreshes paid for it. The size saving (about 5% of the database) was real but
not worth this.

## Evidence

Bisect with `scripts/scale-benchmark.py`, 100,000 files, two runs per arm,
idle machine, dirty search:

| Build | p50 | p95 |
|---|---|---|
| before 40j | 204 ms | 218 ms |
| callee index only (1a2a6d9) | 201 ms | |
| index dropped (73507e9) | 212 ms | |
| end of 40j | 218 ms | 244 ms |

The measurements show the regression began when the index was dropped.

## Decision

- Migration 0022 recreates the index (`CREATE INDEX IF NOT EXISTS`). 0021 is
  not edited: it was applied. Its other changes stay (callee index,
  `specifier_stem`, the `NOT EXISTS` removals).
- A test (`every_foreign_key_child_column_is_indexed`, in `migrations.rs`)
  checks, on the final schema, that every foreign key's first child column
  leads an index (`PRAGMA foreign_key_list`, `index_list`, `index_info`). Keys
  that are exempt are listed in `UNINDEXED_FOREIGN_KEYS`, each with a reason.
  Dropping an index that backs a foreign key now fails the test.

## Other unindexed foreign keys

All allowlisted with reasons: `repositories.current_snapshot_id`,
`symbols.repository_id`, `index_jobs.snapshot_id`, `memories.superseded_by_id`,
`memories.base_version_id`, `context_packets.parent_id`, `task_focus.task_id`,
`checkpoints.session_id`, `activity.task_id`. Only `repositories.current_snapshot_id`
and `index_jobs.snapshot_id` have parents deleted during prune; both tables
hold roughly one row per repository or index run, so no index was added. Not
measured; revisit if `index_jobs` grows.
