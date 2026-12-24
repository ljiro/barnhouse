# CLI reference

Every implemented command is listed here; `barnhouse help <COMMAND>` gives
the full flags.

## Global options

| Option | Description |
|---|---|
| `-w, --workspace <PATH>` | Workspace root (env `BARNHOUSE_WORKSPACE`). Default: nearest workspace at or above the current directory, which is used only if you own it and have trusted it (`barnhouse workspace trust`, [ADR 0075](../decisions/0075-workspace-trust.md)); a workspace given here is never checked. |
| `--json` | Print one JSON document to stdout. |
| `-q, --quiet` | Print errors only. |
| `-v` (repeatable) | Log verbosity: `-v` info, `-vv` debug, `-vvv` trace. Logs go to stderr. `BARNHOUSE_LOG` overrides the filter. |

## Environment variables

| Variable | Effect |
|---|---|
| `BARNHOUSE_WORKSPACE` | Workspace root, as `--workspace` (the flag wins). |
| `BARNHOUSE_CONFIG_DIR` | Directory of the per-user trust record `trusted-workspaces.toml` (absolute path; a relative one is an error). Default on Unix `$XDG_CONFIG_HOME/barnhouse` (when absolute) else `~/.config/barnhouse`, on Windows `%APPDATA%\barnhouse`. Tests and scripts set it so that they never touch the real file. |
| `BARNHOUSE_LOG` | Log filter for stderr, `RUST_LOG` syntax (e.g. `barnhouse=debug`); replaces the filter chosen by `-q` / `-v`. An invalid value falls back to the flags. |
| `BARNHOUSE_DIAG_FILE` | Path of a file to append diagnostic JSON lines to (created if missing; several processes may share it). Records: a refresh that left paths queued (process id, repository, reason, elapsed time, up to 50 paths) or an edit refresh that failed; write transactions that waited or were held 250 ms or more (`tx_wait`, `tx_hold`, with `file:line`); SQLite giving up after its 5 s busy timeout (`busy_timeout`); per-repository index lock waits and holds of 250 ms or more and every refusal (`index_lock_wait`, `index_lock_hold`, `index_lock_refused`). Nothing extra is printed. Unset, nothing is timed or written. |
| `BARNHOUSE_DIAG_MIN_MS` | With `BARNHOUSE_DIAG_FILE`: the threshold in milliseconds for the `tx_wait`, `tx_hold`, `index_lock_wait` and `index_lock_hold` records (default 250; a value that is not a whole number is ignored). |

## Commands

