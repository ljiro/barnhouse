# Implementation Status

What works today, by subsystem of the [target architecture](TARGET_ARCHITECTURE.md).
"Implemented" means covered by automated tests in this repository. This file
replaces the original M1–M12 roadmap (`docs/milestones.md`).

Last updated: 2026-12-21 (Phase 42: hardening, connectors and quality of life merged; schema version 22, configuration version 2, ADRs through 0074) · test count 2026-12-21: 910 passed, 2 ignored (local gate, macOS).

## A. Repository Intelligence — implemented (TypeScript/JavaScript, Python, Go)

| Capability | Status | Commands |
|---|---|---|
| Workspace init, layout, discovery, validated versioned config | Implemented | `init`, `workspace status`, `config show`, `config schema` |
| Repository registration, Git inspection (read-only), path safety, credential redaction | Implemented | `repo add/list/status/remove` |
| File discovery: gitignore, configured ignores, no symlinks, no nested repos, secret exclusion; a request for named paths checks their ancestor directories instead of walking (41b, `discovery/restricted.rs`; falls back to the walk when `.git` is a file) | Implemented | `index` |
| Freshness with conversion attributes (`filter`, `ident`, `working-tree-encoding`): only the tracked files those attributes reach are compared with the working tree, found with one `git ls-files` attribute-pathspec call cached in the flag cache; anything not vouched for (`attr.tree`, unreadable attributes file, old Git) still checks every file | Implemented (ADR 0066, 41a). Timed in 41c on a filter workload: search −24..−50%, after-edit −25..−41%; costs no-op index +8..13%, first search +9..12%, cold RSS +27% at 100,000 files ([raw](../performance/results/phase-41-timed/)) |
| BLAKE3 hashing; incremental, cancellable, resumable snapshots; atomic switch | Implemented | `index [--full]`, Ctrl-C |
| TS/TSX/JS/JSX symbols, imports, exports; heuristic endpoints | Implemented | `index` |
| Class/interface heritage, HTTP client calls | Extracted and stored (heritage in symbol metadata; calls in `file_api_calls`) | `index` |
| Coverage, parse errors, freshness (fresh/stale/dirty/never), changed and queued file counts | Implemented | `index status` |
| Python: symbols, imports (relative and absolute), FastAPI/Flask routes, `requests`/`httpx` calls, call sites, docstring terms | Implemented (ADR 0014) | `index` |
| Call sites for TS/JS and Python (resolved at query time) | Implemented (migration 0010) | `trace`, `impact` |
| Go: symbols (functions, `Type.Method`, structs, interfaces, fields), imports resolved through `go.mod` module paths to package files, gin/echo/chi/`net/http` routes, `net/http` client calls, call sites (package, same-package and receiver-type resolution) | Implemented (ADR 0021) | `index` |
| Rust, Java, C#, PHP, C, C++ parsers | Not started (metadata + hashes only) | — |
| Always-fresh index: targeted re-index of given files, refresh queue (no lost updates), hook-triggered refresh, size/mtime/untracked/HEAD check before queries, working-tree freshness; refreshes proportional to the change (the current file list is changed in place, not copied) and pre-query checks limited to files Git cannot vouch for (where attributes can hide a change, only the files they reach; every file where that is unknown) | Implemented (ADRs 0015, 0040, 0055, 0058, 0066, 0069 (`search` does not scan for new untracked files); migrations 0011, 0016, 0017, 0018, 0019) | `index refresh`, `watch`, `index status` |
| Background file-watching daemon | Not implemented (`watch_files` warns; `watch` polls in the foreground) | — |

## B. Knowledge Engine — interface implemented

