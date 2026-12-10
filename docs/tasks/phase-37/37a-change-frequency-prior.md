# 37a — Change-frequency prior (opt-in ranking feature)

Read first: [README](README.md) (shared rules), ADR 0036 ("Not done: change-
frequency prior"), ADR 0035 (similar past commits), ADR 0033 (evaluation).

## Goal

Files that changed often and recently in the repository's history rank a
little higher **among candidates that already matched the task**. Off by
default; measured on pooled tuning + held-out sets.

## Where things are

- Score features and weights: `crates/barnhouse-domain/src/context.rs:42-70`
  (`ScoreWeights`, `ScoreBreakdown::weighted`). Add a sixth feature
  `change_frequency` (0–1) to both; default weight 0.
- Config weights: `crates/barnhouse-config/src/model.rs` `RankingWeights`
  (~L256) and `ContextConfig` flags (~L133–251). Add
  `ranking.change_frequency = 0.0`; validate 0–1 like the others.
- Weights mapping: `crates/barnhouse-application/src/context.rs:146`
  (`fn weights`).
- Evidence features are filled at `crates/barnhouse-application/src/context.rs:837`
  (`let features = ScoreBreakdown { … }`); memory features at ~L1027 (leave
  memories at 0).
- Selection merges features with `max` in
  `crates/barnhouse-context/src/select.rs:37-45` and `:177-183`
  (`take_strongest`): add the new field there too.
- History data: `history_commits (repository_id, sha, committed_at)` and
  `history_commit_files (commit_id, path)` — `migrations/0015_commit_history.sql`.
  Store: `crates/barnhouse-database/src/history_store.rs` (see the decay at
  ~L208 for the existing half-life pattern).
- **History is read only when `[context] similar_commits = true`**
  (`crates/barnhouse-application/src/index.rs:1051`). The prior needs the
  history even when similar-commit evidence is off: either read history when
  `similar_commits || ranking.change_frequency > 0`, or a separate flag.
  Keep the existing `head_sha == snapshot commit` validity rule.

## Design (keep it simple)

- One store query per compile: for the candidate paths of a repository,
  `Σ exp(-ln2 · age_days / half_life)` over the commits that touched each
  path, `age_days` relative to the **newest commit in that history** (not
  wall-clock, so evaluation at a parent commit is reproducible). Half-life
  constant 90 days (`CHANGE_FREQUENCY_HALF_LIFE_DAYS`); not configurable yet.
- Normalise per repository: `log1p(s) / log1p(max_s)` over the candidates →
  0–1. Files with no commits → 0.
- Exclude commits that touched more than 50 files (mass renames, formatting)
  from the count; name the constant.
- Show the feature in score breakdowns/reasons only when > 0 and the weight
  is > 0 (packets above the footer must stay byte-identical across compiles
  when the weight is 0).

## Tests

- Unit: the normalisation (no history → 0; max file → 1; huge commit
  ignored).
- Store test: counts per path at a given newest-commit time.
- Packet unchanged with weight 0 (existing context tests must pass
  untouched).
- Config schema regenerated.

## Measurement

1. Binary from the branch. Config-append files with
   `[context]\nsimilar_commits = false\n[context.ranking]\nchange_frequency = W`
   for W ∈ {0 (baseline), 0.1, 0.2} — and the history-read switch on.
2. `eval-at-parent.py` on `public-{ts,py,go}.json` + `-holdout.json`
   (pooled), budgets 2000 and 8000.
3. `compare-evals.py` baseline vs each W.

Decision rule (write it in your report before running): adopt a W for the
frozen run only if pooled recall@10 or MRR improves with p < 0.05 at both
budgets and neither worsens; otherwise report "no change".

## Commits

1. "Add an opt-in change-frequency prior to context ranking"
2. (if needed) "Read commit history when the change-frequency prior is on"

## Not in scope

Agent-access prior (37d), changing defaults, frozen sets, ADR text.
