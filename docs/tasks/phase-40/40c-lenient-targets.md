# 40c — Paths and short names as trace targets

Agent: **Sonnet**. Size M. No migration. After 40b (same files). Read
[README](README.md) first.

## Why

The natural thing for an agent to pass to `barnhouse_trace` is a path it
just read (`src/auth.py` or `/Users/…/repo/src/auth.py`) or a bare function
name (`auth_flow`). Today both fail as "symbol `…` not found".

## Where

- `crates/barnhouse-application/src/knowledge.rs`:
  - `pub fn parse_target(raw: &str)` — a target without `:` becomes
    `NodeTarget::Symbol(head)` (`None => Ok((None, NodeTarget::Symbol(head.to_owned())))`).
  - `pub(crate) fn resolve_node(` — `0 => Err(AppError::NotFound(format!("symbol `{name}` not found")))`.
  - `fn ambiguous(` — already returns ranked candidates with exact ids; reuse it.
- `crates/barnhouse-application/src/agent.rs`: `pub(crate) fn locate(`
  maps an absolute path to (repository, relative path) and is callable from
  `knowledge.rs` (same crate); `barnhouse_file_context` already uses it.
- `crates/barnhouse-database/src/search_store.rs`: the symbol lookup
  `WHERE y.qualified_name = ?`. `symbols.name` has an index
  (`idx_symbols_name`, `migrations/0003_index.sql`).
- Seeds of `context_compile` go through the same parsing? Check
  (`context.rs`, grep `seeds`). If yes, they get the same behaviour.
- MCP schema description of `targets`: `crates/barnhouse-mcp/src/args.rs`.

## Rules

1. Absolute path → `locate`; outside every repository → `InvalidInput`
   naming the registered repository roots.
2. No `:` and the token contains `/` or ends in a known source extension
   (`.ts .tsx .js .jsx .mjs .cjs .py .go`) → file target. Repository: the only
   registered one; with several, look the path up in each current snapshot;
   exactly one hit → use it; several → `ambiguous` with `repo:path` ids;
   none → not found with "use `repo:path`".
3. Symbol with no `qualified_name` match → query by `name`; 1 hit → use it;
   several → `ambiguous` (ranked as today); none → "symbol `x` not found;
   try barnhouse_search without `exact`".
4. Existing `repo:path` and `repo:path#Symbol` forms behave exactly as today.

## Tests

Unit tests for `parse_target`/`resolve_node`: absolute path, relative path
in one-repo and two-repo workspaces, short name with 0/1/2 matches, and the
unchanged forms. One MCP test calling `barnhouse_trace` with an absolute
path.

## Check

Gate (README). Retrieval is not affected (only target parsing): no eval
needed, but say so in the report. Update the `targets` description in
`args.rs` with "absolute paths accepted" and report the `tools/list` change
(`scripts/tool-list-sizes.py`). CHANGELOG.
