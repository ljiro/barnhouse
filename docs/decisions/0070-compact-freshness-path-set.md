# ADR 0070: A compact path set for the freshness check of a full index

- Status: implemented (0.2.0, unreleased); no migration, no semantic change
- Date: 2026-12-18
- Phase: 41 (task 41f-mem)

## Problem

A full index (ADR 0066) asks Git for every tracked path and keeps them in a `HashSet<String>` (`Verifiable::paths`) for the whole run: a file whose
path is in the set, and whose mtime is old enough, is marked verified. At 100,000 files the set is about 8.8 MB, and it is the whole of the
cold-index memory increase over 0.1.0 (cold RSS 30.6 → 39.5 MB; with the set switched off in an experiment, 30.65 MB;
`docs/performance/phase41f-cold-index-2026-12-18.md`). The only operation on the set is `contains(&str)`, from the worker threads, read-only.

## Options

| Option | Memory | Freshness result |
|---|---|---|
| (a) One string of all paths, sorted, plus an offsets array; binary search | paths' bytes + 4 bytes per path (about half the hash set) | identical: exact comparison |
| (b) No set: check each file against the caller's sorted list or a query | smallest | identical, but the walk would have to hold or re-ask Git for the list anyway; a per-file query is O(files) Git or SQL calls; rejected |
| (c) A set of 64-bit hashes | about 8 bytes per path | **not identical**: a collision would verify a file Git did not vouch for (the unsafe side); only acceptable if collisions could only fail safe, and they cannot |

## Decision

Option (a): `barnhouse_indexer::PathSet`. `PathSet::build(paths, excluded)` sorts and de-duplicates the tracked paths, drops those `excluded`
returns true for (the files `git status` reports and those a conversion attribute reaches, which `verifiable()` used to `remove` one by one), and
stores them in one pre-sized `String` with `u32` end offsets; `contains` is a binary search with exact `str` comparison. If the path text would not
fit `u32` offsets (4 GiB), `build` returns `None` and `verifiable()` verifies nothing, the safe side.

The result of `contains` is that of the old `HashSet<String>` for every input, because both compare whole strings byte for byte. A differential test
(`path_set::tests::matches_a_hash_set_on_random_paths`) builds the old set and the new one from random path sets with duplicates, unicode (accents,
combining marks, CJK, emoji, the highest code points) and paths sharing long prefixes, hides random paths, and compares `contains` for every
member, every hidden path, every prefix, every extension (`x`, `/`, NUL) of each, and random probes.

## The first version was worse, and why

Building the set from `tracked_paths()`'s `Vec<String>` made cold RSS **higher** (41.2 MB vs 39.4 MB): the 100,000 short-lived `String`s leave freed
small blocks the rest of the run cannot reuse. So the set is built by streaming: a new defaulted port method
`GitInspector::for_each_tracked_path(root, flagged, &mut dyn FnMut(&str))` (same paths as `tracked_paths`; `GitCli` overrides it to walk the
`ls-files` output without a `String` per path; other implementations keep the default). `PathSetBuilder::push` appends in Git's byte order and
`finish` sorts and de-duplicates only if a path arrived out of order or twice, so the result never depends on Git's order.

## Measured (`scripts/scale-benchmark.py`, 100,000 files, `/usr/bin/time -l`, before/after/after/before)

| Build | cold RSS | no-op index RSS |
|---|---|---|
| main (`HashSet`) | 39.39, 39.29 MB | 60.9, 61.0 MB |
| this change | **35.27, 35.44 MB** | 54.4, 54.3 MB |
| v0.1.0 (earlier report) | 30.6 MB | |

About 4 MB (10%) less than main; 4.7 MB more than v0.1.0 remains (the path text itself, about 4 MB). Times were not compared (other builds were running).

## Consequences

- Cost per lookup rises from a hash and one comparison to about 17 string comparisons at 100,000 paths, in worker threads that are parsing or
  hashing files; the cold index time did not visibly change (19.0 to 19.6 s in both arms), but it was not measured under quiet conditions.
- `Verifiable::paths` changes type (`HashSet<String>` to `PathSet`).
- A real-Git test checks that `for_each_tracked_path` passes exactly what `tracked_paths` returns (unicode, similar prefixes, an `assume-unchanged` file) and that Git's order is byte order.
