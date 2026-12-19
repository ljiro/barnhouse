# 42C1 — `barnhouse setup opencode`

Model: **Sonnet** (`implementer`). Size S. Migration: none. ADR: none. Read [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first.
If 42U2 (`ValueEnum` flags) is approved too, it runs first, because both touch `apps/barnhouse-cli/src/cli.rs`.

## Why
The user works in OpenCode, but `setup` supports only Claude Code, Cursor, Codex and Gemini (`enum Agent` in
`crates/barnhouse-application/src/setup.rs`). OpenCode is an MCP client. It also reads `AGENTS.md`, and falls back to `CLAUDE.md` in a
directory without one.

## Facts about OpenCode V2 (docs read 2026-12-19; re-read them, they move)
- MCP servers live under **`mcp.servers.<name>`** (not `mcp.<name>`, which is V1):
  `{"mcp": {"servers": {"barnhouse": {"type": "local", "command": ["barnhouse", "mcp", "serve"], "cwd": "."}}}}`.
  Sources: https://opencode.ai/docs/mcp-servers/ and https://opencode.ai/docs/config/
- Project config is `opencode.json(c)` in a directory, or `.opencode/opencode.json(c)`; `.opencode/` wins. Global config is
  `~/.config/opencode/opencode.json(c)`.
- Config files may be **JSONC** (comments, trailing commas). OpenCode's own CLI can add a server without disturbing the rest:
  `opencode mcp add barnhouse -- barnhouse mcp serve` (project) or `... --global ...` (user).
- Instructions: `AGENTS.md` (project root), `~/.config/opencode/AGENTS.md` (global).

## Facts already checked (scout 2026-12-19)
- **Key order is kept.** The root `Cargo.toml` enables serde_json's `preserve_order`
  (`serde_json = { version = "1.0.154", features = ["preserve_order"] }`), so `parse_json` / `to_json` keep the order of a file's keys.
  The existing test `claude_code_project_setup_keeps_other_settings_and_is_undone` (`setup_tests.rs`) asserts this for Claude Code's
  project scope only. Mirror it for OpenCode.
- **Every MCP entry is pinned.** `setup` adds `--workspace <root>` to every MCP entry (`server_args`). User scope follows 42C4's design: if
  42C4 is merged first, OpenCode's user-scope command omits `--workspace`.
- **OpenCode starts local servers in the workspace.** Per the OpenCode docs (2026-12-19), a local server's `cwd` defaults to the workspace,
  so discovery from the working directory works there.

## Premise check (first)
1. Re-read the two docs pages above and the schema at https://opencode.ai/config.json. Confirm the `mcp.servers` shape, `type`,
   `command`, `cwd` and `codemode`. Report any difference. If the shape differs, stop and report.
2. Read how Codex is handled (`edit_codex_toml`, `instructions_file`, `server_args`) and how Claude Code's local/user scope prints a
   command instead of writing (`setup.rs`, the `claude mcp add` path). Mirror the Codex path.

## Task
1. Add `Agent::OpenCode` (`"opencode"`), and include it in `ALL`, `parse` and `as_str`.
2. **Project scope:**
   - Target `opencode.json` at the workspace root.
   - If the file does not exist, or parses as **strict JSON**, add or replace only `mcp.servers.barnhouse`, preserving everything else and
     the key order. Use the existing `parse_json` / `to_json` path.
   - If it exists but is not strict JSON (comments, a `.jsonc` file, or `.opencode/opencode.json(c)` present), do **not** rewrite it. Print
     the exact `opencode mcp add barnhouse -- barnhouse mcp serve [--workspace …]` command instead, as Claude Code's local scope does.
     Barnhouse never rewrites config it cannot round-trip.
3. **User scope:** always print the `opencode mcp add barnhouse --global -- …` command (never write the user's global config).
4. `--instructions`: write the Barnhouse block into `AGENTS.md` (project) or `~/.config/opencode/AGENTS.md` (user), with the same
   begin/end markers as today.
5. `--remove`, `--dry-run` and `doctor`'s integration check work for OpenCode as they do for Codex.
6. Add `docs/integrations/opencode.md`, modelled on `docs/integrations/claude-code.md`: setup, what gets written, a manual config snippet,
   and the limits (no hooks: OpenCode plugins are not part of this task).

## Correctness bar
- Tests:
  - writing into a missing file
  - writing into an existing strict JSON file with other servers and keys, which must be preserved byte for byte outside `barnhouse`
  - a JSONC file → command printed, file untouched
  - `--remove`
  - `--dry-run` diff
  - user scope prints and does not write
  - the `AGENTS.md` block
- The written JSON validates against the shape confirmed in the premise check. Put a copy of the relevant schema fragment in the test as a fixture.

## Done when
Gate green; `changelog.d/42C1.md` (Added: "`barnhouse setup opencode`"); board row `committed`. Report what you could not verify against a
real OpenCode install.
