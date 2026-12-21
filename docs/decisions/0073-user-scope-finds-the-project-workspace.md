# ADR 0073: User-scope installs find each project's workspace

- Status: implemented (2026-12-21). Agent benefit not measured.
- Date: 2026-12-21
- Phase: 42 (task 42C4)

## Context

`setup` pinned `--workspace <root>` into everything it wrote, at every scope: MCP entries (`server_args` in `setup.rs`), Claude Code's hooks
(`claude_hooks` in `setup_commands.rs`) and the printed `claude mcp add` / `opencode mcp add` commands. For project and local scope that is right:
the file lives in the workspace. For user scope (`~/.claude/settings.json`, `~/.cursor/mcp.json`, `~/.gemini/settings.json`,
`~/.codex/config.toml`) it served one workspace in every project, including projects with their own. Without a pin the CLI walks up from a starting
directory (`WorkspaceLayout::discover`): `mcp serve` from its working directory, hooks from the hook input's `cwd`.

## Premise check (read 2026-12-21)

Where each client starts a user-scope stdio MCP server:

| Client | Starts in the project? | Evidence | Choice |
|---|---|---|---|
| OpenCode | yes, documented | MCP servers docs, `cwd`: "Relative paths resolve from the workspace, which is also the default" (<https://opencode.ai/docs/mcp-servers/>) | user scope unpinned |
| Gemini CLI | yes, from the source; not stated in the prose docs | `mcp-client.ts` passes `cwd: mcpServerConfig.cwd` to the stdio transport; unset means the CLI's own working directory; the `cwd` option documents no other default (<https://github.com/google-gemini/gemini-cli/blob/main/packages/core/src/tools/mcp-client.ts>) | user scope unpinned |
| Claude Code | not documented for stdio servers | The MCP page says only that `CLAUDE_PROJECT_DIR` is set in the server's environment; the one working-directory table (for `headersHelper`) says user scope runs in the configuration directory, `~/.claude` (<https://code.claude.com/docs/en/mcp>) | MCP command keeps the pin |
| Cursor | not documented | `mcp.json` docs list no `cwd`; `${workspaceFolder}` is "the folder that contains `.cursor/mcp.json`", which is `~` for the global file (<https://cursor.com/docs/context/mcp>) | MCP entry keeps the pin |
| Codex | not documented | `cwd` is an option, its default is not stated; open issues report both a thread folder and a daemon workdir (openai/codex #63713, community thread on 0.163.0) | MCP entry keeps the pin |

Claude Code hooks: the input JSON has `cwd` ("Current working directory when the hook is invoked", <https://code.claude.com/docs/en/hooks>, common
input fields; it follows `cd` and worktrees). `run_hook` already starts discovery there.

No existing test asserted `--workspace` in user-scope output (`setup_tests.rs` asserted only the printed command's prefix), so no test changed
meaning; new tests pin the intended output.

## Decision

1. **Project and local scope keep the pin.** The file lives in the workspace; the pin survives a client that starts the server elsewhere.
2. **User scope writes no `--workspace`** where the client passed the premise check: Gemini CLI's MCP entry, OpenCode's printed command, and Claude
   Code's hooks (`unpin_hooks` removes the pair from every handler). Claude Code's printed `claude mcp add --scope user`, Cursor's and Codex's
   user-scope entries keep the pin, and `setup` says so in a note. Re-check when a client documents its working directory.
3. **No workspace found, nothing pinned:**
   - hooks (`run_hook`): exit 0 with nothing on stdout or stderr, only for `WorkspaceError::NotFound` from discovery. A workspace named by
     `--workspace` or `BARNHOUSE_WORKSPACE` that fails to open, an unreadable `cwd` and every other error keep `barnhouse hook: <error>` on stderr;
   - `mcp serve`: unchanged (handshake answered, each tool call explains how to fix it).
4. **`doctor`** warns about a user-scope entry that still pins a workspace for an agent whose user scope is now unpinned (Gemini's
   `~/.gemini/settings.json`, Claude Code's `~/.claude/settings.json` hooks): "pins workspace <path>, so every project uses it; re-run
   `barnhouse setup <agent> --scope user`". The pin still works for that one workspace, so it is a warning. Pinned Cursor and Codex entries are
   intended and not reported. Hooks in `~/.claude/settings.json` are compared with the unpinned form.

## Threat model

- The silent path is narrow: only "no `.barnhouse/config.toml` found walking up from `cwd`". It hides no write and no data: nothing is read or
  recorded when there is no workspace. A pinned or environment-pinned workspace still reports failures, so a typo in a pinned path is not hidden.
- Hook input `cwd` is client-supplied text; it is only used as a path to discover from (as before). A project directory can contain a
  `.barnhouse/config.toml`: with the pin removed, a user-scope hook or MCP server uses *that* workspace's database and config (state under that
  project's `.barnhouse/`, indexing only repositories registered there). This is the trust the CLI already extends to the current directory. Barnhouse
  never executes anything from the config and never writes into registered repositories.
- Printed commands quote the program and workspace for a POSIX shell (`shell_quote`); paths with control or bidirectional characters are still refused
  before anything is printed or written, and the doctor warning prints a pinned path through `one_line` and a 200-character cap.
- Setup still edits only Barnhouse's own entries, backs up first, and never writes `~/.claude.json` or `~/.config/opencode/opencode.json(c)`.

## Consequences

- A user who ran user-scope setup before has a pinned entry; `doctor` says how to fix it. Nothing is rewritten automatically.
- A user-scope Gemini/OpenCode/Claude-hook install works in every project that has a workspace and is inert elsewhere.
- Not measured: whether agents do better with per-project workspaces. Cursor, Codex and Claude Code's MCP entries stay single-workspace until
  their docs allow the change; `CLAUDE_PROJECT_DIR` (set by Claude Code in the server's environment) is a possible future input for `mcp serve`,
  not done here.
