# Barnhouse

**A local-first, agent-agnostic engineering intelligence platform** for
understanding, indexing, remembering and retrieving knowledge across multiple
software repositories.

Coding agents such as Claude Code, Cursor, Codex or Gemini CLI (the clients
`barnhouse setup` configures) do the reasoning, editing and command
execution. Barnhouse gives all of them one persistent, structured,
source-backed understanding of your workspace: repository intelligence, a
cross-repository knowledge graph, engineering memory and task-specific context.
It runs entirely on your machine, needs no hosted model API, and never modifies
your source code.

> **Status: early development.** Workspace and repository management, native
> incremental indexing of TypeScript/JavaScript, Python and Go, cross-repository symbol and
> file search, import and call tracing and impact, versioned engineering memory with
> provenance and approval (shareable as reviewed Markdown files), bounded task-context compilation with a retrieval
> evaluation harness, diagnostics, and database backup/restore work today.
> An optional, read-only adapter can use your own
> [codebase-memory-mcp](docs/integrations/codebase-memory.md) installation for
> other languages and call graphs. Coding agents connect through the
> [MCP server](docs/api/MCP_TOOLS.md) (`barnhouse mcp serve`, stdio), where they
> can propose memories but never approve them. Tasks, checkpoints and optional
> [Claude Code hooks](docs/integrations/claude-code.md) carry work across
> compaction and new sessions. A terminal dashboard (`barnhouse ui`) and a
> slash-command shell (`barnhouse shell`) show the workspace, how repositories
> link to each other, memories awaiting approval, tasks, and a live timeline of
> what agents ask for, read, edit and are given.
> See [implementation status](docs/architecture/IMPLEMENTATION_STATUS.md) and the
> [target architecture](docs/architecture/TARGET_ARCHITECTURE.md).

Requires Git on `PATH`.

## Install

Release archives for macOS and Linux (with `SHA256SUMS` and a Homebrew
formula) are built by [`release.yml`](.github/workflows/release.yml) when a
version tag is pushed; see [packaging/homebrew](packaging/homebrew/README.md).
From source, with the Rust toolchain pinned in `rust-toolchain.toml`
(installed automatically by `rustup`):

```sh
cargo build --release
./target/release/barnhouse            # in a terminal: what to do next
```

Connect an agent with `barnhouse setup claude-code` (also `cursor`, `codex`,
`gemini`): it shows the exact change and writes only after you confirm.

## Quick start

```sh
mkdir dev-workspace && cd dev-workspace
barnhouse init --name "Development Workspace"
barnhouse repo add ./frontend --role user-interface --language typescript
barnhouse repo add ../elsewhere/backend
barnhouse repo list
barnhouse repo status frontend
barnhouse index
barnhouse index status
barnhouse watch                # optional: keep the index current while you edit
barnhouse search user service
barnhouse trace frontend:src/api/users.ts --depth 2
barnhouse impact backend#UserRecord
barnhouse memory propose --type architecture_decision --title "Auth owns tokens" \
  --content "Only auth-service issues tokens." --source auth-service:src/tokens.ts --approve
barnhouse memory search tokens
barnhouse memory export        # share approved memories as Markdown
barnhouse check --base main    # memories and consumers affected by your change
barnhouse context compile "Add pagination to the users API" --budget 4000
barnhouse backends
barnhouse map                  # how repositories depend on each other
barnhouse ui                   # full-screen dashboard
barnhouse shell                # slash-command prompt (/help)
barnhouse activity --follow    # watch agents work: calls, reads, edits, context given
barnhouse mcp serve            # for agents: MCP over stdio
barnhouse task create "Add pagination" --repo backend --start
barnhouse task checkpoint --summary "Route accepts ?page" --next "Add tests"
barnhouse task recover
barnhouse workspace status
barnhouse doctor
barnhouse db backup ../workspace-backup.db
barnhouse config show
```

New here? Follow [Getting started](docs/guides/getting-started.md).

Every command supports `--json` (machine-readable output on stdout),
`--quiet`, `-v/-vv/-vvv`, and `--workspace <PATH>` (or `BARNHOUSE_WORKSPACE`).

## Documentation

- [Getting started](docs/guides/getting-started.md) — from an empty directory to an agent-connected workspace
- [Upgrading from 0.1.0](docs/guides/upgrading.md) — steps, what changes by default, and rolling back
- [Configuration reference](docs/guides/configuration.md) — every `config.toml` key, generated from the schema
- [Architecture decisions](docs/decisions/README.md) — index of the ADRs
- [Terminal interfaces](docs/guides/terminal-interfaces.md) — `barnhouse ui` and `barnhouse shell`
- [Target architecture](docs/architecture/TARGET_ARCHITECTURE.md) — subsystems and principles
- [Roadmap](docs/architecture/ROADMAP.md) — direction and what is next · [Task board](docs/tasks/BOARD.md) · [Roadmap history](docs/architecture/ROADMAP_HISTORY.md) — every phase, its status and results · [Trail-code assessment](docs/architecture/COMPETITIVE_ASSESSMENT_TRAIL_CODE.md)
- [Implementation status](docs/architecture/IMPLEMENTATION_STATUS.md) — what works today
- [Changelog](CHANGELOG.md) — changes and upgrade notes
- [Architecture overview](docs/architecture/overview.md) — crates and dependency rules
- [Module contracts](docs/architecture/MODULE_CONTRACTS.md) · [Migration plan](docs/architecture/MIGRATION_PLAN.md)
- [Original specification](docs/BARNHOUSE-SPECIFICATION.md) — partly superseded (see target architecture)
- [CLI reference](docs/api/cli.md) — commands, JSON envelope, exit codes
- [MCP server](docs/api/MCP_TOOLS.md) — protocol versions, tools, client setup
- [Claude Code hooks](docs/integrations/claude-code.md) · [Agent events](docs/api/agent-events.md)
- [codebase-memory-mcp integration](docs/integrations/codebase-memory.md) — optional external backend
- [Operations](docs/operations/database.md) — database, migrations, backup
- [Security](SECURITY.md) · [Contributing](CONTRIBUTING.md)

## License

MIT — see [LICENSE](LICENSE).
