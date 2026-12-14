# 40a — Name MCP tools in agent-facing text

Agent: **Haiku**. Size S. No migration. Read [README](README.md) first.

## Why

Agents that reach Barnhouse only through MCP (the Phase 27 pilot blocked the
CLI) are told to run CLI commands they cannot run, while the matching MCP
tool is already loaded. `crates/barnhouse-context/src/recovery.rs` already
does it right: "(`barnhouse task checkpoint` or the barnhouse_task_checkpoint
tool)". Copy that pattern.

## Where (grep for the quoted text)

| File | Text today | Becomes (suggested) |
|---|---|---|
| `crates/barnhouse-application/src/edit_context.rs` | `` `barnhouse impact {file}` lists them `` | `` barnhouse_trace (direction impact) on {file} lists them `` |
| same file | `"\n… more dependents exist (barnhouse impact {file})"` | `"\n… more dependents exist (barnhouse_trace impact {file})"` |
| same file | `&format!("barnhouse impact {file}")` (in `render_after_edit`) and `&format!("barnhouse context file {file}")` (in `render_before_edit`) | both are the `more_hint` argument of `fn fit(header, lines, max, more_hint)`, shown when lines are cut: `barnhouse_trace impact {file}` and `barnhouse_file_context {file}` |
| `crates/barnhouse-context/src/render.rs` | ``"- `barnhouse context explain` (or `expand`) with the packet id below lists all of them"`` | ``"- barnhouse_context_explain (CLI: `barnhouse context explain`) with the packet id below lists all of them"`` — must stay a **constant** string |
| `crates/barnhouse-application/src/agent.rs` | ``"no task is focused; give a task id or start one with `barnhouse task start`"`` | `"no task is focused; give a task id or start one (barnhouse_task_update with start, CLI: `barnhouse task start`)"` |
| `crates/barnhouse-application/src/changes.rs` | ``"{path}: dependents were cut at the limit; use `barnhouse impact` for all"`` | name `barnhouse_trace` too |
| `crates/barnhouse-mcp/src/tools.rs` | `"… Only the user re-indexes (`barnhouse index`)."` (barnhouse_status description) | keep meaning, see "stale wording" |

**Stale wording** — grep `run \`barnhouse index\`` in
`crates/barnhouse-application/src/{knowledge.rs,context.rs,map.rs}`. Use
one phrasing everywhere, e.g.
`"<repo> is stale: results may miss recent edits; the user can run `barnhouse index`"`.
It must say the results are still usable and that the agent should not
run the command itself.

## Steps

1. `grep -rn "barnhouse impact\|barnhouse context explain\|barnhouse context file\|barnhouse task start\|barnhouse index" crates/ --include=*.rs`
   and list every agent-visible occurrence (skip CLI `--help` text and
   tests). Put the list in your report.
2. Change the strings. Keep each on one line; keep `{file}` through the same
   escaping as now.
3. Update the tests that assert the old text (e.g.
   `edit_context_tests.rs` asserts `"barnhouse impact backend:src/mods/m12.ts"`).
4. Add one test in `crates/barnhouse-mcp/src/tests.rs` that calls
   `barnhouse_file_context` on a file with more dependents than the cap and
   asserts the text names `barnhouse_trace`.
5. CHANGELOG (Unreleased): "Hook and packet hints name the MCP tools".

## Check

- Gate (README). Hooks touched: concurrency test 3×.
- `scripts/edit-context-benchmark.py` before and after: co-change recall
  identical; report the median after-edit chars change (expected a few
  chars longer or shorter, not more).
- Packet text above the footer still byte-identical across two compiles
  (existing test `context_tests.rs`; run it).

## Not in scope

Shortening hook text (40f), packet layout (40g), server instructions
(needs a decision).
