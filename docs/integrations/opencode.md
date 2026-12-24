# OpenCode

[OpenCode](https://opencode.ai) is an MCP client: it can run Barnhouse's MCP server, and it reads `AGENTS.md` (falling back to
`CLAUDE.md` in a directory without one). Barnhouse has **no OpenCode hooks** (OpenCode plugins are not part of this integration), so
there is no edit-time context, session recovery or activity timeline; the MCP tools and the instructions block are what you get.

Config shape checked against OpenCode's docs and <https://opencode.ai/config.json> on 2026-12-20 (V2: servers live under
`mcp.servers.<name>`; V1's `mcp.<name>` is not written). Not yet checked against a live OpenCode install.

## Setup

```sh
barnhouse setup opencode                 # project: opencode.json at the workspace root
barnhouse setup opencode --instructions  # also the "when to use Barnhouse" block in AGENTS.md
barnhouse setup opencode --scope user    # prints the command; writes nothing
barnhouse setup opencode --remove
```

`setup` shows the change first (`--dry-run` shows it and stops) and writes only after you confirm or pass `--yes`; previous contents are
backed up to `.barnhouse/backups/setup/`.

| Scope | What happens |
|---|---|
| `project` (default) | Adds or replaces only `mcp.servers.barnhouse` in `<workspace>/opencode.json`, creating the file if needed. Other keys, other servers and key order are kept |
| `user` | Never writes `~/.config/opencode/opencode.json(c)`. Prints `opencode mcp add barnhouse --global -- <barnhouse> mcp serve --workspace <root>` (paths quoted for a POSIX shell; Windows shells differ) for you to run. It pins the workspace `setup` ran in, as every user-scope integration does by default ([ADR 0073](../decisions/0073-user-scope-stays-pinned.md)); `--per-project` prints it without `--workspace` (below) |
| `local` | Not supported |

### One server for every project: `--per-project` (opt-in)

```sh
barnhouse setup opencode --scope user --per-project
```

The printed command is then `opencode mcp add barnhouse --global -- <barnhouse> mcp serve`, without `--workspace`. OpenCode starts
a local server in the project's directory ([MCP servers docs](https://opencode.ai/docs/mcp-servers/), `cwd`), so the server finds the
workspace of the project you are in, and only if you have trusted it ([ADR 0075](../decisions/0075-workspace-trust.md)). A project without a trusted
Barnhouse workspace gets a server that explains how to trust one; it never reads that project's configuration.

- Before you confirm, `setup` prints the same review as `barnhouse workspace trust` and the plan with `trust: <workspace>`. After you
  confirm (or pass `--yes`), it records that workspace as trusted, as `barnhouse workspace trust` would, **even if you never run the
  printed command** (setup writes no file here, so the confirmation is for the trust alone). The checks run before anything is
  recorded, also with `--dry-run`: the owner check, the trust file and a configuration that does not parse. With `--dry-run` or a
  declined confirmation nothing is recorded. Undo with `barnhouse workspace untrust`. `--json` adds `trusted: {root, added}`; without a
  terminal, `--yes` is needed.
- Only `gemini` and `opencode` with `--scope user` accept the flag. Claude Code, Cursor and Codex, and project scope, stay pinned;
  any other combination is an error naming ADR 0073 and ADR 0075. It cannot be combined with `--remove`.
- The user-scope skill (`--skill`) keeps its pinned CLI lines: an agent typing commands in a shell is not covered.
- Not measured: whether agents do better with per-project workspaces.

Barnhouse never rewrites an OpenCode config it cannot round-trip. It prints the equivalent `opencode mcp add barnhouse -- …` command
instead when `opencode.json` has comments or trailing commas (JSONC), is not an object, or has V1-style `mcp.<name>` entries, or when
`opencode.jsonc` or `.opencode/opencode.json(c)` exists (`.opencode/` wins over the root file). With `--remove` it tells you which
entry to delete by hand.

`--instructions` writes the Barnhouse block (between the usual begin/end marker comments) into `AGENTS.md` at the workspace root, or
`~/.config/opencode/AGENTS.md` with `--scope user`; `--remove` strips only that block. Codex and OpenCode share the project `AGENTS.md` and the same marker comments, so `--remove --instructions` for one strips the block for both. If the project has a `CLAUDE.md` and no `AGENTS.md`, creating `AGENTS.md` hides `CLAUDE.md` from OpenCode (it falls back to `CLAUDE.md` only in a directory without `AGENTS.md`); `setup` says so. `barnhouse doctor` warns when `opencode.json`
names a missing program or another workspace.

`barnhouse setup opencode --skill` writes `.claude/skills/barnhouse/SKILL.md` (project) or `~/.claude/skills/barnhouse/SKILL.md`
(`--scope user`). OpenCode reads `.claude/skills` too (its docs, Skills → Discovery, read 2026-12-21), so one file serves both agents. A skill costs only its name and description in every session; the body loads when the agent finds it relevant,
unlike the instructions block, which is always in context. **Whether it makes agents call Barnhouse more or work better is unmeasured.**
The text names one MCP tool per situation (a new task, before an edit, callers and impact, definitions, recovery after compaction,
checkpoints) with an example call, and the CLI equivalent for when the MCP server is not connected. The CLI lines are pinned with
`--workspace <root>` and the program path, also at user scope (ADR 0073): nothing in it finds a workspace from the working directory.

The file carries a marker line with a hash of its text. Setup rewrites an unedited file of its own (a newer text, another program or
workspace) without asking for more than the usual confirmation, but refuses a `SKILL.md` that Barnhouse did not write or that you edited,
unless you pass `--force` (the previous contents are backed up first). `--skill --remove` deletes it (and its directory when empty);
a plain `--remove` deletes it only when unedited. Only claude-code and opencode have `--skill`; there is no local scope.
`barnhouse doctor` warns "skill outdated: run `barnhouse setup claude-code --skill`" when the file differs from what setup would write now.

## What gets written

```json
{
  "mcp": {
    "servers": {
      "barnhouse": {
        "type": "local",
        "command": ["/path/to/barnhouse", "mcp", "serve", "--workspace", "/path/to/workspace"]
      }
    }
  }
}
```

An existing `barnhouse` entry is merged: your `cwd`, `codemode`, `disabled` and other keys are kept, and only `type` and `command` are overwritten. `--remove` with no `barnhouse` entry leaves the file untouched. `setup` refuses a program or workspace path that is not valid UTF-8 or contains control characters.

`cwd` is left out: OpenCode starts a local server in the workspace by default, and `--workspace` pins Barnhouse to its own workspace
anyway. By hand, the same snippet works in `opencode.json(c)`; `opencode mcp add barnhouse -- barnhouse mcp serve --workspace <root>`
writes it for you. Under OpenCode's default Code Mode, tools are grouped as `tools.barnhouse.<tool>`; add `"codemode": false` to the
entry to list them directly.

## Limits

- User scope pins one workspace (see above).
- No hooks, no session attribution of MCP calls, no `PreCompact` references.
- Verified only against the published docs and schema, not a running OpenCode.
