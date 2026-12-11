# ADR 0058: Lookup indexes (migration 0019); the slow first open; the journal gap

- Status: implemented; migration 0019
- Date: 2026-12-11
- Phase: 38 (38d)

## Context

ADR 0055 left four open items: the slow first open of a freshly copied
100,000-file database (4.7 s against 1.75 s, 8-11 s cold, one `index` of 86
s), a possible index for `resolve_view`'s sort, per-path history lookups that
walk a repository's commits, and a journal that omits changes of mtime only.

## Decisions

1. **The slow first open is not the database.** In a fresh copy of the
   workspace the first `git status` takes 7.8 s and the second 0.11 s
   (Git re-reads and rewrites its index after `cp` changed inodes and
   times); the v17 binary, which does not migrate, shows the same 7.9 s
   first open. The migration itself adds ~3.1 s, of which the 0018 SQL is 10
   ms and the rest the automatic pre-migration backup (`VACUUM INTO`, 3.1 s
   cold, 0.84 s warm, of a 571 MB database). There are no ANALYZE statistics
   to refresh, no WAL and no VACUUM at open. **No change:** the backup is a
   safety feature and skipping or weakening it would not be safe; Git's
   cost is outside the product. Not reproduced (cause unknown): one first
   open of 911 s and the 86 s `index`.
2. **Migration 0019** (additive, no row changes) adds
   `idx_snapshots_membership_completed` on `index_snapshots (membership_id,
   completed_at)` and `idx_history_commit_files_path` on
   `history_commit_files (path)`. The first removes the sort from
   `resolve_view`'s tip query (plan only; at most ~21 rows per list, so no
   measurable time) and is neutral on every scale metric. The second turns
   the per-path history lookup from a walk over all commits into an index
   search (21.8 ms -> 0.47 ms per path at 50,000 commits / 300,000 rows),
   costing 0.09 s and +1.5% of the database at that size. Both adopted: one
   helps, one is neutral. `idx_snapshots_membership` is now a prefix of the
   new index and is kept.
3. **The journal gap is harmless.** A refresh that keeps the same file id
   (same repository, path, content hash and parser version, the unique key
   of `files`) and changes only mtime writes no `snapshot_changes` row, and
   the shared `snapshot_files` row takes the new mtime. Size cannot differ
   for the same content hash. Readers of the previous state use only paths,
   content hashes and the stored file (`changes::diff`, `edit_context`:
   `snapshot_versions` and `snapshot_file`), never the previous mtime, and
   the mtime is read only from the current list (`current_versions`,
   `versions_to_check`, to compare with the working tree). So `changes` is
   right without the row; the previous snapshot's mtime for such a file
   shows the new value, unused. No code change.

## Measurements

[lookup-indexes-2026-12-11.md](../performance/lookup-indexes-2026-12-11.md):
`scale-benchmark.py --sizes 10000,100000`, order before, after, after,
before, every metric: no change (differences within run-to-run spread), WAL
0, hook stderr 0. Query-level and first-open numbers are in the same file.
Tests: 690 pass; the concurrency test passed 10 of 10. A new test upgrades
the v18 fixture and checks that both lookups use their indexes.

## Caveats

- The scale benchmark has no commit history and one snapshot per list, so it
  cannot show these indexes' benefit; the history figures come from a
  synthetic 50,000-commit history queried with the `sqlite3` CLI, not end to
  end through `context compile`.
- Open: the 911 s first open and 86 s `index` were not reproduced.
