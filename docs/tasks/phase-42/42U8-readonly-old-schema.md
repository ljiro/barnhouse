# 42U8 — A read-only open of an older database says what to do, not "no such column"

Model: **Sonnet** (`implementer`). Size S. Migration: none. ADR: none. Status: **proposed** (found by the 42P5 clerk, 2026-12-21; needs the user's go).
Read [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first.

## Why (evidence)
The 42P5 clerk copied a schema-15 database (made by v0.1.0) and ran `main index status`: exit 6, `no such column: membership_id`, and the
database was not migrated. A later `repo list` migrated it. Cause, read in the code (orchestrator, 2026-12-21):
- `index status` (`crates/barnhouse-application/src/index.rs`, `fn status`) opens with `OpenMode::ReadOnly`.
- `SqliteStore::open` in read-only mode only calls `migrations::status(&conn)?` (`crates/barnhouse-database/src/store.rs`, "Validate the schema
  even in read-only mode"). `migrations::status` verifies the applied rows; it does **not** compare `current_version` with `LATEST_VERSION`.
- The first query that touches a newer column therefore fails with the raw SQLite message.
- Other read-only openers: `check.rs`, `memory.rs`, `activity.rs`, `changes.rs`, `maintenance.rs`, `backup.rs`.

A user who upgrades the binary and runs one of these commands first sees a cryptic error, and nothing tells them to run a writing command.
(`doctor` is the documented first step; confirm it migrates, or says what to do.)

## Task
1. Premise check: reproduce with a copy of a v0.1.0 (schema 15) database, or with the `scripts/generate-db-fixture.sh` fixtures for an older
   version (`just fixture` / `tests/fixtures`), through each read-only opener listed above. Report which commands fail and how.
2. In read-only mode, after `migrations::status`, if `current_version < LATEST_VERSION`, return a clear `StoreError` (or the existing error type
   used for "database needs migration", if one exists) whose message says: the database is at schema N, this build needs M; run any command that
   writes (for example `barnhouse doctor` or `barnhouse index`) to migrate it (name the command that really migrates after checking), and that a
   backup is written first. Single line; no paths from untrusted text. **Do not migrate in read-only mode** (read-only means never modifies).
   If the architect's earlier decision (ADR 0049, retry reads on schema change) conflicts, stop and ask.
3. Hint: `42U4` adds static fix hints to errors; reuse that mechanism if it fits (`error.hint`).

## Correctness bar
- Tests for each read-only opener: an older-schema fixture gives the new message and exit code, and the file is byte-identical afterwards.
- Current-schema and newer-schema behaviour unchanged. Existing tests green; concurrency 5 times (reads race migrations in hooks).

## Done when
Gate green; board `committed`; `changelog.d/42U8.md` (Fixed). A reviewer follows (error text is user-facing).
