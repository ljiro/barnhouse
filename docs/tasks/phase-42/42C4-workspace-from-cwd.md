# 42C4 — User-scope integrations find the workspace from the project, not a pinned path

Model: **Sonnet** (`implementer`). Size S–M. Migration: none. ADR: **0073** (pre-assigned in the README; it changes what `setup` writes). Depends on 42C1. Design decided by the architect on 2026-12-19, below; a premise that fails goes back to the architect.
Read [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first.

## Why (scout report, 2026-12-19; orchestrator-checked)
- **The workspace is found from a starting directory, unless something pins it.**
  - Without `--workspace` (or `BARNHOUSE_WORKSPACE`, the global flag's environment binding in `apps/barnhouse-cli/src/cli.rs`), the CLI
    walks up looking for `.barnhouse/config.toml` (`WorkspaceLayout::discover` in `crates/barnhouse-workspace/src/lib.rs`).
  - `mcp serve` starts the walk from the process's working directory (`commands.rs`).
  - Hooks start from the hook input's `cwd` (`run_hook` in `agent_commands.rs`).
- **`setup` pins `--workspace <root>` into everything it writes, at every scope:**
  - every MCP entry (`server_args` in `setup.rs`);
  - Claude Code's hooks (`setup_commands.rs` passes `Some(layout.root_str())`);
  - the printed `claude mcp add` command.

  So a **user-scope** install (`~/.claude/settings.json`, `~/.cursor/mcp.json`, `~/.gemini/settings.json`, `~/.codex/config.toml`)
  serves **one workspace in every project**, including projects that have their own Barnhouse workspace.
- **A hook that finds no workspace** prints `barnhouse hook: <error>` on stderr and exits 0. For an unpinned user-scope hook that would happen
  on every edit in every project without Barnhouse.

## Design (architect, 2026-12-19)
1. **Project and local scope keep the pin.** The file lives in the workspace, so the pin is always right, and it survives a client that starts
   the server elsewhere.
2. **User scope writes no `--workspace`**, in MCP entries, hook commands and printed commands alike. The process finds the workspace from where
   it runs:
   - hooks from the input `cwd` (already so);
   - `mcp serve` from its working directory.
3. **No workspace found, nothing pinned:**
   - **Hooks:** a silent no-op (exit 0, nothing on stdout or stderr). In user scope, a project without Barnhouse is normal, not an error.
     A *pinned* or `BARNHOUSE_WORKSPACE` workspace that fails to open keeps today's stderr message.
   - **`mcp serve`:** today's behaviour (handshake answered; each tool call explains how to fix it). No change.
4. **`doctor`:** a user-scope entry that still pins a workspace (written before this change) gets a **warning** with the fix: "re-run
   `barnhouse setup <agent> --scope user`". It is not an error: the pin still works for that one workspace.

## Premise check (first; stop if any fails)
1. **Each client's working directory for a user-scope stdio MCP server.** For each client — Claude Code, Cursor, Codex, Gemini CLI and
   OpenCode — read its current docs and write down where it starts the server (the session's project directory, or somewhere else), with the
   URL and the date you read it.
   - A client that does **not** start the server in the project keeps the pin in user scope.
   - Write down for each client which way you chose.
   - If no client is documented to start in the project, stop: the design does not apply.
2. Claude Code hooks receive `cwd` in their input JSON (`run_hook` already reads it): confirm in the current Claude Code hooks docs.
3. Find every test that asserts `--workspace` in a user-scope output (`git grep -n "workspace" -- crates/barnhouse-application/src/setup_tests.rs apps/barnhouse-cli/tests/it/setup.rs`).
   They change deliberately: list them in the report.

## Task
1. In `setup.rs` (and `setup_commands.rs` for Claude Code hooks), user scope leaves out `--workspace` for the clients that passed premise 1.
2. In `run_hook`, when there is no `--workspace` and no `BARNHOUSE_WORKSPACE` and discovery finds nothing, exit 0 silently. Keep the
   message for every other error.
3. Add the `doctor` warning from design point 4.
4. Update `docs/integrations/*.md` and the setup section of `docs/guides/getting-started.md`. Add the ADR text (the orchestrator adds the row
   to `docs/decisions/README.md`).

## Correctness bar
- Tests:
  - user-scope output for each client: no `--workspace` for the clients that passed premise 1, `--workspace` kept for the rest;
  - project scope still pinned;
  - a hook run with `cwd` inside a workspace, `cwd` outside any workspace (silent: empty stdout and stderr, exit 0), and a bad pinned
    workspace (stderr message);
  - the doctor warning on a pinned user-scope file.
- Real processes, not mocks, for the hook cases: `assert_cmd`, as in `apps/barnhouse-cli/tests/it/agent.rs`.
- The gate passes, plus `just concurrency 3` (the hook path changed).

## Done when
Gate green; `changelog.d/42C4.md` (Changed: "user-scope setup no longer pins one workspace; each project uses its own"); board row
`committed`. The benefit to agents is unmeasured.