| Command | Description |
|---|---|
| `barnhouse init [PATH] [--id ID] [--name NAME]` | Initialize a workspace. Never overwrites an existing one. |
| `barnhouse workspace status` | Identity, paths, schema version, configured repository count. |
| `barnhouse workspace trust [PATH] [--yes]` | Trust a workspace on this computer (ADR 0075). Without `--workspace`, commands, hooks and `mcp serve` use a workspace found from the current directory only if you own it (Unix: `.barnhouse` and `config.toml` owned by you, not writable by others, not links) and have trusted it. `PATH` is a workspace root; default `--workspace`, else the workspace found from the current directory (owner check only). Shows the root, the config path, every repository with its resolved path (flagged when outside the workspace), the program `knowledge.codebase_memory.command` when `codebase-memory` is a backend, and whether the prompt hook is on; then asks (`[y/N]`). Without a terminal it is refused unless `--yes`. A workspace you do not own is refused with exit 16 (no override); a config that does not validate is refused with exit 3. Already trusted: "Already trusted", exit 0. `--json`: `{"root", "added"}`. `init` trusts the workspace it creates. |
| `barnhouse workspace untrust [PATH]` | Stop trusting a workspace; the directory may be gone (then give its absolute path). No question, no owner check; exit 0 and "Not trusted" when it was not listed. `--json`: `{"root", "removed"}`. |
| `barnhouse workspace trusted` | The trust file's path, the trusted roots with their time and whether each still exists, and why the file is not used when it is not (exit 0). `--json`: `{"file", "problem", "workspaces": [{"root", "trusted_at", "exists"}]}`. |
| `barnhouse repo add <PATH> [--id ID] [--role ROLE] [--language L]...` | Register a Git working tree. A subdirectory resolves to its repository root (with a warning). Paths inside the workspace are stored relative (`./name`); others absolute. |
| `barnhouse repo list` | Registered repositories with live branch, head, change counts. Refreshes stored metadata. |
| `barnhouse repo status <ID>` | Detailed status: branch, head, upstream ahead/behind, default branch, remotes (credentials redacted), changes. |
| `barnhouse repo remove <ID>` | Unregister. Never touches repository files; history is kept with status `unregistered`. |
| `barnhouse index [REPO...] [--full]` | Incrementally index all (or the named) repositories. Progress goes to stderr on a terminal. Ctrl-C cancels at a consistent point (press twice to exit immediately); the previous snapshot stays current and the next run reuses finished work. `--full` re-reads and re-parses everything. Waits up to 5 s for an edit refresh holding the repository's lock, then refreshes paths that hooks queued while it ran. |
| `barnhouse index status [REPO...]` | Read-only: current snapshot (commit, branch, files, symbols), per-language coverage, parse errors, last run if not current, and freshness: `fresh` (at HEAD and matching the working tree, including indexed uncommitted changes), `stale` (HEAD or parser changed), `dirty` (files changed since indexing; `changed_files` counts them), `never_indexed`, `unavailable`. `queued` counts paths waiting to be re-indexed. |
| `barnhouse index refresh [PATH...] [--repo R] [--budget-ms N]` | Re-index only the given files (absolute, relative to the current directory, or `repo:path`) plus paths already queued, without walking repositories. Deleted, ignored or secret-like paths are removed from the index. Never waits for a running index (`deferred`: the holder picks the paths up); HEAD or parser changes trigger an incremental walk (`full index`). Unfinished paths stay queued. |
| `barnhouse watch [REPO...] [--interval-ms N]` | Foreground: every interval (default 1000 ms), compare indexed files' size and mtime, untracked files and HEAD with the working tree and re-index what changed; prints one line per refresh. Polls; does not use file-system events. Ctrl-C stops. |
| `barnhouse config show` | Effective configuration (defaults applied), TOML or `--json`. |
| `barnhouse config schema [--config-version N \| --install]` | JSON Schema for `config.toml`: of version N (1 or 2), else of the version the workspace's file declares, else of the current version (2). `--install` writes the current version's schema to `.barnhouse/config.schema.json` and prints the `#:schema ./config.schema.json` line to add to an existing `config.toml` by hand; it never edits `config.toml`. `config migrate` writes the schema file before it replaces `config.toml`; if the replace then fails, the schema file is a harmless orphan. |
| `barnhouse config path` | Absolute path of the workspace's `config.toml` (`--json`: `{ "path": … }`). |
| `barnhouse config validate [FILE]` | Parse and validate the workspace's `config.toml`, or `FILE`, without opening the database. Exit 0 when valid (warnings go to stderr), exit 3 with every diagnostic when not (`--json`: the `invalid_config` envelope). A missing or unreadable `FILE`, a file that is not a regular file (FIFO, device) or is larger than 1 MiB exits 8 (I/O). Output is flattened to one line per message. Useful in CI and before `config migrate`. |
| `barnhouse config migrate [--dry-run] [--yes]` | Rewrite a version 1 `config.toml` as version 2 (ADR 0065): removes the keys that were parsed and ignored, keeps the rest, shows the diff, asks (or `--yes`), backs the old file up under `.barnhouse/backups/config/` and writes under the configuration lock. `--dry-run` writes nothing. On version 2 it says so and does nothing. Never runs by itself. |
| `barnhouse search <QUERY>... [--files] [--kind K] [--repo R] [--language L] [--path P] [--limit N] [--cursor C] [--max-tokens N]` | Search symbols (default) or file paths across all indexed repositories. `--max-tokens` keeps the leading results whose printed form fits (estimated). All words must match as case-insensitive substrings; exact names rank first. Each result shows location, evidence class and freshness |
| `barnhouse symbol <QUALIFIED_NAME> [--repo R]` | Exact, case-sensitive lookup, e.g. `UserService.find` |
| `barnhouse trace <TARGET> [--direction outgoing\|incoming\|both] [--depth N] [--limit N] [--max-tokens N]` | Dependencies of a file or symbol. Files, types and constants: imports within one repository (TS/JS relative imports; Python relative and absolute imports; packages as external nodes). Functions, methods and classes: calls (`CALLS`), resolved through imports and `self`/`this` (derived) or a unique name (inferred). codebase-memory-mcp, when enabled, answers symbol traces for its languages first |
| `barnhouse impact <TARGET>... [--depth N] [--limit N] [--max-tokens N]` | Reverse dependencies, transitively: importers of files; callers of symbols plus importers of their file |
| `barnhouse impact --tests [REPOSITORY]... [--since REV]` | Test files that import the working tree's changes (with `--since`, the branch's), directly or transitively, or "run everything" with the reason. Static imports only (ADR 0039) |
| `barnhouse memory propose --type T --title X (--content C \| --content-file F) [--category observed\|derived\|learned] [--scope S] [--repo R] [--package-path P] [--task ID] [--session ID] [--source S]... [--note N] [--confidence 0-1] [--supersedes ID] [--author NAME] [--approve]` | Propose a memory as the local user (approved immediately with `--approve`). `--scope` is `workspace`, `repository`, `package`, `task` or `session`, inferred from the other flags when omitted. A `--package-path` containing `*` or `**` is a glob (`packages/*/src`). Warns about up to three possibly duplicate or conflicting memories and weak wording or evidence; nothing is blocked |
| `barnhouse memory update <ID> [--title] [--content\|--content-file] [--category] [--confidence\|--clear-confidence] [--source S]... [--author NAME]` | Propose a new version; the approved version is unchanged until the new one is approved. `--source` replaces all sources |
| `barnhouse memory approve <ID> [--reason]` / `reject <ID> --reason` | Decide a proposal. A lineage id decides its single open proposal |
| `barnhouse memory show <ID>` | Content, sources, decision and version history |
| `barnhouse memory search [WORDS]... [--type] [--status\|--all] [--category] [--scope] [--repo] [--limit] [--cursor]` | Stemmed full-text search (all words; if none match, any word, with a `note`); approved memories by default |
| `barnhouse memory verify` | Re-check cited files and symbols against the current index; marks memories `verified`, `stale` or `unverified` |
| `barnhouse memory audit [--strict]` | Read-only: lint warnings, memories marked stale, and approved or proposed pairs that look possibly duplicate or possibly conflicting (wording overlap, not proof). Also advisory `usage` findings: approved memories never delivered to an agent in the last `[activity] retention_days` days (skipped while no memory has been delivered at all) and memories rated irrelevant more often than useful (at least 3 ratings). Exits 7 only with `--strict` and something to report; `usage` findings never count ([ADR 0052](../decisions/0052-memory-usage-counts.md)) |
| `barnhouse memory export [--dir DIR] [--check] [--prune]` | Write approved memories as Markdown files (default `.barnhouse-context/memories`); never overwrites files with changes not imported; `--check` exits 14 when out of date |
| `barnhouse graph [TARGET] [--depth 1-3] [--dot]` | A file's or symbol's neighbourhood (what uses it and what it uses) as two trees, JSON or Graphviz DOT; without a target, the repository graph ([ADR 0022](../decisions/0022-graph-view-and-session-attribution.md)) |
| `barnhouse setup AGENT [--scope project\|local\|user] [--dry-run] [--yes] [--remove] [--instructions] [--program PATH] [--per-project]` | Add (or `--remove`) Barnhouse's MCP server and, for `claude-code`, its hooks in the agent's files (`claude-code`, `cursor`, `codex`, `gemini`, `opencode`; OpenCode's global config and non-strict-JSON configs are never written, the `opencode mcp add` command is printed instead, [OpenCode](../integrations/opencode.md)); `--instructions` also writes a short "when to use Barnhouse" block between marker comments into `CLAUDE.md`, `AGENTS.md` (Codex, OpenCode), `GEMINI.md` or `.cursor/rules/barnhouse.mdc` (`--remove` strips only that block; [file locations](../integrations/claude-code.md#instructions-block-optional)); prints a diff, writes only after confirmation or `--yes`, backs up to `.barnhouse/backups/setup/` ([ADR 0020](../decisions/0020-setup-and-releases.md)). `--per-project` (only `gemini` and `opencode` with `--scope user`; not with `--remove`; any other agent or scope is an error naming ADR 0073 and 0075) writes Gemini's user-scope entry, or prints OpenCode's `opencode mcp add` command, without `--workspace`, so the server serves the project it starts in when that project's workspace is trusted ([Gemini CLI](../integrations/gemini.md), [OpenCode](../integrations/opencode.md), [ADR 0075](../decisions/0075-workspace-trust.md)). The workspace's review (as `workspace trust` shows it) and the plan line `trust: <workspace>` come first, and the workspace is trusted only after you confirm (or pass `--yes`); `--dry-run` and a declined prompt record nothing, but `--dry-run` still runs the owner check, reads the trust file and parses the configuration, and fails like the real run. `--json` adds `trusted: {root, added}` |
| `barnhouse check [--base REV] [--repo REPO]... [--memories DIR]... [--no-consumers] [--fail-on SEVERITY] [--markdown]` | Report approved memories citing changed files and their consumers in other repositories; exits 15 with `--fail-on` when a finding is at least that severe ([CI guide](../guides/ci.md)) |
| `barnhouse changes [--repo REPO]... [--dependents]` | What changed between each repository's previous and current index: files by content, symbols by definition hash (a moved function is unchanged; a type is listed only if its own declaration changed, otherwise its changed members are). `--dependents` adds importers and callers of what was modified; removed code is not traced, which a warning says ([ADR 0023](../decisions/0023-change-intelligence.md)) |
| `barnhouse memory capture docs [--repo REPO]... [--dry-run]` | Propose memories from `CLAUDE.md`, `AGENTS.md`, `CONTRIBUTING.md` sections and ADR decisions (read-only; re-runs recognise what was captured) |
| `barnhouse memory capture reviews --repo REPO [--limit N] [--dry-run]` | Propose memories from recent pull-request review comments, read with your `gh` login (the only command that uses the network); reviewer identities are not stored |
| `barnhouse memory import [--dir DIR] [--dry-run]` | Read memory files as proposals (never approved); recognises unchanged, pending, outdated and duplicate memories; exits 2 if a file is invalid |
| `barnhouse context compile <TASK>... [--repo R]... [--budget N] [--seed T]... [--no-memories] [--no-code] [--no-dependencies] [--task-ref ID] [--session ID] [--role R] [--no-store]` | Compile a bounded context packet: Markdown for agents, `--json` for the full packet with scores, reasons, provenance and exclusions. `--no-store` does not keep it (no explain, expand or feedback) |
| `barnhouse context explain <PACKET>` | Score breakdown, reasons, exclusions and feedback of a stored packet |
| `barnhouse context expand <PACKET> [--tokens N]` | Recompile with more budget (default: double), linked to the original; lists added items |
| `barnhouse context feedback <PACKET> <ITEM_KEY> useful\|irrelevant\|missing [--note]` | Record retrieval feedback (`missing` accepts keys not in the packet) |
| `barnhouse eval <DATASET.json> [--budget N] [--backends B,...]` | P@5, R@10, MRR, duplicate rate, tokens and latency for packets versus a grep-style baseline. `--backends` overrides `knowledge.backends` for the run (native is appended); the report lists the order and the backends used |
| `barnhouse backends` | Knowledge backends in priority order: health, version, capabilities and the repositories each has indexed |
| `barnhouse map` | Repositories and inferred links between them: package imports matched to the repository whose `package.json` declares the package; HTTP calls matched to routes by method and normalized path. File-and-line evidence per link |
| `barnhouse ui` | Full-screen dashboard (needs a terminal; [guide](../guides/terminal-interfaces.md)): `1` Overview · `2` Map · `3` Explore (`/` search, `Enter` trace, `i` incoming) · `4` Memory (`a` approve, `x` reject, `t` toggle) · `5` Tasks · `6` Context (recent packets, `/` compile) · `7` Activity (live, `p` pause) · `8` Graph (`g` on an Explore result) · `r` refresh · `q` quit |
| `barnhouse activity [--limit N] [--follow]` | Agent activity timeline, oldest first: MCP tool calls (input summary, results, packet handed over), files read and edited, searches and commands reported by hooks, context given at session start. `--follow` keeps printing new entries (with `--json`, one JSON object per line). Entries are kept 14 days, at most 50,000 per workspace; set `[activity] retention_days` and `max_entries` in `config.toml` to change this |
| `barnhouse shell` | Prompt with slash commands (`/help`, `/map`, `/link <from> <to>`, `/search`, `/trace`, `/memories pending`, `/approve`, `/recover`, `/context`, `/activity`, `/packets`, `/packet`, `/ui`, …); plain text searches symbols. With piped stdin, runs one command per line without prompt or colours |
| `barnhouse task create <TITLE>... [--description D] [--repo R]... [--start]` | Record a task; `--start` marks it in progress and focuses it |
| `barnhouse task list [--status S]... [--all] [--limit N]` | Open, in-progress and blocked tasks by default; `*` marks the focused one |
| `barnhouse task show [ID]` / `start <ID>` | Details (checkpoints, sessions, changed files; default: focused) / mark in progress and focus |
| `barnhouse task update <ID> [--title] [--description] [--status S] [--outcome O]` | Closing (`done`, `cancelled`) the focused task clears the focus |
| `barnhouse task checkpoint [ID] --summary S [--next STEP]...` | Record progress and next steps with the current Git state of the task's repositories |
| `barnhouse task recover [ID]` | Recovery brief: latest checkpoint, files changed since, Git drift, task memories |
| `barnhouse session list [--active] [--limit N]` | Agent sessions reported by hooks or `events ingest` |
| `barnhouse events ingest` | Record one agent event from stdin ([agent-events.md](agent-events.md)) |
| `barnhouse hooks claude-code run` | Claude Code hook entry point (stdin); always exits 0 ([guide](../integrations/claude-code.md)) |
| `barnhouse completions <bash\|zsh\|fish\|powershell\|elvish>` | Print a shell completion script to stdout, e.g. `barnhouse completions zsh > ~/.zfunc/_barnhouse`. Needs no workspace. Completes subcommands, flags and the fixed values below. |
| `barnhouse hooks claude-code settings [--program PATH]` | Print hook settings to merge into Claude Code settings; writes nothing |
| `barnhouse mcp serve [--agent NAME]` | MCP server over stdio for coding agents (no network listener). Callers are recorded as agents: they can propose memories and record packets and feedback, never approve. See [MCP_TOOLS.md](MCP_TOOLS.md) |
| `barnhouse doctor` | Read-only health checks, by check id: `config.valid`: configuration parses and validates; `config.deprecations`: deprecated settings in `config.toml` (warning); `layout.directories`: workspace directories exist; `layout.contained`: paths stay inside the workspace layout; `database.open`: database opens; `database.schema`: schema version is current; `database.integrity`: SQLite integrity check passes; `database.foreign_keys`: no foreign key violations; `database.fts5`: SQLite has FTS5 (warning otherwise); `database.size`: database size and reclaimable space (warning when `db maintain` would help); `workspace.record`: the workspace record matches the configuration; `git.available`: Git runs; it warns when Git is older than 2.45 (`GIT_NO_LAZY_FETCH` protection against lazy fetches is off; Barnhouse still works); `git.untracked_cache`: repositories with many directories use Git's untracked cache (warning with the commands to run yourself); `repositories.paths`: registered paths are reachable; `repositories.languages`: language names in `[[repositories]]` that Barnhouse does not index (warning, only present when there are any); `repositories.overlap`: no registered repositories overlap; `repositories.records`: database records match `config.toml` (warning); `index.coverage`: every repository has an index snapshot (warning); `index.freshness`: no repository's index is behind its `HEAD` (it names the `barnhouse index <repo>` fix) and no deferred edit has waited in the refresh queue for more than 10 minutes (fix: `barnhouse db maintain`); read-only, never takes the index lock (warning); `backups.size` (skips the size comparison when the database size cannot be read): count and bytes of Barnhouse's automatic backups per kind (pre-migration, pre-restore, setup, config), a warning when they total more than the database or 1 GiB (fix: `db maintain --prune-backups`); `integrations.agents`: agent configurations that mention Barnhouse are current (warning); `workspace.trust`: whether this workspace is trusted on this computer (a workspace used through `--workspace` and not listed passes, saying that hooks and MCP servers without `--workspace` ignore it; a trust file that cannot be used warns); `mcp.handshake`: `initialize` and `tools/list` work; `backend.codebase_memory`: the optional backend, only when it is configured (warning only). |
| `barnhouse db backup <DEST>` | Consistent copy of the workspace database (`VACUUM INTO`). Never overwrites; refuses destinations inside registered repositories. |
| `barnhouse db maintain [--dry-run] [--prune-backups[=N]]` | Remove index data nothing refers to (old file versions, abandoned snapshots, removed repositories), optimize the full-text indexes and compact the database (`VACUUM`). Ends agent sessions idle for 24 hours. Memories, tasks and activity are kept; context packets, feedback, events, file changes, delivery records and sessions are deleted only by age under `[retention]` (`packet_days`, `feedback_days`, `event_days`, `file_change_days`, `delivery_days`, `session_days`; unset by default), never when tied to an open task or checkpoint. `--dry-run` reports what would be removed. `--prune-backups[=N]` (N defaults to 2; write `=N` to give a value) also deletes Barnhouse's automatic backups beyond the newest N of each kind: `.barnhouse/state/backups/pre-migration-*.db` and `pre-restore-*.db` (next to the database), and the per-run directories under `.barnhouse/backups/setup/` and `.barnhouse/backups/config/`. Only exact name shapes count (a timestamp such as `20261201T000000000Z` in file names, `2026-12-01T00-00-00-000Z` for directories); other files and directories there, and files written by `db backup <dest>`, are never listed or deleted. The newest backup of a kind is always kept, so `--prune-backups=0` acts as `=1`. A backup directory that is a symbolic link is refused (an error). A directory that cannot be read makes the command fail before deleting anything. A deletion that fails is listed (`data.backups.failed`, an array of `[path, reason]` pairs), the rest goes on, and the command prints its normal output (with `--json`, the normal envelope) and then exits 8. Ancestor directories are not checked for links and check-then-delete is not atomic: this assumes no hostile local writer to `.barnhouse/`; a file you saved under exactly a backup name shape in those directories would be pruned. With `--dry-run` it only lists them. `--json` adds a `backups` object (`dry_run`, `keep`, `kept`, `deleted`, `bytes_freed`); without the flag the output is unchanged. |
| `barnhouse db restore <SRC> --yes` | Replace the workspace database with a validated backup of the same workspace. Writes a pre-restore copy to `.barnhouse/state/backups/`, then applies pending migrations. Refused while an index run holds a lock (exit 11). |

### Fixed-value flags

These flags take a fixed set of words. The parser checks them, `--help` lists them (`[possible values: ...]`) and the completions offer
them; an invalid value is a usage error (exit 2; under `--json` an `invalid_input` envelope). Values are case-sensitive.

| Flag | Values |
|---|---|
| `setup <AGENT>` | `claude-code` (alias `claude`), `cursor`, `codex`, `gemini`, `opencode` |
| `setup --scope` | `project` (default), `local`, `user` |
| `memory propose --type`, `memory search --type` | the memory types |
| `memory propose --category`, `memory update --category`, `memory search --category` | `observed`, `derived`, `learned` (`propose` defaults to `learned`) |
| `memory propose --scope`, `memory search --scope` | `workspace`, `repository`, `package`, `task`, `session` (`search` used to ignore an unknown scope and match nothing; it is now rejected) |
| `memory search --status` | `proposed`, `approved`, `rejected`, `superseded` |
| `context feedback <RATING>` | `useful`, `irrelevant`, `missing` |
| `check --fail-on` | `high`, `medium`, `low` |
| `task list --status`, `task update --status` | `open`, `in_progress`, `blocked`, `done`, `cancelled` |
| `search --kind`, `search --language` | the symbol kinds and the indexed languages |
| `eval --backends` | a comma-separated order of known backends (spaces ignored; unknown and repeated names are rejected) |

`repo add --language` still accepts any name (existing configs may use custom ones) but prints a warning on stderr for a name outside
the indexed languages; `doctor` repeats it as `repositories.languages`.

### Man pages

`docs/man/` holds one page per command (`barnhouse.1`, `barnhouse-memory.1`, `barnhouse-memory-propose.1`, ...), generated from the
command definitions without a binary run, and copied into each release archive as `man/`. Regenerate after changing flags:
`BARNHOUSE_UPDATE_MAN=1 cargo test -p barnhouse-cli man`; a test fails when they are stale. The pages carry no version number.

### Memory references and sources

`<ID>` is a full version id, a lineage id, or the **last** 6+ characters of
either (shown as the short id). Sources: `repo:path`, `repo:path:12`,
`repo:path:12-30`, `repo:path#Qualified.Name`, `repo@<commit>`,
`https://…`, `memory:<id>`; `--note` adds a free-text source. Types:
`architecture_decision`, `technical_constraint`, `repository_convention`,
`package_convention`, `api_contract`, `implementation_learning`, `known_bug`,
`task_outcome`, `operational_knowledge`.

### Context packets

Item keys: `symbol:repo:path#Qualified.Name`, `file:repo:path`, `memory:<lineage id>`.
Packets are stored without source snippets. Evaluation datasets:

```json
{"version": 1, "cases": [
  {"id": "paginate-users", "task": "Add pagination to listUsers",
   "repositories": [], "relevant": ["backend:src/users/service.ts"]}
]}
```

### Targets

`trace` and `impact` accept `repo:path/to/file.ts`, `repo:path/to/file.ts#Qualified.Name`,
`repo#Qualified.Name`, or a bare `Qualified.Name` (rejected with candidates if
it exists in several places).

### Knowledge responses (`--json`)

Requests are routed as described in `docs/integrations/codebase-memory.md`
(each repository's symbol search goes to the first backend that has it
indexed; other requests fall through to native when a backend cannot answer).

`search`/`symbol`: `data.backend` (comma-separated when several answered), `data.items[]` (evidence with `backend`,
`backend_version`, `repository_id`, `path`, `lines`, `source_state`,
`evidence` = `observed`/`derived`/`inferred`/`contract`, `method`,
`confidence` (only when the backend supplies one), `freshness`, `summary`),
`data.next_cursor`, `data.warnings`. `trace`/`impact`: `data.steps[]` (`from`,
`to`, `relationship`, `depth`, `evidence`), `data.total` (absent when truncated
at `--limit`), `data.notes` (backend caveats), `data.warnings`.

## Configuration warnings

Deprecated or not-yet-implemented settings (`[orchestration]`, `context.include_provenance = false`,
`indexing.watch_files = true` (use `barnhouse watch`), `indexing.incremental = false`,
`[knowledge.codebase_memory]` settings without `codebase-memory` in
`knowledge.backends`) never fail a
command. They appear in `workspace status` (`warnings`), as the
`config.deprecations` doctor check, and on stderr for `config show`. Files are
never rewritten automatically.

## JSON envelope (schema_version 1)

```json
{ "schema_version": 1, "ok": true,  "data": { ... } }
{ "schema_version": 1, "ok": false, "error": { "kind": "invalid_config", "message": "...", "diagnostics": [ { "key": "...", "message": "..." } ] } }
```

New optional fields may be added to the envelope without changing `schema_version`. `error.hint` is one example: a
single-line, fixed suggestion for fixing the error. It is present only for some kinds (`busy`, `storage`, `git`, `invalid_config`,
`backend`, `internal`, `untrusted_workspace`), never repeats the message and never contains paths or titles. Human output prints it as a `hint: ...` line
after `error: ...` on stderr. Exit codes are unchanged. MCP error results are separate and carry no hint.

Error `kind` values: `invalid_input`, `invalid_config`, `not_a_workspace`,
`not_found`, `already_exists`, `git`, `busy`, `backend`, `storage`, `io`, `internal`,
`untrusted_workspace` (exit 16: a workspace found from the current directory is not owned by you or not trusted).

## Context around edits

`barnhouse context file <PATH> [--no-dependents] [--max-tokens N]` lists approved memories that
cite a file (or one of its symbols) and what depends on it: importers,
callers of symbols whose definition changed since the previous index, and
HTTP clients of routes it defines. The Claude Code hooks give the same before
and after each edit, once per session ([ADR 0016](../decisions/0016-edit-time-context.md));
`[context] edit_time = false` turns that off, `prompt_time = true` adds
prompt-matched context (the prompt is never stored), and `session_end_nudge = true`
asks the agent once per session, before it stops, to propose memories for
what it learned ([ADR 0018](../decisions/0018-knowledge-capture.md)).

## Sharing memory

`barnhouse memory export` writes one `<lineage-id>.md` per approved memory:
TOML front matter between `+++` lines, then `# <title>` and the content
([ADR 0017](../decisions/0017-shareable-memory.md)). Commit the directory and
review changes like code. `barnhouse memory import` turns files into
proposals; approve them with `barnhouse memory approve`. Export leaves alone
any file holding changes this workspace has not imported, or an open
proposal.

## Keeping the index current

With `indexing.auto_refresh = true` (the default):

- `FILES_MODIFIED` events (`barnhouse events ingest`, the Claude Code
  `PostToolUse` hook) re-index the recorded files within 1.5 s; the JSON
  result of `events ingest` includes `index_refresh`.
- `search`, `symbol`, `trace`, `impact`, `context file` and `context
  compile` / `expand` first re-index files whose size or mtime changed, new
  untracked files and HEAD changes (within 2 s). Since migration 0017 only
  files Git reports or hides (assume-unchanged, skip-worktree) and files
  indexed while Git could not vouch for them are compared; in repositories
  whose Git attributes use `filter` (including Git LFS), `ident` or
  `working-tree-encoding`, every file is
  ([ADR 0040](../decisions/0040-scale-and-robustness.md)). After an upgrade,
  every file stays in the comparison until the next `barnhouse index` run.
  Evidence from a repository verified this way is `fresh` even with
  uncommitted changes. `map` and `backends` never write.
  `search` is the exception for new files ([ADR 0069](../decisions/0069-search-skips-the-untracked-scan.md)): it brings tracked edits up
  to date but does not scan for untracked files, so a file Git does not track yet is found after `barnhouse index`, `watch`, a hook refresh or one of
  the other queries above.

Set `auto_refresh = false` to keep queries read-only and re-index only with
`barnhouse index`, `index refresh` or `watch`.

## Index report (`barnhouse index --json`)

`data.results[]` has `repository_id`, `outcome` (`completed`, `cancelled`,
`skipped`, `failed`), `snapshot` (when completed), `counters` (`seen`,
`parsed`, `reused`, `deleted`, `skipped` = metadata-only, `excluded` =
secret-like files), `duration_ms` and `message`. `data.cancelled` is true
after Ctrl-C. A skipped repository (missing, not Git) does not fail the run.

## Repository status values

`active` (present Git working tree root), `missing` (path does not exist),
`not_git` (no longer a repository root), `unregistered` (removed from config).

## Exit codes (stable)

| Code | Meaning |
|---|---|
| 0 | Success |
| 1 | Internal error |
| 2 | Usage error or invalid input |
| 3 | Invalid configuration |
| 4 | Not inside a Barnhouse workspace |
| 5 | Already exists (e.g. workspace already initialized) |
| 6 | Storage/database error |
| 7 | `doctor` found failing checks, or `memory audit --strict` found something |
| 8 | Filesystem I/O error (including config lock contention) |
| 9 | Not found (e.g. unknown repository ID) |
| 10 | Git unavailable or a Git command failed |
| 11 | Busy: another Barnhouse process holds a required lock |
| 12 | Indexing finished but at least one repository failed |
| 13 | A knowledge backend failed or is unavailable |
| 14 | `memory export --check`: the directory differs from the approved memories |
| 15 | `check --fail-on`: a finding at or above the given severity |
| 16 | A workspace found from the current directory is not owned by you or not trusted (`untrusted_workspace`); run `barnhouse workspace trust` or pass `--workspace` |
| 130 | Cancelled with Ctrl-C |
