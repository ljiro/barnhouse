# ADR 0065: Configuration version 2 drops the ignored keys

- Status: implemented (0.2.0, unreleased); `barnhouse config migrate` is explicit; version 1 files load as before
- Date: 2026-12-14
- Phase: 40 (roadmap decision 5, approved 2026-12-14)

## Decision

`.barnhouse/config.toml` has two versions. **Version 2** no longer has the
keys that version 1 parsed and then ignored; a version 2 file that sets one
is rejected, naming the key and the fix: ``removed in config version 2; run
`barnhouse config migrate` ``. **Version 1 files keep loading exactly as
before** (every key still accepted, with the existing warnings), so nothing
changes for anyone who does nothing. New workspaces (`barnhouse init`) are
written as version 2.

Keys that are not part of version 2 (read from `Config::warnings`, i.e. every
setting that was "accepted and ignored" in 0.2.0):

| Key | Why it was ignored |
|---|---|
| `[orchestration]` (all keys) | Barnhouse does not orchestrate agents (TARGET_ARCHITECTURE) |
| `indexing.incremental` | Indexing is always incremental |
| `indexing.watch_files` | No background daemon; `barnhouse watch` and `auto_refresh` exist |
| `context.include_provenance` | Packets always carry provenance |
| `context.similar_commits`, `context.similar_commits_gate`, `context.test_links`, `context.centred_snippets` | Removed in [0063](0063-remove-unadopted-features.md) |
| `context.ranking.agent_access`, `context.ranking.change_frequency` | Removed in 0063 |

Everything else is unchanged: version 2 has the same keys with the same
meaning, so a migrated file behaves exactly as the version 1 file did.

## `barnhouse config migrate [--dry-run] [--yes]`

The only way a file moves to version 2; nothing calls it on its own (not
`doctor`, not hooks, not `init` on an existing workspace). It

1. loads the file as it is (a file that does not load is refused and left
   alone);
2. removes the keys above and sets `version = 2` with `toml_edit`, so every
   other key, its order and its comments stay (see limits below);
3. checks the result: the migrated configuration must equal the original with
   the removed settings at their defaults, otherwise nothing is written;
4. shows a line diff and asks (`--yes` skips the question; without a terminal
   and without `--yes` it refuses; `--dry-run` shows the diff and writes
   nothing);
5. under the configuration lock, copies the old file to
   `.barnhouse/backups/config/<UTC time>/config.toml` and replaces
   `config.toml` atomically, only if it still holds what the plan read.

On a version 2 file it says "already version 2" and does nothing.
`barnhouse doctor` mentions the command in `config.deprecations` when a
version 1 file sets a removed key (read-only).

Limits of the edit: a comment on its own line directly above a removed key
goes with that key (`toml_edit` attaches it to the key); an empty table left
behind (for example `[context]` whose only keys were removed) stays, so the
section still exists exactly as before; a trailing comment after
`version = 1` is kept.

## Schemas and docs

`schemas/config.v1.schema.json` is unchanged. `schemas/config.v2.schema.json`
is derived from the same Rust type by deleting the removed properties
(`BARNHOUSE_UPDATE_SCHEMAS=1 cargo test -p barnhouse-config` writes both).
`barnhouse config schema` prints the schema of the version the workspace's
file declares, or of `--config-version N`, or version 2 outside a workspace.
`docs/guides/configuration.md` is generated from version 2 and has a short
"Version 1" section.

## Consequences

- The Rust model still has the fields (version 1 needs them); version 2 is
  enforced by `parse` (a pre-scan of the TOML) and by `to_toml_string`, which
  does not write them. They can go when version 1 support ends.
- A 0.1.0 binary refuses a version 2 file ("supports version 1"). To roll
  back, restore the backup `config migrate` made (or set `version = 1`).
- `indexing.incremental = true` and similar harmless values in a version 1
  file are removed too; they had no effect.

## Not done

- No automatic or silent migration, no migration on `init` of an existing
  workspace, no deletion of version 1 support.
- Not measured: nothing here changes a packet or a hot path.
