# ADR 0054: Any-word memory search; ranked packet memories rejected

- Status: any-word fallback implemented (default); `memory_bm25` built, measured, **not merged**
- Date: 2026-12-10
- Phase: 37 (37b)

## Decision

1. **`memory search` falls back to any word.** With two or more words and no
   memory matching all of them, the search reruns with any word (BM25
   order) and the result carries `note: no memory matched every word; showing
   memories matching any`. First page only. CLI, MCP text and MCP JSON show
   the note. `MemoryQuery.match_any` and `MemoryStore::search_memories_scored`
   (BM25 score with each record) are the store support.
2. **Packet memories are not changed.** A `[context] memory_bm25` flag (one
   any-word query, relevance = BM25 over the best hit) was built and
   measured, then dropped before merging.

## Measurements of the rejected flag

Rule written first: go to the frozen run only if recall@10 and MRR are not
worse at both budgets and both K, and memory items per packet rise by no
more than 10%. Pooled tuning + held-out (360 tasks), `--seed-memories` K,
flag off against on:

| K | Budget | recall@10 | MRR | Memory items | Code items | snippet hit |
|---|---|---|---|---|---|---|
| 20 | 2,000 | −0.003 (n.s.) | −0.001 (n.s.) | 1.45 → 10.91 | 26.9 → 21.5 | −0.042 (worse) |
| 20 | 8,000 | 0 | 0 | 18.99 → 19.66 | 50.8 → 50.6 | 0 |
| 100 | 2,000 | −0.011 (p = 0.063) | −0.004 (p = 0.094) | 1.44 → 17.71 | 26.9 → 16.8 | −0.081 (worse) |
| 100 | 8,000 | 0 | 0 | 18.99 → 49.91 | 50.8 → 49.3 | 0 (+1,313 tokens) |

Rule failed on memory items (three of four cells). Memories in the top 10
rose from ~0.09 to ~5.

## Why, and what was not tried

The best hit always scores 1.0 and every memory the any-word query returns
gets some relevance, so memories crowd out code, more with larger K and
tighter budgets. Absolute BM25, a relevance floor, or the share of terms
matched were not tried. The seeded memories are synthetic (they share about
half of the task's words), so memory usefulness is not measured; recall
counts code files only.

## Consequences

- Packets are unchanged. The fallback changes `memory search` results only
  where it used to return nothing.
- Only unit tests cover the fallback; the `terse` text of the note has no
  assertion of its own.
