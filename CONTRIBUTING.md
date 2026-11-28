# Contributing to Barnhouse

## Setup

1. Install [rustup](https://rustup.rs). The toolchain in `rust-toolchain.toml`
   is selected automatically.
2. `cargo build`

## Checks (all must pass before merging)

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Conventions

- Follow the layering in [docs/architecture/overview.md](docs/architecture/overview.md):
  adapters (CLI/MCP/HTTP) contain no business logic; domain types never depend
  on SQLite, CLI, MCP or HTTP.
- Typed errors (`thiserror`) in libraries; validate all external input.
- `unsafe` is forbidden workspace-wide.
- No `unwrap`/`expect` outside tests.
- Database changes: add a new numbered file in `migrations/` and register it in
  `crates/barnhouse-database/src/migrations.rs`. Never edit an applied
  migration — checksums are verified on open.
- Config schema changes: regenerate `schemas/config.v1.schema.json` with
  `BARNHOUSE_UPDATE_SCHEMAS=1 cargo test -p barnhouse-config`.
- Never log source contents, credentials, secrets or agent transcripts.
- Do not claim performance improvements without benchmark evidence.
- Record significant decisions as ADRs in `docs/decisions/`.
