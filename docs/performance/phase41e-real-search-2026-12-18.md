# Phase 41e: why `search` is slower on real repositories than on a synthetic tree

Date 2026-12-18. Machine: arm64, 10 CPUs, macOS 27.2, Git 2.56.1, `caffeinate -is`, nothing else running (no builds during profiling).
Binary: the 0.2.0 build from `a04463d` (code since is tests and docs only), prebuilt, not rebuilt. Not agent task success.
Raw files: [`results/phase41e/`](results/phase41e/) (`perword.json`: every query of the harness, three runs each; `trace2-*.txt`: Git `trace2` excerpts).
Task brief: [41e](../tasks/phase-41/41e-profile-real-search.md). Nothing was implemented; the two candidates at the end are proposals.

## Result in one paragraph

**The cause is known: `git status`.** The pre-query freshness sync runs one `git status --porcelain=v2 --branch -z --untracked-files=normal`
per `search`, and on Django and Terraform it is **90% (Django) and 81% (Terraform) of the 154 ms and 76 ms** the harness sees. It is
slow for two separate Git reasons, neither a Barnhouse bug:
(1) **stale index stat data** in the harness's fresh clones (Django: 3,501 of 7,109 entries re-compared by `refresh` on every call, about 80 ms; a
single plain `git status` makes it 0 and `search` drops from 154 to 79 ms), and (2) **the untracked-file scan**, which visits every
directory (Django 3,277 directories, Terraform 2,659, the 10,000-file synthetic tree only 102) and costs about 48 ms on Django and
42–52 ms on Terraform against 4.5 ms on the synthetic tree. With Git's own untracked cache on, `search` is **33 ms on Django and 27 ms on
Terraform**, the same as the synthetic tree (32 ms). The query terms, the full-text queries, the symbol table and rendering are not the
cause. The brief's other candidates are ruled out below.

## 1. The queries the harness uses (step 1)

`scripts/scale-benchmark.py`, `scenario()`: `candidates` are the tracked source files (`SOURCE_EXTENSIONS`; `--edit-ext .py` for Django, `.go`
for Terraform, as in Phase 40), sorted. `picked = spread(candidates, 30)` takes 30 files evenly over the list. For a **synthetic** tree the query is
a symbol the generator defined in that file (`loadUser4000`: unique, a handful of hits); for a **real** repository it is the **file stem**
(`os.path.basename(p).split(".")[0]`), run as `barnhouse search <stem> --json`. Reproduced here with the harness's own functions on the pinned clones:

- **Django** (`56b3b1bf`, 2,943 `.py` candidates): `__init__` ×**10 of 30**, `models` ×3, `tests` ×2, `adapter`, `predicates`, `color`, `introspection`,
  `trans_real`, `test_operations`, `beginning_with_caret`, `test_asin`, `test_combofield`, `0003_a3`, `thefirst`, `3_auto`, `test_dummy`,
  `test_include`, `transaction`.
- **Terraform** (`ff79b3b4`, 2,095 `.go` candidates): `checkpoint`, `self`, `transport`, `backend_state_test`, `apply_no_input_flag_test`,
  `output_test`, `cliconfig_test`, `init_test`, `action_invocations`, `push`, `init`, `state_push_test`, `provisioner_test`, `mock_provider`, `walk_test`,
  `supplymode`, `redact_test`, `shims_test`, `action_invocation`, `generate`, `provider`, `doc` ×2, `componentinstancestatus_string`,
  `terraform_hook_test`, `diagnostics`, `context_import`, `graph_walk_context`, `provisioner_mock_test`, `ui_output_callback`.
- **Synthetic 10,000**: `loadUser0`, `mergeSession333`, `parseInvoice666`, … (every 333rd module; one symbol each).

The real-repository queries are broad (common stems, `__init__`), the synthetic ones narrow. That looked like the likely cause; it is not
(section 3): the time barely depends on the word.

## 2. Method

Workspaces built exactly as the harness does (`measure()` imported unchanged; a `git clone --no-hardlinks` of each pinned clone into a scratch
workspace, `init`, `repo add`, cold index; the pinned clones themselves were not indexed). Then, on each workspace:

