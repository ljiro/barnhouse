# Competitive Assessment: Trail-code

- Date: 2026-12-01
- Subject: [trailhq/Trail-Code](https://github.com/trailhq/Trail-Code) (formerly
  "graft", `@nanonets/graft`), MIT, TypeScript, installed with
  `npm install -g @trailhq/trail-code`
- Barnhouse baseline: `main`, 379 tests passing, phases 1–9 done
- Method: **documentation only** — its README and `TELEMETRY.md`. The tool was
  not installed, run or read at source level. Every Trail-code statement below
  is what its documentation says; its benchmark figures are its own and were
  not reproduced. The README is internally inconsistent in places (24 vs 28
  languages; whether a Stop hook prompts the agent to save learnings).

## 1. What it is

"The self-learning context layer for coding agents", in two local parts:

- **Code map** ("graft map"): tree-sitter symbol and call graph for 24–28
  languages (full cross-file call and import resolution for TS/JS, Python, Go,
  Java, Kotlin, PHP, Swift, R), content-hash caching, the working tree checked
  on every query, optional language-server edges (`--lsp`), optional
  LLM-written summaries (`--deep`, the user's own key), blast radius after
  edits, monorepos and folders of repositories.
- **Learnings**: Markdown files in `.trail/learnings/` committed with the code
  (personal ones in `~/.trail/`), tied to files with `touches:`, injected per
  prompt when relevant and at session start, reviewed as ordinary pull-request
  changes, checked against branches by `trail check`. Seeded at `trail init` by
  mining past Claude Code sessions and the last 50 merged PRs' review comments.

Integration: hooks and a status line for Claude Code, MCP tools, instruction
files for about a dozen agents, all wired by `trail init` (which also writes
user-level agent settings unless `--no-global`). Telemetry is anonymous and on
by default (opt-out). A hosted team workspace is "coming soon".

## 2. Comparison

| Capability | Trail-code (documented) | Barnhouse (implemented) | Gap |
|---|---|---|---|
| Language coverage | 24–28 languages; call graphs for 8 | TS/JS only, file-level imports, no calls; others via codebase-memory-mcp (never run for real) | **High** |
| Index freshness | Checked on every query; changed files re-parsed (~0.6 s/edit claimed) | Manual `barnhouse index`; agents see stale warnings | **High** |
| Blast radius at edit time | Hook after each agent edit | `impact` on request only | **High** |
| Knowledge delivery | Per prompt (matching files) and at session start | Packets on request; recovery brief at session start | Medium |
| Knowledge capture | Mines past sessions and PR review comments; "save this as a learning" | Explicit proposals only (CLI or MCP) | Medium |
| Team sharing | Git-committed Markdown, PR review | Local SQLite; export not started | **High** for teams |
| CI guardrail | `trail check` against learnings | None | Medium |
| Agents supported out of the box | ~12, wired by `trail init` | Any MCP client; Claude Code hooks via printed settings | Medium |
| Install | npm one-liner | Build from source | Medium |
| Visualization | Local graph viewer (`trail viz`) | Terminal dashboard and map | Low |
| Published measurements | Vendor benchmarks (SWE-bench subset, cost, tokens, calls) | Eval harness, no published results | Medium |
| Memory governance | PR review of files; no versioning or verification described | Versioned, sourced, human-approved, agents cannot approve, verified against the index | Barnhouse ahead |
| Task context | Learnings plus map queries | Budgeted, explained, rated packets; evaluation harness | Barnhouse ahead |
| Session continuity | Not described | Tasks, checkpoints, recovery briefs across compaction | Barnhouse ahead |
| Observability | Status line (tokens saved) | Live activity timeline incl. what agents were given | Barnhouse ahead |
| Cross-repository relationships | Federated index of separate repositories | Inferred package and HTTP links with evidence | Barnhouse ahead (HTTP) |
| Privacy defaults | Telemetry on (opt-out); reads past sessions at init; writes global agent settings | No telemetry; never reads transcripts; never writes agent settings | Barnhouse ahead |

## 3. Conclusions

1. The practical gap is in the **code map**: languages, call graphs,
   freshness and edit-time blast radius. Barnhouse cannot serve a Python
   repository today.
2. Barnhouse's differentiators — governed memory, budgeted context, session
   continuity, activity — hold, but only reach agents when asked. Trail-code
   *pushes* knowledge at the right moment; Barnhouse should too, without
   reading prompts by default.
3. Team value needs memories that travel with the code (reviewable files).
4. Adoption needs a one-command install and setup with a dry run.
5. Claims need measurements: run the evaluation on real repositories before
   and after each improvement. The first [baseline](../performance/baseline-2026-12-01.md)
   shows Barnhouse's own retrieval below a grep-style search today.

The phased plan is in [ROADMAP_HISTORY.md](ROADMAP_HISTORY.md); current direction in [ROADMAP.md](ROADMAP.md).
