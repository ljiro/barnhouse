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
- Events carry labels and paths only. Never send prompts, transcripts, file
  contents or credentials; there is no field for them.

The JSON result (`--json`) is `{event_type, session, recorded, ignored, brief}`.
