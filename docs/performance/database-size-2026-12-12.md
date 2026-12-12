# Phase 39h: what the database is made of (2026-12-12)

Barnhouse at `e06b662` (schema 19) indexed a deterministic synthetic TypeScript tree of 100,000 files (`scripts/scale-benchmark.py`'s generator: 6 symbols per file, 600,000 symbols, imports between files) in a fresh workspace. The database file was copied and measured with SQLite's `dbstat` (`sqlite3` 3.x, DBSTAT compiled in). The scale benchmark's workspaces measure 594 MB at this size; this copy, freshly indexed with nothing else run, is 544.1 MB (the difference was not investigated). Synthetic data: a real repository's symbols are fewer or more per file and its signatures far richer (see "Real repositories"). Not an agent-success measurement.

## Where the bytes are

| part | MB | share | unused pages (MB) |
|---|---|---|---|
| `symbols` table and its 5 indexes | 208.0 | 38.2% | 13.5 |
| symbol full-text index (`symbols_search_fts`, trigram) | 142.8 | 26.3% | 1.0 |
| imports and exports | 54.5 | 10.0% | 2.8 |
| file terms (`file_terms` + full-text) | 53.6 | 9.8% | 2.0 |
| `files` and its indexes | 47.2 | 8.7% | 3.8 |
| symbol calls | 17.9 | 3.3% | 1.0 |
| snapshot membership and change journal | 11.2 | 2.1% | 1.4 |
| path full-text index | 6.2 | 1.1% | 0.1 |
| everything else | 2.8 | 0.5% | 0.5 |
| **total** | **544.1** | | 26 (4.8%) |

Largest single objects: `symbols_search_fts_data` 134.6 MB (24.7%), `symbols` 128.7 MB (23.7%), `file_terms` 38.1, `idx_symbols_snapshot` 29.7, `files` 24.5, `idx_symbols_qualified_name` 21.3, `idx_files_version` 17.8, `file_imports` 17.6, `file_exports` 15.7, `file_terms_fts_data` 14.1. About 5.4 KB per file in total. Free pages are under 5%, so `VACUUM` would not shrink it meaningfully.

## The largest object: the symbol full-text index

`symbols_search_fts` indexes `name`, `qualified_name` and `signature` with the trigram tokenizer: about 238 bytes per symbol (data plus docsize), more than the `symbols` table itself costs (128.7 MB, 225 bytes per symbol). Search ranks with `bm25(symbols_search_fts)` over all three columns (`search_store.rs:211-219`), so any change to its columns can change ranking.

Variants rebuilt on a copy (contentless trigram tables filled from `symbols`; 600,000 rows each):

| columns | data MB | build time |
|---|---|---|
| name, qualified_name, signature (today) | 134.6 | 2.5 s |
| name, qualified_name | 71.9 | 2.1 s |
| qualified_name, signature | 102.5 | 2.2 s |

(`docsize` adds 7.5–8.1 MB to each.) Dropping `signature` would save 62.7 MB (11.5% of the database) and rebuilding the index takes about 2 s at 600,000 symbols, plus the automatic pre-migration backup (a database-sized copy; about 3 s in ADR 0058's measurement).

## Real repositories

On the hono + zod workspace (1,315 files, 10,326 symbols; 22.1 MB database) the signature is 44.6 characters on average against 10.6 for the name, and dropping it cuts the symbol full-text data from 2.61 to 0.84 MB (-68%), about 8% of that database. The synthetic tree's signatures are nearly the name again (`interface LoadUser0Options`), so its saving understates what the column adds to real indexes and says nothing about what it adds to recall.

## Other candidates, looked at and not proposed

- `idx_symbols_snapshot` (29.7 MB, fifth largest): it serves the two `NOT EXISTS (… y.snapshot_id = s.id)` checks of snapshot pruning (`index_store.rs:679`, `maintenance.rs:55`). Without it each check scans the symbols table. Keep.
- `symbols.content_hash` is 64 characters of hex text per symbol (about 38 MB of row content); storing 32 raw bytes would save about 19 MB (3.5%) and touch every reader. Not worth it.
- `file_terms.body` holds 25.6 MB of text feeding `file_terms_fts`; its value for recall is untested here.

## Recommendation

No change now. The only candidate that moves the size noticeably is dropping `signature` from the symbol full-text index (-11.5% on this tree). It cannot be opt-in without a configuration-dependent schema, it changes bm25 ranking, and its effect on recall in real repositories is unmeasured: it would need a variant build, `eval-at-parent.py` on the public datasets with paired comparison, and the frozen sets (ADR 0033) before any adoption. The database size matters mainly through the pre-migration backup (one database-sized copy per migration) and disk use, neither of which has been reported as a problem. Revisit if backup time or size does become one.

## Not measured

Real repositories at 100,000 files; recall effects; the effect of the `signature` column on search results; `VACUUM`/`auto_vacuum` behaviour; Windows and Linux file sizes.
