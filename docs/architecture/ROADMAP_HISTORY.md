# Roadmap history

The record of Phases 10–41: what was proposed, decided and measured, kept verbatim. The current direction, Now/Next/Later and open decisions are in [ROADMAP.md](ROADMAP.md); task status is in [docs/tasks/BOARD.md](../tasks/BOARD.md).

Proposed phases after 1–9 (see [IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md)).
Drawn from the [Trail-code assessment](COMPETITIVE_ASSESSMENT_TRAIL_CODE.md)
and Barnhouse's own open items. The summary table shows each phase's status;
each phase starts only on explicit approval, one at a time, with the usual rules:
additive migrations with backups, no source edits, no secrets or transcripts,
tests before claims.

## Summary

| # | Phase | Track | Size | Depends on | Needs a decision |
|---|---|---|---|---|---|
| 10 | Measurement baseline | Evidence | S | — | — (**done**: [baseline](../performance/baseline-2026-12-01.md)) |
| 11 | Retrieval quality | Evidence | M | 10 | — (**done**: [report](../performance/retrieval-2026-12-01.md)) |
| 12 | Python and call graphs | Code map | L | — | — (**done**: [report](../performance/python-2026-12-02.md), ADR 0014) |
| 13 | Always-fresh index | Code map | M | — | — (**done**: [report](../performance/freshness-2026-12-02.md), ADR 0015) |
| 14 | Edit-time context | Delivery | M | 11, 12, 13 | — (**done**: [report](../performance/edit-context-2026-12-02.md), ADR 0016; prompt context offered, off by default) |
| 15 | Shareable memory | Team | M | — | — (**done**: ADR 0017) |
| 16 | Knowledge capture | Team | M | 15 | — (**done**: ADR 0018) |
| 17 | Guardrails and CI | Team | M | 12, 15 | — (**done**: ADR 0019) |
| 18 | Install and setup | Adoption | M | — | — (**done**: ADR 0020) |
| 19 | More languages and external backends | Code map | L | 12 | — (**done**: Go, ADR 0021) |
| 20 | Views and attribution | Polish | M | 12, 14 | — (**done**: ADR 0022) |
| 21 | Hardening | Platform | S–M | — | — (**done**: ADR 0023; concurrency tests) |
| 22 | Honest token accounting | Tokens | S–M | — | — (**done**: ADR 0024, [report](../performance/token-efficiency-2026-12-03.md#phase-22-results)) |
| 23 | Denser context (23a–e) | Tokens | M | 22 | — (**23a–d done**: ADRs 0025–0028; 23e measured, not adopted: ADR 0039) |
| 24 | Lean MCP results (24a–c) | Tokens | M | 22 | — (**done**: ADR 0029) |
| 25 | Tool surface and long sessions (25a–d) | Tokens | L | 24 | — (**done**: ADRs 0030–0032; 25d measured, not adopted) |
| 26 | Honest evaluation | Evidence | S–M | — | — (**done**: ADR 0033, [report](../performance/honest-eval-2026-12-04.md)) |
| 27 | Live-agent A/B | Evidence | M | 26 | — (**harness built; two pilots hit a ceiling, no result yet**: [report](../performance/live-ab-2026-12-05.md)) |
| 28 | Scale and robustness | Platform | M–L | — | — (**done**, after-edit target not met: ADR 0040, [report](../performance/scale-2026-12-08.md)) |
| 29 | Retrieval from history and tuning | Retrieval | M | 26 | — (**done**: ADRs 0035, 0036; one-pass selection default; [report](../performance/phase29-retrieval-2026-12-08.md)) |
| 30 | Agent-facing result contracts | Tokens | M | — | — (**done**: ADRs 0037, 0039; [report](../performance/result-contracts-2026-12-08.md)) |
| 31 | Memory quality | Team | M | — | — (**done**: ADR 0038) |
| 32 | Later | Mixed | L | 26–28 | Release, embeddings, SCIP |
| 33 | Token accounting per model (33a–b) | Efficiency | S–M | 22 | Dropped (user, 2026-12-08: no paid API key) |
| 34 | Hook and query latency (34a–d) | Efficiency | M | 28 | — (**done**: 34a target not met, ADR 0041; 34b–d ADRs 0042, 0047, 0048) |
| 35 | Fewer tokens per session (35a–e) | Efficiency | M | — | **approved**; 35a not built (see 37e); 35b built opt-in, no significant change (ADR 0043); 35c early stop, default on (ADRs 0044, 0059); 35d part done (ADRs 0045, 0050); 35e done (ADR 0046) |
| 36 | Model profiles | Efficiency | M | 33, 27 | Live A/B budget |
| 37 | Usage-aware retrieval (37a–f) | Retrieval | M–L | 26, 29 | — (**approved** 2026-12-10; 37a built opt-in, not confirmed (ADR 0051); 37b any-word search done, ranked packet memories rejected twice (ADRs 0054, 0057); 37c done (ADR 0052); 37d built opt-in, no signal (ADR 0056); 37e not built; 37f on hold; [tasks](../tasks/phase-37/README.md)) |
| 38 | Platform hardening (38a–d) | Platform | M–L | 28, 34 | — (**done**, approved 2026-12-10: 38a ADR 0053; 38b measured, not adopted; 38c ADR 0055, migration 0018; 38d ADR 0058, migration 0019; [tasks](../tasks/phase-38/README.md)) |
| 39 | Access, cost and docs (39a–l) | Platform | M–L | 38 | **Approved** 2026-12-12 (tasks; the four decisions below are still open); 39a–c, 39e, 39f, 39h–k done, 39d in part; 39g built (`phase-39g`), timed in 41c and **dropped** (cold index −16–19%, cold-index memory +168–188%); 39l moved to 40m ([tasks](../tasks/phase-39/README.md)) |
| 40 | Agent ergonomics, lean output, hot paths, structure (40a–r) | Mixed | L | 39 | **Approved 2026-12-14; done except 40m and decision 6** (both finished in Phase 41 as 41b and 41a): ADRs 0063–0067, migrations 0021–0022, [report](../performance/phase40-results-2026-12-14.md) ([tasks](../tasks/phase-40/README.md)) |
| 41 | Finish, verify, narrow (41a–k) | Mixed | M–L | 40 | **Approved and run 2026-12-15**: 41a kept (ADR 0066); 41b Part 2 kept, Part 1 (parallel walk) dropped; 39g dropped; 41d stopped at its premise check; 41l: 0.2.0 vs 0.1.0 "not better as written" ([report](../performance/release-0.2.0-vs-0.1.0-2026-12-15.md)); 41j docs done 2026-12-18 (ADR 0067) ([tasks](../tasks/phase-41/README.md)) |

Order: the baseline (10) showed Barnhouse retrieves the right files less often
than a grep-style search, so retrieval quality (11) comes first; then close
the code-map gap that blocks Python repositories (12, 13); then push knowledge
at the right moment (14); then make memory a team asset (15–17); then make
adoption easy (18); then breadth and polish (19–21). Phases 15 and 18 do not
depend on the code-map work and can be moved earlier.

Phases 22–25 come from the [token efficiency audit](../performance/token-efficiency-2026-12-03.md):
first make every token count honestly and fix delivery defects (22), then
fit more relevant information into the same budget (23, 24), then shrink the
fixed cost of the tool surface and survive compaction (25).

## Track: Evidence

### Phase 10 — Measurement baseline (done)

Results: [baseline-2026-12-01.md](../performance/baseline-2026-12-01.md).

Goal: numbers before changes, so every later phase reports a measured effect
or none.

- Labelled evaluation datasets for 2–3 real workspaces (e.g. chainsight's web
  app, the demo, one public multi-repository project), committed under
  `fixtures/eval/` without private code (task, relevant `repo:path` lists).
- `barnhouse eval` results recorded in `docs/performance/` with method,
  machine, commit and dataset: P@5, R@10, MRR, tokens, latency vs the
  grep-style baseline — including where Barnhouse loses.
- Index benchmarks: cold and incremental `index` time and database size per
  repository size.
- Optional, later: an agent A/B harness (same tasks with and without Barnhouse,
  tool calls, tokens, time, correctness) — methodology first, no claims until
  run several times.

Acceptance: a reproducible `scripts/benchmark.sh`; published baseline table;
no performance claim anywhere without a linked measurement.

### Phase 11 — Retrieval quality (done)

Results: [retrieval-2026-12-01.md](../performance/retrieval-2026-12-01.md),
design: [ADR 0013](../decisions/0013-content-terms-and-ranking.md). Held-out
MRR 0.226 → 0.401 and recall@10 0.44 → 0.66 (grep 0.369 / 0.632); small
budgets (2,000 tokens) still trail grep on recall.

Goal: find the right files at least as often as a grep-style search, while
keeping packets small. The baseline showed MRR 0.225 vs 0.302 and recall@10
0.49 vs 0.63 on 60 real tasks, with causes identified per case.

- **Content terms without storing content**: a contentless FTS5 index over
  identifier and comment tokens of each file version (consistent with the
  data-ownership rule: tokens and positions, never source text; snippets are
  still read from disk).
- **Term weighting**: rare, specific terms count more than common ones
  (IDF over the workspace); scope words matched against path segments.
- **Repository affinity**: score repositories by how many task terms they
  match and concentrate candidates there, instead of interleaving noise from
  every repository.
- **Tests**: down-weight test files unless the task is about tests
  (configurable).
- Ranking weights stay configurable and explained per item (`context explain`).

Acceptance: on `fixtures/eval/public-ts.json` with `scripts/benchmark.sh`,
MRR and recall@10 at or above the grep baseline at an 8,000-token budget,
packets still within budget, indexing time and database size reported;
results published next to the baseline, including any metric that got worse.

## Track: Code map

### Phase 12 — Python and call graphs (done)

Results: [python-2026-12-02.md](../performance/python-2026-12-02.md), design:
[ADR 0014](../decisions/0014-python-and-call-graphs.md). Held-out Python MRR
0.086 → 0.431 and recall@10 0.17 → 0.73 (grep 0.333 / 0.696); TypeScript
retrieval unchanged. Not done from the original scope: Django URL
configuration, `pyproject.toml` names for the map (packages are found by
directory), call-graph accuracy measurement.

Goal: serve Python repositories natively and answer "who calls this?".

- Python extractor (tree-sitter-python): functions, classes, methods,
  decorators, module-level constants, imports (`import`, `from … import`,
  relative), `__init__` packages; Flask/FastAPI/Django route registrations as
  endpoints; `requests`/`httpx` calls as HTTP calls (feeding the workspace
  map).
- Call extraction for TS/JS and Python: call sites per symbol, resolved within
  the file, through imports, and to methods where the receiver is
  unambiguous; unresolved calls kept as named, `inferred` edges.
- New edges in the index (migration), `trace`/`impact` at symbol level
  (`CALLS`), parser-version bump so existing snapshots re-parse.
- Python package resolution for the map (`pyproject.toml` / `setup.cfg` names).

Out of scope: type inference, dynamic dispatch, language servers (Phase 19).

Acceptance: chainsight's Python services searchable and traceable; call
edges carry provenance (`observed` for syntax, `inferred` for name-only
matches); tests on fixtures for every resolution rule.

Decision: this reverses the frozen native-indexer scope in
[TARGET_ARCHITECTURE.md](TARGET_ARCHITECTURE.md#native-indexer-scope)
(TS/JS only, other languages and call graphs via external backends), and
would be recorded in a new ADR. Alternative: install and validate
codebase-memory-mcp for real (Phase 19) and keep native scope frozen.

### Phase 13 — Always-fresh index (done)

Results: [freshness-2026-12-02.md](../performance/freshness-2026-12-02.md),
design: [ADR 0015](../decisions/0015-always-fresh-index.md). A hook-reported
edit is searchable and traceable when the hook returns (44 ms median on the
Phase 10 workspace); 24 concurrent hooks lost no updates; a killed refresh
left the index consistent. Each query costs about 23 ms more for the check.
Deviation: `barnhouse watch` polls instead of using file-system events, and
hooks refresh within their own process (time-bounded) instead of in the
background.

Goal: agents never need to wait for a human to run `barnhouse index`.
The baseline measured a re-index after a one-file edit at about 0.07 s on
1,429 files, so re-indexing on every reported edit is affordable.

- Single-file re-index API: re-parse given paths into a new snapshot reusing
  everything else (builds on content-hash reuse).
- Hook-triggered: after a reported edit, re-index that file in the background
  (bounded, debounced, never blocking the hook beyond its budget).
- Query-time check: knowledge requests compare mtime/size of files they touch
  and refresh stale ones first (bounded per query).
- Optional `barnhouse watch` (foreground, file-system events, debounced).
- Freshness shown per repository in the dashboard and in tool results.

Acceptance: an edit reported by a hook is reflected in search and trace
within a measured bound on the Phase 10 workspaces; no lost updates under
concurrent hooks; index stays consistent if interrupted.

### Phase 19 — More languages and external backends (done: Go)

Design: [ADR 0021](../decisions/0021-go.md); results:
[go-2026-12-03.md](../performance/go-2026-12-03.md). Decisions taken: Go
first; the real codebase-memory-mcp run and language-server edges were not
chosen and remain open. Held-out MRR 0.355 → 0.659 (grep 0.404); TypeScript
and Python unchanged.

- Next languages by demand (e.g. Go, then Java/Kotlin), same contract as
  Phase 11.
- Run the codebase-memory-mcp adapter against a real installation, record
  fixtures, update the compatibility table.
- Optional language-server edges (`--lsp`) where a server is installed,
  marked `derived`.

## Track: Delivery

### Phase 14 — Edit-time context (done)

Results: [edit-context-2026-12-02.md](../performance/edit-context-2026-12-02.md),
design: [ADR 0016](../decisions/0016-edit-time-context.md). Decision taken:
prompt-time context is offered, off by default. Offline on the Phase 10
tasks, after-edit dependents name 15% (TypeScript) / 37% (Python) of the
other files changed in the same commit; nothing was given twice; every
delivery is on the timeline. Not measured: agent tool calls, tokens and
correctness (needs live A/B sessions).

Goal: push the right knowledge exactly when it matters, without reading
prompts by default.

- `PreToolUse` (Write/Edit) hook: before an edit, inject approved memories
  whose sources cite the file or its symbols (decisions, constraints, known
  bugs), within a small budget; recorded as `given` on the activity timeline.
- `PostToolUse` (Write/Edit) hook: after an edit, inject the blast radius —
  dependents of the changed symbols/file across repositories (imports, calls,
  HTTP consumers from the map).
- Throttling: once per file per session unless something changed; hard size
  caps below Claude Code's context limits.
- Opt-in only: `UserPromptSubmit` context — memories and code matching the
  prompt, with the prompt used in memory and never stored.
- MCP: `barnhouse_file_context` tool returning the same for any agent.

Acceptance: measured on Phase 10 tasks (tool calls, tokens, correctness);
nothing injected twice; every injection visible in the activity timeline.

Decision: whether prompt-time context is offered at all (it requires reading
the prompt, which Barnhouse has never done).

## Track: Team

### Phase 15 — Shareable memory (done)

Design: [ADR 0017](../decisions/0017-shareable-memory.md). Decision taken:
both — `.barnhouse-context/memories/` by default, any directory with `--dir`,
written only by the explicit export command. Round-trip, identity across
workspaces, conflict, duplicate, secret and symlink cases are covered by
tests.

Goal: approved knowledge travels with the code and is reviewed like code.

- `barnhouse memory export`: approved memories as deterministic Markdown
  (stable ids, front matter with type, scope, sources, approval) to a chosen
  directory; `--check` to detect drift.
- `barnhouse memory import`: files become **proposals** (never auto-approved);
  identical memories are recognised; conflicts with approved versions are
  reported, not overwritten.
- Round-trip tests; secrets screening on import.

Decision: where files live. Writing into a registered repository would break
the rule "never modify source files". Options: (a) the workspace's
`.barnhouse-context/` (planned in the target architecture), versioned as its
own Git repository; (b) a path the user chooses, possibly inside a repository,
written only by an explicit export command; (c) both.

### Phase 16 — Knowledge capture (done)

Design: [ADR 0018](../decisions/0018-knowledge-capture.md). Decision taken:
local documents, pull-request review comments (through the user's `gh`) and
the opt-in session-end nudge; batch review in the dashboard, deduplication
hints and "similar to" were not chosen and remain open. Dry run on this
repository: 21 proposals from 19 documents, nothing repeated on a second run.
Not measured: how many captured proposals humans approve, or whether the
nudge produces useful proposals in live sessions.

Goal: fewer memories lost because nobody wrote them down.

- Import existing guidance as proposals: ADRs, `CLAUDE.md`/`AGENTS.md`,
  `CONTRIBUTING.md` sections (read-only, chunked, sourced).
- Opt-in, read-only import of PR review comments via `gh` (bounded, screened,
  each a proposal citing the PR and lines).
- Session-end nudge (opt-in hook): ask the agent to checkpoint and propose
  memories for what it learned — the agent writes them; Barnhouse never
  summarises transcripts.
- Approval queue improvements: batch review in the dashboard, dedupe,
  "similar to" hints.

Decision: which sources are acceptable (PR comments involve other people's
words; docs import is local).

### Phase 17 — Guardrails and CI (done)

Design: [ADR 0019](../decisions/0019-check.md); guide:
[ci.md](../guides/ci.md). `check` also reads exported memory files
(`--memories`), so CI needs no database. On this repository with its ADRs
approved, 48 changed files gave 2 findings. The GitHub Actions example has
not been run on GitHub.

Goal: catch changes that contradict what the team decided.

- `barnhouse check [--base main]`: for changed files, list approved
  constraints/decisions/known bugs that cite them, memories that become stale,
  and changed HTTP routes or exported symbols with consumers in other
  repositories (from the map and call graph).
- Exit codes and JSON for CI; a documented GitHub Actions example.
- Severity from memory type (constraint > decision > learning); report only,
  never blocks unless configured.

## Track: Adoption

### Phase 18 — Install and setup (done)

Design: [ADR 0020](../decisions/0020-setup-and-releases.md). Decisions taken:
setup writes agent files only after showing the diff and a confirmation,
with backups and `--remove`; a tag-triggered workflow creates a draft
release with checksums and a generated Homebrew formula (no tap is created).
`--version` with the commit was not chosen. Not run on GitHub yet; Cursor's
file locations could not be re-verified against its documentation.

Goal: from nothing to an agent using Barnhouse in two commands.

- Release builds for macOS (arm64, x86_64) and Linux via GitHub Actions;
  checksums; a Homebrew tap; `barnhouse --version` with commit.
- `barnhouse setup claude-code|cursor|codex|gemini [--scope project|local|user] --dry-run`:
  shows the exact MCP and hook configuration diff, writes only after
  confirmation, keeps a backup, and `barnhouse setup --remove` undoes it.
- `barnhouse doctor` checks integrations (binary path, settings present,
  matcher up to date, MCP reachable).
- First-run guide in `barnhouse` with no arguments when stdout is a terminal.

Decision: Barnhouse has never written agent settings; this would do so only
on explicit confirmation, with a dry run and an undo.

## Track: Polish

### Phase 20 — Views and attribution (done)

Design: [ADR 0022](../decisions/0022-graph-view-and-session-attribution.md).
Decisions taken: terminal graph only (no web viewer, still no network
listener); session attribution included; the status line and activity
filters were not chosen and remain open. Attribution is tested with
harness-started processes, not yet in a live Claude Code session.

- Graph view: repository and symbol neighbourhoods (terminal first; a local,
  read-only web viewer bound to localhost only if wanted).
- Per-session attribution of MCP calls: the SessionStart hook hands the MCP
  server a session token (e.g. via an environment file the client passes
  through, where supported) so calls are tied to sessions, not just agent
  names.
- Status line for Claude Code: focused task, fresh/stale, memories awaiting
  approval.
- Activity filters (by session, agent, kind) and local time display.

Decision: whether a local web viewer is acceptable (it would be the first
network listener, localhost only, off by default).

## Track: Platform

### Phase 21 — Hardening (done)

- Split `StoreProvider` into per-subsystem providers (done differently: one
  provider, and each service declares only the store ports it needs,
  `barnhouse-application::stores`).
- Configurable activity retention and caps (done: `[activity]` in `config.toml`).
- Database maintenance (done): `db maintain` releases removed repositories'
  index data and compacts; size check in `doctor`.
- Change intelligence (Target Architecture §E; done, ADR 0023, `barnhouse changes`): symbol-level diffs between
  snapshots, downstream impact of a change.
- Concurrency tests for many simultaneous hooks and MCP servers (done:
  `apps/barnhouse-cli/tests/concurrency.rs`; found and fixed `index`
  failing while a hook refresh held the lock, and paths queued during an
  index run never being refreshed).

## Track: Tokens

Goal: more useful information per token an agent spends on Barnhouse, and
no token spent on what the agent cannot use. Each phase re-runs
`scripts/benchmark.sh` (recall, MRR, real tokens) and the edit-context
benchmark before and after.

### Phase 22 — Honest token accounting (done)

Result: packets at 2,000 tokens average 1,929 real tokens (were 2,440; 14 of
60 still over by up to 11%), none over at 8,000; retrieval about level
(ADR 0024). The parent-symbol item was not done: a large type's 60-line
snippet can end before the member that matched.

- Packets: estimate the rendered text of each item plus the packet framing,
  so packets stay within budget (today +12–23% over).
- Packets: move the packet id and estimate to the end, so repeat compiles
  on an unchanged index are byte-identical (cacheable).
- Packets: when a parent symbol fits, include it rather than excluding it
  as covered by one of its members.
- Hooks: count the changed-symbols header against the dependents cap,
  prefer existing over new symbols when tracing callers, and record as
  given only what was shown.
- Hooks: fingerprint dependents without line numbers.
- Hooks: after compaction, give memories again (clear the session's
  memory delivery records on `SessionStart` with source `compact`).
- Hooks: mark inferred call edges.

### Phase 23 — Denser context

Decided: the signature skeleton reserves up to 20% of the budget, and any
part of it no rescued item needs goes back to full items. Each sub-phase is
benchmarked (`scripts/benchmark.sh ts`, `scripts/packet-tokens.py`) and
committed on its own.

- **23a — Signature skeleton (done, ADR 0025).** Items cut for budget
  degrade to one line each (location and signature) instead of being
  dropped. Target was recall@10 at 2,000 ≥ 0.66; reached 0.689 (held-out)
  and 0.707 (tuning) on TypeScript, with gains on Python and Go and no
  change at 8,000.
- **23b — File-grouped rendering (done, ADR 0026).** One heading per
  file; one-line snippets inline; score tags and score-only reasons left to
  JSON and `explain`; shared reasons on the file heading. Target ≥ 30%
  fewer tokens for the same items: 30% at 8,000; recall unchanged.
- **23c — Cut large symbols instead of skipping them (done, ADR 0027).** A
  symbol that does not fit is shown with its first 15 lines and an elision
  marker before lower-ranked items fill the space. Small effect: 22 of
  1,868 items at 2,000 tokens; metrics level.
- **23d — Denser after-edit context (done, ADR 0028).** Dependents grouped
  by directory (median text −40% TypeScript, −47% Python, co-change recall
  unchanged); full lists for the first 12 edited files per session, then a
  count (memories exempt).
- **23e — Importer count when the interface did not change (measured, not
  adopted; ADR 0039).** A commit replay found those importers among the
  commit's other files 8.4% of the time (threshold: under 5%), from 0.5% to
  26% by repository.

### Phase 24 — Lean MCP results

Decided: for clients with `structuredContent`, the text content becomes
terse text; the full JSON stays in `structuredContent`; older clients keep
JSON text.

- **24a — Slim evidence (done, ADR 0029).** Provenance once per
  repository per page; no null or default fields; the capability note only
  when relevant. Search, trace and impact results 54–61% smaller.
- **24b — Terse text (done, ADR 0029).** One line per hit or step with a
  footer for structured-era clients; memory search projection; trimmed
  overview; `file_context` as the hooks' text. Text tokens vs 24a: search
  1,853 → 770, trace 2,033 → 491, impact 4,841 → 1,204.
- **24c — Defaults and schemas (done, ADR 0029).** Search 10, trace depth
  2 and 20 steps, with truncation hints and merged duplicate steps; tighter
  schemas and shorter descriptions (`tools/list` 3,528 → 3,282 tokens).

### Phase 25 — Tool surface and long sessions

Decided: merged tools are listed; the old names are still accepted (not
listed) for one release with a deprecation warning.

- **25a — Merged tools (done, ADR 0030).** 27 → 19 listed tools (`status`,
  `search`, `trace`, `task_update` with `start`); old names callable for one
  release; four core tools `alwaysLoad`; instructions written for tool
  search. `tools/list` 3,282 → 2,921 tokens; ~1,000 upfront under tool
  search.
- **25b — Compaction (done, ADR 0031).** A `PreCompact` hook tells the
  summary which Barnhouse ids to keep (task, memories given, packets, files
  edited); each is re-fetchable by id.
- **25c — Candidate limits and the 8,000-token gap (done, ADR 0032).** The
  gap came from deduplication, not the limits: a covered file lost its
  rank to a weaker symbol of the same file. Fixed (MRR up on every
  dataset, e.g. TypeScript held-out 0.401 → 0.559/0.581; recall@10 0.689 →
  0.733 at 2,000, 0.660 → 0.750 at 8,000). Scaling the limits changed
  nothing and was not adopted.
- **25d — Graph-ranked candidates (measured, not adopted).** Files linked
  to two or more of the five strongest hits got higher proximity and
  relevance. Changes were within ±0.01 and held-out sets lost slightly
  (Python held-out P@5 0.177 → 0.167, Go held-out recall@10 0.908 →
  0.900), so it was reverted. Replaced the planned repository-wide outline
  (decided with the user: off-task content distracts and its benefit could
  not be measured). Raw results:
  `docs/performance/results/2026-12-04-phase25d-not-adopted.json`.

## Track: Next (proposed 2026-12-04)

From the [research and review of 2026-12-04](RESEARCH_2026-12-04.md).
Nothing here is approved. Order: make measurement honest first (26), then
measure agents (27) and scale (28), because every later claim depends on
them.

### Phase 26 — Honest evaluation (done)

Result ([report](../performance/honest-eval-2026-12-04.md), ADR 0033): every
claimed Phase 22–25 gain holds in direction at the parent commit, mostly
smaller; Phase 22 and 23a cost snippet coverage at 2,000 tokens, won back by
23b and 23c. On the frozen sets (178 tasks, run once) Barnhouse leads grep by
recall@10 +0.145 and MRR +0.245 at 2,000 tokens (p < 0.001). Leakage had
inflated grep's recall on most sets and Barnhouse's MRR on all of them.

- Evaluate each task at its parent commit (`commit^`), so the change's own
  names cannot match the task.
- Paired bootstrap 95% intervals for every metric; effects inside the
  interval are reported as "no change".
- A new held-out set, frozen and run once per phase; tune only on tuning
  sets.
- Re-run the Phase 22–25 results under the new method and correct ADRs
  where needed.
- Add a separate metric: whether shown snippets cover the changed lines.

Found while building it (2026-12-04): an incrementally updated index ranks
differently from a fresh one. Full-text BM25 statistics
(`file_terms_fts`, `symbols_fts`, `files_path_fts`) count every stored file
version, including the previous snapshot's, and the content search applies
`LIMIT 5000` before filtering to the current snapshot
(`search_store.rs:300`). Users' rankings therefore depend on indexing
history. **Fixed** (ADR 0034, migration 0014): full-text rows only for
current file versions, with terms stored so a version can be re-added when
it becomes current again; candidates filtered before the limit; ties
broken by location. Incremental and fresh now score identically (0 of 42
checks differ, was 26).

### Phase 27 — Live-agent A/B

- Headless Claude Code on ~30 bug-fix tasks at their parent commits; arms:
  no Barnhouse, MCP only, MCP + hooks; Barnhouse's CLI blocked in all arms;
  3 runs per arm.
- Measure test pass rate (with intervals), tokens, tool calls, time and
  context left; a checklist of live-unverified features (edit-time context,
  attribution, terse text, merged tools, `PreCompact`) with observed
  transcripts.
- Calibrate token estimates to Claude's counts from API usage.
- Benchmark scripts only; calls the model API (needs approval and budget).
- **Status (2026-12-05):** harness `scripts/live-ab.py` built (isolated
  sessions, three arms, hidden tests, graded by the fix's tests). Two pilots
  of 6 click/flask/httpx bug fixes × 3 arms with `claude-sonnet-5-5`
  ($2.08 for 36 sessions): every session passed in 10–30 s and no agent
  called a Barnhouse tool or ToolSearch, so arms cannot be compared. The
  after-edit hook did deliver dependents to the model (7 of 12 `mcp+hooks`
  sessions), and unused MCP tools cost about nothing (deferred). Next: tasks
  the agent cannot solve by grep from memory — less familiar or private
  repositories, larger workspaces, cross-repository changes
  ([report](../performance/live-ab-2026-12-05.md)).

### Phase 28 — Scale and robustness

Result (ADR 0040, [report](../performance/scale-2026-12-08.md)): at 100,000
files the after-edit hook went from 2.9 s to ~0.7 s (p95 728 ms; target
under 500 ms **not met**, roadmap 34a), clean search 407 → 265 ms and dirty
search 1,186 → 795 ms (p50). No-op indexing is 15–28% slower and the
database 7–9% larger. Windows CI passed on `9629df0`.

- 100k+-file benchmark on two public repositories: index time, size,
  query and hook latency (p50/p95).
- Edit refresh proportional to the change, not the repository (copy
  unchanged file rows inside SQLite, or overlay snapshots).
- Skip the per-query freshness stat when HEAD and the Git index are
  unchanged; parallel stats otherwise.
- Windows: separator-safe hook paths, a hook test, a green Windows CI run.
- Retention for packets, events, file changes, deliveries and sessions;
  expire crashed sessions.
- Regression test that Git calls cannot take options from input (**done
  in Phase 29a**, with inherited Git variables removed; ADR 0035).

### Phase 29 — Retrieval from history and tuning

Each measured with Phase 26's method on its own:

- **29a — Similar past commits (built, opt-in, not default).** Read-only
  `git log` at the snapshot's commit, BM25 over stored message terms →
  files, fused with search (ADR 0035, migration 0015,
  `[context] similar_commits`, default off;
  [report](../performance/similar-commits-2026-12-04.md)). Tuning +
  held-out (360 tasks): recall@10 +0.079 at 2,000 and +0.075 at 8,000, MRR
  +0.052 and +0.053 (all p < 0.05); packets +342 tokens at 8,000. Frozen
  sets (178 tasks, run once): pooled recall@10 +0.042 (p = 0.090) and
  +0.046 (p = 0.062), MRR +0.039 and +0.030 — **no change**; TypeScript
  better (recall +0.104, MRR +0.136), Python no change, Go MRR −0.04
  (not significant). Task texts are commit subjects, which likely flatters
  the feature. Open: per-repository or per-language weighting,
  down-weighting generic maintenance queries, the memory-versus-code shift,
  shared BM25 statistics across repositories.
- **Change-frequency prior: not done.**
- **Feature weights tuned on tuning sets: not done** beyond three constants
  of the new features (no change). Per-repository or per-language history
  weighting: not done.
- **Test-to-source links (built, opt-in):** no measurable retrieval change.
- **One-pass selection (done, default):** frozen MRR +0.071 at both budgets,
  recall@10 no change; fewer signature lines (ADR 0036,
  [report](../performance/phase29-retrieval-2026-12-08.md)). Replaces 25c's
  fix; `one_pass_selection = false` restores it.
- **Generic-query gate (built, opt-in):** changed 1 of 360 tasks.
- **Per-repository history statistics: rejected** (worse than BM25).
- **Memory-versus-code shift:** measured, not corrected.

### Phase 30 — Agent-facing result contracts

30a (done, ADR 0037) covers the first two points: results without a budget
are unchanged on hono; the tool list grew by 89 `o200k_base` tokens; no
effect on agent task success was measured.

30b–c (done, ADR 0039,
[report](../performance/result-contracts-2026-12-08.md)) covers the last two.
Affected tests: 49% of replayed commits say "run everything" (31% only for
documentation files; 24% after ADR 0050), and answered lists held 91% of the tests changed.
Users of removed code changed 5 of 937 replayed edits and cost about 96 ms on
a rename at 100,000 files. 23e was not adopted. Agent task success was not
measured.

- `max_tokens` on search, trace, impact and file context: whole items
  trimmed, `shown`/`total` reported, warnings and freshness never trimmed.
- Ambiguous names return ranked candidates with exact ids; trace paths
  carry the confidence of their weakest hop.
- Affected tests for a diff, with "run everything, because …" when the
  graph cannot tell.
- Dependents of removed and renamed code (inferred, from stored call sites
  and imports); a commit-replay mode for the edit-context benchmark, then
  decide 23e.

### Phase 31 — Memory quality (done; ADR 0038)

- "Possibly duplicate" / "possibly conflicting" hints and lint warnings on
  propose and update; `barnhouse memory audit` (read-only, `--strict`).
- Package scope honoured in packets and before edits; path globs.
- Compact memory index in packets, opt-in: smaller on a seeded corpus
  (8,000 tokens: 4,302 → 2,201), effect on agents unmeasured.
- Not done: conflicts with captured docs, lint for unscoped "always/never"
  and for what is derivable from code, a compact index in hooks.

### Phase 32 — Later

- First release (tag 0.1.0); remove the old MCP tool names in 0.2.0
  (done on the 0.2.0 branch).
- Background watcher inside `mcp serve` (OS file events, per-file pending
  notice).
- Optional backend reading user-generated SCIP indexes.
- Change-intelligence events and automatic stale marking (Target
  Architecture §E); validity windows for memories.
- Contracts as records (OpenAPI, protobuf).
- Optional local embeddings fused with BM25 (opt-in download).
- Split the largest modules when next touched; more languages by demand.


## Track: Efficiency (proposed 2026-12-08)

Goal: fewer real tokens and less waiting per agent session, on every model
Barnhouse is used with. Order: count tokens honestly per model first (33),
because every later token claim depends on it; then latency (34) and session
tokens (35), each measured on its own; model profiles (36) last, because only
a live A/B can show they help. Nothing here is approved except 33a.

Facts this plan rests on (Claude docs read 2026-12-08; verify before
building):

- Claude Opus 4.7 and later (including every Claude 5 model) use a tokenizer
  that counts about 30% more tokens for the same text than earlier models.
  ADR 0024's `ceil(chars / 3.5)` was checked against `o200k_base` only, so
  packets may run over their budget in Claude tokens.
- The token-counting endpoint (`/v1/messages/count_tokens`) is free
  (rate-limited) and counts under the tokenizer of the model passed.
- Claude Code hooks learn the model from `SessionStart` (`model`, not always
  present) and `PostModelSwitch` (`to_model`); there is no model variable in
  the environment.
- `PostToolBatch` fires once per batch of parallel tool calls; `PostToolUse`
  fires once per call, concurrently. Hook text over 10,000 characters is
  replaced by a file path and a 2,000-character preview.
- Command hooks accept `async: true` (not awaited) and an `if` rule
  (for example `Edit(*.ts)`) that skips spawning the process.

### Phase 33 — Token accounting per model

**Dropped (2026-12-08):** counting needs an API key the user will not pay
for. Token claims keep using `ceil(chars / 3.5)` and `o200k_base`, which
likely under-count for Claude 4.7 and later; say so with every claim.
`scripts/claude-tokens.py` is ready if a key ever exists.

- **33a — Calibrate against Claude's counts (approved 2026-12-08).** A
  script sends a fixed corpus of rendered Barnhouse text (packets at 2,000
  and 8,000 tokens, after-edit text, MCP terse and JSON results,
  `tools/list`, instructions) from the public benchmark repositories only to
  `count_tokens`, for one model per tokenizer generation (for example
  `claude-haiku-4-5`, `claude-sonnet-5-5`). Report characters per token by
  text kind and model, and the share of packets over budget in real tokens.
  Needs `ANTHROPIC_API_KEY`; no other text leaves the machine. Store raw
  counts under `docs/performance/results/`. **Status:** script
  `scripts/claude-tokens.py` built and checked with `--dry-run` (152 items
  and the tool list); no counts taken yet.
- **33b — Per-model estimate.** If 33a shows a gap above ~5%, replace the
  fixed 3.5 with a factor per tokenizer family (`[tokens] profile =
  "claude" | "o200k" | "auto"`), chosen from the session's model when known
  (record `model` from `SessionStart` and `PostModelSwitch` on the agent
  session). Budgets stay in the model's own tokens. Measure: packets over
  budget in real tokens per family; retrieval at the same real budget.

### Phase 34 — Hook and query latency

Starting point at 100,000 files (2026-12-08, after 28f): after-edit p95
~670 ms (target < 500), `context_compile` clean p50 ~1.65 s, dirty search
p50 ~720 ms vs 264 ms clean.

- **34a — After-edit under 500 ms without losing freshness (done, target
  not met: p95 563 ms; ADR 0041).** Planned: One
  `git status` per hook, passed from the refresh to the pre-query sync
  (~100 ms); no WAL checkpoint inside the hook (leave it to maintenance or
  a later connection; ~80 ms); then re-profile the refresh writes (~255 ms).
  Concurrency test 30× clean.
- **34b — Fewer waits on hooks. Done** (ADR 0042). Read, Grep, Glob and Bash
  `PostToolUse` hooks are `async`; edits stay synchronous. This does **not**
  reduce the number of hook processes. The wait removed is ~5 ms per call in
  a small workspace; not verified in a live session. Fixed first: a
  session-write race between concurrent hooks. Not adopted: `if` rules (one
  rule per handler, no negation; skipped files would lose attribution and
  refresh) and `PostToolBatch` (no matcher, so a process after every batch;
  delays the edit refresh).
- **34c — `context_compile` at scale. Done (ADR 0047).** The profile
  contradicted the guesses: ~40% of a compile was each snippet listing every
  file of the repository, ~19% the whole import graph for five one-step
  traces, ~7% a second `git status`. All three fixed; packets unchanged.
  Clean p50 at 100,000 files 1,670 → 385 ms, dirty 2,130 → 844 ms (10,000
  files: 202 → 73, 266 → 136); no other metric moved. Parallel
  per-repository search was not tried (one repository measured).
- **34d — Dirty queries. Done (ADR 0048).** The profile found no stat
  cost to parallelise: the dirty set's check is under 4 ms (11 files), and
  even with every file forced into the check (attributes) `lstat` is ~65 ms
  against ~3.3 s of Git. What was there: `git status` three times per dirty
  query, twice per clean one. One status now serves every look of a query:
  search at 100,000 files 266 → 155 ms clean, 730 → 506 ms dirty; compile
  dirty 862 → 748 ms; hooks, indexing unchanged (a first version regressed
  the after-edit hook by ~110 ms; caught, fixed, re-measured). The refresh
  (~350 ms of a dirty query) is untouched.
- Kept parked: the `p28-lock` busy handler, unless "database is locked"
  returns.

### Phase 35 — Fewer tokens per session

Needs a session benchmark first: replay sequences of 3–5 related queries
and edits from the evaluation tasks and count total real tokens (33a's
factor), recall and snippet coverage across the session, not per call.

- **35a — Send once per session.** Packets and MCP results replace items
  already delivered in the session with a one-line reference by id
  (re-fetchable), as hooks already do; the cacheable part above the footer
  stays byte-identical.
- **35b — Snippets centred on the match.** A large symbol's window shows
  the lines around the matched member instead of its first lines (open
  since Phase 22). Measure: snippet coverage of changed lines and tokens.
  Built, opt-in (`centred_snippets`), measured: **no significant change**,
  stays off (ADR 0043). Repeat share in the session benchmark 0.19-0.22. The old snippet metric counted
  lines that were not shown; it is fixed.
- **35c — Early stop.** End a packet when the score drops sharply instead
  of filling the budget; ships opt-in until the frozen sets confirm no
  recall loss. Built (`early_stop`; opt-in at first, default on since ADR 0059). Measured: the step rule (below
  0.6 of the previous item) never fires; the rule is now "below 70% of the
  top score", which saves 1.9% (2,000) and 5.5% (8,000) of tokens on the
  pooled sets and 1.5% and 5.4% on the frozen sets, with no recall loss on
  either; it first stayed off because
  agent task success is not measured (ADR 0044,
  [report](../performance/phase35c-early-stop-2026-12-09.md)).
  **Turned on by default 2026-12-11 (ADR 0059)** with the user's approval;
  `early_stop = false` opts out.
- **35d — Leftovers (part done, ADR 0045: compaction note groups files,
  tens of tokens per compaction; no hook memory index, since before-edit
  text is the memory content; dependents already grouped).** Compact memory index in hooks (Phase 31);
  documentation files no longer force "run everything" in affected tests
  (**done**, ADR 0050: 48.7% → 23.9% of replayed commits, proxy recall
  91.3% → 91.0%; prose beside test files still blocks); per-repository path prefix
  written once.
- **35e — Tool surface per client.** Re-measure `tools/list` and upfront
  tokens with 33a's counts; trim descriptions where Claude counts most.
  Done (ADR 0046): `tools/list` 3,093 → 3,021 `o200k_base` tokens (all with
  instructions 3,216 → 3,144; the four upfront tools 1,029 → 996). Small:
  ADR 0029 had trimmed most. Agent effect not measured.

### Phase 36 — Model profiles

- Profiles keyed by model family: default packet budget, after-edit cap,
  which tools load upfront (`alwaysLoad`), instruction detail; terse text
  vs JSON stays per client. Non-Claude clients: `o200k_base` counts, no
  `alwaysLoad`.
- Offline benchmarks cannot show that a smaller model needs smaller or
  more explicit context; only a live A/B can (Phase 27 harness, harder
  tasks, Haiku / Sonnet / Opus × with and without Barnhouse). Needs
  approval and an API budget; without it, profiles change token counts
  only and no benefit is claimed.

### Phase 37 — Usage-aware retrieval

Approved 2026-12-10. Goal: as projects grow, what agents actually use and
what changes often becomes easier to reach, without letting popularity pull
in unrelated items. Every signal is a **prior** on candidates that already
matched the task, ships opt-in (weight 0) and changes a default only after
the frozen sets. Data comes from tables Barnhouse already keeps (`activity`,
`context_deliveries`, `context_feedback`, commit history); counts only, no
transcripts. Task briefs for agents: [docs/tasks/phase-37](../tasks/phase-37/README.md).

- **37a — Change-frequency prior.** Sixth ranking feature from commit
  history (recency-decayed commit counts per file, huge commits ignored).
  Measurable offline with `eval-at-parent.py`. Listed as not done in
  ADR 0036. **Built, opt-in, not confirmed (ADR 0051):** pooled sets
  recall@10 +0.035/+0.039; frozen: +0.030 at 2,000 (p = 0.026), no change at
  8,000, MRR −0.04 at both, +356 tokens (+9%) at 8,000. Stays off.
- **37b — Ranked memory retrieval.** One BM25 full-text query for packet
  memories instead of one query per term with relevance = share of terms
  matched (common words weigh as much as rare ones today); `memory search`
  falls back to any word when every word finds nothing. Measured with
  `--seed-memories`, including the memory-versus-code shift. **Partly done (ADR 0054):** the
  fallback shipped; the packet flag failed its rule (memory items per packet
  +163% to +1,131% in three of four cells, snippet coverage worse at 2,000)
  and was not merged. **Second try (37b-2, ADR 0057) rejected too:** four
  relevance variants on the tuning sets each failed the rule or were
  degenerate on the seeded memories; packets unchanged.
- **37c — Memory usage counts.** Deliveries and ratings per memory in
  `memory audit` (never delivered, mostly irrelevant) and as the tie-break
  of the compact memory index. Reporting and ordering only. **Done (ADR 0052);**
  retrieval unchanged by construction in the eval.
- **37d — Agent-access prior.** Recency-decayed reads and edits per file
  across sessions, excluding files Barnhouse had shown the session first
  (loop guard). Cannot be proven offline: evaluated by replaying recorded
  activity, reported as weak evidence; stays opt-in until a live A/B.
  **Built, opt-in, no evidence of benefit (ADR 0056):** frozen sets identical
  with and without it (no activity in the eval workspaces); the replay script
  exists but no workspace with real activity was available. 37f should not start.
- **37e — Send once per session for MCP results** (revives 35a without
  `after_packet`): verify first that one MCP process maps to one session
  and that compaction can be observed; build opt-in only if both hold.
  **Verified 2026-12-10, not built.** A subagent shares its parent's MCP
  process and `session_id`, so the server cannot tell a subagent that has
  not seen an item from the parent that has; a "sent earlier" reference
  would point at nothing. Compaction is observable only through the
  `SessionStart` hook, which clears just the `memory:` keys, and a lost
  hook leaves dangling references. Revisit only if hook payloads can
  identify subagents (not checked against the Claude Code docs).
- **37f — Session primer** (most-used files and memories at
  `SessionStart`). On hold: 37d showed no signal (ADR 0056); tokens added are
  certain, benefit is not.

Not adopted: popularity as a source of candidates (drift toward a few
files), storing aggregates beyond `[activity]` retention (ask first),
promoting unapproved memories by use.

### Phase 38 — Platform hardening

Approved 2026-12-10. Briefs: [docs/tasks/phase-38](../tasks/phase-38/README.md).

- **38a — Fewer write transactions per hook.** One transaction for a
  hook's outcome; the Windows lock contention (many short fsync'd commits
  past the 5 s busy timeout) was only kept out of CI by running the
  concurrency tests serially (2026-12-10). **Done (ADR 0053):** commits per hook 7 → 2
  (SessionStart), 5 → 1 (before-edit, Stop, SessionEnd), 16 → 8 (after-edit,
  six of them the refresh); no latency change at 10,000 or 100,000 files
  (one session, idle machine); Windows CI 5 of 5 passes since, against
  failures before.
- **38b — Memory listing index.** Only if measurement shows the sort costs
  more than 20 ms at 5,000 memories.
  **Measured 2026-12-10, not adopted:** the listing takes 0.5–0.7 ms at
  5,000 memories and 2–3 ms at 20,000 (generated data, SQLite only, noisy:
  other builds ran). The brief's index `(workspace_id, status, updated_at)`
  would not remove the sort without a status filter; `(workspace_id,
  updated_at DESC, id)` would, saving under 1 ms at 5,000. Revisit at tens
  of thousands of memories.
- **38c — Refresh without copying unchanged snapshot rows.** The remaining
  after-edit cost at 100,000 files (p95 ~560 ms, target < 500). Design note
  first; needs a migration.
  **Profiled 2026-12-10 (38c-1, one idle machine, p50 of 90 hooks):** at
  100,000 files the hook is 561 ms: unchanged-row copy 109 ms (19.5%),
  delete of the released snapshot's rows + orphan scan 86 ms (15.3%), WAL
  checkpoint 76 ms (13.5%, caused by the ~16,200 frames those two write),
  all seven commits 6 ms (1.1%), everything else 278 ms (49.5%; `git status`
  alone ~114 ms). At 10,000 files the O(N) rows are 17%. `synchronous=NORMAL`
  changed nothing. So fsync and transaction merging are not the lever; making
  the refresh O(change) is (projected ~300 ms at 100,000, an estimate).
  **Done 2026-12-11 (38c-2, ADR 0055, migration 0018):** a refresh changes
  the repository's current file list in place (new `snapshot_changes`
  journal; repositories point at the list). One machine, two runs per arm:
  at 100,000 files after-edit p50 555 → 260 ms (p95 ~566 → ~273, target
  < 500 met), before-edit 13 → 6 ms, dirty search 510 → 226 ms, dirty
  compile 745 → 466 ms; at 10,000 files after-edit 89 → 60 ms. Cold index,
  no-op index and database size unchanged; fresh and incremental indexes
  score identically on the public ts/py/go sets. Open: migration costs
  ~3 s plus a backup on a 100,000-file database; slow first open of a
  freshly copied database not investigated.
  **38d, 2026-12-11 (ADR 0058, migration 0019):** the slow first open was
  Git's index refresh of a copied tree (7.8 s for the first `git status`,
  0.11 s after; the v17 binary shows it too), not the migration, whose
  cost is the pre-migration backup (~3 s); no fix, documented. Two lookup
  indexes added (`index_snapshots (membership_id, completed_at)`,
  `history_commit_files (path)`): neutral on the scale benchmark (no
  history there), per-path history lookup 21.8 → 0.47 ms on a synthetic
  50,000-commit history. The journal omits mtime-only changes: harmless
  (nothing reads it), documented.

### Phase 39 — Access, cost and docs

Proposed 2026-12-11 from three read-only surveys (model access, performance,
documentation) and the slow-open investigation; **approved 2026-12-12** (tasks only; the four decisions below still need an explicit yes). Briefs:
[docs/tasks/phase-39](../tasks/phase-39/README.md). Gains below are survey
estimates unless they cite a measurement; each task measures before it claims.

- **39a — Profile first, extend the scale benchmark.** At 100,000 files the
  after-edit hook is 260 ms, of which `git status` is ~114 ms (38c-1); the
  other ~146 ms has never been broken down. Add three metrics the benchmark
  lacks: the first hook and query after a commit, peak RSS per command, and
  a near-empty hook (startup alone). Every later task depends on this.
  **Done 2026-12-12**: [report](../performance/phase39a-hook-profile-2026-12-12.md).
  At 100,000 files the after-edit hook (258 ms) is ~147 ms in 7 Git
  processes (`git status` 109, the pre-query sync's three calls 28), 55 ms
  in a one-path discovery walk that still scans sibling directories (new,
  unmeasured on real repositories: candidate **39l**), 41 ms in the graph
  query and ~10 ms in database work. The first `search` after a commit
  costs 974 ms against 145 ms for the second (39f's target). Start-up is 4
  ms; a recorded-only hook takes 5.7 ms and 14 MB.
- **39b — Subagent-aware deliveries.** Claude Code hook input now carries
  `agent_id` and `agent_type` inside subagents, with the parent's
  `session_id` (hooks docs, read 2026-12-11). Barnhouse ignores them
  (`barnhouse-claude-code/src/lib.rs:69-84`) and de-duplicates deliveries
  per session, so a subagent is not given context its parent already got.
  Key deliveries on (session, agent); needs a migration. **Done 2026-12-12**
  ([ADR 0060](../decisions/0060-subagent-aware-deliveries.md), migration
  0020, [report](../performance/phase39b-subagent-deliveries-2026-12-12.md)):
  no change in hook or query time; migration plus backup +3.1 s once at
  100,000 files; activity rows do not record the agent yet.
- **39c — Git call hygiene.** Bound the wait after a timed-out Git process
  is killed (`barnhouse-repositories/src/lib.rs:251-252`, unbounded today);
  share one `git status` per `index` run (`index.rs:573`, `:1287`); test
  whether `GIT_OPTIONAL_LOCKS=0` makes every call on a copied tree redo
  Git's full re-check (a doc note if so: writing Git's index is out of
  bounds). The 911 s and 86 s outliers (ADR 0058) are explained by machine
  sleep or I/O throttling and a full re-hash, not by a code wait. **Done 2026-12-13** ([report](../performance/phase39c-git-calls-2026-12-13.md)): bounded reap, one status per index (no-op index at 100,000 files 0.58 to 0.46 s); on a copied tree `GIT_OPTIONAL_LOCKS=0` leaves every status at ~1.7 s until Git's own index is refreshed (documented, not changed).
- **39d — Fixed per-hook costs.** The after-edit hook opens the database
  6–7 times, loads config per service and asks Git for remotes and the
  default branch on every run. One connection and one config per process;
  stored remotes in hook mode. Estimate 5–20 ms (matters most at 10,000). **Done 2026-12-13, in part** ([report](../performance/phase39d-hook-fixed-costs-2026-12-13.md)): stored remote and default branch in hook mode (hook -7 ms at 10,000 files, -9 ms at 100,000). One connection and one config per process not done: database opens total about 3 ms and the change would touch ADR 0053.
- **39e — Cache Git's hidden-change flags** (skip-worktree, assume-unchanged,
  attributes) keyed on a fingerprint of `.git/index`. Estimate 10–50 ms at
  100,000 per query and hook; atomic cache writes (concurrent processes). **Done 2026-12-13** ([report](../performance/phase39e-flag-cache-2026-12-13.md), ADR 0061): hook -7 ms at 10,000, -13 ms at 100,000; second search after a commit +16 ms at 100,000.
- **39f — Full walks change the file list in place.** ADR 0055 for walks:
  no-op index 1.1 s at 100,000 and the first hook after a commit write
  every row again. Needs 39a's post-commit metric and the fresh ==
  incremental check (ADR 0034). **Done 2026-12-13** ([report](../performance/phase39f-in-place-walk-2026-12-13.md), ADR 0062, no migration): first search after a commit 1,028 to 477 ms at 100,000 files (128 to 83 ms at 10,000), no-op index 1.10 to 0.62 s, retrieval identical.
- **39g — Indexing page cache.** Cold index is 116 µs per file at 10,000
  and ~195 µs at 100,000 (measured); try `cache_size` on index connections
  only, after profiling. Reports RSS.
- **39h — Database size.** 594 MB at 100,000 files with no breakdown;
  size drives the pre-migration backup. `dbstat` first, then shrink the
  largest table if it pays. **Done 2026-12-12, no change adopted**
  ([report](../performance/database-size-2026-12-12.md)): 544 MB at 100,000
  synthetic files; the symbols table with its indexes is 38%, the symbol
  full-text index 26%. Dropping `signature` from that index would save
  63 MB (11.5%) but changes ranking and needs a retrieval evaluation first.
- **39i — Hook text as facts.** Claude Code's docs say context written as
  commands can trip prompt-injection defences; the Stop nudge
  (`edit_context.rs:390-395`) is imperative. Rephrase; only a live session
  can show an effect. **Done 2026-12-12:** the docs statement is confirmed
  (hooks page: "Write the text as factual statements rather than imperative
  system instructions"). Only the Stop nudge was imperative (opt-in, default
  off) and is reworded; before-edit, after-edit, prompt and SessionStart
  texts already state facts; `PreCompact` stays an instruction by design.
  No effect measured.
- **39j — MCP results under 50,000 characters.** Claude Code saves larger
  results to a file (an extra read); Barnhouse caps at 512 KiB. Measure
  with `mcp-result-sizes.py`, then cap `budget`/`expand` or declare
  `anthropic/maxResultSizeChars`. **Done 2026-12-12, no code change**
  ([report](../performance/mcp-result-limits-2026-12-12.md)): the 50,000-
  character rule and the annotation are confirmed in the Claude Code docs;
  of 19 calls at maximum arguments only `context_explain` exceeds it (53,388
  characters at the default budget), and a file is the right place for that
  diagnostic dump.
- **39k — Documentation structure.** ADR index (`docs/decisions/README.md`),
  a configuration reference checked against `schemas/config.v1.schema.json`,
  an upgrade guide for 0.1.0 → 0.2.0; `ui` help names the Graph view
  (`cli.rs:121`); one `BARNHOUSE_DIAG_MIN_MS` reader for both diagnostic
  kinds. **Done 2026-12-12:** `docs/decisions/README.md`;
  `docs/guides/configuration.md` generated from the schema, with the test
  `committed_configuration_reference_is_current`; `docs/guides/upgrading.md`;
  `ui` help names the graph; `barnhouse_shared::diag` reads
  `BARNHOUSE_DIAG_FILE`/`_MIN_MS` once and the index-lock records now honour
  the threshold.

**Need a decision (not tasks):**

- After-edit hook without the repository-wide sync (drop `git status` and
  `ls-files -v` before the dependents query): estimate 260 → 130–160 ms at
  100,000, but changes ADR 0041's freshness rule (edits made outside the
  agent show one query later).
- Hooks for Codex (Codex now has SessionStart/PreToolUse/PostToolUse/
  PreCompact/Stop hooks; edits arrive as `apply_patch`). Size M–L.
- A Claude Code plugin bundling hooks and server (changes tool names to
  `mcp__plugin_…`; a release decision).
- 37e revived through a `PostToolUse` hook that rewrites repeated MCP
  results (`updatedToolOutput`), after 39b; whether the hook sees
  `structuredContent` is unverified. Needs a live A/B.

**On hold:** a `SubagentStart` brief (like 37f: tokens without shown
benefit); `mmap_size` for reads (expected 0–15%). **Checked and dropped:**
the SessionEnd 1.5 s budget (Barnhouse's `timeout: 5` raises it, per the
hooks docs).

### Phase 40 — Agent ergonomics, lean output, hot paths, structure

**Proposed and approved 2026-12-14** (the user: "all is approved": tasks 40a–r and the seven decisions below). Drawn from four read-only surveys
(performance, architecture, tokens, agent use) of `c8fea25`; the main
agent re-read the cited code for the claims it relies on. Every gain below
is an **estimate from reading code**; nothing was built or measured. Each
task measures before it claims, and none of the offline benchmarks measure
agent task success. Briefs for Sonnet/Haiku agents:
[docs/tasks/phase-40](../tasks/phase-40/README.md).

Why now: the Phase 27 pilot saw agents never call a Barnhouse tool, and
several results still point MCP-only agents at CLI commands they cannot run
(`barnhouse impact …` in after-edit text, `barnhouse context explain` in
every packet). Phases 22–39 made results small and hooks fast; the remaining
friction is in what an agent sees when it guesses an id, passes a path, or
hits an empty or unindexed repository.

**Track A — agent ease of use (offline-testable):**

- **40a — Name MCP tools in agent-facing text.** After-edit, packet,
  `changes` and task errors name `barnhouse_trace`/`barnhouse_context_explain`/
  `barnhouse_task_update` (CLI as the alternative, as `recovery.rs` already
  does); one phrasing for "stale" (results usable, the user re-indexes).
  Keep co-change recall and the constant packet line.
- **40b — Actionable errors.** Unknown repository lists the registered ids;
  unknown `kinds`/`languages` list valid values (schema enums from
  `SymbolKind::ALL`); a single string accepted where a list is expected; a
  never-indexed repository warns instead of returning "0 results"; a task
  reference that matches nothing points to `barnhouse_task_list`.
- **40c — Lenient targets.** `trace` targets and `seeds` accept a plain or
  absolute path (via `agent::locate`; the only repository when one is
  registered); a symbol's short name falls back to `symbols.name` and
  returns ranked exact ids instead of "not found".
- **40d — Status and startup.** The default `barnhouse_status` lists
  repository ids with freshness; the MCP server starts without a workspace
  and answers every call with `not_a_workspace` and the one-line fix (today
  it exits before the handshake, `commands.rs` `McpCommand::Serve`);
  `doctor` checks index coverage and runs an in-process `initialize`;
  CLI parse errors honour `--json`.

**Track B — tokens:**

- **40e — Leaner terse MCP text.** Trace/impact lines grouped by the shared
  endpoint (estimate −15–30% of trace text); memory search prints short ids
  (−15–20 tokens per memory); search lines stop repeating the qualified
  name; file hits drop "typescript file (indexed)"; task tools get a terse
  projection (today full JSON, up to thousands of tokens after compaction).
  `structuredContent` and JSON-era text unchanged.
- **40f — Shorter hook text.** After-edit header `dependents of F (changed:
  …; removed: …)` (~12% of a median text), `inferred` once per label, the
  count line names the file once, no `repo:` prefix for dependents in the
  edited file's own repository. Fingerprints unchanged.
- **40g — Leaner packets.** Signature-only lines under their file heading,
  the `repo:` prefix written once in one-repository packets, per-item
  `(dirty)`/`(stale)` dropped when it equals the repository warning, the
  "Not included" line shortened, the task title capped (MCP). Byte-stable
  above the footer; frees budget, so selection can move: pooled eval, and
  opt-in if any metric drops.

**Track C — hot paths** (estimates; 40h measures first):

- **40h — Python, Go and busy-workspace workloads.** The scale benchmark is
  TypeScript-only with an empty activity table, so it cannot see 40i/40j.
  Add `--repo` runs on a large pinned Python and Go clone and a seeded
  activity table.
- **40i — Graph building for Python and Go.** Absolute Python imports scan
  every file twice per binding (`resolve.rs` `resolve_python`: O(imports ×
  files), on every after-edit hook for a `.py` file); build a suffix map
  once per graph. Go graphs read every symbol twice. `CallIndex::outgoing`
  scans all calls. Identical results (differential tests).
- **40j — Hook query indexes (migration 0021).** `symbol_calls.callee` has
  no index and `current_calls_named` runs on every TS/JS after-edit hook
  (also with no names); relative-import narrowing scans every relative
  import in the database with `instr`; `idx_symbols_snapshot` (29.7 MB at
  100k, ~5.5%) only serves a check that `files.snapshot_id` already implies;
  activity pruning walks up to 50,000 index entries inside every hook's
  write transaction. One migration for all of it.
- **40k — Small reads.** The flag cache hashes `.git/index` two to four
  times per process; baseline reads sort and de-duplicate rows callers turn
  into hash maps.
- **40l — Full-text limit before the snapshot join.** Since ADR 0034 the
  full-text rows are current-only, so the `CURRENT` join can move after
  `LIMIT`. `EXPLAIN QUERY PLAN` first; packets byte-identical.
- **40m — Discovery.** Parallel walker for full walks (no-op index 0.62 s,
  first search after a commit 477 ms at 100k); 39l's restricted discovery
  by ancestor directories instead of a filtered walk. Real-repository
  measurement first.

**Track D — structure** (no behaviour change; after the tracks above land in
the same files):

- **40n — One store-error mapping.** `StoreError::NotFound` ("database not
  found at memory …") is reused for records; five private `store_error`
  helpers map it three ways. Add a record variant; map once.
- **40o — One composition root.** `barnhouse_application::Services` used by
  CLI, MCP and TUI (drops the `HOOK_GIT` static); split the 761-line CLI
  `run`; `NodeRef::label()` once; `IndexProgress` re-exported so the CLI
  drops its indexer dependency.
- **40p — Stages for `compile_with` (~1,035 lines) and hook renderers.**
  Candidates, memories, selection as methods/modules; hook renderers in
  their own module. Guard: byte-identical packets and hook text.
- **40q — Split `index_store.rs` and `native.rs`.** Move-only, after 40i,
  40j, 40l.
- **40r — Test and port hygiene.** One CLI integration-test binary with
  shared helpers (`concurrency.rs` stays separate); `GitInspector` methods
  without silent defaults; `WorkspaceName` in `barnhouse-shared`.

**Decisions (approved 2026-12-14; built after the tasks they touch, each measured and recorded in an ADR):**

1. **"When to use" instructions.** Rewrite server instructions and the four
   upfront tool descriptions as triggers ("who calls X → barnhouse_trace,
   not grep"). Needs the 700-character cap of ADR 0030 raised; only a live
   A/B shows an effect.
2. **SessionStart orientation** with no focused task (indexed repositories,
   tool names): tokens certain, benefit unmeasured (like 37f).
3. **`setup --instructions`** writing a short block into AGENTS.md /
   GEMINI.md / `.cursor/rules` after a diff and confirmation (new kind of
   write to user files).
4. **Remove measured, never-adopted features** (done, [ADR 0063](../decisions/0063-remove-unadopted-features.md); keys kept, parsed with a
   "removed, ignored" warning because config uses `deny_unknown_fields`):
   tier A `centred_snippets`, `test_links`, `similar_commits_gate`,
   `ranking.agent_access`; tier B `similar_commits` and
   `ranking.change_frequency`, the only users of the commit-history
   subsystem (`history_store.rs`, `sync_history`, migration 0015 tables).
5. **Config version 2** dropping the original spec's ignored keys
   (`orchestration.*`, `indexing.watch_files`, …) with an explicit migrate
   command.
6. **LFS / `filter=` repositories:** check only files that carry those
   attributes instead of every file on every query (touches ADR 0040/0041
   freshness).
7. **Short task ids in the recovery brief:** needs suffix resolution of
   `task_ref` before memory scoping, or task-scoped memories silently drop.

Not proposed: a status line, a web viewer, and any change to
`synchronous = FULL`.

**Outcome (2026-12-14):** 40a–l, 40n–r and decisions 1–5 and 7 are done and pushed; measured results in
[phase40-results-2026-12-14.md](../performance/phase40-results-2026-12-14.md) (Django after-edit hook 3,587 → 434 ms; synthetic 100,000 files
after-edit -17%, `context compile` -21%; cold index +15–24% and database +2.3% as the standing cost). 40j's drop of `idx_symbols_snapshot`
was wrong (it backs a foreign key; dirty search +7%) and was reverted by migration 0022 (ADR 0064). 40m and decision 6 were stopped
uncommitted and continue as 41b and 41a; 39g's candidate is timed in 41c.

### Phase 41 — Finish, verify, narrow

**Proposed 2026-12-14; approved by the user and run 2026-12-15 (outcome below).** From re-verifying Phase 40 (every headline number in the report re-computed from the raw JSON: 14 of 14
match; the full gate re-run on `main` (714 tests), on the uncommitted 40m edits (720) and on decision 6's (721), all passing with the concurrency test 5 of 5; CI green on `02cd6c8`) and from what the measurements exposed. Gains are estimates
unless they cite a measurement. Briefs for Sonnet/Haiku agents: [docs/tasks/phase-41](../tasks/phase-41/README.md).

**Carry-overs (finish what was stopped):**

- **41a — Attribute-limited freshness (decision 6).** Uncommitted candidate in `wt-dec6`: Git lists the tracked files that carry `filter`,
  `ident` or `working-tree-encoding` (`ls-files` attribute pathspec, cached in the flag cache); only those are compared with the working tree
  instead of every file in any repository with such an attribute (every Git LFS repository). Review checklist: pathspec semantics, every attribute
  source in the cache key, a real-Git content-hiding test; anything unprovable falls back to checking every file. ADR 0066.
- **41b — Discovery (40m).** Uncommitted Part 2 in `wt-40m` (requested paths checked by ancestors; one request at 100,000 files 53 → 0.46 ms in a
  single sample); Part 1 (parallel full walk) not started.
- **41c — Time the candidates.** 39g (32 MiB page cache on index connections, `6ac2af1`), 41a, 41b part 2 and part 1, each against `main` with
  written decision rules; adopt or drop.

**Hot paths found by the Phase 40 measurements:**

- **41d — Narrow import graphs for Python and Go.** After-edit p50 is 434 ms on Django (2,943 `.py` files) and 178 ms on Terraform (2,095 `.go`)
  against 47 ms on a 10,000-file TypeScript tree, because `import_needles` returns `None` for Python and Go and every such edit builds the whole
  graph. Measure the share first; needles with a written superset argument; narrow == whole-graph results.
- **41e — Real-repository `search`.** 242 ms on Django and 194 ms on Terraform against 34 ms on the 10,000-file synthetic tree; neither repository
  has content-hiding attributes. Cause unknown: profile, then propose.
- **41f — Cold-index cost of migration 0021.** +15–24% cold index; the bisect puts ~3 s at 100,000 files on the callee index, which bought only
  ~-4% on the after-edit hook (the stem index pays for itself). Measure deferred index creation on a first index, dropping or narrowing the
  callee index.
- **41g — `index_jobs.snapshot_id`.** The one allowlisted unindexed foreign key whose parent is deleted while pruning; measure, index only if it pays.

**Tokens and evidence:**

- **41h — Estimates that know the grouping.** 40g's leaner rendering saved only 0.3–0.6% because selection costs each item without the grouping;
  make the estimate grouping-aware behind `[context] grouped_estimate` (off), pooled eval, frozen sets only if it helps.
- **41i — Frozen sets for Phase 40.** Not run in Phase 40; one run on the final build against `c8fea25`.

**Hygiene:**

- **41j — Docs debt.** Summary rows 15–20 and 39–40, IMPLEMENTATION_STATUS, ADR 0067 for decisions 1, 2, 3 and 7, the performance README,
  three `CLAUDE.md` practice lines.
- **41k — Cleanup** (ask first): ~25 branches whose work was cherry-picked (not shown by `--merged`), ~20 worktrees, a 98 GB scratchpad.

**Need a decision (not tasks):**

1. Accept the cold-index cost (+15–24%) if 41f finds no option within noise on the hot paths.
2. Verify `setup --instructions`' Cursor `.mdc` output against a real Cursor install (the docs page read was partly rebranded).
3. Still open from Phase 39: after-edit hook without the repository-wide sync (ADR 0041), Codex hooks, Claude Code plugin packaging, 37e via
   `updatedToolOutput`. Live A/B (Phases 27, 36) stays blocked without an API key; it is the only way to learn whether decisions 1–3 change
   how often agents use Barnhouse.

**Outcome, 2026-12-15 (approved by the user; run with the Opus/Sonnet/Haiku agents in `.opencode/agents`, local):**

- **41a** kept (ADR 0066; `7464e3c`): on a workload with a content-changing attribute, `search` is 24–50% faster and the after-edit hook 25–41%;
  the no-op index is 8–13% and the first search after a commit 9–12% slower there, cold-index memory +27% at 100,000 files. The review found no
  stale-hit path; `attr.tree` and `GIT_ATTR_SOURCE` fall back to checking everything.
- **41b** Part 2 kept (`cbc1854`): synthetic after-edit hook −13% (10,000 files) and −28% (100,000); Django unchanged. **Part 1 (parallel walk)
  dropped** by its rule: cold index at 100,000 files +2.4% (spread 0.06 and 0.18 s) and cold-index memory +93%, against a no-op index −23% and first
  search −22%. A review had found a blocker in it (a repository checked out in a directory named `build` or `target` indexed zero files), fixed
  before timing; the commits are reverted (`7434f67`, `c3c4eed`).
- **39g** dropped: cold index −16–19% but no-op-index memory +13–65% and cold-index memory +168–188%.
- **41c** applied the rules mechanically; for 41a and Part 2 the failed clause was a small improvement in the control and an unrelated memory flag
  on Django, and both were kept on that reading (two runs per arm). Raw: `docs/performance/results/phase-41-timed/`.
- **41d** stopped at its premise check: `specifier_stem` is NULL for Python absolute and all Go imports, so no store query selects importers.
- **41l**: [the report](../performance/release-0.2.0-vs-0.1.0-2026-12-15.md). Verdict by the written rule: **not better as written**. Retrieval
  (frozen sets) has no significantly worse metric and improves on TypeScript and Python; hot paths are 2–25× faster; the upgrade path works. The
  cost list was wrong: database +6–13% (not +2.3%), cold-index memory +28% (unexplained), and one Terraform search metric +4.4%, borderline
  after a rerun. The user decides whether to release on the corrected list.
- **Closed 2026-12-19.** 0.2.0 was released (tag `v0.2.0`, 2026-12-18) with 41e-C1, 41e-C2 (ADR 0069), 41f (ADR 0068) and 41f-mem (ADR 0070).
  - 41d was dropped by its rule (`build_graph` is 5% of the Django hook).
  - 41h was not adopted: pooled eval showed no gain (ADR 0071).
  - The 41l cost corrections stand: cold RSS is 35.3 MB against 30.6 MB in 0.1.0, after ADR 0070.

### Phase 42 — Harden, connect, measure the unexplained

**Proposed 2026-12-19** after a four-part repository review: code quality, performance, MCP and agent connectors, quality of life.
- Findings: [phase-42/findings-2026-12-19.md](../tasks/phase-42/findings-2026-12-19.md). Tasks and briefs: [phase-42/README.md](../tasks/phase-42/README.md).
- **Orchestration changed:** a Sonnet orchestrator runs the phase from its README, and Opus is called as the `architect` at written gates.
  New local agents: `architect` (Opus), `quality` (Sonnet), `janitor` (Haiku).
- **Waves:**
  1. release and CI resilience, `justfile`, timing-harness hygiene, docs truth
  2. correctness and quality (content-search errors, `one_line` copies, Windows home, one subprocess runner, sweeps, test kit)
  3. performance: measure the Python/Go hook first, with a decision rule written in 42P1
  4. connectors: `setup opencode`, a skill, MCP prompts, workspace from the working directory
  5. quality of life: completions, `doctor`, error hints, config schema, install

**Outcome (2026-12-21).** Every approved task is merged to local `main`; the last full gate is 910 passed, 2 ignored, concurrency 5 of 5.
Task status is in [BOARD.md](../tasks/BOARD.md); ADRs 0072 (MCP prompts), 0073 (user-scope installs stay pinned) and 0074 (half-narrow
Python impact) came out of it.
- **Release and CI (done):** 42R1 (release survives missing runners; draft detection by `gh release list`), 42R2, 42R3 (`dry_run`; the v0.2.0 dry
  run passed, builds are not byte-reproducible), 42S1/42S2 (`cargo-deny`, Dependabot, lock-only advisory fixes), 42U1 (`justfile`), 42U7
  (provenance with `actions/attest`, `repository` metadata, binstall metadata, install docs; **never exercised on GitHub**).
- **Correctness and safety (done):** 42Q1 (content-search failure warns), 42Q2 (one `one_line`; a threat-model promise kept), 42Q3 (Windows
  home), 42Q4 (one bounded subprocess runner; the Git port was **kept**: paired `search` no change, hook −0.9% and −0.5%, no gain claimed),
  42Q5 (mechanical sweep; two items skipped by their own rules), 42Q6 (one `write_atomic`), 42Q7 (`barnhouse-testkit`).
- **Performance (measured):**
  - **42P1** broke the Django hook down (call-index build 57.7%), which opened 42P4.
  - **42P2** (Go module rows) kept under the amended paired protocol; **42P3** (freshness from `working_state`) kept, not slower.
  - **42P4** half-narrow Python impact **kept** (ADR 0074): Django hook 290.8 → 111.0 ms (−61.8%) in the benchmark's best case (an edit to a
    name nobody calls); `QuerySet.get` +1.0% (a name that JS also calls pays a wasted read; below the 2% floor); a rarely called name −43%;
    Terraform flat.
  - **42P4 Part 1 (Go):** post-42P2 `build_graph` is 26.6% of the Terraform hook (`graph.resolve` 36.8 ms, 126,827 edges): the architect opened
    **42P9** (share import rows across edges), `proposed`.
  - **42P5:** migration 0015's leftover tables are 40,960 bytes (0.05% of the Django database): no migration; one line in MIGRATION_PLAN.
  - **42P6:** page cache 4/8/16 MiB and `synchronous=NORMAL` all rejected (cold index +2.7% / cold RSS +82% / +147%; hook −0.5% / +0.4% against
    5%); the knob branch is not merged.
  - **Timing protocol amended openly** (paired runs, `--control`, `--impact`, separate-arm 20% gate): see `docs/performance/README.md`.
- **Connectors (done):** 42C1 (`setup opencode`), 42C2 (skill via `setup --skill`; architect edited the text), 42C3 (MCP prompts), 42C4 (**reduced
  scope**: the security review found that unpinning user scope lets a cloned repository's `.barnhouse/config.toml` run a program through
  `knowledge.codebase_memory.command`; user scope stays pinned, ADR 0073, workspace trust is **42C8**, `proposed`), 42C5 (`context_compile`
  advertises `readOnlyHint: true` because Claude Code documents parallel read-only calls).
- **Quality of life (done):** 42U2 (typed flags, completions, man pages), 42U3 (`doctor` freshness/backups/Git version, `db maintain
  --prune-backups` with two security rounds), 42U4 (error hints), 42U5 (`#:schema`, `config path`, `config validate`).
- **Approved and done 2026-12-23/24 (local `main`, not pushed):**
  - **42U8:** a read-only open of an older schema says what to do (`SchemaOutdated`, exit 6).
  - **42P9** kept (ADR 0076): Terraform `.go` hook 151.07 → 117.70 ms (−22%); Django and Go `impact` guards not tripped (Go: 2 valid runs of
    5, improvement unmeasured). The saving is 91% of the `graph.resolve` span, far above the brief's 10–18 ms estimate; not broken down by cause.
  - **42C8a** workspace trust (ADR 0075): without `--workspace`, a discovered workspace is used only if it is owned by the user and listed in
    the per-user trust record; `workspace trust|untrust|trusted`, `BARNHOUSE_CONFIG_DIR`, exit 16. Four security rounds (resumed `init` trusted
    a database value; escapes and quoting of untrusted paths). Windows has no owner check. Deferred: content-bound trust, gid check, `visible`
    in hook text, a `doctor` check of the database root.
  - **42C8b** (opt-in `--per-project` for Gemini and OpenCode user scope) follows.
- **Found, not scheduled:** the generic error renderer does
  not flatten text (toml errors quote source lines), `run_bounded` grandchild pipe hang, signature `collapse_ws`.
- **What reviews caught:** every task with a security or reviewer pass had a real finding (e.g. 42C4's config-driven program run, 42U3's
  over-broad backup name match, 42U5's unbounded `validate` read). Reviewer claims were verified against the code before acting.
- **Not measured:** whether agents use any of this; the connectors' benefit is unmeasured (the live A/B is on hold).

