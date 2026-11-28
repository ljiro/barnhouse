# Barnhouse

Local-first, CLI-first, agent-agnostic infrastructure that gives MCP-compatible
coding agents a shared, source-backed understanding of software spread across
multiple independent Git repositories.

Barnhouse is **not** a coding agent and does not host a model. Core
functionality works offline without any hosted API.

> **Status: early development.** Workspace initialization, configuration,
> diagnostics, Git repository registration and native incremental indexing
> (TypeScript/JavaScript symbols, imports and exports) work today. Search,
> memory, context compilation, MCP, tasks and worktrees are planned (see
> [docs/milestones.md](docs/milestones.md)).

Requires Git on `PATH`.

## Install (from source)

Requires the Rust toolchain pinned in `rust-toolchain.toml` (installed
automatically by `rustup`).

```sh
cargo build --release
./target/release/barnhouse --help
```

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
barnhouse workspace status
barnhouse doctor
barnhouse config show
```

Every command supports `--json` (machine-readable output on stdout),
`--quiet`, `-v/-vv/-vvv`, and `--workspace <PATH>` (or `BARNHOUSE_WORKSPACE`).

## Documentation

- [Specification](docs/BARNHOUSE-SPECIFICATION.md) — product and architecture source of truth
- [Architecture](docs/architecture/overview.md) — crates and dependency rules
- [CLI reference](docs/api/cli.md) — commands, JSON envelope, exit codes
- [Operations](docs/operations/database.md) — database, migrations, backup
- [Security](SECURITY.md) · [Contributing](CONTRIBUTING.md)

## License

MIT — see [LICENSE](LICENSE).
