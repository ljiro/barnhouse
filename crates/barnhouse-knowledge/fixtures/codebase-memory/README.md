# codebase-memory-mcp response fixtures

MCP result envelopes as printed by `codebase-memory-mcp cli --json <tool>` with
`"format": "json"` arguments. Used by the adapter's contract tests.

**Provenance:** these were **constructed from codebase-memory-mcp source**
(v0.12.1, commit `d5e39e5`: `src/mcp/mcp.c` — `bm25_render`,
`emit_search_results_tree_json`, `add_project_record_json`,
`handle_index_status`/`add_index_freshness_json`, `bfs_to_tree_json`,
`cbm_mcp_text_result`). They were **not** recorded from a running binary.
Re-record them with `scripts/record-cbm-fixtures.sh` against an installed
release before relying on a new version, and update the compatibility table in
`docs/integrations/codebase-memory.md`.

`{{ROOT}}` is replaced with the test repository's directory at test time.
