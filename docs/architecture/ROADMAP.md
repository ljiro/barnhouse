# Roadmap

Proposed phases after 1–9 (see [IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md)).
Drawn from the [Trail-code assessment](COMPETITIVE_ASSESSMENT_TRAIL_CODE.md)
and Barnhouse's own open items. **Nothing here is approved or started**; each
phase starts only on explicit approval, one at a time, with the usual rules:
additive migrations with backups, no source edits, no secrets or transcripts,
tests before claims.

## Summary

| # | Phase | Track | Size | Depends on | Needs a decision |
|---|---|---|---|---|---|
| 10 | Measurement baseline | Evidence | S | — | Which repositories to measure |
| 11 | Python and call graphs | Code map | L | — | Reverse the "native scope frozen" decision |
| 12 | Always-fresh index | Code map | M | — | — |
| 13 | Edit-time context | Delivery | M | 11, 12 | Opt-in prompt-time context |
| 14 | Shareable memory | Team | M | — | Where exported files live |
| 15 | Knowledge capture | Team | M | 14 | Sources allowed (PR comments, docs) |
| 16 | Guardrails and CI | Team | M | 11, 14 | — |
| 17 | Install and setup | Adoption | M | — | Writing agent settings after confirmation |
| 18 | More languages and external backends | Code map | L | 11 | Which languages first |
| 19 | Views and attribution | Polish | M | 11, 13 | Local web viewer or terminal only |
| 20 | Hardening | Platform | S–M | — | — |

Order: measure first (10) so later phases can show real improvement; then
close the code-map gap that blocks Python repositories (11, 12); then push
knowledge at the right moment (13); then make memory a team asset (14–16);
then make adoption easy (17); then breadth and polish (18–20). Phases 14 and
17 do not depend on the code-map work and can be moved earlier.

## Track: Evidence

### Phase 10 — Measurement baseline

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

## Track: Code map

### Phase 11 — Python and call graphs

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

Out of scope: type inference, dynamic dispatch, language servers (Phase 18).

Acceptance: chainsight's Python services searchable and traceable; call
edges carry provenance (`observed` for syntax, `inferred` for name-only
matches); tests on fixtures for every resolution rule.

Decision: this reverses the frozen native-indexer scope in
[TARGET_ARCHITECTURE.md](TARGET_ARCHITECTURE.md#native-indexer-scope-frozen)
(TS/JS only, other languages and call graphs via external backends), and
would be recorded in a new ADR. Alternative: install and validate
codebase-memory-mcp for real (Phase 18) and keep native scope frozen.

### Phase 12 — Always-fresh index

Goal: agents never need to wait for a human to run `barnhouse index`.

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

### Phase 18 — More languages and external backends

- Next languages by demand (e.g. Go, then Java/Kotlin), same contract as
  Phase 11.
- Run the codebase-memory-mcp adapter against a real installation, record
  fixtures, update the compatibility table.
- Optional language-server edges (`--lsp`) where a server is installed,
  marked `derived`.

## Track: Delivery

### Phase 13 — Edit-time context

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

### Phase 14 — Shareable memory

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

### Phase 15 — Knowledge capture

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

### Phase 16 — Guardrails and CI

Goal: catch changes that contradict what the team decided.

- `barnhouse check [--base main]`: for changed files, list approved
  constraints/decisions/known bugs that cite them, memories that become stale,
  and changed HTTP routes or exported symbols with consumers in other
  repositories (from the map and call graph).
- Exit codes and JSON for CI; a documented GitHub Actions example.
- Severity from memory type (constraint > decision > learning); report only,
  never blocks unless configured.

## Track: Adoption

### Phase 17 — Install and setup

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

### Phase 19 — Views and attribution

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

### Phase 20 — Hardening

- Split `StoreProvider` into per-subsystem providers (open design debt).
- Configurable activity retention and caps (`[activity]` in `config.toml`).
- Database maintenance: prune abandoned index snapshots, `VACUUM` command,
  size report in `doctor`.
- Change intelligence (Target Architecture §E): symbol-level diffs between
  snapshots, downstream impact of a change.
- Concurrency tests for many simultaneous hooks and MCP servers.