| Capability | Status |
|---|---|
| `KnowledgeBackend` interface, capabilities as data, normalized evidence, contract check, backend selection | Implemented |
| Native backend: TS/JS and Python symbol search and lookup, file search, import trace and impact, symbol-level call trace and impact (`CALLS`), coverage gaps | Implemented (`search`, `symbol`, `trace`, `impact`) |
| Persisted HTTP client calls; trigram FTS5 for symbols and paths | Implemented (migration 0004) |
| Content search: contentless BM25 index of path, symbol and identifier/comment terms (no text, no string literals) | Implemented (migration 0009, native `text_search`, ADR 0013) |
| Endpoint ↔ client-call matching | Implemented across repositories (workspace map); calls to routes in the same repository are not linked |
| codebase-memory-mcp adapter (optional, read-only): symbol search and lookup, working-tree snippets, call-graph trace and impact, freshness; root-directory bindings; version gate | Implemented against fixtures constructed from CBM 0.12.1 source and fake executables; **not yet run against a real installation** (`docs/integrations/codebase-memory.md`) |
| Per-repository routing across backends with fall-through to native; `backends` command; `eval --backends` | Implemented |
| Workspace map: inferred links between repositories (package imports via `package.json` names, HTTP calls to routes) with evidence (`map`, MCP) | Implemented (TypeScript/JavaScript, native index) |
| Type resolution, semantic search | **Not planned** — obtained from external backends |

## C. Engineering Memory — implemented

| Capability | Status |
|---|---|
| Nine memory types; observed/derived/learned categories; workspace, repository, package, task and session scopes | Implemented |
| Immutable versions, proposals, human-only approval/rejection, conflict detection, supersession (same and other lineage) | Implemented |
| Sources (files with line ranges, symbols, commits, URLs, memories, notes) with recorded hashes | Implemented |
| Verification against the current index (`verified` / `stale` / `unverified`) | Implemented (`memory verify`) |
| Credential rejection, content bounds, identifier-only audit events | Implemented |
| Stemmed full-text search with filters; a several-word search that matches nothing with every word falls back to any word (BM25 order) with a `note` | Implemented (`memory search`; fallback ADR 0054) |
| Agent identity for proposals and feedback | Implemented for MCP callers (always agents; cannot approve); the CLI acts as the local human |
| Shareable memory: deterministic Markdown export (default `.barnhouse-context/memories`, or `--dir`), drift check, import as proposals with unchanged/pending/outdated/duplicate detection and credential screening | Implemented (ADR 0017; `memory export`, `memory import`) |
| Knowledge capture as proposals: guidance-file sections and ADR decisions (read-only), pull-request review comments through `gh` (no reviewer identities), opt-in session-end nudge (`Stop` hook) | Implemented (ADR 0018; `memory capture docs`, `memory capture reviews`) |
| Change check: approved memories (workspace or exported files) citing files changed since a base, cited-file drift, consumers in other repositories; severity by memory type; `--fail-on`, JSON and Markdown for CI | Implemented (ADR 0019; `check`) |
| Quality: up to three "possibly duplicate / conflicting" hints and lint warnings on propose and update; read-only `memory audit [--strict]` | Implemented (ADR 0038); advisory word overlap, measured only on a small hand-written set |
| Usage counts per memory (deliveries, ratings): advisory `usage` findings in `memory audit` (never delivered, mostly irrelevant; not counted by `--strict`) and the tie-break of the compact memory index | Implemented (ADR 0052); reporting and ordering only, retrieval unchanged |
| Package scope applied by path (packets and before-edit context), including `*` / `**` globs | Implemented (ADR 0038); `check` goes by citations only |
| Contracts as records | Not started |

## D. Context Intelligence — implemented

