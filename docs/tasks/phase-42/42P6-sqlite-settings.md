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

## Architect ruling on the gate trip (2026-12-21)

**Decision.** The four REJECT verdicts stand, and 42P6 closes as **measured, no change**. Do not re-run anything and do not run CN. Remove
the knob (delete branch `phase-42-42P6`, commit `243d565`; nothing merged). The five Django rows that failed the gate (no-op index,
search and context compile, clean and dirty) are **invalid and diagnostic only**. No verdict uses them.

**Why the verdicts stand despite the gate.** Protocol item 6 makes a run with a tripped gate invalid as evidence *for* a change. Here
every verdict is a rejection, and each one rests on a clause measured on a metric whose A0 spread is far below 20%:
- C4: cold index (100k) +2.7% against the required 8% (A0 spread 9.9%; the gain is inside the default arm's noise). This is not near
  the threshold: 1.5× short of 8% would be ≥ 5.3%.
- C8: cold RSS +82%. C16: cold RSS +147% and no-op RSS +34%. The limit is 10%. RSS spreads are 0.2–0.7%, and RSS grows monotonically
  with cache size (39 → 64 → 87 MB), so the cache knob did take effect.
- N: after-edit p50 −0.5% at 100k (A0 spread 0.2%) and +0.4% on Django (A0 spread 0.4%), against the required +5%. Not near the
  threshold (that would be ≥ 3.3%). Unit test `tuning_set_is_applied_to_read_write_only` in `243d565` reads back `synchronous = 1`
  (NORMAL), so the null result is not a knob that failed to apply.

The invalid rows feed only the "nothing else worse" clauses. Those clauses can only add a failure, never remove one, so no value in the
invalid rows can turn a REJECT into an adopt. The NEAR flags (C4 cold RSS 12.5%; C8 no-op RSS 14.4% and cold index 10.4%) do not
decide any verdict, because each of those arms fails another clause by a wide margin.

**CN is not needed.** Adopting CN means adopting its cache size. The cold-index pick (C16) fails both RSS clauses by 3–15×. The only cache
inside the no-op RSS limit (C4) fails cold index and cold RSS. N leaves RSS unchanged (−0.1% / −1.7%) and does not speed up the hook. So
no CN arm can meet the cache rule. This is an inference from deterministic RSS data, not a CN measurement; record it that way.

**Report corrections** (`docs/performance/phase42p6-sqlite-settings-2026-12-21.md`; the N column used only r1 and r2; `r3-N-100k.json` and
`analysis.md` have r3). None of them changes a verdict.
- 100k table header: `N r1, r2 (mean)` → `N r1, r2, r3 (mean)`. Cells: cold index `21.10, 20.16, 21.33 (20.86)`; cold RSS
  `35.21, 35.13, 33.05 (34.46)`; no-op RSS `54.41, 54.44, 54.46 (54.44)`; after-edit `143.3, 145.8, 144.5 (144.5)`; search
  `88.1, 89.6, 89.0 (88.9)`; context compile `279.1, 282.6, 281.1 (280.9)`.
- Django table, N means: cold index 1.80; cold RSS 52.53; after-edit 110.9; no-op 0.280; search 128.9; context compile 215.0.
- Arithmetic row N: cold index `100k +2.2%, Django +0.4%` (was +3.3% / −0.7%); cold RSS `−1.7%` (was +0.3%). The after-edit figures
  (−0.5% / +0.4%) and no-op RSS (−0.1%) were already right.
- Status line: replace it with "Closed: measured, no change (architect ruling 2026-12-21). Django query and no-op rows are invalid
  (gate tripped) and diagnostic only."
- Line 16 ("Not confirmed"): add "Unit test `tuning_set_is_applied_to_read_write_only` (knob commit `243d565`) reads the PRAGMAs back.
  The cache arms' RSS also scales with size."
- Sign conventions: the report uses improvement = (A0 − arm)/A0. `analysis.md` prints the hook change as (arm − A0)/A0 ("100k +0.5%").
  Both describe the same 0.5% slowdown; add one line saying so.

**Uncertain or unmeasured:** CN; cache sizes between 2 and 4 MiB (C4 already exceeds cold RSS +10%, so smaller sizes would gain less
than C4's 2.7%); the durability of NORMAL (moot); Django query latency under these knobs (invalid here).
