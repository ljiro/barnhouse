# 40e — Leaner terse MCP text

Agent: **Sonnet**. Size M. No migration. After 40a and 40d (same files).
Read [README](README.md) first.

**Only the terse text changes** (clients with `structuredContent`,
protocol 2025-06-18+). `structuredContent` and the JSON text of older
clients stay byte-for-byte as today. Test both eras for every item.

## Decision rule (write it in the report before measuring)

Each item ships if `scripts/mcp-result-sizes.py` shows fewer characters for
its call kind and no existing test needed a semantic (not textual) change.
Report chars and `o200k_base` tokens before/after per call.

## Items (one commit each)

1. **Trace/impact grouped by the shared endpoint.**
   `crates/barnhouse-mcp/src/terse.rs`: each edge is
   `format!("{} -> {} {} d{}", node(&step["from"]), node(&step["to"]), relationship, depth)`;
   for impact/incoming traces every depth-1 line repeats the same `to`.
   Group consecutive steps that share `(to, relationship, depth)` (or
   `(from, …)` for outgoing — pick the side with fewer distinct nodes):
   ```
   hono:src/router.ts <- IMPORTS d1:
     hono:src/hono-base.ts L3
     hono:src/preset/quick.ts L1 (inferred)
   ```
   `trim_trace` measures this text, so more steps may fit under
   `max_tokens`: say so. Update `trace_steps_as_lines` (test).
2. **Memory search: short ids.** Same file, memory search projection:
   `"- {} ({}) [{}]: {}{sources}"` prints the full 36-char UUID. Print the
   last 8 characters (memory lookups accept the last 6+ and fail on
   ambiguity: `crates/barnhouse-application/src/memory.rs`). Hooks and
   packets already print short ids.
3. **Search: qualified name once.** Search lines are `"{at}{lines} {summary}{marks}"`
   where `at` ends in `#Qualified.name` and the summary (from
   `crates/barnhouse-knowledge/src/native.rs`, `"{kind} {qualified_name} — {signature}"`)
   repeats it. When the ref ends with `#{q}` and the summary starts with
   `{kind} {q}`, print `{ref}{lines} {kind} — {signature}`.
4. **File hits: no redundant summary.** File search summaries are
   `"{language} file ({status})"`. In terse text omit it when status is
   `indexed`; keep it otherwise (`unsupported`, parse errors…).
5. **Trace limit hint into the footer.** The ~120-char hint when a trace
   reaches its step limit (grep `limit` hint in `terse.rs`): fold into the
   footer, e.g. ``steps: 20 (limit; raise `limit` ≤200, lower `depth` or narrow the target)``.
   Keep the facts it states (what to change, the maximum).
6. **Task tools get a terse projection.** `crates/barnhouse-mcp/src/tools.rs`:
   `barnhouse_task_get` and `barnhouse_task_list` use `Output::data`
   (full JSON for every client). `TaskDetail` holds up to 20 sessions (3
   UUIDs + 3 timestamps each) and 100 file changes (each repeating
   `task_id`). Add terse text: task header (short id, title, status),
   checkpoints with next steps, files grouped by directory (reuse
   `grouped_files` from `crates/barnhouse-application/src/edit_context.rs`
   if public, else a small local helper), sessions as `n sessions, last
   <date>`. Follow how other tools return terse + structured output
   (grep `Output::terse` in `tools.rs`).

## Measuring

`scripts/mcp-result-sizes.py BARNHOUSE WORKSPACE CALLS.json`. Write
`CALLS.json` covering: trace incoming + outgoing, impact, search (symbols),
search (files), memory search, task get, task list, status. Use a hono clone
(`scripts/benchmark.sh` pins it) for code calls. For memories and tasks,
seed a workspace with a small script in the scratchpad (CLI: `barnhouse
memory propose …`, `barnhouse task start …`, `barnhouse task checkpoint …`,
a few hook-reported edits); commit the seeding script under `scripts/` if it
is reusable and the calls file and raw JSON under
`docs/performance/results/`. Run old and new binaries on the same workspace.

## Check

Gate (README). CHANGELOG: "Terse MCP text is shorter (…)".
