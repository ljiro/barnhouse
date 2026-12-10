# 37c — Memory usage counts: audit and index order

Read first: [README](README.md), ADR 0038 (memory quality, `memory audit`,
compact memory index), ADR 0016/0024 (edit-time delivery, `context_deliveries`).

## Goal

Know which approved memories agents actually receive and how they are
rated, and use that **for reporting and ordering only** (no ranking-score
change, no promotion of unapproved memories).

## Where things are

- Deliveries: table `context_deliveries (session_id, item_key, fingerprint,
  delivered_at)`, `migrations/0012_context_deliveries.sql`. Memory keys are
  `memory:<lineage_id>` (`crates/barnhouse-application/src/edit_context.rs:1082`,
  `:1135`). Rows cascade-delete with sessions (session retention applies).
- Packet items and ratings: `context_packets.packet_json` (items keyed
  `memory:<lineage>`?) — **verify the key format** in
  `crates/barnhouse-application/src/context.rs` ~L1027 — and
  `context_feedback (packet_id, item_key, rating)`,
  `migrations/0006_context.sql:22`; store
  `crates/barnhouse-database/src/context_store.rs:90-130`.
- Audit: `crates/barnhouse-application/src/memory_quality.rs` (read-only
  `memory audit [--strict]`).
- Compact memory index (opt-in `[context] memory_index`, ADR 0038):
  find where it is built (`grep -rn memory_index crates/barnhouse-application/src`).

## Design

- New read-only store method (no migration):
  `memory_usage(workspace, since) -> Vec<MemoryUsage { lineage_id,
  delivered, sessions, useful, irrelevant, last_delivered_at }>` from
  `context_deliveries` (+ `agent_sessions` for workspace) and
  `context_feedback` joined on item keys. One grouped query each; no N+1.
- `memory audit`: new advisory findings
  - "never delivered in the last N days" (N = activity retention, default 14)
    for approved memories older than N days;
  - "rated irrelevant more often than useful" (≥ 3 ratings).
  Text and JSON; `--strict` behaviour unchanged unless you find a reason
  (then ask).
- Compact memory index order: ties broken by delivered count (desc), then
  the current order. Must stay deterministic and stable across compiles
  within a session (prompt caching): compute once per compile from the DB,
  no wall-clock in the order key except via stored timestamps.

## Tests

- Store: counts across two sessions, feedback join, workspace isolation.
- Audit: both findings appear/do not appear at the thresholds.
- Index order: two memories equal on score, the delivered one first.

## Measurement

None needed for audit (reporting). For the index order, confirm with
`--seed-memories 100` and `memory_index = true` that recall@10/MRR are
unchanged (it reorders only ties); report the numbers.

## Commits

1. "Add memory usage counts from deliveries and feedback"
2. "Make memory audit report memories never delivered or rated irrelevant"
3. "Make the compact memory index break ties by delivery count"

## Not in scope

Any change to packet scores, storing new data, migrations.