- `search` for each of the 30 words, 3 runs each, median per word, median over words (`results/phase41e/perword.json`).
- One run under `/usr/bin/time -l` with `BARNHOUSE_DIAG_FILE` and `BARNHOUSE_DIAG_MIN_MS=0` and `GIT_TRACE2_PERF=<file>`.
- A timeline (9 runs, median) of launch → first Git call → each Git call → last Git exit → process exit, from the trace2 timestamps.
- The Git calls repeated outside Barnhouse with the same environment (`GIT_OPTIONAL_LOCKS=0`, `core.fsmonitor=false`), 7 runs, median.
- `BARNHOUSE_LOG=trace` for the order of Git calls.

Not an instrumented build: the Git trace plus the timeline gave the cause, so no profiling patch was made. Traced runs are 2–5 ms slower than
untraced ones (trace2 writes a file); the proportions are the point.

## 3. Breakdown (step 2 and 3)

### Totals (`search --json`, median of the 30 per-word medians, untraced)

| Tree | Tracked files | Directories | `search` p50 | Peak RSS | Wall (`time -l`) |
|---|---|---|---|---|---|
| Django | 7,109 | 3,277 | **154 ms** (146.5–162.7 over words) | 16.2 MB | 0.16 s |
| Terraform | 5,687 | 2,659 | **76 ms** (72.9–84.4) | 15.8 MB | 0.10 s (traced) |
| Synthetic 10,000 | 10,000 | 102 | **32 ms** (31.6–32.9) | 14.7 MB | 0.03 s |

`BARNHOUSE_DIAG_FILE` recorded nothing at `MIN_MS=0`: `search` takes no write transaction and no index lock, so there are no lock waits or
holds to report. Four Git calls per search, in this order (`BARNHOUSE_LOG=trace`): `git status`, `git var -l`, `git symbolic-ref -q --short
refs/remotes/origin/HEAD`, `git config --local --get-regexp ^remote\..*\.url$`. The last three cost 0.7–1.6 ms each on every tree.

### The Git call (`git status`, as the harness-built workspace leaves it)

| Part of `git status` (Git trace2) | Django | Terraform | Synthetic 10,000 |
|---|---|---|---|
| read index | 0.5 ms | 0.5 ms | 0.2 ms |
| `preload` (lstat of all entries, parallel) | 7.0 | 5.6 | 6.5 |
| **`refresh`** (re-compare entries whose stat data is stale) | **80.4** (3,501 entries) | **19.5** | 0.06 (0 entries) |
| **untracked scan** (`read_directory`) | **47.9** (3,277 dirs, 10,386 paths) | **52.1** (2,659 dirs, 8,346 paths) | **4.5** (102 dirs, 10,102 paths) |
| whole `git status` process | 138.5 | 79.8 | 13.2 |

(One traced run each: `results/phase41e/trace2-*.txt`. Untraced medians of the same command outside Barnhouse: Django 146.9 ms,
Terraform 62.0 ms, synthetic 15.6 ms. The Terraform traced run is slower than its untraced median; read the table for proportions.)

`git status` therefore accounts for about 138–147 of Django's 154 ms and about 62–80 of Terraform's 76 ms. On the synthetic tree it is about 13–16 of 32 ms.

### Everything that is not `git status`

Timeline with the Git index already refreshed (so `status` does not dominate), median of 9 traced runs:

| Step | Django | Terraform | Synthetic 10,000 |
|---|---|---|---|
| launch → first Git call (start-up, workspace discovery, database open) | 7.3 ms | 7.4 | 7.5 |
| `git status` | 54 | 45 | 12 |
| the three other Git calls | 2.1 | 2.1 | 2.1 |
| work between the Git calls (freshness decision, full-text queries, result building, rendering, process spawns) | 15.8 | 12.7 | 11.9 |
| last Git exit → process exit | 0.9 | 0.9 | 0.8 |
| total (traced) | 79.7 | 68.0 | 34.5 |

Outside `git status` every tree costs **22–26 ms**, within 4 ms of each other: database open, freshness sync bookkeeping, full-text queries and
rendering are **not** what makes real repositories slower. I did not split the 12–16 ms "between" row further (that needs an instrumented build; see
"Not measured").

