# 40h — Python, Go and busy-workspace benchmark workloads

Agent: **Sonnet**. Size S–M. Scripts and docs only (no Rust). Read
[README](README.md) first.

## Why

`scripts/scale-benchmark.py` builds synthetic **TypeScript** trees with an
**empty activity table**. It cannot see:

- 40i: Python absolute-import resolution is O(imports × files) on every
  after-edit hook for a `.py` file (whole-graph path; `import_needles`
  returns `None` for Python and Go);
- 40j: activity pruning cost in a workspace with ~50,000 activity rows.

## Task

1. **Real-repository runs.** The script has `--repo PATH` ("also measure a
   local clone"). Pick one public Python repository and one Go repository
   with roughly 2,000–10,000 source files each (larger than the pinned
   flask/httpx/gin clones, which are too small to show O(imports × files));
   say why you chose them, and pin the commit in the report and in the
   script's docstring. Clone into the
   scratchpad (`git clone --filter=blob:none`, then `git checkout <sha>`).
   Run the current `main` release binary:
   ```sh
   cargo build --release   # in your worktree, own CARGO_TARGET_DIR
   caffeinate -is python3 -I scripts/scale-benchmark.py --barnhouse BIN \
     --out $SCRATCH/out/py.json --sizes 10000 --repo $SCRATCH/clones/<py-repo>
   ```
   Check the after-edit hook in that run edits a `.py`/`.go` file (read
   the script: it may only edit `.ts` files; if so, add an option to pick
   the edited file by extension).
2. **Seeded activity.** Add `--activity-rows N` (default 0) that fills the
   workspace's activity table before the hook samples (insert through the
   CLI or hook commands if possible; if only SQL is practical, write rows
   in the same shape the store writes — read
   `crates/barnhouse-database/src/agent_store.rs`). Run once with 50,000.
3. Do not change existing metrics or their names (earlier reports compare
   against them). New metrics get new names.
4. Write `docs/performance/phase40h-workloads-<date>.md`: machine, commits,
   commands, tables (p50/p95 per metric), and the raw JSON under
   `docs/performance/results/`. This is the baseline 40i–40m compare to.

## Rules

Idle machine, `caffeinate -is`, two runs. `scale-benchmark.py` calls
`main()` unguarded at import time (to reuse helpers, exec the source
without its last line). No Rust changes.
