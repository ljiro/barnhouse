# Phase 40h: Python, Go and busy-workspace benchmark workloads (2026-12-14)

**Baseline pending.** The script changes are in; the timed runs have not been taken. They need an idle machine, so they are left to the orchestrator. Nothing below is a measurement yet.

## What changed in `scripts/scale-benchmark.py`

New options (existing metrics and names are unchanged):

- `--edit-ext EXT` (`.py`, `.go`, ...): queries, dirty files and hook samples use only tracked source files ending in EXT. Without it, files are sampled from all source extensions, which on a mixed repository can leave the after-edit hook on the wrong language. New result fields: `edit_ext` (top level), `edit_extension`, `edit_candidates` (per scenario).
- `--activity-rows N` (default 0): after the index and before the hooks, inserts N rows into `activity` through SQLite, in the shape of migration 0008 (recent timestamps, so only the 50,000-entry cap prunes). New fields: `activity_rows` (top level), `activity_rows_seeded`, `activity_seed_s`, `activity_rows_before`, `activity_rows_after`.

## Pinned repositories

| Language | Repository | Commit | Tracked files of that language |
|---|---|---|---|
| Python | django/django | `56b3b1bf02099ec86c6a4ef7ed17dd674689cedd` | 2,943 `.py` |
| Go | hashicorp/terraform | `ff79b3b490ca06ec4acc0003212f46a0e89c9008` | 2,095 `.go` |

Why these: both are in the 2,000–10,000 file range the brief asks for (larger than flask/httpx/gin), single-language enough that `--edit-ext` picks a real Python/Go file, and import-heavy (Django has many absolute `django.*` imports; Terraform has many in-module package imports), which is what 40i's O(imports × files) resolution depends on.

Clones: `git clone --filter=blob:none URL DIR && git -C DIR checkout <sha>`, under `<scratchpad>/clones`.

## Commands (run on an idle machine, twice each)

```sh
S=/private/tmp/claude-501/-Users-liammorales-Projects-barnhouse/5c5ee6fd-4ae5-47f1-86c0-faa1fa09985c/scratchpad
BIN=$S/target-40h/release/barnhouse   # or a fresh release build of main
caffeinate -is python3 -I -B scripts/scale-benchmark.py --barnhouse $BIN --sizes "" \
  --repo $S/clones/django --edit-ext .py --out $S/out/py-run1.json
caffeinate -is python3 -I -B scripts/scale-benchmark.py --barnhouse $BIN --sizes "" \
  --repo $S/clones/terraform --edit-ext .go --out $S/out/go-run1.json
caffeinate -is python3 -I -B scripts/scale-benchmark.py --barnhouse $BIN --sizes 10000 \
  --activity-rows 50000 --out $S/out/activity-run1.json
```

Repeat as run2, then copy the JSON to `docs/performance/results/` and fill in the tables.

## Results

Baseline pending (machine, commit, p50/p95 tables for index, queries, hooks, rss, after_commit).

## Smoke tests (not timed, not a baseline)

`--sizes 1000 --samples 3 --activity-rows 2000`: 2,000 rows seeded in 0.03 s, 2,010 after the run (hooks do write activity). `--repo terraform --edit-ext .go --samples 3`: 2,095 candidates, after-edit hook edited `.go` files. The 50,000-row cap path (pruning on every hook) was not exercised by the smoke run.
