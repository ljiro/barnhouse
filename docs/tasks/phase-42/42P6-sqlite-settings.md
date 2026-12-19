# 42P6 — SQLite settings sweep: page cache and `synchronous`

Models:
- **Sonnet** (`implementer`) adds a temporary measurement knob.
- **Haiku** (`clerk`) runs the sweep in the timing lane.

A default changes only with the **user's OK** and an ADR. Depends on 42P0. Read [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first.

## Why
Scout report 2026-12-19. `crates/barnhouse-database/src/store.rs` `open`:
- every connection sets `foreign_keys=ON` and `trusted_schema=OFF`;
- read-write connections also set `journal_mode=WAL` and `synchronous=FULL`;
- no connection sets `cache_size`, `mmap_size` or `temp_store`.

Two things were never measured:
- **The page cache between the default and 32 MiB.** 39g gave index connections a 32 MiB page cache: cold index −16..−19%, but no-op index
  RSS +13..65% and cold RSS +168..188%. It was dropped in 41c. Sizes in between (the default is about 2 MiB) were never tried.
- **`synchronous=NORMAL` in WAL mode.** `FULL` fsyncs the write-ahead log on every commit, so every hook that writes pays for it. `NORMAL`
  keeps the database consistent after a crash, but a power loss can drop the last transactions, for example a memory approved a moment before.

## Task (implementer)
1. Read two environment variables once in `open` and apply them to **read-write connections only**:
   - `BARNHOUSE_SQLITE_CACHE_KIB` (positive integer → `PRAGMA cache_size = -<KiB>`);
   - `BARNHOUSE_SQLITE_SYNCHRONOUS` (`FULL` | `NORMAL`).

   When unset, behaviour is exactly today's. A comment marks this as a temporary measurement knob, and it is not documented for users.
2. Tests:
   - unset: the PRAGMA values read back equal today's;
   - set: they are applied;
   - an invalid value is ignored, with a `tracing::warn!`.
3. **After the sweep the knob is removed in every case.** If a value is adopted, it becomes the code default in a separate commit.

## Sweep (clerk, timing lane: nothing else builds)
- **Arms:**
  - default;
  - cache 4, 8 and 16 MiB;
  - `synchronous=NORMAL` with the default cache;
  - the best cache size combined with `NORMAL`.
- **Workloads:**
  - `scripts/scale-benchmark.py --sizes 100000`: cold index, no-op index, after-edit hook, `search`, `context compile`, each with RSS;
  - Django after-edit hook (`--repo <django copy> --edit-ext .py`).
- 3 runs per arm (42P0's multi-run support). Record each binary's sha256 (one binary; the arms differ only in the environment).

## Decision rule (architect, written 2026-12-19, before measuring)
- **A cache size is adopted** only if all of these hold:
  - cold index improves by ≥ 8%;
  - no-op index RSS and cold RSS each grow by ≤ 10% (39g failed on memory);
  - nothing else gets worse beyond its spread plus 2%.
- **`synchronous=NORMAL` is adopted** only if all of these hold:
  - the after-edit hook p50 improves by ≥ 5% at 100,000 files or on Django;
  - nothing gets worse;
  - **the user accepts the durability trade-off** in an ADR, which the orchestrator assigns.
- **Near the threshold** (within 1.5×): escalate to the architect.
- Otherwise remove the knob, and record the numbers in `docs/performance/phase42p6-sqlite-settings-<date>.md`.

## Done when
The report is written, the knob is removed, any adopted default has its ADR and the user's OK, and the board row is `measured` or `done`.
