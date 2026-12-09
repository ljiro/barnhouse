# ADR 0049: Retry full-text reads that race a schema change

- Status: accepted
- Date: 2026-12-09

## Context

`db maintain` runs `VACUUM` and `PRAGMA optimize`, both of which change the
schema cookie. In the concurrency test
`db_maintain_runs_alongside_hooks_mcp_servers_and_an_index`, an MCP
`barnhouse_context_compile` once failed with `storage error: vtable
constructor failed: paths_search_fts` (1 failure in 36 runs, 6 at a time).

Cause, reproduced in isolation: preparing a statement that names an FTS5
table calls the table's constructor, which prepares a statement of its own
(it reads the table's `_config`). If another connection commits a schema
change between the outer schema load and that inner prepare, the inner one
returns `SQLITE_SCHEMA`. SQLite wraps it as `vtable constructor failed: <table>`
and does not re-prepare, which it does for every other `SQLITE_SCHEMA`. One
immediate retry always succeeded in the reproduction (every retried read
needed exactly one retry).

The reproduction (`maintenance_race_tests.rs`): connections that open and
search every full-text table while another connection loops
`wal_checkpoint(TRUNCATE); VACUUM; PRAGMA optimize; wal_checkpoint(TRUNCATE)`.
It fails in 5 of 6 parallel runs without the fix and in none with it.

## Decision

`retry_schema_change` (in `store.rs`) runs a read again, up to 8 times, when
it failed with `SQLITE_SCHEMA`; any other error, and the ninth failure,
returns as before. It wraps the reads that touch a full-text table: `collect`
in `search_store.rs` (symbols, files, content), `search_history`,
`search_memories`. `backend` marks the error ("the database schema changed
during the query") so the helper does not parse SQLite's message.

Write transactions need no retry: they take the write lock first
(`write_tx`), and the schema cannot change under the holder of the write lock.

## Rejected

- A custom busy handler or a longer busy timeout: this is not a busy error.
- Making `db maintain` hold a lock readers honour: readers would wait for the
  whole `VACUUM`, and nothing else needs that.
- Splitting `optimize` from `VACUUM`: both change the schema.
- Retrying at connection open: a long-lived connection (an MCP server) loads
  the schema again after every `VACUUM`.

## Consequences

A read that races `db maintain` is slower by one failed prepare; reads that
do not race are unchanged (no extra statement, no sleep). The Windows
`database is locked` seen once in the same test (`session 4 hook 0: cannot
record agent event`) is a different error (`SQLITE_BUSY`, from a write) and was
not reproduced; it is not addressed here.
