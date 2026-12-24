# Task board

**The single source of task status.** Direction and priorities: [ROADMAP.md](../architecture/ROADMAP.md). How to write and run a task:
[TEMPLATE.md](TEMPLATE.md). Current phase: [phase-42/README.md](phase-42/README.md).

## Rules

- Each agent updates **only its own row**, and only in the same commit as its work. The orchestrator updates the rest.
- **Status values:**
  - `proposed`: needs the user's approval.
  - `approved`: may start.
  - `in progress`: a branch exists.
  - `committed`: on its branch, gate green.
  - `measured`: timed or evaluated.
  - `done`: merged to `main`.
  - `dropped`: say why in Next action.
- **Agent / model:** the agent file in `.opencode/agents/` and the model it sets.
  - **Sonnet:** `orchestrator`, `implementer`, `quality`, `reviewer`, `security`, `bisector`, `release`.
  - **Opus:** `architect`.
  - **Haiku:** `scout`, `janitor`, `clerk`, `evaluator`, `ci-watcher`.
- **Branch / commit:** branches live in the repository (`phase-42-<task>`); worktrees and target directories go under the session scratchpad. WIP commits stay on the branch.
- **Numbers:** ADR 0072 is pre-assigned to 42C3 and 0073 to 42C4; 0074 went to 42P4, 0075 to 42C8 and 0076 to 42P9; the next free ADR is **0077**. Migration **0023** is reserved for 42P5
  if its rule adopts one.

Phase 42 was proposed 2026-12-19 after a repository review ([findings](phase-42/findings-2026-12-19.md)). Haiku scouts re-read the code that night, and every task now has a full brief. **Wave 1 (42R1, 42R2, 42U1, 42P0, 42D1) was approved by the user on 2026-12-19**; every other task still needs its own go.

## Now — Phase 42, Wave 1 (release, CI, dev loop)

| Task | Title | Agent / model | Status | Branch / commit | Depends on | Files owned | Next action |
|---|---|---|---|---|---|---|---|
| 42R1 | Release workflow survives missing runners | implementer / Sonnet | done | `main` (3 commits) | — | `.github/workflows/release.yml` | Review; untested on GitHub |
| 42R2 | CI: stale skip filter, cache, changelog check, Node 24 | implementer / Sonnet | done | `main` | — | `.github/workflows/ci.yml` | A real bug: one concurrency test escapes the serial step |
| 42U1 | `justfile` for repeated flows | implementer / Sonnet | done | `main` (2 commits) | — | `justfile`, `CONTRIBUTING.md` | Orchestrator starts it |
| 42P0 | Timing harness hygiene | implementer / Sonnet | done | — | — | `scripts/scale-benchmark.py`, `scripts/phase40-compare-timed.py` | Blocks every Wave 3 timing |
| 42D1 | Docs truth pass | clerk / Haiku | done | `main` (docs truth pass) | — | `docs/performance/README.md`, `docs/guides/upgrading.md`, `IMPLEMENTATION_STATUS.md` | Orchestrator starts it |

## Next — Phase 42 (all proposed; every brief is written: [phase-42/](phase-42/README.md))

