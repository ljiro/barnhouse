# Roadmap

Where Barnhouse is going next. It is short on purpose: **read this first, then [docs/tasks/BOARD.md](../tasks/BOARD.md)** for the status of
every task. The full record of Phases 10–41 (proposals, decisions, measurements) is in [ROADMAP_HISTORY.md](ROADMAP_HISTORY.md).
Last revised 2026-12-24 (42U8, 42P9 and 42C8 merged to local `main`, not pushed; last pushed state: CI green on `1a7643c`).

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

Phase 42 ([README](../tasks/phase-42/README.md)): **every approved task is merged to local `main`; the work listed below is not
pushed** (local gate 1000 passed, concurrency 5 of 5 on 2026-12-24).
- **Merged 2026-12-24, awaiting your push:** 42U8 (an older schema in a read-only open says what to do), 42P9 (Go import rows shared: Terraform
  `.go` hook 151.1 → 117.7 ms, −22%; ADR 0076) and 42C8 (workspace trust, ADR 0075: commands, hooks and MCP servers without `--workspace` use a
  discovered workspace only if it is owned and trusted; `setup --per-project` unpins Gemini and OpenCode user scope). Dependabot PR #1 is merged.
- **Upgrade note:** the first command typed in each existing workspace without `--workspace` fails once (exit 16) until `barnhouse workspace trust`.
- **Earlier push:** The first CI run on `main` after the push (`21a3d71`) failed on Windows, from three test-only bugs and no product bug: an
import unused on Windows (clippy), and six `setup` tests that expected the workspace path unquoted although `setup` quotes Windows paths in
printed commands. Fixed in `b7c9e1d`, `7cf3087` and `1a7643c`; **CI run 50988072143 is green on all four jobs** (Ubuntu, macOS, Windows, `deny`;
Windows took about 12 minutes). The dry run's `barnhouse.rb` must never be used: builds are not byte-reproducible (see
`docs/operations/releasing.md`).

Results in one line each (details in [ROADMAP_HISTORY.md](ROADMAP_HISTORY.md#phase-42--harden-connect-measure-the-unexplained)): the
Python after-edit hook is 61.8% faster on Django in the benchmark's best case (ADR 0074); the Git, `gh` and codebase-memory processes share one
bounded runner; `setup opencode`, a skill and MCP prompts exist; user-scope installs stay pinned (ADR 0073); `doctor` checks freshness and
backups; page-cache and `synchronous` changes were rejected; no migration is needed for 0015's leftover tables.

## Next (all need the user's go; briefs exist or are noted)

1. **Push `main`** (your go; the local commits are titled "WIP" in places: squash if wanted), then check CI on all four jobs. The Windows job is
   the first run of 42C8's tests there (no owner check on Windows).
2. **Trust follow-ups** (board "Later" rows): content-bound trust, a gid check, `visible` for hook and packet text, a `doctor` check of the
   database root. Also not measured: the hook cost of the unpinned trust read, and the interactive `[y/N]` prompt.
5. **Follow-ups found, not scheduled:**
   - the generic error renderer does not flatten error text (toml errors quote source lines);
   - `run_bounded`: a grandchild that keeps a pipe open can hang the reader join; `gh` failure stderr is not flattened or capped; Windows
     `cmd /C` runner tests;
   - signature `collapse_ws` (Go, Python, ECMAScript) uses `split_whitespace` only: trace whether signatures reach packets or MCP text;
   - a compile-level test that a content-search warning reaches `## Warnings`;
   - the run-level timing bimodality in Git-spawning commands (cause unknown; matters for every freshness claim);
   - not exercised on GitHub: the attest step, `gh attestation verify`, a binstall install, creating a draft release, a real Windows `setup` run (only its tests run on Windows CI).
   - Windows CI lagged the other jobs by a test-only gap twice (24 tests are unix-only): run Windows-sensitive path tests through `shell_quote`
     rather than comparing raw paths.
6. **User actions:** delete the merged `phase-42-*` branches (and `phase-42-42P4-go`, `phase-42-42P6`, the unmerged measurement branches); enable
   Dependabot alerts; the Homebrew tap is still 0.1.0 (take the sums from the PUBLISHED v0.2.0 `SHA256SUMS`); back up `.opencode/`.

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

1. Push `main` (and decide whether to squash the WIP commits).
2. Check `setup --instructions`' Cursor `.mdc` output against a real Cursor install.
3. Still open since Phase 39:
   - an after-edit hook without the repository-wide sync (ADR 0041)
   - Codex hooks
   - 37e via `updatedToolOutput`
4. A budget for the live A/B: an API key, or headless Claude Code under a subscription with a cap.
5. Go-only narrowing of `build_graph` (41d): superseded by 42P1's breakdown and 42P9 (done).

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
