# 40j — Hook query indexes (migration 0021)

Agent: **Sonnet**. Size M. **Adds migration `0021`** — no other branch may
add a migration at the same time. Needs 40h's baseline. Read
[README](README.md) first.

## Items

1. **Calls by callee.** `crates/barnhouse-database/src/search_store.rs`,
   `current_calls_named`:
   ```sql
   FROM symbol_calls c CROSS JOIN files f ON f.id = c.file_id {CURRENT}
   ...
   WHERE c.callee IN (SELECT value FROM json_each(?1)) AND r.id = ?2
   ```
   `symbol_calls` has indexes on `file_id` (0010) and `caller_symbol_id`
   (0016) only, and `CROSS JOIN` forces it outermost: a full scan of all
   calls on every TS/JS after-edit hook (via `narrow()` in
   `crates/barnhouse-knowledge/src/native.rs`).
   - (a, no migration) return an empty result when `names` is empty.
   - (b) `CREATE INDEX idx_symbol_calls_callee ON symbol_calls (callee);`
   - Check with `EXPLAIN QUERY PLAN` that the index is used; report it.
2. **Relative-import narrowing.** Same file, the query with
   `WHERE i.specifier >= '.' AND i.specifier < '/' AND (EXISTS (SELECT 1 FROM json_each(?2) n WHERE instr(i.specifier, n.value) > 0) …`
   scans every relative import of every repository and version. Proposal:
   a generated column or expression index on the specifier's last path
   segment up to its first dot, matched by equality against the needles;
   keep the existing branch for `.`/`..` specifiers.
   - **Prove superset first:** read `relative_candidates`
     (`crates/barnhouse-knowledge/src/resolve.rs`) and write down why every
     specifier that can resolve to a needle's file has that stem as its last
     segment (`stem`, `stem.js`, `stem/index`…). If you find a counter-example,
     stop this item and report it.
   - Narrow-vs-whole-graph equivalence tests must pass unchanged.
3. **Drop `idx_symbols_snapshot`.** It (29.7 MB at 100k files, ~5.5% of the
   database) serves only
   `NOT EXISTS (SELECT 1 FROM symbols y WHERE y.snapshot_id = s.id)` in
   `crates/barnhouse-database/src/index_store.rs` and `maintenance.rs`.
   Symbols are inserted only in `insert_extraction` with their file's
   `snapshot_id` and cascade-deleted with the file. **Verify both claims**
   (`grep -rn "INSERT INTO symbols\|UPDATE symbols" crates/`), then remove
   the two symbol checks (the `files.snapshot_id` check implies them) and
   `DROP INDEX idx_symbols_snapshot`.
4. **Activity pruning outside the hot path.**
   `crates/barnhouse-database/src/agent_store.rs`:
   ```sql
   DELETE FROM activity WHERE workspace_id = ?1 AND id <= (
       SELECT id FROM activity WHERE workspace_id = ?1
       ORDER BY id DESC LIMIT 1 OFFSET ?2)
   ```
   runs inside every hook's write transaction (`apply_hook_writes`); with
   `max_entries = 50_000` the `OFFSET` walks up to 50,000 index entries.
   Run the count cap only when `last_insert_rowid() % 256 == 0` (the cap
   becomes approximate by ≤ 256 rows: document it in the `[activity]`
   config doc comment); keep the cheap time-based retention delete as is.
   No migration needed for this item.

## Migration

`migrations/0021_hook_query_indexes.sql` with items 1b, 2 and 3; register it
in `crates/barnhouse-database/src/migrations.rs` next to
`0020_delivery_agents.sql` (and bump the supported schema version there). Then
`scripts/generate-db-fixture.sh 21` and commit the fixture. Measure the
migration time on a 100,000-file database (40h/`scale-benchmark.py`
workspace) — the pre-migration backup dominates; report both.

## Measure

`scripts/scale-benchmark.py --sizes 10000,100000` (+ 40h's `--activity-rows
50000`), old/new/new/old, idle machine: every metric, plus database size.
Retrieval: `eval-at-parent.py` on `public-ts.json` with and without
`--incremental`, old vs new — scores identical.

## Check

Gate (README) + concurrency test **30×** (storage + hooks). CHANGELOG
(upgrade note: migration 0021 runs once, with a backup).
