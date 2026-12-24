# Gemini CLI

[Gemini CLI](https://github.com/google-gemini/gemini-cli) is an MCP client: it can run Barnhouse's MCP server, and it reads
`GEMINI.md`. Barnhouse has **no Gemini CLI hooks**, so there is no edit-time context or session recovery; the MCP tools and the
instructions block are what you get.

## Setup

```sh
barnhouse setup gemini                    # project: .gemini/settings.json at the workspace root
barnhouse setup gemini --instructions     # also the "when to use Barnhouse" block in GEMINI.md
barnhouse setup gemini --scope user       # ~/.gemini/settings.json, pinned to this workspace
barnhouse setup gemini --scope user --per-project
barnhouse setup gemini --remove
```

`setup` shows the change first (`--dry-run` shows it and stops) and writes only after you confirm or pass `--yes`; previous contents
are backed up to `.barnhouse/backups/setup/`. It adds or replaces only `mcpServers.barnhouse`; other settings are kept. There is no
local scope.

| Scope | `mcpServers.barnhouse` |
|---|---|
| `project` (default) | `{"command": "<barnhouse>", "args": ["mcp", "serve", "--workspace", "<root>"]}` in `<workspace>/.gemini/settings.json` |
| `user` | The same in `~/.gemini/settings.json`: it serves the workspace `setup` ran in, in every project ([ADR 0073](../decisions/0073-user-scope-stays-pinned.md)) |
| `user` with `--per-project` | `"args": ["mcp", "serve"]`: no `--workspace` (below) |

## One server for every project: `--per-project` (opt-in)

With `--per-project` the user-scope entry has no `--workspace`, so the server finds the workspace from the directory it starts in. Gemini
CLI starts a stdio server in its own working directory unless the entry sets `cwd` (from the source, `mcp-client.ts`; the prose docs do
not say so, [ADR 0073](../decisions/0073-user-scope-stays-pinned.md)). The workspace is used only if you own it and have trusted it
([ADR 0075](../decisions/0075-workspace-trust.md)). In a project without a trusted Barnhouse workspace, every tool call answers
`untrusted_workspace` with the steps for you to take; the server never reads that project's configuration and the agent is told not to
run the trust command itself.

- Before you confirm, `setup` prints the same review as `barnhouse workspace trust` (repositories, the program codebase-memory would
  run, the prompt hook, the database) and the plan with `trust: <workspace>`. After you confirm (or pass `--yes`), it records that
  workspace as trusted, as `barnhouse workspace trust` would. The checks run before anything is written, also with `--dry-run`: the
  owner check, the trust file (an unusable one stops `setup`) and a configuration that does not parse. With `--dry-run`, or when you
  do not confirm, nothing is written or trusted. A workspace that is already trusted is not asked about again. Undo with
  `barnhouse workspace untrust`. `--json` adds `trusted: {root, added}` when trust was recorded or already held (`plan.trust` names
  the root in every mode); without a terminal, `--yes` is needed to write or to record trust.
- Other projects need their own `barnhouse workspace trust` (after you reviewed their `.barnhouse/config.toml`).
- `barnhouse doctor` treats the entry without `--workspace` as current. `barnhouse setup gemini --scope user --remove` removes either
  form.
- Only `gemini` and `opencode` (see [OpenCode](opencode.md)) with `--scope user` accept the flag. Everything else stays pinned, and
  any other combination is an error naming ADR 0073 and ADR 0075. It cannot be combined with `--remove`.
- Not measured: whether agents do better with per-project workspaces.

## Limits

- No hooks, no session attribution of MCP calls, no `PreCompact` references.
- Checked against the published source, not a running Gemini CLI.
