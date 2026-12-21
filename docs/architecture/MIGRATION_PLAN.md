# Migration Plan

How existing workspaces move to the target architecture without data loss.

## 1. Database

### Current schema (version 20)

| Migration | Tables |
|---|---|
| 0001 initial | `schema_migrations`, `workspaces`, `events` |
| 0002 repositories | `repositories` |
| 0003 index | `index_snapshots`, `files`, `snapshot_files`, `symbols`, `file_imports`, `file_exports`, `index_jobs` (+ `repositories.current_snapshot_id`) |
| 0004 search | `file_api_calls`, `symbols_fts`, `files_path_fts` |
| 0005 memory | `memories`, `memory_sources`, `memories_fts` |
| 0006 context | `context_packets`, `context_feedback` |
| 0007 agent work | `tasks`, `task_repositories`, `task_focus`, `agent_sessions`, `checkpoints`, `file_changes` |
| 0008 activity | `activity` (agent activity timeline; pruned after 14 days and beyond 50,000 entries) |
| 0009 content terms | `file_terms_fts` (contentless FTS5; filled by the next index run after the parser-version bump) |
| 0010 calls | `symbol_calls` (call sites; filled by the next index run after the parser-version bump) |
| 0011 refresh_queue | `index_refresh_queue` (paths reported changed and not yet re-indexed; ADR 0015) |
| 0012 context_deliveries | `context_deliveries` (item key and fingerprint given per agent session; ADR 0016) |
| 0013 session_processes | `agent_session_processes` (client process ids of a session, to attribute MCP calls; ADR 0022) |
| 0014 current_search | `file_terms`, `search_current`, `symbols_search_fts`, `paths_search_fts` (contentless) replacing `symbols_fts` and `files_path_fts`; full-text rows only for current file versions. Drops the two old search tables (rebuildable, no data lost); `file_terms` filled by the next index run after the parser-version bump |
| 0015 commit_history | `history_state`, `history_commits`, `history_commit_files`, `history_fts` (contentless; search terms of subjects and bodies, never raw bodies). Additive; unused since 0.2.0 (ADR 0063: nothing reads or writes the tables; a future migration may drop them). Was empty until `context.similar_commits` was on and an index run reads history; each repository's history is replaced in full when HEAD changes (ADR 0035) |
| 0016 prune_indexes | No new tables: indexes on `files.snapshot_id`, `symbols.snapshot_id` and `symbol_calls.caller_symbol_id`, so pruning does not scan whole tables |
| 0017 unverified_files | `snapshot_files.unverified` (default 1) and a partial index: the files a query must compare with the working tree itself. Existing rows stay 1 until the next full index run |
| 0018 snapshot_membership | `index_snapshots.membership_id` and `refreshed_from`, `repositories.current_membership_id`, `snapshot_changes` (what the last refresh of a file list added and removed). A refresh changes the current file list in place instead of copying it. Additive: existing snapshots own their lists (backfill touches only `index_snapshots` and `repositories`; no `snapshot_files` row is rewritten, nothing is re-indexed) |
| 0019 lookup_indexes | No new tables: indexes on `index_snapshots (membership_id, completed_at)` (the tip of a file list without a sort) and `history_commit_files (path)` (per-path history lookups no longer walk every commit). Additive; ADR 0058 |
| 0020 delivery_agents | `context_deliveries` rebuilt with `agent_id` (primary key `(session_id, agent_id, item_key)`): what a session's main agent (`''`) and each of its subagents was given. Existing rows become the main agent's. ADR 0060 |

