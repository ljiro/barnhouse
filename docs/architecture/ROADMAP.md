# Roadmap

Where Barnhouse is going next. It is short on purpose: **read this first, then [docs/tasks/BOARD.md](../tasks/BOARD.md)** for the status of
every task. The full record of Phases 10–41 (proposals, decisions, measurements) is in [ROADMAP_HISTORY.md](ROADMAP_HISTORY.md).
Last revised 2026-12-20 (Waves 1, 1b and 2a done and pushed; the v0.2.0 release dry run passed).

## Direction

0.2.0 is released: tag `v0.2.0` on 2026-12-18, and the GitHub release was published 2026-12-19 with all six assets.
Offline, Barnhouse is fast and lean:
- After-edit hook p50: 39 ms at 10,000 files (0.1.0: 310) and 145 ms at 100,000 (0.1.0: 2,880).
- `search` p50 on real repositories: 23–29 ms once Git's index is refreshed.
- Frozen-set recall@10 beats grep in TypeScript, Python and Go.
- Sources: [release report](../performance/release-0.2.0-vs-0.1.0-2026-12-15.md), [ADR 0069](../decisions/0069-search-skips-the-untracked-scan.md).

What is **not** shown is whether agents use it and whether it helps them. A repository review on 2026-12-19
([findings](../tasks/phase-42/findings-2026-12-19.md)) found a sound core, with the weak spots around it:
- release and CI plumbing
- Windows `setup`
- duplicated subprocess and text-safety code
- no OpenCode connector
- a Python/Go hook cost (about 250 ms on Django) that was never broken down

**Phase 42, "harden, connect, measure the unexplained"**, addresses these, in this order:
1. **Release and CI that need no rescue.**
2. **Correctness and safety debts.**
3. **Explain the Python/Go hook** (measure, then design).
4. **Connect to the agents the user runs** (OpenCode first).
5. **Quality of life.**
6. **Code structure, behaviour-neutral.**

**Priority order when nothing else decides:**
1. Correctness and freshness.
2. What blocks a release.
3. Latency on real repositories.
4. Tokens.
5. Agent connectors.
6. Code structure.

## Now

Phase 42 ([README](../tasks/phase-42/README.md)). **Done and pushed through `022c80c`** (2026-12-20; CI green on all four jobs):
- Wave 1: 42R1, 42R2, 42U1, 42D1, 42P0 (timing harness hygiene; Wave 3 timings are unblocked).
- Wave 1b: 42D2 (docs after the release), 42S1 (`cargo-deny` in CI and Dependabot), 42S2 (`serde_json` advisories), 42R3 (the `dry_run`
  input; the v0.2.0 dry run passed, run 50598840225).
- Wave 2a: 42Q1 (content-search failure warns), 42Q2 (one `one_line`; the threat-model promise is kept), 42Q3 (Windows home), 42Q6 (one
  `write_atomic`).

Nothing else is approved; every task after this needs the user's go. Dependabot PR #1 (7 cargo updates, CI green) is open and unmerged.
The dry run's `barnhouse.rb` must never be used: builds are not byte-reproducible (see `docs/operations/releasing.md`).

## Next (Phase 42, in the recommended order; [README](../tasks/phase-42/README.md) has lanes, chains and agents)

1. **Open follow-ups from Wave 2a:**
   - signature `collapse_ws` (Go, Python, ECMAScript) uses `split_whitespace` only; trace whether signatures reach packets or MCP text;
   - a compile-level test that a content-search warning reaches `## Warnings`;
   - from the 42Q4 security review (both exist on `main` too, not regressions): a grandchild that keeps a pipe open after the child
     exits can hang the reader join (`process.rs`; give the readers a post-exit grace deadline); `gh` failure stderr is not flattened
     or capped where it is rendered (`gh.rs`); Windows `cmd /C` runner tests;
   - the Windows CI test step's 212 s was not reproduced (86 s on the next run): leave it.
2. **Wave 2b:** 42Q4 (one bounded subprocess runner; needs 42P0 and a timing slot), then 42Q5 and 42Q7 last.
3. **Wave 3, measure first:**
   - 42P1 breaks down the Python/Go hook (about 250 ms unexplained on Django). Its rule opens or drops 42P4.
   - 42P3: freshness labels from one `git status` instead of three Git processes.
   - 42P2: Go module rows.
   - 42Q4: one bounded subprocess runner, with a bounded `gh` reap.
   - 42P5: migration 0015's tables. Drop now only if they are big; otherwise bundle with the next migration.
   - 42P6: SQLite page cache and `synchronous`.
