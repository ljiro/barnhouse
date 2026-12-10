# 38a — Fewer write transactions per hook

## Why

Windows CI showed "database is locked" in the concurrency tests: no single
long holder, but dozens of short commits per hook (fsync under
`synchronous = FULL`) queue past the 5 s busy timeout. From a diag log of
605 records (run 48324155510): `agent_store.rs` record-activity 116 holds
(median 94 ms), `touch_session` 71 holds (median 67 ms), `context_store.rs:28`
median 323 ms, `memory_store.rs:199` median 510 ms. CI now runs the
concurrency tests serially (commit `d3aecd7`); real users can still hit it.

## Where things are

- Hook event handling: `crates/barnhouse-application/src/agent.rs` (~L780-910:
  session touch/save, file changes, activity entries pushed then written).
- Store writes, each its own `write_tx()`:
  `crates/barnhouse-database/src/agent_store.rs` — `touch_session` (~L410),
  `insert_activity` (~L471), `save_session`, `record_file_changes`.
- Context deliveries write: `crates/barnhouse-database/src/context_store.rs:28`.
- Diagnostics: `BARNHOUSE_DIAG_FILE`, `BARNHOUSE_DIAG_MIN_MS`
  (`crates/barnhouse-database/src/diag.rs`); the concurrency tests print it
  on failure.
- `synchronous = FULL`: `crates/barnhouse-database/src/store.rs:171` — **do
  not change** (user decision).

## Task

1. Count write transactions per hook kind today (SessionStart, PreToolUse,
   PostToolUse edit/read, Stop) with the diag file at `MIN_MS=0` on macOS;
   table in the report.
2. Add one store method that applies a hook's whole outcome (touch/save
   session, file changes, activity, deliveries) in **one** write
   transaction; keep the existing methods for other callers.
3. Do not move slow work (refresh, git, parsing) inside that transaction —
   the hot-path rule.
4. Count again; run `cargo test -p barnhouse-cli --test concurrency` 10×
   (0 failures required) and `scripts/scale-benchmark.py` at 10k for hook
   p50/p95 before/after (no other agents building).

## Commits

1. "Make each hook write its outcome in one transaction"

## Not in scope

Busy handler changes (`p28-lock` stays parked), pragma changes.
