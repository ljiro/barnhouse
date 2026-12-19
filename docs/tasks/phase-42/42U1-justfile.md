# 42U1 — `justfile` for the flows agents and the user repeat

Model: **Sonnet** (`implementer`). Size S. Migration: none. ADR: none. Read [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first.

## Why
The gate, the concurrency loop, the "before" binary in a scratch worktree, the `shasum` check, schema and fixture regeneration, and the
changelog check exist only as prose in `CLAUDE.md` and `TEMPLATE.md`. Agents retype them every task. Past mistakes: a shared target
directory reused a stale binary, and `$var` did not word-split in zsh. There is no `justfile`, `Makefile` or `xtask` at the root.

## Premise check (first)
`ls justfile Justfile Makefile xtask .cargo/config.toml 2>&1` shows none exist. `which just` (if `just` is missing, still write the file,
and also give each recipe's command in `CONTRIBUTING.md` so nobody needs `just`).

## Task
Write `justfile` at the root with `set shell := ["bash", "-euo", "pipefail", "-c"]` and these recipes. Each puts
`/opt/homebrew/opt/rustup/bin` on `PATH` only if that directory exists.
- `gate`: `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
- `concurrency n="5"`: under `caffeinate -is` when it exists (macOS), run
  `cargo test -p barnhouse-cli --locked --test concurrency -- --test-threads=1` `n` times; stop at the first failure and print which run failed.
- `before-binary rev out`: create a `git worktree` at `rev` in a temporary directory *under `out`'s parent*, build `--release -p barnhouse-cli`
  with its own `CARGO_TARGET_DIR`, copy the binary to `out`, print `rev`, `git rev-parse rev` and `shasum -a 256 out`, then remove the worktree.
- `same-binary a b`: print both sha256 values; exit 1 if they are equal (the stale-target guard in TEMPLATE.md rule 5).
- `schemas`: `BARNHOUSE_UPDATE_SCHEMAS=1 cargo test -p barnhouse-config`
- `fixture version`: `scripts/generate-db-fixture.sh {{version}}`
- `fragments`: `python3 -I -B scripts/check-changelog-fragments.py`
- `clean-pycache`: remove `scripts/__pycache__`

Add a short "Common tasks" section to `CONTRIBUTING.md` listing the recipes with the raw command for each.
Add one line to `docs/tasks/TEMPLATE.md` rule 3 ("or `just gate`"). That line is the only edit to TEMPLATE.md.

## Correctness bar
Run `just --list`, `just gate`, `just fragments`, and `just before-binary HEAD <scratchpad>/bin/test` followed by `just same-binary` on that
binary against itself (must exit 1). Report the outputs. Never run recipes against `/tmp`; use the scratchpad.

## Done when
One commit, board row `committed`. No changelog fragment (developer-only).
