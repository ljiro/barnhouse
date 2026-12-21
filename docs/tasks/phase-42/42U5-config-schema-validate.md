# 42U5 — Editors validate `config.toml`; `config path`, `config validate`

Model: **Sonnet** (`implementer`). Size S. Migration: none. ADR: none (the architect's design is below). Read [TEMPLATE.md](../TEMPLATE.md)
and [README.md](README.md) first.

## Why (scout report 2026-12-19)
- **The schema pointer is not usable.** `to_toml_string` (`crates/barnhouse-config/src/lib.rs`) starts every generated config with the
  comment `# Schema: schemas/config.v{N}.schema.json in the Barnhouse repository.` Editors cannot use that: nothing writes a `#:schema`
  directive. The schemas exist in `schemas/config.v{1,2}.schema.json`, and `barnhouse config schema` prints one.
- **Missing subcommands.** The `config` subcommands are `show`, `schema` and `migrate`. There is no `config path` and no
  `config validate`: today only `doctor` and `config show` validate, and only implicitly.

## Design (architect, 2026-12-19)
- **Offline, versioned with the binary.**
  - `init` and `config migrate` write the matching schema to `.barnhouse/config.schema.json`.
  - The generated config's **first line** is `#:schema ./config.schema.json` (Taplo / Even Better TOML directive), followed by today's
    comment header.
  - No URL: editors then fetch nothing, and the schema always matches the binary that wrote the config.
- **Existing configs are never rewritten** (CLAUDE.md). `barnhouse config schema --install` writes `.barnhouse/config.schema.json` for the
  current version and prints the line the user can add by hand. It never edits `config.toml`.
- **`config path`** prints the absolute path of the workspace config (`--json`: `{ "path": … }`).
- **`config validate [FILE]`** validates the workspace config, or `FILE`, without opening the database.
  - Exit 0 when the config is valid.
  - Exit 3 (InvalidConfig) when it is not, with all diagnostics; JSON gives the usual `invalid_config` envelope.
  - Useful in CI and before `config migrate`.

## Premise check (first)
1. Current Taplo docs: the `#:schema` directive's syntax, that it must come before any key, and that relative paths resolve from the file's
   directory. Quote the URL and the date.
2. Every writer of `config.toml`: `init`, `config migrate`, `barnhouse_config::edit` callers (`repo add`, …). Which use `to_toml_string`?
   `edit` is used for registrations: it must keep the user's text, so the directive line must survive the `toml_edit` round trip. Test that.
3. Does `config show` print the file or a re-rendered config? If it prints `to_toml_string`, decide whether the directive belongs in its
   output (it should not: show is for reading). Report.

## Task
1. The directive and the schema file on `init` and `migrate`.
2. `config schema --install`.
3. `config path`.
4. `config validate`.
5. Docs: `docs/guides/configuration.md`, or wherever the config is documented (find it), and `docs/api/cli.md`.

## Correctness bar
- After `init`:
  - line 1 is `#:schema ./config.schema.json`;
  - `.barnhouse/config.schema.json` equals `barnhouse config schema` for version 2.
- `repo add` (which goes through `edit`) keeps line 1.
- `config migrate` from a v1 fixture writes the v2 schema file.
- No command except `migrate` changes an existing `config.toml` (test: a hand-written config without the directive is byte-identical
  after `init --force`-like paths, `repo add` aside).
- `config validate`: a valid file exits 0; an invalid one exits 3 with diagnostics (human and `--json`).
- The gate passes; `just schemas` leaves `git status` clean.

## Done when
Gate green; `changelog.d/42U5.md` (Added: "`config path`, `config validate`, editor validation for new configs"); board row `committed`.

## Follow-up
- The generic error renderer does not flatten error text (toml errors quote source lines): a hostile `config.toml` can reach the terminal in every command; not fixed here.
