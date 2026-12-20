# Roadmap

Where Barnhouse is going next. It is short on purpose: **read this first, then [docs/tasks/BOARD.md](../tasks/BOARD.md)** for the status of
every task. The full record of Phases 10–41 (proposals, decisions, measurements) is in [ROADMAP_HISTORY.md](ROADMAP_HISTORY.md).
Last revised 2026-12-19 (night: briefs for all of Phase 42; new agents; agent permissions tested live and fixed).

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

Phase 42 ([README](../tasks/phase-42/README.md)). **Wave 1:** 42R1, 42R2, 42U1 and 42D1 are done and pushed (CI green on all three OSes),
and **42P0 (timing harness hygiene) is done** (2026-12-20, `e2e60c7`); Wave 3 timings are unblocked. Nothing else is approved.

On 2026-12-19, Haiku scouts re-read the code and **every Phase 42 task now has a full brief** with a premise check, a correctness bar and,
where something is measured, a decision rule written in advance. A Sonnet orchestrator can run them without designing anything. Every task
after 42P0 needs the user's go.

## Next (Phase 42, in the recommended order; [README](../tasks/phase-42/README.md) has lanes, chains and agents)

1. **Next session:**
   - 42D2 docs after the release;
   - 42S1 dependency advisories and licences in CI, plus Dependabot (new);
   - 42R3 release dry run (new; the run needs an OK).
2. **Wave 2a, correctness:**
   - 42Q2: one `one_line`. A threat-model promise is broken today: ESC and NUL survive.
   - 42Q1: content-search errors.
   - 42Q3: Windows home.
   - 42Q6: one `write_atomic` (keeps permissions, directory fsync).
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
   - 42C5 `readOnlyHint` (rule: drop unless a client documents a behaviour).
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
