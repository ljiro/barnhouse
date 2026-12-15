# 41d — Narrow import graphs for Python and Go edits

> **Premise false (2026-12-15), do not start.** `specifier_stem` (migration 0021) is NULL for every absolute Python specifier and every Go
> import path, so no store query can fetch the importers of a Python or Go file by specifier; `resolve_go` also needs `go.mod` module paths that
> `current_symbols_named` cannot find without already knowing them, and both resolvers need the whole path set. A rewrite needs a design note and
> new read-only `SearchStore` methods (`barnhouse-domain/src/ports.rs`, `barnhouse-database/src/search_store.rs`): importer files by specifier or
> binding, and `go.mod` module symbols. Design points from the agent's report: select importer files, then read all their rows
> (`drop_replaced_rows` keys on `(path, line)`); the Python needle is the last segment of `python_module(F)`; `from . import c` never creates an
> edge to `c.py` and the narrow path must reproduce that; narrow only when every path is in one language family. Whether `build_graph` is worth
> narrowing at all is unmeasured (41e-style profile first).


Agent: **Sonnet**. Size M. No migration. Read [README](README.md) first.

## Why (measured 2026-12-14)

After Phase 40 the after-edit hook is still much slower on real Python and Go repositories than on a larger TypeScript tree:

| Workload | Files | after-edit p50 |
|---|---|---|
| Synthetic TypeScript | 10,000 | 47 ms |
| Django (`.py` edits) | 2,943 | 434 ms |
| Terraform (`.go` edits) | 2,095 | 178 ms |

Source: `docs/performance/phase40-results-2026-12-14.md`.

Cause found by reading the code; the share of hook time is not measured yet:
- `import_needles` (`crates/barnhouse-knowledge/src/native/graph.rs`) returns `None` for any Python or Go path:
  `if is_python(path) || is_go(path) || stem.is_empty() { return None; }`
- So `narrow` and `narrow_trace_graph` (`native/traverse.rs`) build the **whole** import graph of the repository for every edit of a `.py` or `.go` file.
- TypeScript edits look up only the import rows that can name the edited file.

## Step 1 — measure first (decision rule before running)

Confirm the share before changing anything:
- Time `barnhouse impact <repo>:<file.py>` on Django and `<file.go>` on Terraform with `BARNHOUSE_DIAG_FILE`/`BARNHOUSE_DIAG_MIN_MS=0`, or with a
  test that calls the native backend's narrow path. Report the time spent in `build_graph`.
- If it is under half of the hook time, stop and report: the brief's premise is wrong.

## Step 2 — narrow needles for Python and Go

- **Python:** a file `a/b/c.py` (or `a/b/c/__init__.py`) can be imported as module `a.b.c`, with any dotted suffix the resolver accepts. Read
  `resolve_python` and `PythonSuffixes` in `resolve.rs`. It can also be imported relatively (`.c`, `..b.c`, `from . import c`).
  - The needles are the module's last segment, and its parent package name for `from pkg import c`.
  - Import rows whose specifier contains a needle are a **superset** of the rows that can resolve to the file. **Write down why**, as 40j did for
    TypeScript stems, including counter-examples you checked (e.g. `from . import *`, star imports, namespace packages).
- **Go:** a file belongs to its directory's package. Importers name the package by module path plus directory (`go.mod` module prefix).
  - The needle is the directory's import path, or its last path segment as a superset.
  - Same-package calls do not import, and they are handled by the call index, not imports. Check that narrowing does not drop them.
- Resolve only the candidate rows, with the same resolver as the whole graph.

## Correctness bar

- Narrow and whole-graph results must be **identical** for every edited file in the Python and Go test fixtures.
- Also for a generated set of 200 random files of the Django and Terraform clones, compared through the same API both ways. Keep the old path as
  the oracle in the tests.
- `eval-at-parent.py` on `public-py.json` and `public-go.json` at 8,000 tokens, old versus new binary: every case field identical.
- `scripts/edit-context-benchmark.py`: co-change recall identical.

## Check

Gate (README) and the concurrency test 3×. The timed run (Django and Terraform `--repo` workloads, order before, after, after, before) happens
in an exclusive slot run by the orchestrator, or by this agent if nothing else is building.
