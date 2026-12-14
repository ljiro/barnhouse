# Configuration reference

Generated from [`schemas/config.v1.schema.json`](../../schemas/config.v1.schema.json), which is generated from the Rust types: do not edit by hand. Regenerate with `BARNHOUSE_UPDATE_SCHEMAS=1 cargo test -p barnhouse-config`; the test `committed_configuration_reference_is_current` fails when this file is stale.

The file is `.barnhouse/config.toml` in the workspace. Keys the schema does not list are rejected (`additionalProperties: false`), so a configuration that sets a key added in a newer version is refused by an older binary. "Unset" in the Default column means the key is absent unless you add it (the description says what absence means). Barnhouse never rewrites the file on its own.

## Top-level keys

| Key | Type | Default | Description |
|---|---|---|---|
| `version` | integer | required | Configuration format version. Must be 1. |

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
| `incremental` | boolean | `true` | Indexing is always incremental; `false` is not supported (use `barnhouse index --full`). |
| `watch_files` | boolean | `false` | Background file-watching daemon. **Not implemented**; `true` produces a warning. Use `barnhouse watch` (foreground) or `auto_refresh`. |
| `max_parallel_parsers` | integer | `4` | Upper bound on concurrent parser workers (1–64). |
| `max_file_size_bytes` | integer | `2000000` | Files larger than this are recorded but not parsed. |
| `ignore` | array of string | `["node_modules","vendor","dist","build","coverage",".git",".next","target"]` | Directory or file names excluded from discovery, in addition to repository ignore files. |
| `auto_refresh` | boolean | `true` | Keep the index current without `barnhouse index`: re-index files that agent hooks report as edited, and files whose size or modification time changed before answering knowledge queries (both time-bounded). |

## `[context]`

Context compilation settings. Omitted from new configs (defaults apply).

| Key | Type | Default | Description |
|---|---|---|---|
| `default_token_budget` | integer | `8000` | Default estimated-token budget for compiled context packets. |
| `max_token_budget` | integer | `20000` | Hard ceiling for any requested budget. |
| `include_provenance` | boolean | `true` | Provenance is always included; `false` is not supported (warning). |
| `edit_time` | boolean | `true` | Agent hooks add context around file edits: approved memories citing the file before an edit, and what depends on it after. |
| `prompt_time` | boolean | `false` | The prompt hook (`UserPromptSubmit`) adds memories and code matching each prompt. Reads the prompt, in memory only; it is never stored or logged. Off unless set. |
| `session_end_nudge` | boolean | `false` | When an agent that changed files is about to stop (Claude Code `Stop`), tell it once per session how to checkpoint and propose memories for what it learned. The agent writes them; a human approves. Off unless set. |
| `session_orientation` | boolean | `true` | When a session starts with no focused task, Claude Code's `SessionStart` hook prints two lines: how many repositories Barnhouse indexes (ids; those not yet indexed are flagged) and the names of its lookup tools. Read from the configuration and the database only. On unless set to `false`. |
| `similar_commits` | boolean | `false` | Rank files changed by past commits whose messages match the task (read with `git log` at the current snapshot's commit; stored locally as search terms and short subjects). Opt-in: measured gains were not significant on the frozen sets (ADR 0035). |
| `similar_commits_gate` | boolean | `false` | With `similar_commits`, ignore a repository's history for generic tasks: some task word other than a maintenance word ("bump", "typo", "deps" …) must match a few of its commits. Opt-in (ADR 0036). |
| `memory_index` | boolean | `false` | Packets list memories that are not binding as one line each (title and id, to be read with `memory show`) instead of their text. Off unless set. |
| `test_links` | boolean | `false` | Add the source file a matched test file is named after (`x.test.ts` → `x.ts`, `x_test.go` → `x.go`, `test_x.py` → `x.py`). Opt-in (ADR 0036). |
| `one_pass_selection` | boolean | `true` | Decide files and symbols in one ranked pass, combining a file's relevance with its best symbol's, instead of symbols first and the larger value (ADR 0032). On unless set to `false` (ADR 0036). |
| `centred_snippets` | boolean | `false` | Show a long symbol by its signature and the lines holding the most task words, instead of its first lines. Opt-in (ADR 0043). |
| `early_stop` | boolean | `true` | End a packet at the first item (after the fifth) scoring below 70% of the top item's score, instead of filling the budget; mandatory items stay. On unless set to `false`; saves tokens without recall loss in offline evals (ADR 0044, ADR 0059). |

### `[context].ranking`

Weights of the context ranking score (each 0–1; they need not sum to 1).

| Key | Type | Default | Description |
|---|---|---|---|
| `relevance` | number | `0.3` | Match between the task text and the item. |
| `dependency_proximity` | number | `0.25` | Direct hit (1.0) versus reached through a dependency (0.5). |
| `freshness` | number | `0.2` | Fresh evidence scores higher than stale or dirty evidence. |
| `memory_relevance` | number | `0.15` | Match between the task and engineering memory. |
| `source_confidence` | number | `0.1` | Confidence reported for the evidence. |
| `change_frequency` | number | `0.0` | Files that changed often and recently in the repository's history rank higher among the candidates that matched the task. Off (0) by default; reads the commit history even when `similar_commits` is off. |
| `agent_access` | number | `0.0` | Files agents opened on their own initiative in earlier sessions (reads and edits, decayed, not counting files Barnhouse showed them first) rank higher among the candidates that matched the task. Off (0) by default; depends on the current time. |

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

## `[orchestration]`

**Deprecated**: Barnhouse no longer orchestrates agents or merges. Parsed and ignored with a warning; removed in configuration version 2.

| Key | Type | Default | Description |
|---|---|---|---|
| `max_parallel_agents` | integer | `2` | Maximum concurrent implementation agents (1–8; v1 recommends 2). |
| `require_plan_approval` | boolean | `true` |  |
| `require_merge_approval` | boolean | `true` |  |

## `[[repositories]]`

Registered repositories. Paths may be relative to the workspace root or absolute.

| Key | Type | Default | Description |
|---|---|---|---|
| `id` | string | required | Stable repository identifier (slug rules). |
| `path` | string | required | Repository path, relative to the workspace root or absolute. |
| `role` | string (optional) | unset | Free-form role, e.g. "api-service". |
| `languages` | array of string | unset | Languages expected in the repository (hints; detection is automatic). |
