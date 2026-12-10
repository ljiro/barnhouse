# 38b — Memory listing order index (measure first)

## Why

`search_memories` without terms orders by `m.updated_at DESC, m.id`
(`crates/barnhouse-database/src/memory_store.rs` ~L419-423) with no index
covering the order: a full sort per call. Existing indexes:
`migrations/0005_memory.sql:44-47`.

## Task

1. Measure first: `sqlite3` on a copy of a real or generated DB with 1k,
   5k, 20k memories: `EXPLAIN QUERY PLAN` and time of the listing query with
   and without `CREATE INDEX … ON memories (workspace_id, status,
   updated_at DESC, id)`.
2. Decision rule (write first): add the index only if the listing takes
   > 20 ms at 5k memories and the index removes the sort.
3. If adopted: new migration `migrations/00NN_memory_listing_index.sql`,
   then `scripts/generate-db-fixture.sh <version>`, full gate.
4. If not: report the numbers; no code.

## Commits

1. (if adopted) "Add an index for listing memories by recency"
