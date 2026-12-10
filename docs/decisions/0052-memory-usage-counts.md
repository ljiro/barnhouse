# ADR 0052: Memory usage counts in audit and index order

- Status: implemented
- Date: 2026-12-10
- Phase: 37 (37c)

## Context

Nothing reported which approved memories reach agents or how they were
rated, although `context_deliveries` and `context_feedback` already record
both.

## Decision

- `ContextStore::memory_usage(workspace, since)`: per lineage, deliveries
  (rows in `context_deliveries` of the workspace's sessions), ratings and the
  last delivery; two grouped queries, no migration.
- `memory audit` reports, as advisory `usage` findings (text and JSON; never
  counted by `--strict`): an approved memory older than `[activity]
  retention_days` and never delivered in that window, and a memory rated
  irrelevant more often than useful with at least 3 ratings. "Never
  delivered" is skipped where no memory has been delivered at all (hooks not
  running).
- With `[context] memory_index = true`, items with equal scores are ordered by
  delivery count (all kept deliveries, no clock), then by key as before. No
  packet score changes.

## Measurements

Eval workspaces have no delivery records, so every count is 0 and results are
identical by construction: six non-frozen datasets, `--seed-memories 100`,
budget 8,000, `memory_index = true`, "no change" everywhere (p = 1.000). The
ordering itself is covered by a unit test only.

## Consequences

- Delivery counts undercount: a row is overwritten on re-delivery and
  deleted at compaction (`forget_delivered`); session retention prunes them.
- The tie order can change mid-session when a delivery is recorded, which
  may break the prompt cache for memories that tie exactly. Opt-in index only.
- No effect on agent success is measured.
