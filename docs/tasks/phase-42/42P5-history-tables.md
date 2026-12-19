# 42P5 — Migration 0015's leftover history tables: measure, then drop now or bundle

Models: **Haiku** (`clerk`) measures. The rule below decides. **Sonnet** (`implementer`) writes migration 0023 only if the rule says so.
**The user approves** any migration: it deletes data in upgraded databases and makes every user's machine write a database-sized backup.
Read [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first.

## Why
ADR 0063 (`docs/decisions/0063-remove-unadopted-features.md`, "Data"):
> The history tables of migration 0015 (`history_state`, `history_commits`, `history_commit_files`, `history_fts`) and their indexes (0019)
> stay; existing rows are neither read nor updated, and `db maintain` still compacts them. A future migration may drop them once the release
> has shipped; until then a rollback to 0.1.0 still finds the schema it expects.

0.2.0 shipped on 2026-12-18. Scout report 2026-12-19: no non-test code reads these tables. Only `crates/barnhouse-database/src/maintenance.rs`
touches them: it deletes their rows when a repository is removed, and it lists `history_fts` for compaction. Migration 0015 also creates
the trigger `history_fts_delete`; 0019 adds `idx_history_commit_files_path`.

**Cost of any migration:** `pre_migration_backup` (`crates/barnhouse-database/src/backup.rs`) writes a copy of the whole database on every
user's machine. A migration that frees little costs more than it saves.

## Step 1 — measure (clerk; not timing, so other work may run)
1. Build v0.1.0 and `main`: `just before-binary v0.1.0 <scratch>/bin/v0.1.0`, `just before-binary main <scratch>/bin/main`. Record each
   binary's sha256.
2. Get a Django copy at `56b3b1bf02099ec86c6a4ef7ed17dd674689cedd` (pinned in the header of `scripts/scale-benchmark.py`). Clone it from
   GitHub into the scratchpad.
3. With v0.1.0 and its **default** configuration: `init`, `repo add`, `index`.
   - Read v0.1.0's config reference (`git show v0.1.0:docs/` …) to see whether commit-history indexing depended on a setting.
   - If it did, make a second workspace with that setting on.
4. Copy each database, then open each copy with `main` (any command migrates it to schema 22).
5. In each migrated copy, run `SELECT name, SUM(pgsize) FROM dbstat GROUP BY name ORDER BY 2 DESC` (Python's `sqlite3` module, or `sqlite3`
   if it has `dbstat`). Report bytes for:
   - every `history_*` table;
   - the FTS shadow tables `history_fts_*`;
   - `idx_history_commit_files_path`;
   - the database total.
6. Do the same for a database created by `main` (expected: empty tables).

## Decision rule (architect, written 2026-12-19, before measuring)
- **Write migration 0023 now** if the history objects take ≥ 5% of the upgraded Django database **with the default 0.1.0 configuration**,
  or ≥ 10 MB. Ask the user first.
- **Otherwise, add no migration for this alone.**
  - Record the numbers in ADR 0063's "Data" section.
  - Add a line to `docs/architecture/MIGRATION_PLAN.md`: "drop the 0015 history objects in the next migration needed for any other reason".
    That way users pay for one backup, not two.

## If a migration is written (implementer, migration number 0023)
- `migrations/0023_drop_commit_history.sql`: drop the trigger, then the FTS table, the index and the tables, all with `IF EXISTS`, in
  dependency order.
- In the same commit, remove the `history_*` references from `maintenance.rs`.
- `just fixture 23`; schema version 23; update `MIGRATION_PLAN.md`.
- `every_foreign_key_child_column_is_indexed` still passes.
- `docs/guides/upgrading.md`: 0.2.x binaries refuse schema 23. Undo by restoring the pre-migration backup (`barnhouse db restore`).
- Gate; `just concurrency 5`; upgrade tests from the v22 fixture and from a v0.1.0-created database.
- `changelog.d/42P5.md` (Changed: "upgraded databases drop the unused commit-history tables; one-time migration, with a backup").

## Done when
The numbers and the rule's outcome are in the board row and in ADR 0063; the migration is merged only if the rule and the user say so.
