# ADR 0035: Similar past commits (opt-in)

- Status: accepted (setting off by default)
- Date: 2026-12-04
- Phase: 29a

## Context

Code search finds files whose names and terms match a task. It misses
files that usually change together with them but share no terms with the
task. A repository's commit history records which files changed for which
kind of work: a past commit whose message resembles the task points at the
files that work touched.

An offline prototype (360 tuning and held-out tasks, each at its parent
commit) fused Barnhouse's top 10 with the files of the 10 best-matching
commits per repository (reciprocal rank fusion, 1-year recency half-life,
equal weights). Recall@10 rose 0.770 → 0.857 and MRR 0.586 → 0.678 (both
p < 0.001). A control that ranked recently changed files without matching
messages did not raise recall and lowered MRR by 0.08–0.10, so the gain
comes from message matching, not recency.

## Decision

1. **Read history locally** with `GitInspector::recent_commits`: one
   fixed-argument `git log` (`--no-merges`, at most 2,000 commits) at the
   **current snapshot's commit**, not HEAD, so a commit or checkout after the
   snapshot cannot put newer commits into an older snapshot's history.
   Signatures, notes, external diff and textconv are off; output is forced
   to UTF-8 (`--encoding=UTF-8`); the revision must be a full commit id and
   follows `--end-of-options`. Paths are validated and secret-like file
   names dropped with the indexer's rules; commits touching more than 100
   paths keep their message but no paths.
2. **Store search terms, not messages** (migration 0015: `history_state`,
   `history_commits`, `history_commit_files`, contentless `history_fts`;
   `HistoryStore`):
   - subjects are stored screened and cut to 72 characters (`[withheld]`,
     with no terms, when credential-shaped);
   - bodies are reduced to at most 256 search terms; a body with a
     detected secret keeps no terms;
   - trailer lines naming a person by email (`Signed-off-by:`,
     `Co-authored-by:`, `Reviewed-by:` …) are removed before tokenizing,
     so names and addresses are not stored.
3. **Gate.** History counts only when `history_state.head_sha` equals the
   repository's current snapshot commit, and only for files in the current
   snapshot of registered repositories. A history read at another commit
   adds nothing. History is rebuilt in full when HEAD changes.
4. **When it is read**: after a completed snapshot, in the refresh queue's
   HEAD-changed branch, and in the pre-query sync. Where a time budget
   applies, the read is skipped unless the time left is at least
   max(300 ms, 1.5 × the last read's duration); the next index reads it.
   A failed or skipped read never fails an index run and keeps the old
   history (which the gate then ignores if HEAD moved). Edits that do not
   move HEAD cost one lookup.
5. **Scoring**: a commit scores −bm25 × 0.5^(age_days / 365), with age
   measured from the newest stored commit of its repository (computed once
   per repository in a materialized CTE: 1,500 matching commits 264 ms →
   3.6 ms, debug build). The 10 best commits per repository contribute
   their files.
6. **Ranking** (`context.rs`): relevance = (p(search) + w·p(history)) /
   (1 + w), where p(x) = 0.5 + 0.5x if the file is in that list and 0
   otherwise, w = 1. Up to 30 files from history; a file found only through
   history gets proximity 0.5 (like an import neighbour). Reason: `changed
   with similar past commits: "<subject>"` (subject on one line, cut to 60
   characters, quoted with `\` and `"` escaped).
   This keeps the prototype's property: a file both lists find ranks above
   every file only one finds.
7. **Setting**: `[context] similar_commits`, default **false**. When off,
   history is not read and packets are byte-identical to before (JSON and
   rendered Markdown tested).
8. `barnhouse db maintain` also optimizes `history_fts` (all five FTS
   tables).
9. Git hardening found while building it (applies to every Git call):
   inherited variables that redirect Git (`GIT_DIR`, `GIT_WORK_TREE`,
   `GIT_CONFIG_PARAMETERS`, `GIT_EXTERNAL_DIFF`, `GIT_PAGER`, `GIT_SSH_COMMAND`
   and others) are removed; `GIT_NO_LAZY_FETCH=1` keeps partial clones from
   fetching missing objects over the network (Git 2.45 and later; older
   Git ignores the variable and may still fetch); tests check that option-like
   revisions and paths are not read as options.

## Measurements

Method of ADR 0033: each task at its parent commit, fresh index, paired
bootstrap intervals and sign-flip test. Full tables:
[report](../performance/similar-commits-2026-12-04.md).

- **Tuning + held-out, pooled (360 tasks), off → on** (`a3faa6a`): recall@10
  +0.079 at 2,000 tokens and +0.075 at 8,000; MRR +0.052 and +0.053; all
  p < 0.05. Tokens −11 at 2,000; **+342 per packet at 8,000**.
- **Two variants tried on the tuning sets** (180 tasks), both rejected:
  symbols inheriting their file's history score lowered MRR (−0.027 at
  2,000, −0.035 at 8,000); an agreement floor of 0.3 changed nothing.
  Constants were not changed.
- **Frozen sets (178 tasks, run once on `78aa1d5`), off → on**: pooled
  recall@10 +0.042 [−0.005, +0.091] at 2,000 and +0.046 [+0.001, +0.092]
  at 8,000; MRR +0.039 and +0.030. **None significant** (p 0.06–0.29).
  TypeScript is better at both budgets (recall +0.104, MRR +0.136). Python
  shows no change. Go MRR trends down (−0.037 at 2,000, −0.046 at 8,000),
  not significant.

The setting stays off by default: the frozen sets, the only data not used
while developing, do not show a significant pooled gain. The direction is
positive and TypeScript gains clearly, so it ships as an opt-in.

## Consequences

- Users who turn it on pay about 340 more tokens per packet at 8,000
  tokens (none at 2,000, where the budget binds) and one `git log` of up
  to 2,000 commits per HEAD change per repository.
- The database stores commit subjects (≤ 72 characters, screened), search
  terms of bodies and changed paths; never raw bodies or trailer
  identities.
- **Side effect**: when history finds anything, a file found only by search
  scores at most 0.5, so code relevance is compressed and non-mandatory
  memories gain relative to code. Not measured separately.
- **Shared BM25 statistics**: `history_fts` is one table for all
  repositories, so a HEAD change in one repository can change history
  scores, and packet text, for tasks in another. This can break prompt-cache
  reuse across that change.
- Task texts in the evaluation are commit subjects, written in the same
  style as the history they are matched against; this probably flatters the
  feature. Real agent prompts, and agent task success, are not measured.
  Offline benchmarks do not measure agent outcomes.
- The harness gained `scripts/eval-at-parent.py --config-append FILE` to
  compare settings.

## Open items

- Per-repository or per-language weighting (TypeScript gains, Go MRR trends
  down).
- Down-weighting generic maintenance queries ("bump", "fix typo", "update
  deps") that match many unrelated commits.
- Measure and, if needed, correct the memory-versus-code shift above.
- Per-repository BM25 statistics, to remove the cross-repository coupling.
- The remaining Phase 29 items (change-frequency prior, weight tuning,
  test-to-source links, one-pass files and symbols).
