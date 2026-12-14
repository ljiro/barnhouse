# Phase 38 — Platform hardening: task pointers

Approved 2026-12-10. Roadmap: [ROADMAP.md § Phase 38](../../architecture/ROADMAP_HISTORY.md#phase-38--platform-hardening).
Shared rules: [Phase 37 README](../phase-37/README.md#rules-every-task-inherits-also-in-claudemd)
(worktrees, gate, concurrency test, migrations, no pushes).

| Task | Title | Agent size | Overlaps |
|---|---|---|---|
| [38a](38a-fewer-commits-per-hook.md) | Fewer write transactions per hook | Sonnet | `agent.rs`, `agent_store.rs` |
| [38b](38b-memory-listing-index.md) | Memory listing order index (measure first) | Haiku | new migration only |
| [38c](38c-refresh-snapshot-layout.md) | Refresh without copying unchanged snapshot rows | Opus-level design first, then Sonnet | indexer, `index_store.rs`, migration |

38a and 38b can run in parallel. 38c starts with a design note reviewed by
the orchestrator; it adds a migration, so it runs alone.

Not tasks (need the user's explicit yes, each time): publishing the `v0.1.0`
release, deleting remote branches, `synchronous = NORMAL`, turning
`early_stop` on by default (approved and done 2026-12-11, ADR 0059).
