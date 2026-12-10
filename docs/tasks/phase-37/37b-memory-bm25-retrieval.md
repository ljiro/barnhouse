# 37b — Memory retrieval: one ranked query, any-word fallback

Read first: [README](README.md), ADR 0036 §6 (`--seed-memories`, memory-
versus-code shift), ADR 0038 (memory quality).

## Goal

1. Packets find memories with **one** full-text query whose rank weights
   rare terms (BM25), instead of one query per term with relevance =
   share of terms matched.
2. `memory search` with several words returns results when not every word
   matches (fallback to any word), ranked by BM25.

## Where things are

- Packet memory block: `crates/barnhouse-application/src/context.rs:895-1035`.
  Today: a loop over `terms.words` calling `search_memories` with one term
  each, `limit: MEMORIES_PER_TERM` (const at L62 = 10); relevance at L944 =
  `matched_terms.len() / n_terms`; citation boost at L949-958.
- Store: `crates/barnhouse-database/src/memory_store.rs:401-473`
  (`search_memories`). Terms are joined as `"t1"* "t2"*` (implicit AND) at
  L425-431; order `bm25(memories_fts), m.updated_at DESC`.
- Port: `crates/barnhouse-domain/src/ports.rs` (`MemoryStore`) and
  `MemoryQuery` in `crates/barnhouse-domain/src/memory.rs`.
- FTS table: `memories_fts` (title, content), porter tokenizer —
  `migrations/0005_memory.sql:82`.
- CLI/MCP `memory search` caller: `crates/barnhouse-application/src/memory.rs:742-770`.

## Design

- Add `MemoryQuery.match_any: bool` (default false). When true, join terms
  with ` OR ` in the FTS expression. Return the BM25 score with each record
  (new port method or an extra field — prefer a new method
  `search_memories_scored(...) -> Vec<(MemoryRecord, f64)>` so existing
  callers are untouched).
- Packets (behind `[context] memory_bm25 = false`, default off): one
  `match_any` query, limit 50; relevance = BM25 normalised to 0–1 against
  the best hit in that query (bm25() is negative: lower is better — map
  carefully). Keep the citation boost and `memory_applies` filter unchanged.
  Keep the "matched terms" reasons (compute which query terms appear in
  title/content after the fact, cheap, already lower-cased).
- `memory search`: if the AND query returns 0 rows and there were ≥ 2
  terms, rerun with `match_any` and say so in the result
  (`note: no memory matched every word; showing memories matching any`).
  This one is a behaviour fix, not a ranking feature: default on.

## Tests

- Store: OR query returns a memory matching one of two words; AND does not.
- Score ordering: a memory matching a rare word ranks above one matching a
  common word.
- Application: `memory search` fallback note appears only when AND found
  nothing.
- Packets unchanged with `memory_bm25 = false`.

## Measurement

`eval-at-parent.py --seed-memories K` (K = 20 and 100) on pooled tuning +
held-out, budgets 2000/8000, flag off vs on via `--config-append`.
Report recall@10, MRR, and the number of code items displaced by memories
(the memory-versus-code shift).

Decision rule (write first): `memory_bm25` goes to the frozen run only if
recall@10 and MRR are not worse (p ≥ 0.05 or positive) at both budgets and
both K, and memory items per packet do not rise by more than 10%.

## Commits

1. "Add any-word memory search with BM25 scores to the memory store"
2. "Make memory search fall back to any word when every word finds nothing"
3. "Add opt-in ranked memory retrieval to context packets"

## Not in scope

Usage counts (37c), changing the memory schema, frozen sets.
