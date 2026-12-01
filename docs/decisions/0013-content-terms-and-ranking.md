# ADR 0013: Content-terms index and retrieval ranking

- Status: accepted
- Date: 2026-12-01

## Context

The [baseline](../performance/baseline-2026-12-01.md) showed context packets
finding the right files less often than a grep-style search (MRR 0.225 vs
0.302). Per-case analysis: Barnhouse matched only symbol names and paths,
common words pulled in unrelated repositories, rare terms counted no more than
common ones, and test files outranked the source they test.

## Decision

1. **Content terms, no content.** The TS/JS extractor collects the words of
   identifiers (split into parts, joined form kept) and comments — never
   string literals — and drops tokens that look like keys or ids (long with
   several digits). Files are capped at 20,000 terms. They go into a
   **contentless** FTS5 table (`file_terms_fts`, migration 0009, porter
   stemming) with three columns: path segments, symbol names and body terms.
   Only terms and positions are stored, never text; rows are deleted with
   their file version. The parser version is bumped so existing indexes
   re-extract on their next run.
2. **BM25 search** (`SearchStore::search_content`, native `text_search`
   capability) ranks current files by any-term matches with column weights
   4 (path) / 2 (symbols) / 1 (body); rare terms count more by construction.
3. **Context compilation** adds the top 30 content matches of the whole task
   as file candidates ("content matches the task") and records which task
   terms each contains (coverage), alongside the existing symbol, path, seed
   and import-expansion candidates.
4. **Repository affinity**: with several repositories in scope, each
   candidate's relevance is multiplied by `0.5 + 0.5 × share`, where `share`
   is its repository's content-match strength relative to the strongest
   repository. Applied adjustments are listed as reasons.
5. **Test files** (test directories, `.test.`/`.spec.` names) get relevance
   × 0.6 unless the task mentions tests.
6. Constants are fixed in code for now; making them configurable waits for
   more evaluation data.

## Consequences

- Measured on held-out tasks: MRR 0.226 → 0.401, recall@10 0.44 → 0.66
  (grep: 0.369 / 0.632), at the cost of about 18% longer full indexing and
  17% more database space ([report](../performance/retrieval-2026-12-01.md)).
- The terms index reveals a file's vocabulary (identifier and comment words)
  to anyone who can read the database, as the symbol index already did for
  names. Values in string literals are not included.
- Only TS/JS bodies are indexed; other files contribute path terms only until
  more languages are parsed (Phase 12).
