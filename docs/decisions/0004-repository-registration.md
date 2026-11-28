# ADR 0004: Repository registration and Git access

- Status: accepted
- Date: 2026-11-28

## Context

Spec §3 puts `[[repositories]]` in `config.toml` (human-readable, shareable);
spec §6 defines a `repositories` table with observed Git state. Two sources of
truth would drift unless one is authoritative.

## Decision

- `config.toml` is authoritative for *which* repositories are registered.
  The database stores observed operational state and keeps unregistered rows
  (status `unregistered`) so future snapshot/index tables can reference them.
- CLI edits to `config.toml` use `toml_edit` to preserve comments and
  formatting, are validated before writing, are serialized with an OS advisory
  lock, and are written atomically (temp + rename) only if the file did not
  change since it was read.
- Read-write repository commands reconcile the database with the configuration.
- Git access uses the `git` executable (spec §2 "git CLI adapter initially")
  through the `GitInspector` port, read-only, with `core.fsmonitor=false`,
  `GIT_OPTIONAL_LOCKS=0`, no prompts and a timeout. Remote URLs are
  credential-redacted inside the adapter.
- Registration requires a non-bare Git working tree; a path inside a
  repository resolves to its root; overlapping/nested registrations and
  repositories containing the workspace root are rejected.

## Consequences

- Users may edit `config.toml` by hand; Barnhouse picks the change up on the next command.
- Hand-edited duplicates are surfaced by `doctor` and `repo list` instead of crashing.
- Replacing the Git CLI with a library later only requires a new `GitInspector` implementation.
