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
| `user` | Never writes `~/.config/opencode/opencode.json(c)`. Prints `opencode mcp add barnhouse --global -- <barnhouse> mcp serve` (paths quoted for a POSIX shell; Windows shells differ) for you to run. It pins no workspace: OpenCode starts a local server in each project's directory, and Barnhouse finds that project's workspace from there ([ADR 0073](../decisions/0073-user-scope-finds-the-project-workspace.md)); a project without a Barnhouse workspace answers tool calls with how to set one up |
| `local` | Not supported |

Barnhouse never rewrites an OpenCode config it cannot round-trip. It prints the equivalent `opencode mcp add barnhouse -- …` command
instead when `opencode.json` has comments or trailing commas (JSONC), is not an object, or has V1-style `mcp.<name>` entries, or when
`opencode.jsonc` or `.opencode/opencode.json(c)` exists (`.opencode/` wins over the root file). With `--remove` it tells you which
entry to delete by hand.

`--instructions` writes the Barnhouse block (between the usual begin/end marker comments) into `AGENTS.md` at the workspace root, or
`~/.config/opencode/AGENTS.md` with `--scope user`; `--remove` strips only that block. Codex and OpenCode share the project `AGENTS.md` and the same marker comments, so `--remove --instructions` for one strips the block for both. If the project has a `CLAUDE.md` and no `AGENTS.md`, creating `AGENTS.md` hides `CLAUDE.md` from OpenCode (it falls back to `CLAUDE.md` only in a directory without `AGENTS.md`); `setup` says so. `barnhouse doctor` warns when `opencode.json`
names a missing program or another workspace.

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

`cwd` is left out: OpenCode starts a local server in the project directory by default (its MCP docs, read 2026-12-21), and the project-scope entry pins `--workspace` to its own workspace
anyway. By hand, the same snippet works in `opencode.json(c)`; `opencode mcp add barnhouse -- barnhouse mcp serve --workspace <root>`
writes it for you. Under OpenCode's default Code Mode, tools are grouped as `tools.barnhouse.<tool>`; add `"codemode": false` to the
entry to list them directly.

## Limits

- User scope pins one workspace (see above).
- No hooks, no session attribution of MCP calls, no `PreCompact` references.
- Verified only against the published docs and schema, not a running OpenCode.
