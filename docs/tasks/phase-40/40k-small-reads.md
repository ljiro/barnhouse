# 40k — Flag-cache key once; unordered baseline reads

Agent: **Haiku**. Size S. No migration. Read [README](README.md) first.
Two independent commits.

## 1. Hash `.git/index` once per process

- `crates/barnhouse-repositories/src/flag_cache.rs`: `Key::new` reads the
  `.git` directory and computes blake3 of the whole `.git/index` (~10 MB at
  100,000 files). It is called separately from `tracked_attribute_files`
  and `tracked_paths` in `crates/barnhouse-repositories/src/lib.rs`, and
  `store()` hashes again. A pre-query sync therefore hashes 2× on a hit,
  ~4× on a miss.
- Memoise the key per repository root inside the `GitCli` value for the
  life of the process (`OnceLock`/`Mutex<HashMap<PathBuf, Key>>`, following
  how `reusing_status`/`sharing_status` memoise `git status` in `lib.rs`).
  **Keep** the re-hash in `store()`: it is the safety check that the index
  did not change while Git ran.
- Test: a counter (test-only) shows one hash for two lookups in one
  process; existing flag-cache tests still pass.

## 2. Baseline reads without sort and de-duplication

- `crates/barnhouse-database/src/index_store.rs`: the baseline read
  de-duplicates with `seen.insert(path.clone())` (clones every path), and
  `current_versions` uses `ORDER BY f.path`. Callers that only build hash
  maps or sets: `crates/barnhouse-indexer/src/inplace.rs` (baseline load),
  `crates/barnhouse-application/src/index.rs` (two sites: grep
  `current_versions`).
- Add unordered variants (no `ORDER BY`, no `seen` set) and use them only
  at those callers. Before removing the de-duplication, confirm with a
  query or test that a snapshot cannot hold two versions of one path (the
  consistency checks claim it); if unsure, keep de-duplication but without
  cloning (`HashSet<&str>` over the rows).

## Measure

`scripts/scale-benchmark.py --sizes 10000,100000`, old/new/new/old, idle
machine. Expected effect is small (estimate: a few ms per hook at 100k for
item 1, 10–20 ms on no-op index for item 2): report it even if it is
inside the noise, and say so.

## Check

Gate (README) + concurrency test 3×.