Every migration was additive, except that 0014 replaces two derived search
indexes (rebuilt from `symbols` and `files` in the migration) and 0020 rebuilds
`context_deliveries` to change its primary key (its rows are copied). The schema as of version 3 is assessed in
[ARCHITECTURE_AUDIT.md §4](ARCHITECTURE_AUDIT.md#4-database-schema-assessment).

### Safety net (Stage 1)

1. **Automatic pre-migration backup.** Before applying any pending migration
   to an existing database (schema version ≥ 1), Barnhouse writes a
   consistent copy with `VACUUM INTO` to
   `.barnhouse/state/backups/pre-migration-v{from}-to-v{to}-{UTC timestamp}.db`.
   If the backup fails, the migration is not attempted and the command fails.
   Backups are never deleted automatically.
2. **Each migration runs in its own `BEGIN IMMEDIATE` transaction** with its
   `schema_migrations` row (existing behaviour); a failure leaves the previous
   version intact.
3. **Checksums** of applied migrations are verified on every open (existing).
4. **`barnhouse db backup <dest>`** produces a consistent copy (never overwrites).
5. **`barnhouse db restore <src> --yes`** validates the source (SQLite
   integrity, known migrations, matching checksums, not newer than this build),
   writes a pre-restore backup of the current database, copies the source in
   with SQLite's online backup API, then applies any pending migrations
   (backing up first, as above).
6. **Fixtures**: `fixtures/databases/schema-v3-sample.db` through
   `schema-v20-sample.db` are real databases, one per schema version
   (`scripts/generate-db-fixture.sh <version>` after adding a migration);
   tests open and migrate each, so every migration is tested against actual
   prior data.

### Additive migrations by phase

All planned changes add tables, columns or indexes. None drops or rewrites
existing data.

Revised after the [competitive assessment](COMPETITIVE_ASSESSMENT_CODEBASE_MEMORY.md)
(native graph breadth is no longer planned; numbers are assigned when a
migration lands):

| Adds | Phase |
|---|---|
| **Landed as 0004:** `file_api_calls`, `symbols_fts`, `files_path_fts` (trigram, external content, triggers, rebuilt from existing rows). Heritage was already stored in `symbols.metadata_json` | 2 (native backend) |
| **Landed as 0005:** `memories` (immutable versions by lineage), `memory_sources`, `memories_fts`. `contracts` deferred to the context phase | 3 (memory) |
| **Landed as 0006:** `context_packets` (no snippets), `context_feedback`. Separate `retrieval_events` were not needed: compile events carry identifiers and counts | 4 (context) |
| ~~`backend_bindings`~~ — **not needed**: the adapter discovers bindings live by root directory (ADR 0008), so no migration landed in Phase 5 | 5 (adapter) |
| **Landed as 0007:** `tasks`, `task_repositories`, `task_focus`, `agent_sessions` (client kind/version as columns instead of `agent_clients`), `checkpoints`, `file_changes`. `task_dependencies` and the `events.task_id` FK column were not needed yet | 7 (sessions) |

New FTS tables are populated by the next index run (a parser-version bump
triggers re-extraction). Until then search reports "not indexed".

### Known schema debt (non-blocking)

- Resolved: `index_snapshots` rows are pruned without a migration: each index update
  drops finished snapshots beyond the most recent ones that nothing refers
  to, and `barnhouse db maintain` removes every unused snapshot (not
  current, not the base of a current refresh, owning no file list, files or
  symbols).
- `events.task_id` has no FK; a nullable FK column will be added alongside
  `tasks` rather than altering the existing column.
- The history objects of migration 0015 (`history_state`, `history_commits`, `history_commit_files`, `history_fts`) and their indexes (0019)
  stay: drop them in the next migration needed for any other reason. Measured 2026-12-21 (42P5): 40,960 bytes, 0.050% of the upgraded Django
  database, below the 5% / 10 MB rule; a migration for them alone would cost every user a database-sized backup (69.4 MB on Django).

### Rollback

Restore the automatic pre-migration backup with `barnhouse db restore`. Older
Barnhouse builds refuse databases newer than they support (existing check), so
rolling back the binary requires restoring the matching backup. They also
reject a `config.toml` that uses keys added later (§2): remove those keys
before going back.

## 2. Configuration (`config.toml`)

Configuration is never rewritten automatically.

| Key | Status | Handling |
|---|---|---|
| `[orchestration]` (`max_parallel_agents`, `require_plan_approval`, `require_merge_approval`) | **Deprecated** — Barnhouse no longer orchestrates agents or merges | Parsed and ignored with a warning; omitted from new configs; removed in config version 2 |
| `[context]` | **Used** since the context engine (Phase 4) | `default_token_budget`, `max_token_budget`, `[context.ranking]` weights. `include_provenance = false` warns (provenance is always included). Omitted from new configs; defaults apply |
| `[knowledge]` (`backends`, `[knowledge.codebase_memory]` `command`, `timeout_seconds`) | **New** in Phase 5, additive to version 1 | Backend priority order (native always appended) and the user's codebase-memory-mcp executable. Settings without `codebase-memory` in `backends` warn. Omitted from new configs |
| `indexing.watch_files = true` | Not implemented (no background daemon) | Warning; use `barnhouse watch` or `indexing.auto_refresh` |
| `context.edit_time` (new, default `true`), `context.prompt_time` (new, default `false`) | Context around edits; prompt-matched context | Absent keys use the defaults; prompt context stays off unless set |
| `context.session_end_nudge` (new, default `false`) | Opt-in `Stop` hook asking the agent to propose memories | Absent key means off |
| `context.similar_commits` (new, default `false`) | Rank files changed by past commits whose messages match the task (read with `git log` at the current snapshot's commit; search terms and short screened subjects stored locally in migration 0015's tables; ADR 0035) | **Removed in 0.2.0 (ADR 0063).** The key is still accepted and ignored, with a warning when set to a non-default value; remove it at leisure. A 0.1.0 binary rejects a config that sets it (unless it was `similar_commits`, which 0.1.0 knows) |
| `context.one_pass_selection` (new, default `true`) | Files and symbols decided in one ranked pass (ADR 0036). **Changes packets on upgrade** | Absent key means on; `false` restores the previous selection. An older Barnhouse rejects a config with this key |
| `context.test_links`, `context.similar_commits_gate` (new, default `false`) | Add the source file a matched test is named after; ignore history for generic tasks (ADR 0036) | **Removed in 0.2.0 (ADR 0063).** The key is still accepted and ignored, with a warning when set to a non-default value; remove it at leisure. A 0.1.0 binary rejects a config that sets it (unless it was `similar_commits`, which 0.1.0 knows) |
| `context.early_stop` (new, default `true` since ADR 0059; opt-in when added, ADR 0044) | Packets end below 70% of the top score. **Changes packets on upgrade** | Absent key means on; `false` restores full packets. Configs are not rewritten. An older Barnhouse rejects a config with this key |
| `context.centred_snippets` (new, default `false`) | Show long symbols around the task's words (ADR 0043) | **Removed in 0.2.0 (ADR 0063).** The key is still accepted and ignored, with a warning when set to a non-default value; remove it at leisure. A 0.1.0 binary rejects a config that sets it (unless it was `similar_commits`, which 0.1.0 knows) |
| `context.memory_index` (new, default `false`) | Non-binding memories appear in packets as one line (title and id); ADR 0038 | Absent key means off. An older Barnhouse rejects a config with this key |
| `context.ranking.change_frequency` (new, default `0`, 0–1) | Files changed often and recently in commit history rank higher among candidates that matched the task; reads commit history when above 0 (ADR 0051) | **Removed in 0.2.0 (ADR 0063).** The key is still accepted and ignored, with a warning when set to a non-default value; remove it at leisure. A 0.1.0 binary rejects a config that sets it (unless it was `similar_commits`, which 0.1.0 knows) |
| `context.ranking.agent_access` (new, default `0`, 0–1) | Files other agent sessions read or edited on their own rank higher among candidates that matched the task; reads the activity timeline (ADR 0056) | **Removed in 0.2.0 (ADR 0063).** The key is still accepted and ignored, with a warning when set to a non-default value; remove it at leisure. A 0.1.0 binary rejects a config that sets it (unless it was `similar_commits`, which 0.1.0 knows) |
| `[activity]` `retention_days` (default 14, 1–365), `max_entries` (default 50,000, 1,000–1,000,000) | Activity timeline retention and cap (since 0.1.0) | Absent keys use the defaults. Barnhouse before 0.1.0 rejects the section |
| `[retention]` (new; `packet_days`, `feedback_days`, `event_days`, `file_change_days`, `delivery_days`, `session_days`; 1–3650, all unset) | Age limits applied by `barnhouse db maintain`; records tied to an open task or a checkpoint are kept (ADR 0040) | Absent section or keys mean nothing is deleted by age. An older Barnhouse rejects a config with this section |
| `indexing.auto_refresh` (new, default `true`) | Re-index edited and changed files on hooks and before queries | Absent key means `true`; set `false` to keep queries read-only |
| `indexing.incremental = false` | Not supported | Warning: indexing is always incremental; use `barnhouse index --full` |

Warnings appear in `barnhouse workspace status`, `barnhouse config show`
(stderr) and as a `config.deprecations` doctor check.

**Configuration version 2 (ADR 0065).** `version = 2` drops every key in the
table above that is marked deprecated, removed or unsupported: `[orchestration]`,
`indexing.incremental`, `indexing.watch_files`, `context.include_provenance`,
`context.similar_commits`, `context.similar_commits_gate`, `context.test_links`,
`context.centred_snippets`, `context.ranking.agent_access` and
`context.ranking.change_frequency`. A version 2 file that sets one is rejected
with ``removed in config version 2; run `barnhouse config migrate` ``; version
1 files load exactly as before. `barnhouse config migrate [--dry-run] [--yes]`
is the only way a file changes version: it shows a diff, copies the old file to
`.barnhouse/backups/config/<time>/config.toml` and replaces it atomically under
the configuration lock; on version 2 it does nothing. New workspaces are
written as version 2; a 0.1.0 binary refuses a version 2 file. Schemas:
`schemas/config.v1.schema.json` (unchanged) and `config.v2.schema.json`.

## 3. Memory files (`.barnhouse-context/memories/`)

Format defined by [ADR 0017](../decisions/0017-shareable-memory.md): TOML
front matter (unknown keys rejected) and Markdown. Future fields are added as
optional keys; older Barnhouse versions reject files that use them rather
than drop them. No database migration was needed.

## 4. Documentation

`docs/milestones.md` (original M1–M12 roadmap) is replaced by
[`IMPLEMENTATION_STATUS.md`](IMPLEMENTATION_STATUS.md). The original
specification is kept for history; superseded sections are listed in
[`TARGET_ARCHITECTURE.md`](TARGET_ARCHITECTURE.md).
