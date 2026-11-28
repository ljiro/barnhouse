# ADR 0005: Index storage, change detection and extraction confidence

- Status: accepted
- Date: 2026-11-28

## Context

Spec §5–§6 require snapshot-scoped records, incremental indexing that skips
unchanged files, resumable and cancellable jobs, atomic snapshot replacement,
and honest confidence for extracted relationships.

## Decision

**Content-addressed file versions.** A `files` row is unique per
(repository, path, BLAKE3 hash, parser version); symbols, imports and exports
hang off that row. `snapshot_files` lists the versions in each snapshot.
Unchanged files therefore keep their rows and symbols across snapshots instead
of being copied, and rows written by an interrupted or cancelled run are
reused by the next run (resumability without checkpoint files).

**Atomic switch.** Readers use `repositories.current_snapshot_id`. A snapshot
becomes current in one transaction, after consistency checks (file count
matches the run, one version per path, no foreign rows). Failed or cancelled
runs never touch it. The previous complete snapshot is retained; older
memberships and unreferenced file versions are pruned on completion.

**Change detection.** A file is re-read only if its size or mtime differs from
the baseline, or its mtime is within 2 s of the run start (a same-tick write
could otherwise be missed). A re-read file is re-parsed only if its hash or
`PARSER_VERSION` changed. `--full` bypasses the baseline. Watcher events
(future daemon) will be hints only; every run reconciles against the
filesystem.

**Extraction confidence.** Extraction is syntactic and file-local. Imports
and exports record what the source text says (`extraction_method =
syntactic`, confidence 1.0 for the text, not for runtime behaviour). HTTP
endpoints are detected by a `receiver.method('/path', ...)` pattern and stored
as `heuristic` with confidence 0.6. No call graph is claimed.

**Concurrency.** Discovery, `max_parallel_parsers` workers and a single writer
communicate over bounded channels; each worker holds at most one file. The
writer batches up to 256 entries per transaction. One index run per
repository at a time (advisory lock).

## Consequences

- Re-indexing an unchanged repository costs a directory walk and `stat` calls.
- Renames are a delete plus an add (re-parsed; cheap at target scale).
- The baseline map is held in memory (one entry per file), which is
  acceptable for the target of 5–20 repositories; revisit with benchmarks.
