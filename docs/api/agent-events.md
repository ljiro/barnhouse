# Agent events (schema version 1)

Agent-agnostic intake for session continuity. Adapters (such as the Claude
Code hooks adapter) translate their client's format into these events; any
other agent or script can send them directly:

```sh
barnhouse events ingest < event.json
```

```json
{
  "schema_version": 1,
  "event_type": "FILES_MODIFIED",
  "session_id": "run-7",
  "client": { "kind": "my-agent", "version": "0.3" },
  "occurred_at": "2026-11-30T10:00:00.000Z",
  "payload": { "paths": ["/abs/path/to/repo/src/a.ts", "api:src/b.ts"], "tool": "edit" }
}
```

| `event_type` | `payload` | Effect |
|---|---|---|
| `SESSION_STARTED` | `source?` | Creates or reactivates the session (keyed by `client.kind` + `session_id`); returns the focused task's recovery brief |
| `FILES_MODIFIED` | `paths` (1–100), `tool?` | Records each path inside a registered repository (absolute, or `repo:relative/path`); others are ignored and counted |
| `FILES_READ` | `paths` (1–100), `tool?` | Adds a `file_read` entry to the [activity timeline](../decisions/0012-agent-activity.md) for each path inside a registered repository |
| `TOOL_USED` | `tool`, `path?` | Adds a `tool_used` entry (e.g. a search or shell command); `path` is the directory searched and is kept only if it is inside a registered repository |
| `SESSION_ENDED` | `reason?` | Marks the session ended |

Rules:

- `schema_version` must be `1`; unknown `event_type`s and unknown fields
  (top level or payload) are rejected with `invalid_input` (exit 2).
- `client.kind`: 1–64 lowercase letters, digits, `-`, `_`. `session_id`,
  `client.version`, `source`, `reason`, `tool`: 1–128 printable characters.
  Paths: up to 1,024 characters.
- `occurred_at` is optional (default: now).
- Paths inside `.git`, with `..` segments, or outside every registered
  repository are not recorded.
- Work is attributed to the task focused at the time (`barnhouse task start`).
- Every event also adds entries to the activity timeline (`barnhouse activity`),
  kept for 14 days, at most 50,000 entries. Change both with
  `[activity] retention_days` and `max_entries` in `config.toml`.
- Events carry labels and paths only. Never send prompts, transcripts, file
  contents, search patterns, command text or credentials; there is no field
  for them.

The JSON result (`--json`) is `{event_type, session, recorded, ignored, brief}`.
