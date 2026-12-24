# ADR 0073: User-scope installs stay pinned until workspaces are trusted

- Status: accepted (2026-12-21). Reduced scope: only the silent unpinned hook shipped. Agent benefit not measured. Gap closed by ADR 0075
  (2026-12-24): processes started without `--workspace` use a discovered workspace only if it is owned and trusted.
- Date: 2026-12-21
- Phase: 42 (task 42C4; follow-up 42C8 workspace trust)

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


The table is the evidence the follow-up needs. Only OpenCode and Gemini CLI would pass for MCP, and Claude Code hooks receive `cwd`. None of it is used in 42C4: nothing is unpinned.

## Decision

1. **Nothing is unpinned.** `setup` writes `--workspace <root>` at every scope for every agent: MCP entries, Claude Code's hooks and the printed
   `claude mcp add` / `opencode mcp add` commands. Files written before 42C4 stay correct.
2. **A hook with nothing pinned and no workspace found is silent** (`run_hook`): exit 0, nothing on stdout or stderr, only for
   `WorkspaceError::NotFound` from discovery. A workspace named by `--workspace` or `BARNHOUSE_WORKSPACE` that fails to open, an unreadable `cwd`
   and every other error keep `barnhouse hook: <error>` on stderr. `mcp serve` is unchanged.
3. **Why user scope stays pinned (security blocker B1).** An unpinned hook or server discovers a workspace from a project directory, and that
   directory's `.barnhouse/config.toml` is not necessarily the user's: a cloned repository can ship one. The config is not inert (below), and hooks
   reach the spawn path. Read in the code on `main`:
   - after-edit: `run_hook` → `Translation::Event` (`FILES_MODIFIED`) → `give(.., Moment::AfterEdit(..), "PostToolUse")` →
     `EditContextService::deliver` → `gather_after_edit` → `dependents_of` (`edit_context.rs`) → `knowledge.impact_unlabelled` → `impact_with` →
     `with_backends` → `Backends::assemble`, which builds the `CbmBackend`/`CliTransport` when `knowledge.backends` lists `codebase-memory` →
     `first_answer(.., Capability::ImpactAnalysis, ..)` → `resolve_node` per backend in config order → `CliTransport::run` → `Command::new(program)`;
   - prompt: with `context.prompt_time = true`, `UserPromptSubmit` → `gather_prompt` → `compile_with` → `Backends::assemble` (`context.rs`).
   Both trigger keys live in the config.
4. Options weighed and rejected for 42C4: (a) ignoring `codebase_memory.command` in a discovered workspace closes only the spawn path, not which
   directories a hook indexes or an MCP tool serves, and every future key would need the audit; (b) a per-user trust record is the right fix but is
   new user-level state and CLI surface, so it needs its own design note and ADR (task 42C8).

## Threat model

1. The config is **not** inert. `knowledge.codebase_memory.command` names a program Barnhouse runs. It runs from the after-edit hook, the prompt
   hook (`context.prompt_time`), the `context` / `knowledge` / `impact` MCP tools and `doctor`, whenever `knowledge.backends` lists
   `codebase-memory`. `repositories[].path` decides which directories are indexed and served.
2. Therefore a hook or MCP server must only read a config the user chose. `setup` pins it at every scope, and a pinned process ignores the config
   in its working directory (tests `a_pinned_server_never_runs_the_cwd_configs_backend`, `a_pinned_hook_never_runs_the_cwd_configs_backend`).
3. **Known gap, stated plainly.** A command the user types inside a directory with a `.barnhouse/config.toml` they did not create (a cloned
   repository, a planted `/tmp/.barnhouse`), and an integration run without `--workspace`, use that config, including the program it names. This
   was already so before 42C4. The controls `an_unpinned_server_in_b_runs_its_backend_documented_gap` and
   `an_unpinned_hook_in_b_runs_its_backend_documented_gap` record it (the marker file is created). Until 42C8, do not run Barnhouse inside
   untrusted checkouts that contain `.barnhouse/`.
4. The silent path is narrow: only `WorkspaceError::NotFound`, with nothing pinned. It hides no write and no data. A pinned workspace that fails to
   open still reports.
5. Printed commands quote the program and workspace for a POSIX shell (`shell_quote`); paths with control or bidirectional characters are refused
   before anything is printed or written; text from files goes through `one_line`.
6. Setup edits only Barnhouse's own entries, backs up first, and never writes `~/.claude.json` or `~/.config/opencode/opencode.json(c)`.

## Consequences

- User-scope integrations serve one workspace in every project, as before. Per-project use ("unpinning") waits for **42C8, workspace trust**:
  a per-user trust record listing canonical workspace roots, an owner check on `.barnhouse/` and `config.toml` (Unix: effective uid;
  `WorkspaceError::NotOwned`), accepted only when nothing is pinned and the caller is a hook or `mcp serve`; a pinned workspace skips both checks.
- 42C8's first premise: can a hook (`refresh_edited`) or an MCP query (`sync_before_query` with `indexing.auto_refresh`) index a registered
  repository that was never indexed? Its acceptance tests invert the two `*_documented_gap` controls and add: an untrusted discovered workspace
  registering an absolute path outside its root never gets that repository's identifiers into the database.
- Not measured: whether agents do better with per-project workspaces. `CLAUDE_PROJECT_DIR` (set by Claude Code in the server's environment) is a
  possible future input for `mcp serve`, not done here.
