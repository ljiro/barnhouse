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

## Common tasks

A [`justfile`](justfile) wraps the flows below (`just --list`; needs [`just`](https://github.com/casey/just) and `bash`).
You do not need `just`: each recipe's raw command is given here. Put `/opt/homebrew/opt/rustup/bin` on `PATH` if
`cargo` is a Homebrew rustup shim. Recipes run from the repository root.

| Recipe | What it does | Raw command |
|---|---|---|
| `just gate` | fmt, clippy, tests | `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` |
| `just concurrency [n=5]` | the concurrency test `n` times (under `caffeinate -is` if present); stops at the first failure | `cargo test -p barnhouse-cli --locked --test concurrency -- --test-threads=1` (repeat `n` times) |
| `just before-binary <rev> <out>` | release binary of `rev` built in a scratch worktree with its own target directory; prints the commit and sha256 | `<dir>` is a scratch directory next to `<out>` (prefer an `<out>` under the session scratchpad, not inside the checkout): `git worktree add --detach <dir>/src <rev>`, then `(cd <dir>/src && CARGO_TARGET_DIR=<dir>/target cargo build --release -p barnhouse-cli)`, copy `<dir>/target/release/barnhouse` to `<out>`, `shasum -a 256 <out>`, `git worktree remove --force <dir>/src`, `git worktree prune`, remove `<dir>` |
| `just same-binary <a> <b>` | prints both sha256 values; exits 1 if equal (stale-target guard before timing) | `shasum -a 256 <a> <b>` and compare |
| `just schemas` | regenerate `schemas/` and the configuration reference | `BARNHOUSE_UPDATE_SCHEMAS=1 cargo test -p barnhouse-config` |
| `just fixture <version>` | generate `fixtures/databases/schema-v<version>-sample.db` | `scripts/generate-db-fixture.sh <version>` |
| `just fragments` | check the `changelog.d/` fragments | `python3 -I -B scripts/check-changelog-fragments.py` |
| `just clean-pycache` | remove `scripts/__pycache__` | `rm -rf scripts/__pycache__` |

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