4. **Wave 4, connectors** (benefits unmeasured offline):
   - 42C3 MCP prompts (ADR 0072);
   - 42C1 `setup opencode`;
   - 42C2 a skill;
   - 42C4 per-project workspaces for user-scope installs (ADR 0073);
   - 42C5 `readOnlyHint` on `context_compile` (done: Claude Code documents parallel read-only calls).
5. **Wave 5, quality of life:**
   - 42U2 typed flags, completions, man pages;
   - 42U4 error hints;
   - 42U5 `#:schema`, `config path` and `config validate`;
   - 42U3 `doctor` freshness, backups, Git version;
   - 42U7 install path.
6. **Last:**
   - 42Q5 mechanical sweep;
   - 42Q7 test kit (alone).

## Later

- Claude Code plugin packaging (42C6) and an opt-in grep nudge (42C7); both need an architect design, and publishing needs the user.
- One-step first run (42U6).
- MCP resources, `roots` and `outputSchema`.
- Extending ADR 0069's untracked-scan skip to the hook and compile. This changes freshness, so it needs the architect and the user.
- A per-snapshot graph cache in the MCP server.
- Config version 3 cleanup: remove `one_pass_selection`, `early_stop`, `include_provenance`, `watch_files` and the v1 deprecated keys.
- A rollback for `setup`'s multi-file apply when it fails part-way (backups already exist).
- Evidence of use: a `barnhouse usage` report, then the live A/B. Both are on hold by the user's choice and need a budget decision.
- From the history, not scheduled: background watcher, SCIP backend, contracts as records, local embeddings, more languages
  ([Phase 32](ROADMAP_HISTORY.md#phase-32--later)).

## Open decisions (the user's)

1. Approve Phase 42 tasks after Wave 1 (Wave 2 is the recommended next block).
2. Check `setup --instructions`' Cursor `.mdc` output against a real Cursor install.
3. Still open since Phase 39:
   - an after-edit hook without the repository-wide sync (ADR 0041)
   - Codex hooks
   - 37e via `updatedToolOutput`
4. A budget for the live A/B: an API key, or headless Claude Code under a subscription with a cap.
5. Go-only narrowing of `build_graph` (41d): superseded by 42P1's breakdown.

## How work is done (summary; details in [TEMPLATE.md](../tasks/TEMPLATE.md))

- **Approval:** a task starts only once approved. Status lives in [BOARD.md](../tasks/BOARD.md), and each agent updates only its own row.
- **Who orchestrates:** a **Sonnet** orchestrator runs approved tasks by the phase README, literally. **Opus** is the `architect`,
  called only at written gates:
  - design notes for freshness, migrations, ranking, packet or hook or MCP text, defaults, CLI surface
  - failed premises
  - reviewer disagreements
  - near-threshold numbers
  - bisects that failed twice
- **Models by work** (agent files in `.opencode/agents/`, local; the model is set explicitly on every subagent):
  - **Haiku, reading and measuring:**
    - `scout`: facts with quotes, premise checks;
    - `clerk`: timing, docs;
    - `evaluator`: retrieval evals;
    - `ci-watcher`: CI reports;
    - `janitor`: mechanical code edits.
  - **Sonnet, building and checking:**
    - `implementer`: features to a brief;
    - `quality`: behaviour-neutral refactors;
    - `bisector`: first bad commit;
    - `release`: release preparation;
    - `reviewer` and `security`: fresh, read-only.
  - **Opus:** `architect`, at written gates only.
- **Lanes:** at most three build agents at once, with disjoint files. One exclusive timing lane. Docs edits may run alongside.
- **Agent permissions** (tested live on 2026-12-19):
  - **Every agent** is denied `git push`, tagging, destructive Git (`clean`, `reset --hard`, branch deletion) and GitHub write commands.
    The guards also catch wrappers (`timeout`, `env`, `sh -c`) and Git options (`git -C`).
  - **Read-only agents** (scout, reviewer, security, ci-watcher) are also denied writes, builds, scripts and interpreters.
  - **Subagents** set the shell tool's `workdir` instead of using `git -C`.
- **Definition of done:**
  - a premise check
  - a code commit with tests
  - the full gate (`just gate`)
  - a changelog fragment in `changelog.d/` if user-visible
  - WIP commits at every green test run
- **Measurement:** a decision rule written first, one timing lane, nothing else building, and the binary's sha256 recorded.
