# Changelog

Notable changes to Barnhouse. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Releases are
tagged `vMAJOR.MINOR.PATCH`, matching the crate version.

## [0.2.0] — 2026-12-18

### Removed

- The 11 old MCP tool names merged in ADR 0030 (`barnhouse_workspace_overview`, `barnhouse_repository_list`, `barnhouse_repository_status`, `barnhouse_index_status`, `barnhouse_backend_status`, `barnhouse_search_symbols`, `barnhouse_search_files`, `barnhouse_lookup_symbol`, `barnhouse_dependency_trace`, `barnhouse_impact_analysis`, `barnhouse_task_start`) and the `_meta["barnhouse/deprecated"]` note. They now fail as unknown tools (JSON-RPC `-32602`).

- **Opt-in retrieval features measured and never adopted** (ADR 0063). Their keys are still accepted in `config.toml` so no configuration stops loading; each prints a warning (`removed in 0.2.0, ignored`) in `barnhouse doctor`, `config show` and workspace status when set to a non-default value, and does nothing. `[context] similar_commits` (since 0.1.0; ranked files changed by past commits whose messages match the task) and `[context.ranking] change_frequency`: neither was confirmed on the frozen evaluation sets (ADR 0035, 0051). `[context] centred_snippets`, `test_links` and `similar_commits_gate`, and `[context.ranking] agent_access`, were added and removed within 0.2.0 (ADR 0043, 0036, 0056). With them go the commit-history reader (`git log`, `GitInspector::recent_commits`), its store port and `sync_history`, and `scripts/access-prior-replay.py`. `barnhouse index` no longer runs `git log`.

### Upgrade notes