| Task | Title | Agent / model | Status | Depends on | Next action |
|---|---|---|---|---|---|
| 42D2 | Docs after the 0.2.0 release | clerk / Haiku | done | — | Docs lane; the orchestrator applies the `decisions/README.md` rows and moves `scripts/README.md` |
| 42S1 | `cargo-deny` in CI and `dependabot.yml` | implementer / Sonnet | done | — | Dependabot opens PRs: the user's go. **Security** review |
| 42S2 | Update `serde_json` (RUSTSEC-2026-0649, -0650, -0659) and the yanked `serde` 1.0.229 and `pin-project-lite` 0.2.18 | implementer / Sonnet | done | 42S1 | Lock-only. `cargo deny check` passes; only the `nix` and `syn` duplicate warnings remain |
| 42R3 | Release dry run, plus one run on v0.2.0 | implementer / Sonnet; ci-watcher / Haiku | done | 42R1 | Dry run of v0.2.0 passed 2026-12-20 (run 50598840225): 4 builds 2m57s–5m17s of 45 min; lookup reported "already published" and continued; create skipped; artifact verified. Builds are not byte-reproducible |
| 42Q1 | Content-search errors not dropped | implementer / Sonnet | done | — | The premise check may close it (if `.ok()` is deliberate) |
| 42Q2 | One `one_line`, one `truncate_chars` | quality / Sonnet | done | — | Keeps a threat-model promise. **Security** review |
| 42Q3 | Windows home for `setup` and `doctor` | implementer / Sonnet | done | — | — |
| 42Q6 | One `write_atomic`, one `io_error` | quality / Sonnet | done | — | Allowed changes: permissions kept, directory fsync |
| 42Q4 | One bounded subprocess runner | quality / Sonnet; clerk times | measured (kept) | 42P0 | Git port kept: paired `search` no change (D −0.02 ms, S 0.09, control `memory_search` ok, shim proof: 0 Git calls), hook Terraform −0.9%, Django −0.5% (rule threshold 2%); no gain claimed. Report `docs/performance/phase42q4-git-port-timing-2026-12-20.md`. **Security** review |
| 42Q5 | Mechanical sweep | janitor / Haiku | done | 42Q2 | Items 1, 2, 5, 6 done (13 `#[expect]`, 2 stale expectations deleted, `ports/` split with identical body lines); item 3 `hash_hex` skipped (`barnhouse-shared` has no `blake3`), item 4 `mtime_nanos` skipped (copies differ: `unix_nanos_now` returns `i64`, the others `Option<i64>`). `context_stage` does not exist (`content_stage`/`add_hit` were converted). Gate 878 passed, concurrency 5 of 5 |
| 42Q7 | `barnhouse-testkit` | quality / Sonnet, then janitor / Haiku | done | Wave 2 merged | `barnhouse-testkit` (std only; `git`, `git_out`, `commit_all`, `init_repo`, identity constants `T` / `t@example.invalid`); 12 copies of `fn git` ported, per-crate totals identical (910). Not ported by the brief: the inline copies in `it/cli.rs` and `mcp/src/tests.rs`. The kit's `git` now shows Git's stderr in its panic message. Final gate 910 passed, concurrency 5 of 5 |
| 42P1 | Python/Go hook breakdown | implementer / Sonnet patch; clerk / Haiku times | measured | 42P0 | Its rule opens or drops 42P4 |
| 42P2 | Go module rows only | implementer / Sonnet | measured (kept) | — | Paired re-run (5 runs x 40 samples, Terraform): trace -34.7 ms (-14.1%), context compile -34.6 ms (-13.6%), faster in 5/5 runs, paired spread <= 0.42 ms; search control flat (-0.02 ms). The absolute-spread validity gate tripped (50%); the architect amended it after seeing the data (it measured run-level machine state that pairing cancels), see the brief's 2026-12-20 rulings. |
| 42P8 | `paired-bench.py`: print the paired statistic (d_r, D, S, M, runs faster/slower, verdict) and `--control NAME` check; write `paired` to `summary.json` | implementer / Sonnet | done | 42P7 | Specified in the 42P2 brief (amended protocol, items 4-5); must land before 42P4 is timed |
| 42P7 | Paired timing script (`scripts/paired-bench.py`) and a warm-up in `scale-benchmark.py`'s queries | implementer / Sonnet | done | 42P0 | Added 2026-12-20 after the 42P2 and 42P3 runs showed per-run bimodality; scripts only; must land before any further timing |
| 42P3 | Freshness labels from `working_state` | implementer / Sonnet | measured | — | Labels must be identical (differential test) |
| 42P4 | Half-narrow Python/Go impact | architect design, implementer / Sonnet | measured (kept) | 42P1 | Python depth 1 only. Django hook 290.8 -> 111.0 ms (-61.8%, best case: the edit changes a name nobody calls); `QuerySet.get` +1.0% (3.97 ms, below the 2% floor); rare name -43%; Terraform hook flat. ADR 0074; report `docs/performance/phase42p4-half-narrow-2026-12-21.md`. Go: Part 1 measured 26.6% of the Terraform hook, architect decides |
| 42P9 | Go import fan-out: share import rows across edges (`Rc<ImportRow>`) | implementer / Sonnet; clerk / Haiku times | measured (kept) | 42P4 | Merged to local `main` 2026-12-24. Terraform `.go` hook 151.07 -> 117.70 ms (-33.4 ms, -22%; threshold 7.55); Django guard 120.07 vs 119.40 ms, not tripped; Go `impact` guard not tripped (2 valid runs of 5, improvement unmeasured; architect ruling 2026-12-24: `worsens` was impossible). Gate 923 passed, concurrency 5 of 5. ADR 0076; report `docs/performance/phase42p9-go-import-fanout-2026-12-24.md`. Timed binaries predate the rebase onto main; the rebased head is not timed |
| 42P5 | Migration 0015 leftover tables | clerk / Haiku; implementer / Sonnet if adopted | measured (no migration) | — | Rule: drop only at >= 5% or >= 10 MB. Measured 40,960 bytes = 0.050% (Django, default config; 1.575% with similar_commits): no migration; line added to MIGRATION_PLAN and ADR 0063. Report `docs/performance/phase42p5-history-tables-2026-12-21.md` |
| 42P6 | SQLite page-cache and `synchronous` sweep | implementer / Sonnet knob; clerk / Haiku sweep | measured (no change) | 42P0 | 15 of 21 runs (round robin, 100,000 files + Django). Cache 4/8/16 MiB rejected (cold index +2.7% / cold RSS +82% / cold RSS +147%); `synchronous=NORMAL` hook -0.5% (100k), +0.4% (Django) vs the 5% needed. Gate tripped on Django query rows only; architect: verdicts stand, no CN. Report `docs/performance/phase42p6-sqlite-settings-2026-12-21.md`; knob branch not merged |
| 42C1 | `setup opencode` | implementer / Sonnet | done | 42U2 if approved | **Security** review |
| 42C2 | Barnhouse skill (`setup --skill`) | implementer / Sonnet; architect reviews text | done | 42C1 | Benefit unmeasured. **Security** review Architect approved the text with four line changes; security: bounded doctor read, backtick refusal; gate 910 passed, concurrency 5 of 5. Benefit for agents unmeasured. |
| 42C3 | MCP prompts (ADR 0072) | implementer / Sonnet | done | — | **Security** review |
| 42C4 | User-scope installs find each project's workspace (ADR 0073) | implementer / Sonnet | done | 42C1 | Reduced scope: user scope stays pinned (ADR 0073); workspace trust deferred (42C8, proposed). Only the silent unpinned hook shipped. Security blocker found and fixed by the architect's ruling (cwd config could run a program); gate on merged main 850 passed, concurrency 5 of 5 |
| 42C8 | Workspace trust (per-user trust record, owner check; unpins user scope) | architect design, then implementer + security / Sonnet | done | 42C4 | Size M. Approved 2026-12-23. **42C8a** (trust core, ADR 0075) merged to local `main` 2026-12-24: `workspace trust\|untrust\|trusted`, exit 16, `untrusted_workspace`, inverted `*_documented_gap` controls with trusted controls; four security rounds (B1 resumed `init`, S2 `visible`, quoting and escapes); gate 986 passed, concurrency 3 of 3. Not tested: Windows (no owner check), case-insensitive roots, the interactive `[y/N]` prompt, `sudo`; hook cost of the unpinned read and two `lstat`s unmeasured. **42C8b** (opt-in `--per-project` for Gemini and OpenCode user scope) merged to local `main` 2026-12-24: trust recorded only after confirmation or `--yes`, with the `workspace trust` review shown first; security and reviewer rounds had no blockers; gate 1000 passed, concurrency 5 of 5. Not tested: the prompt on a real terminal, Windows, a real Gemini CLI or OpenCode starting the server in the project directory |
| 42C5 | `readOnlyHint` on `context_compile` | scout / Haiku; janitor / Haiku if adopted | done | — | Claude Code documents parallel read-only calls, Gemini CLI policy matches the hint: compile is `ReadStoring` (`readOnlyHint: true`) Rule's second branch (Claude Code documents parallel read-only calls); gate 850 passed, concurrency 5 of 5; agent benefit unmeasured. |
| 42U2 | Typed flags, completions, man pages | implementer / Sonnet | done | 42R3 if approved | Heads the `cli.rs` and `release.yml` chains |
| 42U3 | `doctor` gaps; `db maintain --prune-backups` | implementer / Sonnet | done | 42U2, 42C4 | — Two security rounds (exact backup name shapes, symlinked dirs, partial failures, unreadable dirs); gate 878 passed, concurrency 5 of 5. |
| 42U4 | Error hints per kind | implementer / Sonnet | done | — | — |
| 42U5 | `#:schema` and local schema; `config path` / `validate` | implementer / Sonnet | done | — | Never rewrite an existing config. **Security** review Reviewer + security rounds (bounded `validate` read, flattened output, schema symlink mode); gate 892 passed, concurrency 5 of 5. Not exercised: Taplo/editor behaviour, Windows. Follow-up: the generic error renderer does not flatten error text (toml errors quote source lines). |
| 42U7 | Binstall, provenance, install docs | implementer / Sonnet | done | 42U2 if approved | Signing is the user's decision Not exercised on GitHub: the attest step, `gh attestation verify`, a binstall install from a tag that carries the metadata (first tag after this). |
| 42U8 | A read-only open of an older database says what to do, not "no such column" | implementer / Sonnet | done | — | Merged to local `main` (rebased onto Dependabot's merge). `StoreError::SchemaOutdated` (exit 6); new `OpenMode::ReadOnlyAnySchema` for `doctor` and `inspect_backup`. Not tested: a hook racing a migration; Windows. Brief `docs/tasks/phase-42/42U8-readonly-old-schema.md` |

## Later

| Task | Title | Agent / model | Status | Next action |
|---|---|---|---|---|
| 42C6 | Claude Code plugin packaging | architect | later | Needs 42C2 and 42C4; publishing needs the user |
| 42C7 | Opt-in grep nudge | architect | later | Benefit unmeasurable offline |
| 42U6 | One-step first run | architect | later | — |
| usage | `barnhouse usage` report | architect, implementer | on hold | On hold by the user's choice (2026-12-14) |
| cfg-v3 | Config version 3 cleanup: `one_pass_selection`, `early_stop`, `include_provenance`, `watch_files`, v1 deprecated keys | architect | later | Bundle with the next config-version change |
| setup-tx | `setup` multi-file apply rolls back on a part-way failure | architect | later | Backups already exist; design the rollback |
| trust-hash | Content-bound workspace trust (hash of `config.toml`, like `direnv allow`) | architect | later | Architect deferral (H2, 2026-12-23): path-only trust stays trusted after `git pull` changes a tracked config; ADR 0075 Uncertain 1 |
| trust-gid | Group-writable `.barnhouse/` and `config.toml` under the owner check | architect | later | Architect deferral (H4): a gid check protects nothing on macOS (every user's group is `staff`); ADR 0075 Uncertain 3 |
| visible-hooks | `visible` (invisible/bidi escaping) for hook and packet text | architect | later | Changes hook text and delivery fingerprints: needs `scripts/edit-context-benchmark.py` first |
| doctor-db-root | `doctor` check: `workspaces.root_path` against the workspace root (planted database) | architect | later | Residual of ADR 0075: a workspace's database is used as found, trusted or pinned |

## Recently done

- **Phase 41** (closed 2026-12-19). Released as 0.2.0: tag `v0.2.0` on 2026-12-18, GitHub release published 2026-12-19 with all six assets.
  - **Kept:**
    - 41a (ADR 0066)
    - 41b Part 2
    - 41e-C1 (`doctor` hint for Git's untracked cache)
    - 41e-C2 (ADR 0069)
    - 41f (ADR 0068)
    - 41f-mem (ADR 0070)
    - 41g (no index needed)
    - 41j, 41k
  - **Dropped by their written rules:**
    - 39g
    - 41b Part 1
    - 41d (`build_graph` is 5% of Django's hook and 40% of Terraform's; superseded by 42P1)
    - 41h (no gain, ADR 0071)
    - 41i (superseded by 41l)
  - **41l verdict:** "not better as written". The user accepted the corrected costs and released.
  - Details: [phase-41/README.md](phase-41/README.md), [release report](../performance/release-0.2.0-vs-0.1.0-2026-12-15.md).
- **Phase 40** (2026-12-14): see [the report](../performance/phase40-results-2026-12-14.md) and ADRs 0063–0065.
