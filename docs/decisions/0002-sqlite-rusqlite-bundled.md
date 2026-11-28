# ADR 0002: SQLite via rusqlite (bundled), synchronous API

- Status: accepted
- Date: 2026-11-28

## Context

The spec allows rusqlite or SQLx. Barnhouse needs FTS5 (M4), transactions,
STRICT tables and predictable behaviour across platforms.

## Decision

Use `rusqlite` with the `bundled` feature (ships a recent SQLite with FTS5
enabled; verified by a test and by `barnhouse doctor`). Access is
synchronous; Tokio is reserved for transports and background jobs (spec §2).

Connection settings: `foreign_keys=ON`, `journal_mode=WAL`, `synchronous=FULL`,
`busy_timeout=5000`, `trusted_schema=OFF`. `synchronous=FULL` is chosen for
durability first; relax only with benchmark evidence.

Migrations are SQL files embedded at compile time and verified by BLAKE3
checksum on every open. Read-write opens apply pending migrations, each in its
own `BEGIN IMMEDIATE` transaction. Read-only opens (doctor) never migrate.

## Consequences

- No system SQLite dependency; binary size grows by ~1–2 MB.
- Editing an applied migration is detected and refused.
