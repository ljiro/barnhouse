# Performance

No benchmarks have been run yet, and no performance claims are made.

## Memory and throughput controls in place (indexing)

- Bounded worker pool (`indexing.max_parallel_parsers`) and bounded channels.
- At most one file's bytes per worker; files above `indexing.max_file_size_bytes`
  are stream-hashed, never loaded or parsed.
- Syntax trees are dropped immediately after extraction; source text is not stored.
- Unchanged files (same size and mtime, outside a 2 s racy window) are not read.
- Writes are batched (256 entries per transaction) with prepared statements.

## Known memory cost

The change-detection baseline holds one small record per file of the
repository being indexed.

## Retrieval evaluation

`barnhouse eval <dataset.json>` measures packet quality against a grep-style
baseline on your own labeled tasks (see docs/api/cli.md). No dataset results
are published yet; results describe the dataset and machine they were run on.

## To do

Reproducible small/medium/large fixtures and measurements of peak RSS,
files/s, symbols/s, index duration and incremental cost (spec §11), compared
with a ripgrep baseline.