| Capability | Status |
|---|---|
| Deterministic, offline packet compilation (terms, backend search, seeds, import expansion, memories) | Implemented (`context compile`) |
| Configurable ranking weights, de-duplication, disclosed token estimates, budget with mandatory constraints | Implemented; estimates cover the rendered packet and packets are trimmed to fit, footer-last for prompt caches (ADR 0024); code cut for budget kept as signature lines (ADR 0025); Markdown grouped by file with score detail left to JSON (ADR 0026); a symbol covering its file keeps the file's rank (ADR 0032); files and symbols decided in one ranked pass (ADR 0036, `one_pass_selection`, default on) |
| Live, scoped, freshness-checked snippets | Implemented (native and codebase-memory `snippet` capability) |
| Explain, expand, feedback; packets stored without source text | Implemented |
| Evaluation against a grep-style baseline (P@5, R@10, MRR, duplicates, tokens, latency) | Implemented (`eval`); [baseline](../performance/baseline-2026-12-01.md) and [Phase 11 results](../performance/retrieval-2026-12-01.md): on held-out tasks now above grep on MRR and recall@10 at 8,000 tokens, below it on recall at 2,000; re-measured at each task's parent commit with paired intervals (ADR 0033, [report](../performance/honest-eval-2026-12-04.md)): frozen sets recall@10 0.729 vs grep 0.584, MRR 0.543 vs 0.298 at 2,000 tokens |
| Ranking with content matches, repository affinity and test down-weighting, each shown as a reason | Implemented (ADR 0013) |
| Similar past commits: files changed by past commits whose messages match the task, fused with search, reason "changed with similar past commits: …"; history read with `git log` at the snapshot's commit, search terms and screened subjects stored (migration 0015) | Removed in 0.2.0 (ADR 0063; built in ADR 0035). Not significant on the pooled frozen sets; never default. The key is accepted and ignored; migration 0015 tables stay, unused |
| Test-to-source links by file name (`test_links`); generic-query gate for history (`similar_commits_gate`) | Removed in 0.2.0 (ADR 0063; built in ADR 0036). Opt-in, no measured gain; keys accepted and ignored |
| Early stop below 70% of the top score (`early_stop`) | Implemented (ADR 0044), **on by default** since ADR 0059 (`early_stop = false` opts out): recall@10, precision@5 and `shown_coverage` identical on pooled tuning+held-out (360 tasks) and on the frozen sets (178 tasks); estimated tokens -1.5% at 2,000 and -5.4% at 8,000 on the frozen sets (pooled: -1.9% and -5.5%) ([report](../performance/phase35c-early-stop-2026-12-09.md)); agent task success not measured |
| Tool list trimmed (ADR 0046): 3,216 → 3,144 `o200k_base` tokens for `tools/list` plus instructions; `scripts/tool-list-sizes.py`; effect on agent tool use not measured |
| Snippets centred on the task's words (`centred_snippets`) | Removed in 0.2.0 (ADR 0063; built in ADR 0043). Opt-in, measured: no significant change; key accepted and ignored |
| Compaction note lists edited files grouped by repository and directory | Implemented (ADR 0045); saves ~60% of that line on a 20-file sample, nothing for one file |
| Compact memory index: non-binding memories as one line each | Implemented (ADR 0038), **opt-in** (`[context] memory_index`, default off) |
| Change-frequency prior: files changed often and recently in commit history rank higher among matched candidates (`[context.ranking] change_frequency`) | Removed in 0.2.0 (ADR 0063; built in ADR 0051). Not confirmed on the frozen sets; key accepted and ignored |
| Agent-access prior: files other sessions read or edited on their own (`[context.ranking] agent_access`) | Removed in 0.2.0 (ADR 0063; built in ADR 0056). Not measurable offline, no benefit shown; key accepted and ignored |
| Packet memories ranked by one BM25 query (`memory_bm25`) | Measured twice and rejected (ADRs 0054, 0057): every variant raised memory items per packet past the rule's 10% limit (with worse snippet hits at 2,000) or was degenerate on the seeded memories; not merged, packets unchanged |
| Contracts as first-class records; agent-specific tokenizers | Not started |

## E. Change Intelligence — partial

Snapshot comparison during indexing (parsed/reused/deleted counts, branch and
commit tracking, freshness), files reported modified by agent sessions
(`events ingest`, Claude Code hooks), and Git drift since a task checkpoint in
recovery briefs. Symbol-level diffs between a repository's previous and
current index, and the importers and callers of what was modified
(`changes`, ADR 0023). `changes` does not trace callers of removed symbols (a
warning says so); the after-edit context matches them by name (ADR 0039); change events and stale marking from them are not started.

