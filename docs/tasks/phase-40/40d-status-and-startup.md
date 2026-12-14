# 40d — Status lists repositories; MCP starts without a workspace; doctor; CLI JSON errors

Agent: **Sonnet**. Size M. No migration. Read [README](README.md) first.
Four independent items: one commit each.

## 1. Default `barnhouse_status` gives repository ids

- `crates/barnhouse-mcp/src/terse.rs` (status projection, ~L264–279): the
  default (`about: workspace`) prints the workspace id/name, a **count** of
  configured repositories, schema version and warnings. Every `repo:path`
  target needs an id, so agents need a second call (`about: repositories`).
- Add one line per repository: `id  freshness  files` (whatever the
  workspace status already knows cheaply — **no Git calls added**; if
  freshness needs Git, print `indexed`/`never indexed` only). Same data in
  `structuredContent`, JSON-era text too.
- Measure `scripts/mcp-result-sizes.py` for the status call before/after.

## 2. MCP server without a workspace

- `apps/barnhouse-cli/src/commands.rs`, `Command::Mcp(McpCommand::Serve { agent })`:
  `let layout = locate(cli)?;` fails before the handshake; the client only
  sees "failed to connect" and the agent never sees the stderr message
  (`no Barnhouse workspace found … (run barnhouse init)`).
- Start a minimal server instead: `initialize` and `tools/list` work (same
  tool list); the `instructions` say the workspace is missing and how to fix
  it; every `tools/call` returns an error result with kind
  `not_a_workspace` and the fix. Do not create anything on disk.
- Test: an integration test in `apps/barnhouse-cli/tests/` that pipes
  JSON-RPC (`initialize`, `tools/list`, one `tools/call`) into
  `barnhouse mcp serve` run in an empty temp directory.

## 3. `doctor` checks the index and MCP

- Add a check `index.coverage`: warn for each registered repository with no
  current snapshot ("never indexed: run `barnhouse index`"). Find where
  doctor checks are listed (grep `fn doctor` / check ids in
  `crates/barnhouse-application/src/{workspace.rs,repository.rs,setup.rs}`).
- Add `mcp.handshake`: in-process `initialize` + `tools/list` through
  `barnhouse_mcp` (no subprocess, no network) and report the tool count.

## 4. CLI argument errors with `--json`

- `apps/barnhouse-cli/src/main.rs`: `Cli::parse()` prints clap's text even
  with `--json`. Use `Cli::try_parse()`; if `--json` is among the raw
  arguments, print the normal error envelope (see
  `apps/barnhouse-cli/src/output.rs`, `{"ok":false,"error":{"kind":"invalid_input",…}}`)
  and exit with the invalid-input code; `--help`/`--version` stay as they are.

## Check

Gate (README). Test both MCP eras for item 1. CHANGELOG entry per item.
