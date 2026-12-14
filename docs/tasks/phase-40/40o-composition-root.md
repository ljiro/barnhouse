# 40o — One composition root; split the CLI `run`

Agent: **Sonnet**. Size M. No behaviour change. After 40d and 40n. Read
[README](README.md) first. One commit per item; each must leave every
output byte-identical (existing CLI/MCP/TUI tests are the guard).

## Items

1. **`barnhouse_application::Services`.** Today three adapters build the
   same services by hand: MCP `Tools::new` (`crates/barnhouse-mcp/src/tools.rs`),
   TUI `Services` (`crates/barnhouse-tui/src/data.rs`), and the CLI through
   free functions (`apps/barnhouse-cli/src/{commands.rs,context_commands.rs,agent_commands.rs,memory_commands.rs}`).
   The CLI also keeps `static HOOK_GIT: OnceLock<GitCli>` (`commands.rs`) so
   hook-mode services share one `GitCli::new().reusing_status()`.
   - Add `pub struct Services<P, G>` in `barnhouse-application` (generic over
     the store provider and `GitInspector`, bounded like the existing
     services), built once from a layout + provider + git value.
   - Use it in all three adapters; build the hook-mode `GitCli` in `main`
     and pass it in; delete `HOOK_GIT`.
   - Hook mode must still share one `git status` per process (ADR 0048):
     keep the test that guards it passing, or add one.
2. **Split `run`.** `apps/barnhouse-cli/src/commands.rs` `run` is a ~760-line
   match with text renderers above it. Following the existing
   `*_commands.rs` files: `knowledge_commands.rs` (search, symbol, trace,
   impact, graph, map), `index_commands.rs`, `db_commands.rs`,
   `repo_commands.rs`, and `render.rs` for the text helpers. Move only.
3. **`NodeRef::label()`.** The node label is written three times
   (`commands.rs`, `crates/barnhouse-tui/src/views.rs`, `crates/barnhouse-mcp/src/terse.rs`);
   MCP prints `external:{native_ref}` where CLI/TUI print the bare ref. Add
   `label()` in `barnhouse-domain` with the CLI behaviour and use it in CLI
   and TUI; leave MCP terse text as it is (changing it is a token/format
   decision) unless identical.
4. **Budgeted search helper.** The search-trimmed-to-`max_tokens` block
   appears in `tools.rs` and `commands.rs`; move it next to `trim_page` in
   `barnhouse-application` (`trim` module) and call it from both.
5. **`IndexProgress` re-export.** The CLI depends on `barnhouse-indexer`
   only for `barnhouse_indexer::IndexProgress` (`commands.rs`). Re-export it
   from `barnhouse-application` and drop the dependency from
   `apps/barnhouse-cli/Cargo.toml` (keep it if anything else needs it, and
   say what).

## Check

Gate (README) + concurrency 3×. No CHANGELOG entry (internal).
