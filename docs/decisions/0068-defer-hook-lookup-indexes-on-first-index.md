# ADR 0068: Build the after-edit hook's lookup indexes after a first index

- Status: implemented (0.2.0, unreleased); no migration
- Date: 2026-12-18
- Phase: 41 (task 41f)

## Problem

Migration 0021 (Phase 40j) added `idx_symbol_calls_callee` and a stored `specifier_stem` with the partial index `idx_file_imports_stem`, for the
after-edit hook's lookups. They made the cold index at 100,000 files 15–24% slower (19.2 → 23.8 s): every inserted call and relative import
also maintains an index entry.

## Options measured (`docs/performance/phase41f-cold-index-2026-12-18.md`)

At 100,000 files, two runs per arm, nothing else running, rule written before measuring:

| Option | `cold_index_s` | `hooks.after_edit` | Other metrics |
|---|---|---|---|
| 1 keep | 23.63 s | 144.2 ms | baseline |
| 2 build the two indexes after a first index | **19.38 s (−18%)** | 144.25 ms (noise) | noise |
| 3 drop the callee index (migration 0023) | 20.51 s (−13%) | **153.5 ms (+6.4%)** | noise; database −1.4% |
| 4 narrower callee index | not built (dominated) | | |

## Decision

Adopt **option 2**. `IndexStore::begin_bulk_load` (called with the repository's index lock held, before the run) drops both indexes when
`files`, `symbol_calls` and `file_imports` are all empty and returns `true`; `end_bulk_load` recreates them (`CREATE INDEX IF NOT EXISTS`, the
same definitions as migration 0021, checked by a test) after the run, whatever its outcome. On a populated database `begin_bulk_load` only
ensures the indexes exist, which heals a run that died in between. No migration, no schema change, no default change; results are identical
because the indexes only speed lookups up.

Option 3 is rejected: it saves 3.1 s once per workspace but makes every after-edit hook about 9 ms (6%) slower at 100,000 files, and
option 2 saves more (4.25 s) with no per-edit cost.

## Consequences

- The first index of a new workspace is about 18% faster at 100,000 files (back to the 0.1.0 level). Later repositories' first index,
  `--full-rebuild`, and upgraded workspaces still pay index maintenance.
- Hooks or queries from other processes during that first load run without the indexes (correct, slower).
- Rebuilding adds `CREATE INDEX` time at the end of the run (included in the measured time).

## The cold-index memory increase (not caused by this)

The 41l report's +8.8 MB peak RSS at 100,000 files comes from the set of tracked paths built for freshness verification (`verifiable()`), not
from the indexes: with it switched off in an experiment build, RSS is 30.65 MB, equal to 0.1.0's 30.62 MB. It is accepted for now; a compact
representation needs a design note because it touches freshness.
