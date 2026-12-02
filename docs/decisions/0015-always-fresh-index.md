# ADR 0015: Always-fresh index

- Status: accepted
- Date: 2026-12-02

## Context

The index changed only when someone ran `barnhouse index`. Agents edit files
continuously, so search, trace, impact and context packets drifted from the
working tree, and evidence from repositories with uncommitted changes was
labelled `dirty` even when it was current. A one-file incremental run already
took about 0.07 s (Phase 10), so keeping the index current is affordable.

## Decision

1. **Targeted refresh** (`barnhouse_indexer::refresh_paths`): re-index given
   repository-relative paths into a new snapshot that reuses every other file
   of the current snapshot, without walking the repository. Each path goes
   through the full-run discovery rules (ignore files, configured names,
   secret-like files, symlinks, nested repositories) via a path-restricted
   walk; a path that fails them, or is gone, is removed from the snapshot.
   The current snapshot switches only after the usual consistency checks.
2. **Refresh queue** (migration 0011, `index_refresh_queue`): reported paths
   are queued first. Re-queuing a path replaces its row with a new id, and a
   refresh deletes only the ids it read, so a report that arrives during a
   refresh is never dropped. Refreshing never waits for a repository's index
   lock: whoever holds it drains the queue, then checks once more after
   releasing it. A full `barnhouse index` clears entries queued before its walk.
   If HEAD or the parser version moved, the refresh runs an incremental full
   walk instead (other files may have changed too).
3. **Triggers** (`indexing.auto_refresh`, default on):
   - Agent hooks (`FILES_MODIFIED`, including Claude Code `PostToolUse`)
     refresh the edited files within 1.5 s; leftovers stay queued.
   - `search`, `symbol`, `trace`, `impact` and context compilation first
     compare indexed files' size and mtime with the working tree, list
     untracked files (`git ls-files --others --exclude-standard`, then the
     discovery rules) and refresh what changed within 2 s; HEAD changes and
     more than 256 changed files use the incremental walk. `map` and
     `backends` do not write.
   - `barnhouse watch` runs the same check in the foreground on an interval
     (polling, not file-system events: no new dependency, same code path).
4. **Freshness**: a repository checked this way before a query reports
   uncommitted changes as `fresh` ("matches the working tree"). `index status`
   and the dashboard run the check read-only and show changed and queued file
   counts.
5. **Snapshot history** is bounded to the 20 most recent finished snapshots
   per repository (snapshots still named as the origin of stored file versions
   are kept), since every edit now creates one.
6. **Write transactions** take the write lock up front (`BEGIN IMMEDIATE`);
   see Consequences.

## Consequences

- Measured on the Phase 10 workspace
  ([report](../performance/freshness-2026-12-02.md)): a hook-reported edit is
  searchable and traceable when the hook returns (44 ms median); 24 concurrent
  hooks lost no updates; a killed refresh left the index consistent and the
  queue intact; each query costs about 23 ms more on 1,429 files.
- Queries can now write to the workspace database. They only ever re-index
  files of registered repositories under the normal discovery rules; with
  `auto_refresh = false` they stay read-only.
- Concurrency testing exposed deferred transactions failing in WAL mode
  (`SQLITE_BUSY_SNAPSHOT`) when another process committed in between; this also
  affected hook event recording before this phase and is fixed for every store
  write.
- `indexing.watch_files` (a background daemon) remains unimplemented and warns.
