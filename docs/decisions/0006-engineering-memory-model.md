# ADR 0006: Engineering memory model

- Status: accepted
- Date: 2026-11-29

## Context

Engineering memory is Barnhouse's main differentiator (see the
[competitive assessment](../architecture/COMPETITIVE_ASSESSMENT_CODEBASE_MEMORY.md)).
It must be shared across agents and sessions, carry provenance, never be
silently overwritten, and never hold secrets or transcripts.

## Decision

- **Immutable versions grouped by lineage.** Every change is a new row
  (`version` n+1, `status = proposed`) with `base_version_id` = the approved
  version it was derived from. A trigger forbids updating recorded content;
  another forbids deletes. Only status, decision and verification columns change.
- **Human decisions.** Agents propose; only `human` actors approve or reject.
  Approval is atomic: it fails with a conflict if the lineage's approved
  version is no longer the proposal's base (someone approved another change
  first), otherwise it marks the previous approved version `superseded`
  (and, if requested, the approved version of another lineage). A partial
  unique index guarantees at most one approved version per lineage.
- **Categories.** `observed` memories must cite indexed files, symbols or
  commits; `derived` must cite what they derive from; `learned` may cite
  anything. Cited file hashes are recorded from the current index.
- **Verification as freshness.** `barnhouse memory verify` recompares cited
  hashes and symbol presence with current snapshots and marks memories
  `verified`, `stale` or `unverified`. Staleness never changes approval status.
- **Safety.** Title ≤ 200 and content ≤ 8,000 characters (distilled knowledge,
  not transcripts); credential-like text is rejected; audit events contain
  identifiers only.
- **Short ids** are the last characters of a UUIDv7 (the random part); prefixes
  are timestamps and collide.
- **Search** uses a porter-stemmed FTS5 index over title and content and returns
  approved memories by default.

## Consequences

- History is complete and auditable; storage grows with versions (text only).
- Concurrent edits surface as explicit conflicts instead of last-writer-wins.
- The CLI acts as the local human user, so a process running the CLI can
  approve. Agents should use the MCP interface (Phase 6), which identifies
  them as agents and cannot approve.
