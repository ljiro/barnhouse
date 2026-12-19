# 42U2 — Typed flag values, shell completions, man pages

Model: **Sonnet** (`implementer`). Size M. Migration: none. ADR: none. It changes the public CLI surface; the architect's constraints are below.
It is the first task of the `cli.rs` chain (42U2 → 42C1 → 42C4 → 42U3; one at a time). Read [TEMPLATE.md](../TEMPLATE.md) and
[README.md](README.md) first.

## Why (scout report 2026-12-19; the orchestrator checked exit codes)
- **Hand-checked string flags.** These flags take a fixed set of words but are typed `String` / `Vec<String>` in
  `apps/barnhouse-cli/src/cli.rs`. They are checked by hand in `*_commands.rs` or in the domain:
  - `setup <agent>` (alias `claude`)
  - `setup --scope`
  - `memory propose --type / --category / --scope`
  - `memory update --category`
  - `memory search --type / --status / --category / --scope`
  - `context feedback <rating>`
  - `check --fail-on`
  - `task list --status`, `task update --status`
  - `search --kind / --language`
  - `eval --backends`

  Only `trace --direction` uses `ValueEnum`.
- **Validation gaps:**
  - `memory search --scope` is **not validated** (`scope_kinds: a.scopes.clone()`): a typo silently matches nothing.
  - `repo add --language` accepts any slug (`config/validate.rs`), while `search --language` rejects names outside `Language::ALL`.
  - The setup error text ("use claude-code, cursor, codex or gemini") does not mention the accepted alias `claude`.
- **No `clap_complete` or `clap_mangen`.** `Cargo.toml` has `clap = { version = "4.6.10", features = ["derive", "env"] }`.
- **Exit codes:** clap usage errors and `ErrorKind::InvalidInput` both exit **2** (`exit.rs`). Under `--json`, `main.rs` turns a clap error
  into the `invalid_input` envelope. Typed values therefore keep the exit codes.

## Architect constraints (2026-12-19)
1. **No flag is renamed, and no accepted value is removed.**
   - Every spelling accepted today still parses to the same value, including aliases (`#[value(alias = "claude")]`) and the default values.
   - If today's parsing is case-insensitive somewhere, keep that.
2. **Layering:** clap stays in the CLI. Values that come from domain enums (`MemoryType`, `MemoryStatus`, `MemoryCategory`, `SymbolKind`,
   `Language`, `TaskStatus`, the rating, the setup `Agent` and `Scope`) are parsed by a `value_parser` built from the domain's list of
   values, or by thin CLI enums that map one to one. `barnhouse-domain` must not depend on clap.
3. **Error text:**
   - clap's message ("invalid value … [possible values: …]") replaces the hand-written one;
   - `--json` still gives `invalid_input` with exit 2.
4. **The two gaps:**
   - `memory search --scope` **rejects** unknown values: they never matched anything.
   - `repo add --language` **warns** on stderr for a name outside `Language::ALL` (and `doctor` repeats the warning), but still accepts it:
     existing configs may use custom names.
5. **Completions:** `barnhouse completions <bash|zsh|fish|powershell|elvish>` prints a script to stdout (`clap_complete`).
6. **Man pages:** generated with `clap_mangen` into the committed directory `docs/man/`, the way the config reference is kept:
   - an environment variable such as `BARNHOUSE_UPDATE_MAN=1` regenerates them;
   - a test fails when they are stale.

   `release.yml` copies `docs/man/` into each archive. That needs no binary run, so it also works for the cross-compiled x86_64 macOS
   build.
7. **New dependencies** `clap_complete` and `clap_mangen` are permissively licensed. If 42S1's `deny.toml` is merged, it must pass.

## Premise check (first)
Re-list the fixed-word flags: `grep -n "String" apps/barnhouse-cli/src/cli.rs`, then find the parsing for each. Report any flag the list
above missed, and any accepted spelling it missed.

## Task (one commit per group)
1. `setup`
2. `memory`
3. `context feedback`, `check`, `task`
4. `search`, `eval`
5. the language warning
6. completions
7. man pages, plus the `release.yml` packaging line, plus `docs/api/cli.md`

## Correctness bar
- **For every converted flag, a table-driven test:**
  - every previously accepted spelling parses to the same domain value;
  - one invalid value exits 2 in human mode and gives `invalid_input` under `--json`.
- `barnhouse completions zsh` is non-empty and contains `context`.
- The man-page staleness test passes, and `docs/man/barnhouse.1` exists.
- The gate passes.

## Done when
Gate green. `changelog.d/42U2.md`:
- Added: shell completions, man pages;
- Changed: flag values are checked by the parser and listed in `--help`; `memory search --scope` rejects unknown scopes.

Board row `committed`.
