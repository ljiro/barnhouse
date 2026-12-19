# 42U4 — A fix hint with every error

Model: **Sonnet** (`implementer`). Size S–M. Migration: none. ADR: none. Read [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first.

## Why (scout report 2026-12-19)
- `Output::error` (`apps/barnhouse-cli/src/output.rs`) prints `error: {err}` on stderr. The JSON envelope is
  `{ "schema_version": 1, "ok": false, "error": { "kind", "message", "diagnostics" } }`.
- `ErrorKind` (`crates/barnhouse-application/src/error.rs`) has: `InvalidInput`, `InvalidConfig`, `NotAWorkspace`, `NotFound`,
  `AlreadyExists`, `Git`, `Busy`, `Backend`, `Storage`, `Io`, `Internal`. Exit codes come from `exit.rs` and are documented in
  `docs/api/cli.md`.
- Some messages carry a fix: NotAWorkspace's says "(run `barnhouse init`)", and config version errors have one. **`Busy` (exit 11),
  `Storage`, `Git`, `Backend` and `Internal` do not.**

## Design (architect, 2026-12-19)
- Add `AppError::hint(&self) -> Option<&'static str>`.
  - Prefer a hint specific to the variant; fall back to one per kind.
  - **Never include untrusted text.** Hints are static strings; the message already carries the details.

| Kind | Hint |
|---|---|
| `Busy` | "another Barnhouse process (an index run or `db maintain`) holds the lock; wait for it to finish (`barnhouse index status` shows a running index)" |
| `Storage` | "run `barnhouse doctor`; `barnhouse db restore <backup>` rolls back to a backup" |
| `Git` | "check that `git` is installed and on PATH (`barnhouse doctor` shows the version)" |
| `InvalidConfig` | "`barnhouse doctor` lists every problem in the configuration" |
| `Backend` | "`barnhouse doctor` checks the configured knowledge backends" |
| `Io` | none, unless a variant knows better |
| `Internal` | "this is a bug: please report it with the output of `barnhouse doctor`" |
| `NotAWorkspace` | none (the message already says what to do) |
| `InvalidInput`, `NotFound`, `AlreadyExists` | none (the message is the fix) |

- **Human output:** a second line, `hint: …`, on stderr, only when a hint exists.
- **JSON:** `error.hint`, a string, present only when a hint exists. `schema_version` stays 1 if `docs/api/cli.md`'s envelope section says
  that new fields are allowed. If the section is silent, add a sentence saying so (new optional fields do not change the version).
- **Out of scope:** MCP error results. They have their own wording, chosen for agents.

## Premise check (first)
1. Quote the envelope section of `docs/api/cli.md` and what it says about adding fields.
2. Every `Busy` source: is it always the index lock? Quote the places that construct it.
3. Grep the tests for assertions on the exact error envelope (`"error":` with `kind` and `message` only). List the ones that will change.

## Correctness bar
- One test per kind that has a hint:
  - human stderr ends with the `hint:` line;
  - JSON has `error.hint`;
  - the exit code is unchanged.
- Kinds without a hint have no `hint:` line and no `error.hint` field.
- No hint repeats text already in its message.
- The gate passes.

## Done when
Gate green; `changelog.d/42U4.md` (Added: "errors show a fix hint; JSON errors carry `error.hint`"); `docs/api/cli.md` updated; board row
`committed`.