## F. Agent Integration — implemented

| Capability | Status |
|---|---|
| MCP server over stdio (`mcp serve`): handshake versions 2024-11-05 to 2025-11-25 and per-request 2026-07-28; 19 tools over workspace, knowledge, memory, context and tasks, four loaded upfront under tool search ([MCP_TOOLS.md](../api/MCP_TOOLS.md)); lean results and terse text with `structuredContent` (ADR 0029); merged tools (ADR 0030; the old names, aliases in 0.1.0, were removed in 0.2.0) | Implemented; checked by hand with the official TypeScript (1.32.2) and Python (2.3.0) SDK clients and Claude Code 2.1.331 (headless); per-request mode covered by Barnhouse's own tests only; the terse text of ADR 0029 and the merged tools of ADR 0030 not yet re-checked with those clients |
| Tasks, focus, checkpoints with Git state, recovery briefs (`task`, MCP task tools) | Implemented |
| Agent-agnostic events (`SESSION_STARTED`, `FILES_MODIFIED`, `SESSION_ENDED`; `events ingest`), agent sessions, reported file changes | Implemented ([agent-events.md](../api/agent-events.md)) |
| Claude Code hooks adapter (SessionStart context, PostToolUse file writes, SessionEnd; fail-open; printed settings) | Implemented against the documented hook format (read 2026-11-30); run live with Claude Code 2.1.331 in headless mode (interactive sessions not yet tested) ([guide](../integrations/claude-code.md)) |
| Edit-time context: approved memories citing a file before an edit (`PreToolUse`), dependents after (`PostToolUse`), prompt-matched context only with `context.prompt_time`; once per session (memories again after compaction, ADR 0024); `context file`, `barnhouse_file_context` | Implemented (ADR 0016, migration 0012); offline measurement only, **not yet run in a live Claude Code session** |
| Agent activity timeline: MCP tool calls, reads, edits, searches and commands reported by hooks, context given at session start; 14-day retention (`activity`, dashboard view 7, shell `/activity`) | Implemented (ADR 0012); live view exercised in a pseudo-terminal |
| Agent setup: MCP server for Claude Code, Cursor, Codex and Gemini CLI, plus Claude Code hooks; diff, confirmation, backups, `--remove`; integration check in `doctor`; first-run guide | Implemented (ADR 0020; `setup`); not yet used against real Cursor, Codex or Gemini installations |
| `setup --instructions`: a short "when to use Barnhouse" block between marker comments in `CLAUDE.md`, `AGENTS.md`, `GEMINI.md`, or `.cursor/rules/barnhouse.mdc` with `alwaysApply: true`; diff and confirmation; `--remove` strips it | Implemented, off by default (ADR 0067). Cursor's `.mdc` format checked only against Cursor's web documentation; Codex and Gemini not checked against installs. Effect on agent behaviour not measured |
| SessionStart orientation with no focused task: registered repositories (at most 12 ids, then "and N more") and the lookup tool names; `[context] session_orientation`, default true | Implemented (ADR 0067). +58 tokens per session (`o200k_base`); effect on agent behaviour not measured |
| MCP server instructions as triggers, capped at 1,200 characters (under Claude Code's 4,096-character cut), four tools loaded upfront | Implemented (ADR 0067). `tools/list` +79 tokens; effect on agent behaviour not measured (the Phase 27 pilots saw no Barnhouse calls) |
| Short task references: at least 6 hex characters, matched as a suffix of the id, resolved before memories are scoped; the recovery brief prints short ids | Implemented (ADR 0067). Recovery brief −36 tokens on one synthetic brief |
| `config migrate [--dry-run] [--yes]`: moves a version 1 file to configuration version 2 (drops the removed keys), shows a diff, backs up the old file | Implemented (ADR 0065); nothing migrates by itself; version 1 files load as before |
| Session attribution of MCP calls and proposals through the client process recorded at SessionStart | Implemented (ADR 0022, migration 0013; Unix); tested with harness-started processes, not yet in a live Claude Code session |
| Graph view: neighbourhood of a file or symbol and repository graph as text, JSON, DOT and dashboard view 8 | Implemented (ADR 0022; `graph`, `ui`) |
| Task dependencies, per-session focus, other agents' adapters | Not started |

## Operations and safety

| Capability | Status | Commands |
|---|---|---|
| Health checks (config, deprecations, layout, schema, integrity, FKs, FTS5, Git, repositories, optional codebase-memory backend) | Implemented | `doctor` |
| Checksummed, transactional migrations | Implemented | automatic |
| Automatic pre-migration backups | Implemented | automatic |
| Consistent backup; validated restore with pre-restore copy | Implemented | `db backup`, `db restore --yes` |
| Full-text index of current file versions only, so incremental and fresh indexes rank identically | Implemented (ADR 0034, migration 0014) | automatic |
| Git calls ignore inherited redirecting variables (`GIT_DIR`, `GIT_CONFIG_PARAMETERS`, `GIT_EXTERNAL_DIFF` …), set `GIT_NO_LAZY_FETCH=1` so partial clones don't fetch missing objects (honoured by Git 2.45+; older Git may still fetch); tests that option-like revisions and paths are not options | Implemented (ADR 0035) | automatic |
| Commit history per repository (migration 0015), compacted by `db maintain` with the other full-text tables | Reading removed in 0.2.0 (ADR 0063): nothing writes or reads the tables any more; they stay, and a future migration may drop them | `db maintain` |
| Full-text reads that race a schema change from `db maintain` (`VACUUM`, `PRAGMA optimize`) run again, up to eight times, on that error only | Implemented (ADR 0049) | automatic |
| Each hook's outcome written in one transaction (re-planned if another process changed the session first) | Implemented (ADR 0053); no latency change measured; Windows lock failures not seen in 5 of 5 CI runs since | automatic |
| Opt-in lock and refresh diagnostics as JSON lines (`BARNHOUSE_DIAG_FILE`, `BARNHOUSE_DIAG_MIN_MS`) | Implemented ([CLI reference](../api/cli.md#environment-variables)) | environment |
| Migrations tested against committed real databases (schemas v3–v22, with memories, packets, tasks, activity, call sites, a queued refresh and a context delivery) | Implemented | `fixtures/databases/` |
| Release builds (macOS arm64/x86_64, Linux x86_64/arm64), `SHA256SUMS`, Homebrew formula, draft GitHub release on version tags | Implemented (ADR 0020): run on tag `v0.1.0` (2026-12-07, succeeded); the v0.1.0 release with four archives, `SHA256SUMS` and the formula is published (2026-12-11) | `.github/workflows/release.yml` |
| Benchmarks | Published: indexing time, database size, retrieval, edit-to-index latency, edit-time context, scale (10k–200k files) | `scripts/benchmark.sh`, `scripts/freshness-benchmark.py`, `scripts/edit-context-benchmark.py`, `scripts/scale-benchmark.py` |

## Roadmap (approved phases)

| Phase | Scope | Status |
|---|---|---|
| 1 | `KnowledgeBackend` interface, documentation | **Done** |
| 2 | Native backend + minimal search | **Done** |
| 3 | Engineering memory engine | **Done** |
| 4 | Context compiler, budgets, evaluation harness | **Done** |
| 5 | codebase-memory-mcp adapter (optional) | **Done** |
| 6 | Barnhouse MCP server | **Done** |
| 7 | Sessions, tasks, checkpoints, Claude Code hooks | **Done** |
| 8 | Workspace map, terminal dashboard and shell | **Done** |
| 9 | Agent activity timeline (live) | **Done** |
| 10 | Measurement baseline | **Done** |
| 11 | Retrieval quality | **Done** |
| 12 | Python and call graphs | **Done** |
| 13 | Always-fresh index | **Done** |
| 14 | Edit-time context | **Done** |

Phase 30a (**done**, ADR 0037): `max_tokens` on search, trace, impact and
file context (MCP and CLI), ranked candidates for ambiguous names, and
`path_evidence` on trace steps.

Phase 30b–c (**done**, ADR 0039): affected tests of the working tree's
changes (`impact --tests`, `barnhouse_trace`), from static imports only, or
"run everything" with the reason; after-edit context names imports and calls
of removed or renamed definitions (inferred, by name); a commit-replay mode
of the edit-context benchmark. 23e not adopted. Measured offline only.
Documentation files (`.md`, `.mdx`, `.rst`) outside test, hidden and
test-bearing directories no longer force "run everything" (ADR 0050).

Phase 37d (built, **removed in 0.2.0**, ADR 0063): `[context.ranking] agent_access` (default 0), recency-decayed reads and edits by other sessions with a guard against files Barnhouse showed first; (`scripts/access-prior-replay.py`, since deleted). Identical results on the frozen sets (no activity there); not replayed on real activity; no benefit shown.

Phase 29 (**partly done**, ADR 0035, 0036): similar past commits, test
links and the generic-query gate (all three **removed in 0.2.0**, ADR 0063),
one-pass selection (default).
The change-frequency prior was built later (Phase 37a, ADR 0051; not
confirmed on the frozen sets; **removed in 0.2.0**, ADR 0063). Not done: feature-weight
tuning, per-language weighting, correcting the memory-versus-code shift.

Phase 37 (approved 2026-12-10): 37a change-frequency prior built, opt-in,
not confirmed (ADR 0051); 37b any-word memory search done, ranked packet
memories rejected twice (ADRs 0054, 0057); 37c memory usage counts done
(ADR 0052); 37d built, opt-in, no evidence of benefit (ADR 0056); 37e
verified and not built; 37f on hold.

Phase 38 (approved 2026-12-10): 38a one transaction per hook (ADR 0053);
38b memory listing index measured, not adopted; 38c refresh changes the
file list in place (ADR 0055, migration 0018; after-edit p50 at 100,000
files 555 → 260 ms); 38d lookup indexes and the slow first open
(ADR 0058, migration 0019). Early stop on by default (ADR 0059).

Phase 39 (approved 2026-12-12): 39a done — `scale-benchmark.py` measures the
first after-edit hook, a recorded-only Read hook, the first and second
search after a commit, peak memory per command (macOS) and, with a
profiling build, per-step hook times; report in
`docs/performance/phase39a-hook-profile-2026-12-12.md`. ADR index added
(39k). 39j done, no code change: only `context_explain` exceeds
Claude Code's 50,000-character result limit (`docs/performance/mcp-result-limits-2026-12-12.md`).
39i done: the opt-in Stop nudge is worded as facts (no effect measured).
39h done, no change adopted (`docs/performance/database-size-2026-12-12.md`).
39k done (ADR index, generated configuration reference, upgrade guide, one
diagnostics reader). 39b done (ADR 0060, migration 0020, schema version 20): deliveries are
remembered per agent. 39e done (ADR 0061): the Git flag cache. 39f done (ADR 0062): full walks change the file list in place. 39c done (bounded reap, one status per index). 39d done in part (stored remote and default branch in hook mode). 39g (32 MiB page cache on index connections) dropped after timing in 41c: cold index −16–19% but no-op-index memory +13–65% and cold-index memory +168–188% ([raw](../performance/results/phase-41-timed/)). Candidate 39l moved to Phase 40 (40m). Phase 40 (agent ergonomics, lean output, hot paths, structure) approved 2026-12-14, done except 40m and decision 6, which finished as 41b and 41a ([briefs](../tasks/phase-40/README.md)); Phase 41 ran 2026-12-15 ([briefs](../tasks/phase-41/README.md)).

41h grouping-aware packet estimates: not adopted (ADR 0071)

Phase 28 (**done**, ADR 0040): scale benchmark, refreshes proportional to
the change, pre-query checks limited to files Git cannot vouch for (with
the attributes guard), dependents that read only the rows around their
targets, session expiry and opt-in retention, Windows fixes. The after-edit
hook at 100k files is ~0.7 s, against a 500 ms target that was not met.
Windows CI passed on `9629df0` (2026-12-08).

Phase 34a (**done**, ADR 0041): the edit hook runs `git status` once;
after-edit p95 563 ms at 100k files (target 500 not met).

Phase 34b (**done**, ADR 0042): Claude Code's read, search and command hooks
run in the background; session writes by concurrent hooks are atomic. **Not
verified in a live Claude Code session.**

Phase 34c (**done**, ADR 0047): `context compile` at 100,000 files 1,670 →
385 ms clean and 2,130 → 844 ms dirty (p50); snippets look up one file, file
traces read only their rows (Python and Go still read everything), the sync's
`git status` serves the freshness labels; packets unchanged.

Phase 34d (**done**, ADR 0048): one `git status` serves the sync, its
refresh and the freshness labels of a query; 100,000 files: search 266 → 155
ms clean and 730 → 506 ms dirty (p50), compile dirty 862 → 748 ms. No
parallel stats: the profile showed no stat cost to parallelise.

Phase 42 (**done** locally, 2026-12-21; not yet pushed): release and CI hardening (draft detection, `dry_run`, `cargo-deny`, provenance
step, `justfile`); one bounded subprocess runner (`barnhouse_shared::process::run_bounded`, 42Q4); one `one_line` and one `write_atomic`;
half-narrow Python impact for the after-edit hook (ADR 0074; Django hook 290.8 → 111.0 ms in the benchmark's best case); `setup opencode`,
`setup --skill`, MCP prompts (ADR 0072), `context_compile` advertising `readOnlyHint: true`; completions and man pages, error hints,
`doctor` freshness/backups/Git-version checks, `db maintain --prune-backups`, `config path|validate|schema --install` and the `#:schema`
directive; `barnhouse-testkit` for test Git helpers. User-scope installs stay pinned to a workspace (ADR 0073). Workspace trust (42C8a, ADR 0075): commands, hooks and
`mcp serve` without `--workspace` use a discovered workspace only if the user owns it and has trusted it
(`workspace trust|untrust|trusted`, a per-user trust record, exit 16, `untrusted_workspace`); opt-in unpinning for Gemini and OpenCode user scope (`setup --per-project`, 42C8b) records trust only after confirmation. Offline timing only; whether agents use the connectors is unmeasured. Details: [ROADMAP_HISTORY.md](ROADMAP_HISTORY.md#phase-42--harden-connect-measure-the-unexplained).

Phase status and what is proposed next: [ROADMAP.md](ROADMAP.md) (33
dropped; 34–35 and 37–42 approved and done, with the exceptions in the
phase table of [ROADMAP_HISTORY.md](ROADMAP_HISTORY.md); 36 needs a live A/B
budget; release 0.2.0 is published).

## Interfaces

| Interface | Status |
|---|---|
| CLI command mode (JSON envelope, stable exit codes) | Implemented |
| Terminal interfaces: full-screen dashboard (`ui`) and slash-command shell (`shell`) | Implemented (ADR 0011); exercised in a pseudo-terminal and with an in-memory test backend |
| MCP server (stdio) | Implemented (`barnhouse mcp serve`); HTTP transport not implemented |
| HTTP API, Rust/TS SDKs, web dashboard | Not started |

## Deprecated

- `[orchestration]` configuration: ignored with a warning; removed in
  configuration version 2. Barnhouse does not orchestrate agents, run commands
  or manage worktrees; external agents own those capabilities.
