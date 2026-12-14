# 40n — One store-error mapping

Agent: **Sonnet**. Size S. No migration. After Tracks A–C are merged (it
touches many services). Read [README](README.md) first.

## Why

- `crates/barnhouse-domain/src/ports.rs`: `StoreError::NotFound { path }`
  is documented and displayed as `"database not found at {path}"`, but
  stores reuse it for records (`memory_store.rs`: `path: format!("memory {id}")`,
  `agent_store.rs`: `"task {}"`, `context_store.rs`, `fk_not_found` in
  `agent_store.rs`). Users and agents read "database not found at memory …".
- Five private helpers map store errors differently:
  `fn store_error` in `crates/barnhouse-application/src/{agent.rs,changes.rs,context.rs,edit_context.rs,memory.rs}`
  (NotFound → not_found in three, Conflict → already_exists in two,
  everything → storage in two). `impl From<StoreError> for AppError`
  (`crates/barnhouse-application/src/error.rs`), used by `?`, maps
  everything to `AppError::Store` (kind storage).

## Task

1. Add `StoreError::RecordNotFound(String)` (message `"{0} not found"`);
   keep `NotFound { path }` for a missing database file only. Change the
   record sites in the stores to the new variant (grep
   `StoreError::NotFound` in `crates/barnhouse-database/src`).
2. One mapping in `error.rs`: `From<StoreError>` maps `RecordNotFound` →
   `AppError::NotFound`, `Conflict` → the already-exists kind, the rest →
   storage. Where a helper added context (`"loading task: …"`), keep the
   context with a small `AppError::store_context(what, e)` that uses the
   same mapping.
3. Delete the five helpers; callers use `?` or `store_context`.
4. MCP error kinds and CLI exit codes follow from `AppError` kinds: list
   every user-visible change in the report (e.g. some `storage` errors
   become `not_found`) and the CHANGELOG.

## Tests

A test per mapping; update tests that assert old messages. Run the MCP
tests for error kinds (`crates/barnhouse-mcp/src/tests.rs`).

## Check

Gate (README) + concurrency 3×.