### Candidates in the brief, one by one

| Candidate | Verdict | Evidence |
|---|---|---|
| `git status` cost on a real tree | **the cause** | 138 of 154 ms (Django), table above |
| pre-query sync | no (beyond `git status`, which it runs) | non-status work 22–26 ms on all three trees |
| many full-text matches for the query terms | no | See below |
| symbol-table size | no | non-status work is the same on Django (84.7 MB database) as on synthetic (58.5 MB) within 4 ms |

Query terms: Django words that return no hit (`trans_real`, `test_operations`, `test_asin`: 162-byte results) take 146.5–147.6 ms; words with
~15 KB results (`__init__`, `models`) take 154–156 ms; `tests` (15 KB) 162.5 ms. So hits cost about **7 ms** on Django and about 7 ms on Terraform
(73 vs 80 ms), against under 1 ms on the synthetic tree (31.6–32.9 ms for 4.5 KB results). The other **~147 ms (Django) and ~73 ms (Terraform) are constant per
tree whatever the word**. The 7 ms hit-dependent part is real, small, and not split further.

## 4. Why `git status` is slow here

**(a) Stale stat data (`refresh`).** Git can trust an index entry only if the file's modification time is older than the index file's own
(racy-clean rule). Entries written during a fresh checkout are not, so Git re-compares them against the file contents on every `status`. A normal
`git status` rewrites the index and the entries stop being racy; Barnhouse sets `GIT_OPTIONAL_LOCKS=0` (`barnhouse-repositories/src/lib.rs`), so its
`status` never writes the index and **repeats the work on every call**. This is the effect measured in
[Phase 39c](phase39c-git-calls-2026-12-13.md) on a copied 100,000-file tree. Here it is a fresh `git clone --no-hardlinks` (what the harness does):

- A fresh clone of the pinned Django has **366** such entries (three traces, same count each time); the harness-built Django workspace had **3,501**
  (the count differs per clone and I cannot say why; it depends on the checkout's timing). One plain `git status` in the scratch workspace
  made it **0**, and `search` went from **154 ms to 79 ms** (-75 ms). The same on Terraform: **76 ms to 67 ms**.
- The pinned clone I did not touch (it was cloned long ago, and has been used) has 0 such entries.
- A real user's repository is refreshed by their own `git status` calls (editor, shell prompt), so this part overstates what users see. The benchmark
  harness always measures it, because it clones fresh.

**(b) The untracked scan.** `--untracked-files=normal` makes Git walk every directory of the work tree that is not ignored: Django 3,277, Terraform
2,659, the synthetic tree 102. That costs 42–52 ms on the real trees and 4.5 ms on the synthetic one, and is **independent of file count and of (a)**:
with a refreshed index `git status -uno` takes 11.7 ms on Django and `-uall` 58.3 ms; Terraform 10.8 and 49.5 ms. Barnhouse needs the untracked
list: `sync` indexes new files (`SYNC_MAX_UNTRACKED`, `application/src/index.rs`).

With Git's own **untracked cache** (`git config core.untrackedCache true` and `git update-index --untracked-cache`, then two plain `git status`
runs) in a scratch copy of each workspace (`GIT_OPTIONAL_LOCKS=0` reads the cache; it does not write it):

| `search` p50, index refreshed | Django | Terraform |
|---|---|---|
| untracked cache off | 76.3 ms | 63.4 ms |
| untracked cache on | **32.7 ms** | **26.9 ms** |

(30 words, 3 runs each, median of word medians, untraced. The synthetic tree: 32 ms.) The untracked cache is in the user's repository; Barnhouse never
writes Git config or the index, so it can only suggest it.

### Putting it together

| Django `search` p50 | ms |
|---|---|
| as the harness leaves it (stale index, no untracked cache) | **154** |
| after one plain `git status` (fresh index) | **76–79** |
| and untracked cache on | **33** |
| synthetic 10,000 files, same binary | 32 |

The synthetic tree is fast because it has **few directories** (102) and a clean index: not because it has fewer files (it has more).

## 5. Why the brief's 242 / 194 ms were not reproduced

