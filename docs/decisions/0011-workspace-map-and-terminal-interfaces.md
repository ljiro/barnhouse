# ADR 0011: Workspace map and terminal interfaces

- Status: accepted
- Date: 2026-11-30

## Context

Users want to see the state of the knowledge base — repositories, index
freshness, memories awaiting approval, tasks — and how repositories relate,
from the terminal, in the interactive style of tools like Claude Code.
The native index traced imports only within a repository, so no
relationships between repositories existed yet.

## Decision

1. **Workspace map** (`barnhouse map`, MCP `barnhouse_workspace_map`),
   computed on request from the native index, nothing stored:
   - *package links*: a non-relative import (`@scope/name/...` → `@scope/name`)
     matched to the repository whose `package.json` (any in the current
     snapshot, outside `node_modules`; read from the working tree through
     `PathScope`, at most 200 files of 256 KiB) declares that name;
   - *HTTP links*: an outgoing client call (`fetch`, axios-style) matched to
     a route registration in another repository with the same method and
     normalized path.
   Every link is `inferred` (confidence 0.8 for packages, 0.6 for HTTP) with
   up to 10 file-and-line evidence items and a total count. Hosts, base URLs,
   mount prefixes and registry-versus-workspace resolution are not modelled.
2. **Two terminal interfaces in one crate** (`barnhouse-tui`), sharing a
   data layer over the application services and a view layer that renders
   styled lines:
   - `barnhouse ui`: full-screen dashboard (ratatui/crossterm): Overview,
     Map, Explore (search, trace), Memory (approve/reject proposals), Tasks
     (recovery briefs), Context (compile packets).
   - `barnhouse shell`: a prompt with slash commands whose results print
     inline; plain text searches symbols; `/ui` opens the dashboard. With
     piped stdin it runs commands without a prompt or colours.
3. **The interfaces act as the local human**, like the CLI: approving or
   rejecting memories is allowed (with an explicit confirmation in the
   dashboard); everything else is read-only apart from compiled packets.
   No model, no network listener, no history file.

## Consequences

- Links are only as good as the native TypeScript/JavaScript extraction;
  other languages show no links unless a future backend provides them.
- The dashboard needs an interactive terminal; scripts use `map --json` or
  `shell` with piped commands.
- Adds `ratatui` (with `crossterm`) and `rustyline` (MIT) as dependencies.