- **Configuration version 2 (ADR 0065), optional.** New workspaces are written with `version = 2`, which no longer has the keys that were parsed and ignored: `[orchestration]`, `indexing.incremental`, `indexing.watch_files`, `context.include_provenance` and the ADR 0063 keys (`context.similar_commits`, `similar_commits_gate`, `test_links`, `centred_snippets`, `context.ranking.agent_access`, `change_frequency`). A version 2 file that sets one is rejected with "removed in config version 2; run `barnhouse config migrate`". **Existing version 1 files load exactly as before**, with the same warnings; nothing rewrites them. To move one: `barnhouse config migrate --dry-run`, then `barnhouse config migrate` (backup under `.barnhouse/backups/config/`). A 0.1.0 binary refuses `version = 2`; restore the backup to roll back.
- **Removed settings and the stored history.** Delete the keys above from `config.toml` when convenient (a rewrite of the file never adds them). Packets with default settings are byte-identical to before. The commit-history tables from migration 0015 (`history_state`, `history_commits`, `history_commit_files`, `history_fts`) stay in the database, unused and no longer updated; a future migration may drop them. A database that already holds history keeps its rows; `db maintain` still compacts them.
- Claude Code: run `barnhouse setup claude-code` again (`doctor` reports old hooks as out of date). Read, search and command hooks now run in the background (`async`), so the agent no longer waits for them (about 5 ms each in a small workspace; not checked in a live session). Use Claude Code 2.1.119 or later (ADR 0042).
- Package-scoped memories now apply only to their package: a packet includes one only when matching code lies under its path, no longer for any code in the repository. They are also given before editing a file they cover. Run `barnhouse memory search --scope package` and check each path; use repository scope for knowledge meant for the whole repository.
- A package path containing `*` is read as a glob.
- **Context packets change on upgrade.** Two new settings are on by default: `[context] one_pass_selection` (files and symbols chosen in one ranked pass, ADR 0036) and `[context] early_stop` (packets end below 70% of the top score, ADR 0059). Configs are not rewritten; to keep 0.1.0's packets, set `one_pass_selection = false` and `early_stop = false` under `[context]`.
- **Configuration compatibility.** A 0.1.0 binary refuses a `config.toml` that sets any key added in 0.2.0: under `[context]` `one_pass_selection`, `early_stop`, `session_orientation`, `memory_index`; or a `[retention]` section (0.2.0 also accepts, and ignores, the removed keys `test_links`, `similar_commits_gate`, `centred_snippets`, `change_frequency` and `agent_access`; a 0.1.0 binary rejects those). Barnhouse never writes these keys itself, so this matters only for keys you add (including the opt-outs above).
- **Database migrations 0016–0022 run automatically** on first use, after the usual pre-migration backup (`VACUUM INTO`, a copy the size of the database; about 3 s for a 571 MB, 100,000-file database). 0016 adds three indexes; 0017 adds which files a query must check itself; 0018 lets a refresh change the current file list in place (adds `snapshot_changes` and membership columns, rewrites no file rows; about 10 ms at 100,000 files); 0019 adds two lookup indexes (0.09 s at 300,000 file rows); 0020 rebuilds `context_deliveries` with an `agent_id` column (existing rows become the main agent's; the table holds one row per item given to a session). Run `barnhouse index` once afterwards: until an index run walks each repository, every file counts as unchecked and queries compare all of them with the working tree, as 0.1.0 did.
- **Rolling back to 0.1.0.** A 0.1.0 binary refuses the upgraded database. Remove any 0.2.0 configuration keys, then, with the 0.1.0 binary, run `barnhouse db restore .barnhouse/state/backups/pre-migration-v15-to-v22-<UTC>.db --yes` (restoring with 0.2.0 would migrate the copy again). Everything recorded since the upgrade (memories, tasks, packets, activity) is lost; export memories first with `barnhouse memory export` and `barnhouse memory import` them after (they return as proposals to approve).
- **Migrations 0021 and 0022** (run once, after the backup above) adds an index on `symbol_calls.callee` and a stored `file_imports.specifier_stem` column with its index (backfilled for existing imports). **Migration 0022** keeps `idx_symbols_snapshot`: it backs the foreign key from `symbols.snapshot_id`, which SQLite follows on every snapshot delete (ADR 0064; 0021 first dropped it in error, and 0022 recreates it where 0021 already ran). A 0.1.0 binary refuses the upgraded database as before; the rollback steps above apply.
- Switch permission allowlists (`mcp__barnhouse__…`) and scripts to `barnhouse_status`, `barnhouse_search`, `barnhouse_trace` and `barnhouse_task_update` (`start: true`).

### Added

- `barnhouse config migrate [--dry-run] [--yes]` rewrites a version 1 `config.toml` as version 2: it removes the keys version 2 dropped, keeps every other key, comment and the order of the file (`toml_edit`; a comment on its own line above a removed key goes with it), checks that the effective configuration is unchanged, shows a line diff, asks (or `--yes`; without a terminal it refuses), copies the old file to `.barnhouse/backups/config/<time>/config.toml` and replaces it atomically under the configuration lock. A file that does not load is refused and left alone; on version 2 it says so. It never runs by itself; `barnhouse doctor` only mentions it when a version 1 file sets a removed key. `barnhouse config schema` takes `--config-version N` (default: the version the workspace's file declares); `schemas/config.v2.schema.json` is new and `config.v1.schema.json` is unchanged.
- The task recovery brief is shorter (148 instead of 184 `o200k_base` tokens in a small example): its footer names the last 8 characters of the task id (`task_ref` accepts them since the previous entry) and the MCP tools, and the checkpoint time is a date. Full ids keep working everywhere.
- `barnhouse_context_compile` (and `barnhouse context compile`) resolves a `task_ref` that is a unique task id suffix of at least 6 characters to the full id before selecting task-scoped memories, as the task tools already do; an ambiguous suffix is an error listing the candidates. A reference matching no task is used as given, as before.
- `barnhouse setup <agent> --instructions` (opt-in) also writes a short "when to use Barnhouse" block (about 900 characters; the MCP server's triggers, as statements) into the agent's rules file between `<!-- barnhouse:begin … -->` and `<!-- barnhouse:end -->` lines: `CLAUDE.md` (`--scope local`: `CLAUDE.local.md`; user: `~/.claude/CLAUDE.md`), `AGENTS.md` (Codex; user: `~/.codex/AGENTS.md`), `GEMINI.md` (user: `~/.gemini/GEMINI.md`) or `.cursor/rules/barnhouse.mdc` (Cursor, project scope only). It shows the diff and asks like the rest of setup, backs the file up, replaces a changed block, says "already present" when current, refuses files over 4 MiB and unbalanced markers, and never touches text outside the markers. `setup <agent> --remove` strips the block (and deletes a file that held only it); text and tool names are shared with the server instructions through `barnhouse_mcp::AGENT_RULES`. Whether it changes what agents do is unmeasured.
- `SessionStart` with no focused task prints a two-line orientation: how many repositories Barnhouse indexes (ids; those not yet indexed flagged) and the names of `barnhouse_context_compile`, `barnhouse_search`, `barnhouse_trace` and `barnhouse_file_context`. It reads the configuration and the database only (no Git calls) and costs about 60 `o200k_base` tokens once per session. On by default; set `[context] session_orientation = false` to turn it off. A focused task still gets its recovery brief. Whether it changes what agents do is unmeasured.
- `barnhouse_trace` (and `impact`) targets accept what an agent has at hand: an absolute file path (`/…/repo/src/a.py`, also with `#Symbol`) or a repository-relative path without `repo:` (found in the current index; several repositories holding it list `repo:path` ids), and a bare last name segment (`login` for `Auth.login`) when no qualified name matches. Ambiguous short names list exact `repo:path#Qualified.Name` ids; a path outside every repository names the registered roots. `repo:path` forms are unchanged. Context-packet seeds get the relative-path and short-name forms but not absolute paths.
- After-edit hooks for TypeScript and JavaScript no longer scan every call site and every relative import of the workspace: the call lookup uses an index on the callee name, and the import lookup uses the stored last-segment stem of each relative specifier (migration 0021; query plans only, not yet timed).
- Hooks enforce `[activity] max_entries` only when a write crosses a multiple of 256 activity ids (it walked up to `max_entries` index entries in every hook's write transaction), so the cap can be exceeded by up to 256 entries between checks; `retention_days` is still applied on every write.
- With `--json`, a command-line mistake (unknown command or flag, missing argument) prints the usual error envelope (`{"ok":false,"error":{"kind":"invalid_input",…}}`) on stdout and exits with code 2, instead of clap's text on stderr. `--help` and `--version` are unchanged.
- `barnhouse doctor` adds `index.coverage` (warns for each registered repository that was never indexed, with the fix) and `mcp.handshake` (runs `initialize` and `tools/list` through the MCP server in the same process and reports the tool count; no subprocess or network).
- `barnhouse mcp serve` outside a workspace no longer exits before the handshake (the client only showed "failed to connect"). It answers `initialize` and `tools/list`, its instructions say the workspace is missing and how to fix it (`barnhouse init`, or `--workspace`), and every tool call returns an error result of kind `not_a_workspace`. Nothing is created on disk; restart the server after initializing.
- `barnhouse_status` (default `about: workspace`) now lists each configured repository with its id and index state (`indexed <commit>` or `never indexed`), so agents have the id for `repo:path` targets without a second call. Read from stored records; no Git calls. Same data in `structuredContent` and in JSON text for older clients.
- The edit hook's repository refresh no longer runs two Git processes for the remote and the default branch; it keeps the stored values (`index`, `repo` and `status` still refresh them). After-edit hook about 7 ms faster at 10,000 files and 9 ms at 100,000.
- `barnhouse index` asks Git for the working-tree status once, not twice, per repository (a no-op index at 100,000 files: 0.58 s to 0.46 s), and a Git process that times out is waited for at most 5 s after the kill.
- A full walk (`barnhouse index`, and the pre-query check after a commit or checkout) changes the current file list in place when at most 2,000 files need reading, instead of writing a new list (ADR 0062). At 100,000 files the first search after a commit takes about 0.48 s instead of 1.03 s and a no-op index 0.62 s instead of 1.10 s (peak memory 87 to 68 MB); the database is 4% smaller. Results are unchanged. An interrupted index no longer saves work for such a walk (up to 2,000 files are read again). No migration.
- The pre-query sync keeps what Git reports about the index (flagged files, tracked attributes files) in the workspace cache directory, keyed on a hash of `.git/index` (ADR 0061). After-edit hook 7 ms faster at 10,000 files and 13 ms at 100,000; the second search after a commit is about 16 ms slower at 100,000 (one cache miss per index change). The cache file can be deleted at any time.
- With `[context] memory_index = true`, packets order memories that score the same by how often agents were given them (most first), then by id as before. Only ties change; scores and selection are untouched, and the order stays the same across compiles until a new delivery is recorded.
- `barnhouse memory audit` also reports, as advisory `usage` findings (text and JSON; never counted by `--strict`), approved memories never delivered to an agent in the last `[activity] retention_days` days (default 14) and memories rated irrelevant more often than useful (at least 3 ratings). Counts come from tables already kept (`context_deliveries`, `context_feedback`); no new data, no migration.
- `max_tokens` on `barnhouse_search` and `--max-tokens` on `barnhouse search`: keeps the leading results that fit the estimated budget, reports `budget: {shown, total}` and never drops warnings. Without it, results are unchanged.
- The same budget on `barnhouse_trace` (including `impact`) and `barnhouse trace` / `impact`: the nearest steps are kept.
- The same budget on `barnhouse_file_context` and `barnhouse context file`: memories are kept before dependents.
- Trace and impact steps carry `path_evidence`, the weakest evidence class on the path to the step, so a resolved call reached through a guessed one is visible. MCP results include it only when it differs from the step's own class.
- `BARNHOUSE_DIAG_FILE=<path>` appends a JSON line whenever a refresh leaves paths queued (process id, reason, elapsed time, paths), for diagnosing slow machines. Nothing extra is printed.
- With `BARNHOUSE_DIAG_FILE` set, the same file also records lock contention, one JSON line each (process id, command, `file:line` of the write): `tx_wait` / `tx_hold` for a write transaction that waited or was held 250 ms or more, `busy_timeout` when SQLite gave up after 5 s, `index_lock_wait` / `index_lock_refused` / `index_lock_hold` for the per-repository index lock. Unset, nothing is timed or written. `BARNHOUSE_DIAG_MIN_MS=<n>` lowers or raises the 250 ms threshold of `tx_wait` and `tx_hold` (the concurrency tests use 20 ms and print the file when they fail).
- `memory propose` and `memory update` warn about up to three possibly duplicate or possibly conflicting memories, and about weak wording or evidence. Nothing is blocked.
- `barnhouse memory audit` (read-only; `--strict` exits 7 when it reports anything).
- Path globs in package scope (`--package-path 'packages/*/src'`).
- Optional `[context] memory_index` (off): non-binding memories appear in packets as one line each. An older Barnhouse rejects a config with this key.
- Optional `[retention]` settings (`packet_days`, `feedback_days`, `event_days`, `file_change_days`, `delivery_days`, `session_days`; 1–3650), off by default. `barnhouse db maintain` deletes older records, reports the counts (`--dry-run` only counts) and keeps anything tied to an open task or a checkpoint, packets with feedback or a follow-up packet, and sessions with remaining file changes or activity. Deleting a session deletes its delivery records. An older Barnhouse rejects a config with this section.
- `barnhouse impact --tests` (and affected tests on `barnhouse_trace`): the test files that import the working tree's changes (or, with `--since`, the branch), directly or through other files, or "run everything" with the reason when the import graph cannot tell. Only static imports are followed.
- After an edit that removes or renames a definition, the dependents list also names the imports and calls that still use the old name (`removed_symbols`; `imports_removed` and `calls_removed`, at most 20). They are matched by name and marked inferred. Nothing is reported while the file does not parse.
- `[context] early_stop` (on by default; see Changed): a packet ends before the first item after the fifth that scores below 70% of the top item's score, instead of filling the budget; mandatory items stay. An older Barnhouse rejects a config with this key (ADR 0044).
- The PreCompact note writes the repository and directory of edited files once per group (`backend:src/users/ a.ts, b.ts`) and words the memories line more briefly; ids and titles are unchanged (ADR 0045).
- `barnhouse doctor` prints a `git.untracked_cache` warning (never a failure) for a registered repository with at least 1,500 directories where Git's untracked cache is off, with the commands to turn it on and run one `git status`. Barnhouse only prints them; it never changes Git's configuration or index. On Django `search` measured 154 ms before and 33 ms with the cache on and the index refreshed.

### Changed

- `barnhouse init` writes `version = 2` (without the removed keys); the library constant `CURRENT_VERSION` is 2 and `OLDEST_VERSION` 1. The unsupported-version error now says "supports versions 1 and 2". The deprecation warning for `[orchestration]` points to `barnhouse config migrate`. `docs/guides/configuration.md` is generated from the version 2 schema and has a "Version 1" section (ADR 0065).
- MCP server instructions and the descriptions of the four always-loaded tools (`barnhouse_search`, `barnhouse_trace`, `barnhouse_file_context`, `barnhouse_context_compile`) are written as triggers (who calls or imports X → trace; before editing a file → file_context; a new task → context_compile; where a symbol is defined → search). The instructions cap rises from 700 to 1,200 characters (Claude Code cuts at 4,096); `tools/list` plus instructions grows by about 80 `o200k_base` tokens. Tool names, schemas and behaviour are unchanged; whether agents call the tools more is unmeasured.
- Terse MCP text (clients that receive `structuredContent`) is shorter; `structuredContent` and the JSON text of older clients are unchanged. Trace and impact lists group edges that share an endpoint (`to <- IMPORTS d1:` then one indented line per source), so `max_tokens` fits more steps; memory search prints the last 8 characters of an id (lookups accept 6 or more); search lines name a symbol once (`ref L1 function — signature`); file hits drop the usual `file (parsed)` summary; the trace step-limit hint moves into the `steps:` footer line; `barnhouse_task_get` and `barnhouse_task_list` return terse text (task header, checkpoints with next steps, files grouped by directory, session count) instead of JSON text (the JSON stays in `structuredContent`). Measured on hono: traces −39 to −41 % tokens, file search −28 %, symbol search −5 %, memory search −27 %, task get −94 %, task list −80 % (`docs/performance/results/2026-12-14-phase40e-*.json`).
- Shorter after-edit text (hooks and `barnhouse_file_context`): the header reads `dependents of FILE (changed: …; removed: …):`, a label whose entries are all inferred says `(inferred)` once, dependents in the edited file's own repository drop the `repo:` prefix, and the over-12-files line is one sentence. The same dependents are listed.
- Hook and packet hints name the MCP tools (`barnhouse_trace`, `barnhouse_file_context`, `barnhouse_context_explain`, `barnhouse_task_update`) next to the CLI command. Stale-evidence warnings say results are still usable and that the user, not the agent, runs `barnhouse index`.
- Errors name the next step: an unknown repository lists the registered ids (and suggests a close one), an unknown search kind or language lists the valid values, and a task reference that matches nothing points to `barnhouse_task_list` (an ambiguous one shows titles).
- MCP list arguments (`targets`, `repositories`, `seeds`, `sources`, `kinds`, `languages`, `statuses`, …) also accept a single string. The published schema is unchanged.
- Search and trace results warn when a searched or named repository has never been indexed.
- **Subagents are given context their parent already got.** Claude Code names the subagent in hook input (`agent_id`, with the parent's `session_id`) and a subagent has its own conversation, but deliveries were remembered per session, so a subagent editing a file its parent had been given context for received nothing. They are now remembered per (session, agent): the parent and each subagent are given a memory or a dependents list once each, and the per-session limit on full dependents lists applies per agent. Hook input without `agent_id` behaves as before. A subagent's session therefore costs more context tokens, by design. Compaction notes and the forgetting of memories after a compaction concern the main agent only. Migration 0020; schema version 20.
- **The Stop nudge is worded as facts** (only with `context.session_end_nudge = true`). It now says what the session changed and how checkpoints and memory proposals are saved, instead of telling Claude to record them; Claude Code's hooks guidance says text framed as commands can trigger its prompt-injection defences. The tools named and the once-per-session behaviour are unchanged. The `PreCompact` note stays an instruction because Claude Code uses its output as instructions for the summary. No effect on agent behaviour has been measured (only a live session can show one).
- **Context packets end early by default** (ADR 0059). `[context] early_stop` now defaults to on: after the fifth item, a packet ends before the first item scoring below 70% of the top item's score instead of filling the budget; mandatory items stay. On 178 frozen benchmark tasks recall@10, precision@5 and `shown_coverage` were unchanged and estimated tokens fell 1.5% at 2,000 and 5.4% at 8,000 (1.9% and 5.5% on the 360 pooled tuning and held-out tasks); agent task success has not been measured. Workspaces that never set the key get shorter packets after upgrading; configs are not rewritten. To opt out, set `early_stop = false` under `[context]` in `config.toml`.
- Each hook now records its outcome (the session seen, started or ended, file changes, deliveries, the timeline entry and its pruning) in one write transaction instead of three to five, so concurrent hooks queue for the database lock fewer times (fewer fsyncs under `synchronous = FULL`). In a small workspace: PreToolUse 5 commits → 1, a read or command 4 → 1, an edit hook's own writes 6 → 2 (the refresh still commits separately), session start 7 → 2, session end 5 → 1. Slow work (refresh, Git, parsing) stays outside the transaction. What is stored is unchanged; no migration. If another process changes the session between a hook's reads and its write, the hook plans again (up to four times).
- `barnhouse impact --tests` no longer says "run everything" only because a `.md`, `.mdx` or `.rst` file changed; such files are set aside with a note, unless they are in a test or hidden directory or next to test files (tests may read them). In a replay of 540 commits of nine repositories, "run everything" fell from 49% to 24% of commits; the share of changed tests found was unchanged (91%) (ADR 0050).
- The MCP tool list is 72 `o200k_base` tokens smaller (3,216 → 3,144, with the server instructions): restated wording trimmed, no `"default": false` on booleans. No tool or parameter changed. Two garbled parameter descriptions (`limit`, `confidence`) read correctly again (ADR 0046).
- `context compile` (CLI and MCP) is much faster in large repositories, with identical packets: at 100,000 files about 1.7 s → 0.39 s clean and 2.1 s → 0.84 s with uncommitted changes; at 10,000 files about 0.20 s → 0.07 s and 0.27 s → 0.14 s. Snippets no longer list every file of the repository, the one-step dependency expansion reads only the import rows around the files it follows (Python and Go files still read the whole repository), and the check before the query and the freshness labels share one `git status` when it is under a second old (ADR 0047).
- Queries that check the index before answering (`search`, `symbol`, `trace`, `impact`, file context, `context compile`) run `git status` once instead of two or three times: at 100,000 files `search` takes about 155 ms instead of 266 ms on a clean tree and 506 ms instead of 730 ms with uncommitted changes (10,000 files: 42 and 91 ms instead of 56 and 119 ms), and `context compile` with changes 750 ms instead of 860 ms. Results are unchanged; a file edited in the second after the status is seen by the next query (ADR 0048).
- The after-edit hook runs `git status` once instead of twice (the check before its dependents query reuses the refresh's result), which makes it about 17 ms faster at 10,000 files and 120 ms at 100,000.
- Context packets decide files and symbols in one ranked pass, combining a file's relevance with its best symbol's, so packets order and choose items differently. On 178 held-back benchmark tasks the first relevant file ranked higher (mean reciprocal rank 0.55 → 0.62); packets under about 2,000 tokens list fewer signature-only lines, and a file is not listed beside one of its own symbols, which then stands in for it. This does not measure agent task success (ADR 0036). `[context] one_pass_selection` (new key, default on) `= false` restores the previous selection; an older Barnhouse rejects a config with this key.
- The error for an ambiguous symbol name lists up to 10 exact ids, ranked (exported, non-test, most callers, path), and counts the rest. It listed every match by path.
- `barnhouse db maintain` also ends idle agent sessions.
- Agent sessions with no hook event for 24 hours are marked ended (reason `expired`) when another session starts; their next hook event reactivates them.
- Refreshing edited files (the after-edit hook, `index refresh`, query-time sync) changes the repository's current file list in place instead of copying every unchanged file's row into a new snapshot, and skips the full-text scan when the repository is not searchable and has no rows. The previous state stays readable (rebuilt from a small journal) for `changes`. At 100,000 files the after-edit hook is 555 → 260 ms (p50), the before-edit hook 13 → 6 ms and `search` with uncommitted changes 510 → 225 ms; at 10,000 files 89 → 60 ms; cold index, no-op index and database size are unchanged (one machine, two runs per arm; ADR 0055). Migration 0018 itself takes about 10 ms on a 100,000-file database; its automatic pre-migration backup takes about 3 s there (ADR 0058). A path listed twice in one refresh is taken once.
- One-step impact (used by the after-edit hook, file context and change checks) reads only the calls, symbols and imports around its targets instead of the whole repository. Results are unchanged. Targets in Python or Go files, names also called from Python or Go, and names called from more than 2,000 files still read everything.
- Per-path commit-history lookups (change frequency in context packets) use an index on `history_commit_files (path)` instead of walking every commit of the repository: 21.8 ms → 0.47 ms per path on a synthetic 50,000-commit history (migration 0019, +8.5 MB at 300,000 file rows, 0.09 s to build). No change on the scale benchmark, which has no history. (The change-frequency feature that used it was removed again in 0.2.0; the index stays.)
- Looking for HTTP clients of an edited file no longer builds the whole workspace map: nothing is read unless there is another repository and the file defines a route.
- Collecting dependents no longer runs Git to label evidence freshness that the hook, `context file` and change checks never showed.
- Before a query, only files that Git reports or hides (assume-unchanged, skip-worktree), and files indexed while Git could not vouch for them (edited, untracked, ignored), are compared with the working tree. Repositories whose Git attributes (committed, repository-private, user or system) use `filter` (including Git LFS), `ident` or `working-tree-encoding` can hide content changes from `git status`, so every file is still checked there. Line-ending conversion (`text`, `eol`, `core.autocrlf`) does not count: it can only hide carriage returns before newlines, which change no line number, symbol or search term.
- Packet "Not included": the heading now reads `## Not included (N) — barnhouse_context_explain lists them` and the constant bullet below it is gone; over-budget keys are printed without the `symbol:`/`file:` prefix.
- Leaner packet Markdown (selection can change slightly: the task title is reserved at its shortened size): signature-only lines go under their file's `###` heading as `- L12-40 function add — add(…) (signature only)`; when every item is from one repository the packet says `Repository: x` once and drops `x:` from headings and paths; an item's `(stale)`/`(dirty)` mark is dropped when the packet's staleness warning already names that repository and state; the title echoes at most 100 characters of the task (`…` after the cut).
- A missing memory, task or packet is now reported as `not_found` with a
  message like "memory <id> not found" (it used to read "database not found
  at memory …"). Store errors now map to error kinds in one place: missing
  records are `not_found`, conflicts `already_exists`, the rest `storage`.
  Operations that used to report `storage` for a missing or conflicting
  record in changes, edit-context, context and activity paths now report
  `not_found` / `already_exists`.
- In repositories where `.gitattributes` assigns `filter`, `ident` or `working-tree-encoding` (every Git LFS repository), queries and hooks now compare with the working tree only the files those attributes reach, instead of every tracked file. Repositories where Git cannot say which files are reached (attributes read from a tree, an old Git) keep checking every file (ADR 0066).
- Refreshing a few named paths (after-edit hooks and the freshness check) now decide each path from its ancestor directories instead of walking whole directories; the files found, their order and the skipped-entry counts are the same as the walk's.
- `search` no longer scans the work tree for new untracked files before it answers (ADR 0069). A file Git does not track yet, created since the last index, is found by `search` only after `barnhouse index`, `barnhouse watch`, a hook refresh of that file, or a query that still checks for new files (`symbol`, `trace`, `impact`, `context`). Tracked edits are still brought up to date first, and nothing else changes. On repositories with thousands of directories this removes the untracked scan, most of Git's time in the pre-query check.
- A full index keeps the set of tracked paths it uses to verify file freshness in one sorted buffer instead of a `HashSet<String>`: the cold index of a 100,000-file repository peaks at a lower memory use, and which files are verified is unchanged (ADR 0070).
- The first `barnhouse index` of a new workspace builds the two lookup indexes of the after-edit hook (`idx_symbol_calls_callee`, `idx_file_imports_stem`) after loading instead of maintaining them during the load: at 100,000 files the cold index takes 19.4 s instead of 23.6 s (the 0.1.0 level), and results are unchanged (ADR 0068). Later repositories and full rebuilds are unchanged.

### Fixed

- `BARNHOUSE_DIAG_MIN_MS` now also sets the threshold of the index-lock diagnostic records (`index_lock_wait`, `index_lock_hold`); before, only the transaction records honoured it and the index lock always used 250 ms. `barnhouse ui --help` now names the dependency graph among the dashboard's views.
- `barnhouse memory search` (and the MCP `barnhouse_memory_search`) with several words returned nothing unless one memory contained every word. It now falls back to memories matching any word, best match first, and says so in a `note` (`no memory matched every word; showing memories matching any`). Results are unchanged whenever the all-words search finds something.
- Looking up the approved memories that cite a file or its symbols (the before-edit hook and `check`) scanned every source of the repository for each memory when symbols were given, so it slowed down with the square of the number of memories (about 0.1 s at 1,000 memories, 64 s at 20,000 in a SQLite-only measurement on synthetic data). It now uses two index lookups (about 2 ms at 20,000).
- `memory propose`, `memory update` and `memory audit` read all memories page by page, sorting them again for each page, so they slowed down faster than the number of memories grew (about 90 ms at 3,000 memories); they now read them in one query (about 30 ms).
- A search, a context packet or a memory search that began while `barnhouse db maintain` was compacting could fail with `storage error: … vtable constructor failed: <table>`. SQLite returned a schema-changed error (`VACUUM` and `PRAGMA optimize` change the schema) without re-preparing; such reads now run again, up to eight times, and only on that error (ADR 0049).
- Concurrent hooks of one agent session could reopen a session that had just ended, or drop one of its first events.
- A hook or query could fail with `Query returned no rows` while another process pruned old index data.
- Opening an up-to-date database no longer takes the write lock, so commands and hooks no longer queue behind other writers just to start.
- An MCP server could be attributed to a long-dead session whose client process id had been reused.
- The freshness check before a query ignored its time budget and cancellation while comparing files.
- Pruning after an index update scanned whole tables, so edit refreshes slowed down as more files were edited.
- On Windows, hooks and `index refresh` ignored files in subdirectories given as absolute paths.
- Symbol names in after-edit text are kept on one line, like paths and titles.

## [0.1.0] — 2026-12-07

### Upgrade notes

Read these before you upgrade.

- **MCP tools were merged: 27 → 19** ([ADR 0030](docs/decisions/0030-merged-tools.md)).
  The 11 old names still work in this release. They are no longer listed,
  and their results carry `_meta["barnhouse/deprecated"]`. **They will be
  removed in the next release.** Update tool allowlists
  (`mcp__barnhouse__…`) and scripts to the new names:

  | Old name | New name |
  |---|---|
  | `barnhouse_workspace_overview` | `barnhouse_status` |
  | `barnhouse_repository_list` | `barnhouse_status` |
  | `barnhouse_repository_status` | `barnhouse_status` |
  | `barnhouse_index_status` | `barnhouse_status` |
  | `barnhouse_backend_status` | `barnhouse_status` |
  | `barnhouse_search_symbols` | `barnhouse_search` |
  | `barnhouse_search_files` | `barnhouse_search` |
  | `barnhouse_lookup_symbol` | `barnhouse_search` |
  | `barnhouse_dependency_trace` | `barnhouse_trace` |
  | `barnhouse_impact_analysis` | `barnhouse_trace` |
  | `barnhouse_task_start` | `barnhouse_task_update` (with `start`) |

  Arguments of the new tools are in [MCP_TOOLS.md](docs/api/MCP_TOOLS.md).
- **Re-run `barnhouse setup claude-code`** to install the new `PreCompact`
  hook. Existing settings keep working without it.
- **Two database migrations run automatically** on first use: 0014
  (full-text index of current file versions only) and 0015 (commit
  history). A pre-migration backup is written to
  `.barnhouse/state/backups/` first.
  - The first `barnhouse index` after upgrading re-parses every file
    (migration 0014 bumps the parser version).
  - On large databases, migration 0014 can hold the write lock for a while.
    Other agents' Barnhouse calls may fail until it finishes.
  - An older binary refuses the upgraded database. To go back, restore the
    pre-migration backup with `barnhouse db restore <SRC> --yes`.
- **New configuration keys** (all optional; defaults apply when omitted):
  - `[activity] retention_days` (default 14, 1–365) and `max_entries`
    (default 50,000, 1,000–1,000,000).
  - `[context] similar_commits` (default `false`). See below.

  A `config.toml` that uses these keys does not load in older binaries.

### Added

- `barnhouse changes [--repo REPO]... [--dependents]`: file and symbol
  changes between a repository's previous and current index, with the
  importers and callers of modified code
  ([ADR 0023](docs/decisions/0023-change-intelligence.md)).
- `barnhouse db maintain [--dry-run]`: removes index data nothing refers to
  (old file versions, abandoned snapshots, removed repositories) and
  compacts the database. Memories, tasks, packets and activity are kept.
  `doctor` gained a database size check.
- `barnhouse context compile --no-store`: compiles a packet without keeping
  it (for scripts and evaluation).
- `PreCompact` hook for Claude Code. Before compaction it asks the summary
  to keep the session's Barnhouse ids: task, memories, packets and edited
  files ([ADR 0031](docs/decisions/0031-compaction-notes.md)).
- `[context] similar_commits` (opt-in, off by default): ranks files changed
  by past commits whose messages match the task. Commit history is read
  locally with `git log` and stored as search terms and short subjects
  (migration 0015). On 360 tuning and held-out tasks recall@10 rose about
  0.08; on the frozen sets the gain was not significant, so it stays off
  ([ADR 0035](docs/decisions/0035-similar-past-commits.md)).
- `[activity]` settings for the activity timeline's retention and cap.
- Parent-commit evaluation with paired intervals and permutation tests
  (`scripts/eval-at-parent.py`, `scripts/compare-evals.py`) and frozen
  held-out task sets ([ADR 0033](docs/decisions/0033-honest-evaluation.md)).
- Concurrency tests for parallel hooks, MCP servers and `index`.

### Changed

- **MCP results are smaller** ([ADR 0029](docs/decisions/0029-lean-mcp-results.md)):
  provenance once per repository, no null or default fields, trace notes
  only when useful. Clients that receive `structuredContent` (protocol
  2025-06-18 and later) get terse text; older clients still get JSON text.
  The CLI `--json` output stays complete.
- First-call MCP defaults are smaller: search 10 results, trace depth 2 and
  20 steps, task list 20. Results that stop at a limit say how to widen
  them. The CLI keeps its own defaults.
- `barnhouse_search`, `barnhouse_trace`, `barnhouse_file_context` and
  `barnhouse_context_compile` are loaded upfront in Claude Code
  (`anthropic/alwaysLoad`); the other tools are found through tool search.
- Packet token estimates now cover the rendered packet, and packets are
  trimmed to their budget. Output above the footer is identical across
  compiles, for prompt caching ([ADR 0024](docs/decisions/0024-token-accounting.md)).
- Code that does not fit the budget is kept as signature lines; such items
  have `outline: true` in the packet JSON
  ([ADR 0025](docs/decisions/0025-signature-skeleton.md)).
- Packet Markdown is grouped by file with one-line items; scores and
  reasons are left to the JSON
  ([ADR 0026](docs/decisions/0026-compact-packet-rendering.md)).
- Long, highly ranked symbols are shortened before they are skipped
  ([ADR 0027](docs/decisions/0027-shortened-symbols.md)).
- A symbol that covers its whole file keeps the file's rank
  ([ADR 0032](docs/decisions/0032-covering-symbols-keep-their-files-rank.md)).
- After-edit context groups dependents by directory. A session gets full
  lists for its first 12 edited files, then one line with a count
  ([ADR 0028](docs/decisions/0028-denser-after-edit-context.md)).
- `barnhouse check` marks dependents found by name only with "(inferred)".
- The full-text index holds current file versions only, so incremental and
  fresh indexes rank identically. The database grows (about +46% on the
  TypeScript corpus) ([ADR 0034](docs/decisions/0034-current-only-search-index.md)).
- Search ties are broken by path, line, name and repository, not row id.
- Git calls drop inherited variables that redirect Git (`GIT_DIR`,
  `GIT_WORK_TREE`, `GIT_CONFIG_PARAMETERS`, `GIT_EXTERNAL_DIFF`,
  `GIT_PAGER`, `GIT_SSH_COMMAND` and others) and set
  `GIT_NO_LAZY_FETCH=1`. Only Git 2.45 and later honour that variable;
  older Git may still fetch missing objects in a partial clone.
- `barnhouse index` waits up to 5 s for edit refreshes from hooks, and picks
  up paths queued while it ran.
- Merged MCP tools refuse arguments they would ignore: `barnhouse_status`
  refuses `repository` unless `about` is `repositories`, and `repositories`
  unless `about` is `index`; `barnhouse_search` with `exact` refuses
  `files`, `kinds`, `languages`, `path_prefix`, `limit` and `cursor`.
- Packet reasons from similar past commits quote the commit subject:
  `changed with similar past commits: "<subject>"`.

### Fixed

- Memories are given again after compaction. Dependents fingerprints no
  longer include line numbers, so moved lines don't resend context.
- Content search filters to current files before its candidate limit.
- Full-text rows are dropped when a repository is unregistered and restored
  when it returns.
- Git timeouts under a second are reported in milliseconds (were reported as 0 seconds).
- Commit history is read with UTF-8 output whatever the repository
  configures.
- Old MCP tool names no longer append a deprecation note to JSON text,
  which made it unparseable; the note is in `_meta` (and in terse text).
- Task titles, memory titles and file paths printed by hooks (including
  PreCompact notes) are kept to one line, so stored text can't add lines.
- After-edit hooks no longer re-sync the repository's full-text rows on
  every edit (76 ms → 0.05 ms per update on 20,000 files, debug build).
- A repository unregistered while it was being indexed no longer gets
  full-text rows when the snapshot completes.
- `barnhouse_task_update` with `start` applies and validates the other
  changes first: a rejected change no longer leaves the task started, and
  `{status: "open", start: true}` reopens and starts a closed task. `start`
  with status `blocked`, `done` or `cancelled` is refused.
- `barnhouse index` reads commit history after releasing the index lock, so
  edit hooks don't wait for `git log`. History read for a snapshot that is
  no longer current is not stored.
- Email addresses in commit subjects and bodies are no longer
  commit-history search terms; stored subjects show `[email]` instead.
- `barnhouse db maintain` now refreshes edits that hooks deferred to it while it held the index locks; before, they stayed queued until a later edit.
- `barnhouse index refresh` (and the edit hook) no longer fails when the queue holds edits of a repository that has since been unregistered.