Phase 40 reported clean `search` p50 of 242 ms (Django) and 194 ms (Terraform). The same binary family on the same pinned commits gives **154 ms and
76 ms** in this run, from workspaces built the same way. I do not know why Phase 40 was slower: the number of racy entries differs per clone
(366 and 3,501 on two Django clones here), and part of the older gap may be run order, machine state or an index in a worse state; none of it was
checked. The cause (`git status`) holds at both levels: in this run it is 90% of Django's time. The exact Phase 40 numbers are an **unexplained
difference of about 90–120 ms** and I did not look for it further.

## 6. Candidate tasks (at most two; not implemented)

**C1 — Suggest Git's untracked cache and a first `git status` (docs and a `barnhouse doctor` hint).** No change to behaviour; Barnhouse still never writes
Git state.
- What: when `doctor` finds a repository with more than a threshold of directories (say 1,500) and `core.untrackedCache` unset, print the two commands;
  mention in the performance docs that a stale index makes every `search` and hook repeat a re-compare until the user's own `git status` runs.
- Measured on scratch copies (not an estimate): Django `search` 76 → 33 ms and Terraform 63 → 27 ms with the cache on; Django 154 → 79 ms after a plain `git status`.
- **Estimate** for users: the gain applies only to repositories with many directories whose owners have not enabled the cache. I did not measure how many that is. Size S, one-line threshold, no migration.
- Risk: a hint the user may not act on; nothing else.

**C2 — Skip the untracked scan for `search` when the sync does not need it (changes freshness; design note first).**
- What: have the pre-query sync use `--untracked-files=no` (tracked changes only; the existing 1-second shared status cache is unchanged) and leave new
  files to `barnhouse index`, the watcher and the hooks, as for repositories above `SYNC_MAX_UNTRACKED`.
- **Estimate:** Django `search` about 76–79 → **about 45 ms** (-46 ms, from `-uno` 11.7 ms vs `-uall` 58.3 ms on a refreshed index); Terraform 63–67 → **about 35 ms**;
  stale-index trees stay at the `refresh` cost. Not measured as a `search` run: only the Git call was.
- Cost: a file the user just created (not yet tracked) is not found by `search` until an index; this changes the Phase 13 "always-fresh" promise for
  untracked files and needs a design note, a decision rule on stale-warning behaviour, `fresh == incremental` tests, and the frozen sets run for any result-set change.
  Do not adopt without a decision from the user. I would do C1 first and only take C2 if C1 is not enough.

No candidate for the stale index itself: the fix is a write to Git's index, which the safety rules forbid; the documentation in C1 is all that is available.

## 7. Not measured, and limits

- Only the pinned Django and Terraform clones and one synthetic 10,000-file tree; no 100,000-file contrast (the brief names 10,000), no dirty-tree `search`
  profile, no `context compile`, no hooks.
- The 12–16 ms of work between the Git calls (full-text queries, sync bookkeeping, rendering) is not split further; no instrumented build was made. The
  ~7 ms of hit-dependent time on the real repositories is not explained.
- One machine, macOS 27.2, APFS, Git 2.56.1. Linux and Windows `status` costs differ (Windows Git has its own untracked-cache and fsmonitor behaviour).
- The stale-index count on a harness clone (3,501 vs 366 on two clones here) was not explained, and I could not recreate the 3,501 state on demand
  (restoring a saved index file with `cp` changes the file's modification time and removes the staleness; this is how I learned the mechanism).
- The 242 / 194 ms of Phase 40 were not reproduced (section 5).
- One side effect on a pinned clone: a plain `git status --short` was run once in `clones/src/django` (it can rewrite `.git/index` stat data; it listed no changes
  and its `refresh` count was already 0, so the clone's content and state are unchanged).

## 8. Anything wrong in the brief

- The brief's candidate "the pre-query sync" is part of the cause only through its single `git status`; the rest of the sync is not visible.
- "Neither real repository has content-hiding attributes, so decision 6 is not the cause": correct; ADR 0066 is not involved.
- The brief's `BARNHOUSE_DIAG_FILE` suggestion records only write-lock and index-lock waits and holds (`barnhouse-shared/src/diag.rs`); `search` has none, so the file stays empty. Git's trace2 was what worked.
