# Configuration reference

Generated from [`schemas/config.v2.schema.json`](../../schemas/config.v2.schema.json), which is generated from the Rust types: do not edit by hand. Regenerate with `BARNHOUSE_UPDATE_SCHEMAS=1 cargo test -p barnhouse-config`; the test `committed_configuration_reference_is_current` fails when this file is stale.

The file is `.barnhouse/config.toml` in the workspace. Keys the schema does not list are rejected (`additionalProperties: false`), so a configuration that sets a key added in a newer version is refused by an older binary. "Unset" in the Default column means the key is absent unless you add it (the description says what absence means). Barnhouse never rewrites the file on its own.

## Editor validation

`barnhouse init` writes `#:schema ./config.schema.json` as the first line of a new `config.toml` and the matching schema to `.barnhouse/config.schema.json` (Taplo and Even Better TOML read the directive; relative paths resolve from the file's directory; no URL, nothing is fetched, and the schema always matches the binary that wrote the file). `barnhouse config migrate` does the same for the file it rewrites, unless it already has a `#:schema` line. An existing config is never changed otherwise: run `barnhouse config schema --install` to write the schema file, then add the printed line at the top yourself. `barnhouse config path` prints the file's location and `barnhouse config validate [FILE]` checks it without opening the database (exit 3 with every diagnostic when invalid).

## Version 1

This reference describes configuration version 2. A `version = 1` file still loads unchanged: it may set keys that were parsed and ignored (the `[orchestration]` table, `indexing.incremental`, `indexing.watch_files`, `context.include_provenance` and the keys removed in ADR 0063), each with a warning. Version 2 rejects them. `barnhouse config migrate` shows the change and rewrites a version 1 file after you confirm; see the [upgrading guide](upgrading.md) and ADR 0065. The version 1 schema stays in [`schemas/config.v1.schema.json`](../../schemas/config.v1.schema.json).

This is the whole configuration file; omitted sections use defaults.

## Top-level keys

| Key | Type | Default | Description |
|---|---|---|---|
| `version` | integer | required | Configuration format version. Must be 2. |

The sections below are tables, except `repositories`, which is an array of tables (`[[repositories]]`).

## `[workspace]`

| Key | Type | Default | Description |
|---|---|---|---|
| `id` | string | required | Stable workspace identifier: lowercase letters, digits, '-' and '_' (max 64). |
| `name` | string | required | Human-readable workspace name. |

## `[storage]`

| Key | Type | Default | Description |
|---|---|---|---|
| `mode` | `"local"` | `"local"` |  |
| `database` | string | `".barnhouse/state/barnhouse.db"` | SQLite database path, relative to the workspace root. |
| `cache` | string | `".barnhouse/cache"` | Cache directory, relative to the workspace root. |

## `[indexing]`

| Key | Type | Default | Description |
|---|---|---|---|
| `auto_refresh` | boolean | `true` | Keep the index current without `barnhouse index`: re-index files that agent hooks report as edited, and files whose size or modification time changed before answering knowledge queries (both time-bounded). |
| `ignore` | array of string | `["node_modules","vendor","dist","build","coverage",".git",".next","target"]` | Directory or file names excluded from discovery, in addition to repository ignore files. |
| `max_parallel_parsers` | integer | `4` | Upper bound on concurrent parser workers (1–64). |
| `max_file_size_bytes` | integer | `2000000` | Files larger than this are recorded but not parsed. |

## `[context]`

Context compilation settings. Omitted from new configs (defaults apply).

| Key | Type | Default | Description |
|---|---|---|---|
| `default_token_budget` | integer | `8000` | Default estimated-token budget for compiled context packets. |
| `max_token_budget` | integer | `20000` | Hard ceiling for any requested budget. |
| `early_stop` | boolean | `true` | End a packet at the first item (after the fifth) scoring below 70% of the top item's score, instead of filling the budget; mandatory items stay. On unless set to `false`; saves tokens without recall loss in offline evals (ADR 0044, ADR 0059). |
| `edit_time` | boolean | `true` | Agent hooks add context around file edits: approved memories citing the file before an edit, and what depends on it after. |
| `prompt_time` | boolean | `false` | The prompt hook (`UserPromptSubmit`) adds memories and code matching each prompt. Reads the prompt, in memory only; it is never stored or logged. Off unless set. |
| `session_end_nudge` | boolean | `false` | When an agent that changed files is about to stop (Claude Code `Stop`), tell it once per session how to checkpoint and propose memories for what it learned. The agent writes them; a human approves. Off unless set. |
| `session_orientation` | boolean | `true` | When a session starts with no focused task, Claude Code's `SessionStart` hook prints two lines: how many repositories Barnhouse indexes (ids; those not yet indexed are flagged) and the names of its lookup tools. Read from the configuration and the database only. On unless set to `false`. |
| `memory_index` | boolean | `false` | Packets list memories that are not binding as one line each (title and id, to be read with `memory show`) instead of their text. Off unless set. |
| `one_pass_selection` | boolean | `true` | Decide files and symbols in one ranked pass, combining a file's relevance with its best symbol's, instead of symbols first and the larger value (ADR 0032). On unless set to `false` (ADR 0036). |

### `[context].ranking`

Weights of the context ranking score (each 0–1; they need not sum to 1).

| Key | Type | Default | Description |
|---|---|---|---|
| `relevance` | number | `0.3` | Match between the task text and the item. |
| `dependency_proximity` | number | `0.25` | Direct hit (1.0) versus reached through a dependency (0.5). |
| `freshness` | number | `0.2` | Fresh evidence scores higher than stale or dirty evidence. |
| `memory_relevance` | number | `0.15` | Match between the task and engineering memory. |
| `source_confidence` | number | `0.1` | Confidence reported for the evidence. |

## `[knowledge]`

Knowledge backend selection. Omitted from new configs (native only).

| Key | Type | Default | Description |
|---|---|---|---|
| `backends` | array of string | `["native"]` | Backends in priority order: `native`, `codebase-memory`. Each request goes to the first usable backend that supports the capability and has the repository indexed. `native` is always the last-resort fallback, even when omitted. |

### `[knowledge].codebase_memory`

Optional codebase-memory-mcp adapter (read-only). Used only when `codebase-memory` is listed in `backends`.

| Key | Type | Default | Description |
|---|---|---|---|
| `command` | string | `"codebase-memory-mcp"` | The user's installed executable: an absolute path, or a bare name looked up on `PATH`. Barnhouse never bundles or installs it. |
| `timeout_seconds` | integer | `30` | Per-call timeout in seconds (1–600). |

## `[activity]`

How much agent activity is kept. Older entries, and entries beyond the cap, are pruned whenever activity is recorded.

| Key | Type | Default | Description |
|---|---|---|---|
| `retention_days` | integer | `14` | Days an entry is kept (1–365). |
| `max_entries` | integer | `50000` | Entries kept per workspace at most (1,000–1,000,000). Hooks enforce the cap every 256 entries, so it can be exceeded by up to 256 between checks. |

## `[retention]`

Ages after which `barnhouse db maintain` deletes stored records. Each is off unless set (1–3650 days). Records tied to an open task or a checkpoint are kept. The activity timeline has its own limits (`[activity]`).

| Key | Type | Default | Description |
|---|---|---|---|
| `packet_days` | integer (optional) | unset | Context packets, by creation. A packet with feedback or a follow-up (child) packet is kept. |
| `feedback_days` | integer (optional) | unset | Context feedback, by creation. |
| `event_days` | integer (optional) | unset | Audit events, by creation. |
| `file_change_days` | integer (optional) | unset | Files reported as changed, by last change. |
| `delivery_days` | integer (optional) | unset | Records of what ended sessions were already given, by delivery. |
| `session_days` | integer (optional) | unset | Ended sessions, by last hook event, with their delivery records. A session with remaining file changes or activity is kept. |

## `[[repositories]]`

Registered repositories. Paths may be relative to the workspace root or absolute.

| Key | Type | Default | Description |
|---|---|---|---|
| `id` | string | required | Stable repository identifier (slug rules). |
| `path` | string | required | Repository path, relative to the workspace root or absolute. |
| `role` | string (optional) | unset | Free-form role, e.g. "api-service". |
| `languages` | array of string | unset | Languages expected in the repository (hints; detection is automatic). |
