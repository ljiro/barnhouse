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
  adapters (CLI, MCP, terminal interfaces, hooks) contain no business logic; domain types never depend
  on SQLite, CLI, MCP or HTTP.
- Typed errors (`thiserror`) in libraries; validate all external input.
- `unsafe` is forbidden workspace-wide.
- No `unwrap`/`expect` outside tests.
- Database changes: add a new numbered file in `migrations/` and register it in
  `crates/barnhouse-database/src/migrations.rs`. Never edit an applied
  migration — checksums are verified on open. Then generate a fixture of the
  new schema with `scripts/generate-db-fixture.sh <version>` so migrations are
  tested against real data.
- Config schema changes: regenerate `schemas/config.v1.schema.json` and `config.v2.schema.json` (the reference `docs/guides/configuration.md` too) with
  `BARNHOUSE_UPDATE_SCHEMAS=1 cargo test -p barnhouse-config`.
- Changing extraction output or bumping a Tree-sitter grammar requires bumping
  `PARSER_VERSION` in `crates/barnhouse-parsers/src/lib.rs` so stored files are re-parsed.
- New dependencies must have permissive licenses; record them in `THIRD_PARTY_NOTICES.md`.
- Never log source contents, credentials, secrets or agent transcripts.
- Do not claim performance improvements without benchmark evidence: run
  `scripts/benchmark.sh` before and after, and publish both (see
  `docs/performance/`).
- Record significant decisions as ADRs in `docs/decisions/`.
- Build output under `target/` grows to several GB; `cargo clean` reclaims it.
