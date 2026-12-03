# ADR 0020: Agent setup and releases

- Status: accepted
- Date: 2026-12-03

## Context

Connecting an agent meant copying JSON from the docs into the right file by
hand, and installing meant building from source. Barnhouse had never written
agent settings. The user decided it may, but only after showing the exact
change and getting confirmation, with a backup and an undo; and chose a
release workflow plus a Homebrew formula kept in this repository (no tap is
created or published by Barnhouse).

## Decision

1. **`barnhouse setup <claude-code|cursor|codex|gemini> [--scope
   project|local|user] [--dry-run] [--yes] [--remove]`**:
   - Plans first: reads the agent's files, computes the new contents and
     prints a line diff per file. `--dry-run` stops there. Without `--yes`
     it asks on a terminal and refuses (exit 2) without one.
   - Writes only Barnhouse's entries: the `barnhouse` MCP server (`command`
     = this executable, `args` = `mcp serve --workspace <root>`) and, for
     Claude Code, the hooks from `barnhouse hooks claude-code settings`
     (prompt and Stop hooks only when enabled in `[context]`). Earlier
     Barnhouse hooks (exec or string form) are replaced; everything else in
     the file is kept, including JSON key order (`serde_json`
     `preserve_order`) and TOML comments (`toml_edit`).
   - Refuses files that do not parse (e.g. JSON with comments), files over
     4 MiB, and workspace files that resolve outside the workspace through a
     symlink. A symlinked file in the home directory is written at its
     target. A file that changed between planning and writing is not
     written.
   - Copies every existing file to `.barnhouse/backups/setup/<time>/`
     before an atomic replace (same permissions). `--remove` takes out only
     Barnhouse's entries.
2. **Files per agent** (workspace root for project/local scope):

   | Agent | project | local | user |
   |---|---|---|---|
   | Claude Code | `.mcp.json`, `.claude/settings.json` | `.claude/settings.local.json` | `~/.claude/settings.json` |
   | Cursor | `.cursor/mcp.json` | — | `~/.cursor/mcp.json` |
   | Codex | `.codex/config.toml` (trusted projects only) | — | `~/.codex/config.toml` |
   | Gemini CLI | `.gemini/settings.json` | — | `~/.gemini/settings.json` |

   Claude Code keeps local- and user-scope MCP servers in `~/.claude.json`,
   which it owns; Barnhouse prints the `claude mcp add` command instead of
   editing it. Checked against the agents' documentation on 2026-12-03:
   Claude Code and Codex formats verified; Gemini's server format verified,
   its file locations from a summary of its docs; Cursor's documentation
   could not be fetched, so its paths are the long-standing
   `.cursor/mcp.json` / `~/.cursor/mcp.json` and are unverified.
3. **`barnhouse doctor`** adds `integrations.agents`: warns about Barnhouse
   MCP entries pointing at a missing program or another workspace, and
   Claude Code hooks that differ from what setup would write now.
4. **First run**: `barnhouse` with no arguments on a terminal prints next
   steps (create a workspace, or what to do in this one); otherwise usage as
   before.
5. **Releases**: pushing a `vX.Y.Z` tag matching the crate version builds
   and tests macOS (arm64 native; x86_64 cross-compiled, not tested) and
   Linux (x86_64, arm64; Ubuntu 22.04 glibc) archives, and creates a
   **draft** GitHub release with `SHA256SUMS` and a generated Homebrew
   formula (`packaging/homebrew/formula.py`). A maintainer publishes the
   draft and copies the formula into a tap.

## Consequences

- One command connects an agent, and the user sees every byte before it is
  written.
- The release workflow has not run on GitHub; a local release build of the
  arm64 macOS binary is 15 MB (5.3 MB archived).
- `barnhouse --version` still shows only the crate version (not chosen).
