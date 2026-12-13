# ADR 0062: A full walk changes the current file list in place

- Status: implemented (default); no migration
- Date: 2026-12-13
- Phase: 39 (39f)

## Context

A full run (`index`, and the pre-query sync when HEAD moved) writes one row
per file into a new file list, then deletes the previous list. At 100,000
files, with nothing changed, that is the no-op index (1.1 s) and the first
search after a commit (974 to 1,028 ms against 145 to 167 ms for the second).
A profile of a full walk after a commit (100,000 files, one build with
timers, not kept) split about 830 ms as: baseline load 43 ms; walk plus
writing 100,000 list rows 502 ms; completion checks 43 ms; full-text row sync
118 ms; deleting the old list 71 ms; deleting unreferenced file versions
19 ms; commit and WAL 40 ms. ADR 0055 already lets a targeted refresh change
the list in place and journal the difference; walks did not use it.

## Decision

1. Before a full run starts, `index_repository` tries an **in-place walk**
   (`barnhouse-indexer/src/inplace.rs`). It loads the current list, walks the
   tree with the discovery rules and the size/mtime reuse test of a full run,
   and reads only the files that differ (new, changed, racy mtimes).
2. What differs, with the files now gone, goes to the new store method
   `IndexStore::refresh_walk`: one write transaction, the code of ADR 0055's
   refresh (list changed in place, journal in `snapshot_changes`, search rows
   of the changed files only, previous state rebuilt from the journal). The
   one difference: the new snapshot may describe another commit than the base
   (the files are read from the working tree, as a full run reads them).
3. **Verified flags.** A refresh never marks files verified; a full run does.
   So that the set of unverified files does not grow with every edit, the walk
   writes a verified entry again for each unchanged file that is unverified
   and that Git now vouches for (`Verifiable`, same racy-mtime rule).
4. **When a full run follows instead:** no complete current snapshot, parser
   version changed, `full_rebuild`, more than `IndexOptions::in_place_max_changed`
   (2,000) files to read (what was read is dropped; memory is bounded), or the
   refresh was refused (another process moved the current snapshot first: the
   transaction wrote nothing).
5. **Cancelling.** The single progress report comes before the write, so a
   caller that cancels on progress stops it; the current snapshot stays.
6. No migration: no schema or stored-data change.

## Consequences

- Measured at 100,000 files ([report](../performance/phase39f-in-place-walk-2026-12-13.md)):
  first search after a commit 1,028 to 477 ms; no-op index 1.10 to 0.62 s,
  its peak memory 87 to 68 MB; database 594 to 571 MB. At 10,000: 128 to 83
  ms and 0.137 to 0.095 s. After-edit hook, second search, queries, cold
  index unchanged within the spread between runs.
- Retrieval is unchanged: before and after builds, and incremental against
  fresh indexes, score identically on `public-ts` at 8,000 tokens (60 tasks, all
  six metrics, p = 1.0; 18 of 18 fresh-index checks the same).
- An interrupted full run no longer helps the next one when that one walks in
  place: it starts from the current list, so up to 2,000 files are read
  again (hash-equal files are reused, not parsed again). A full run (above the
  limit, or parser change) still resumes from the interrupted work.

## Not measured

Walks that read between 2 and 2,000 files (the benchmark changes one file);
how many of the evaluation's checkouts walked in place rather than fell back;
the 2,000 limit is a memory bound, not a tuned break-even.
