# 42P1 — Break down the Python/Go after-edit hook

Models: **Sonnet** (`implementer`) writes the timing patch; **Haiku** (`clerk`) times it in the timing lane. Size S. Depends on 42P0 merged.
Read [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first. Nothing from this task is merged into the code: the patch is a result
file.

## Why
On Django (`.py` edits), the after-edit hook's p50 is about 295 ms. On Terraform (`.go`) it is about 176 ms. 41d measured `build_graph`
at 13 ms and 70 ms of that. **The rest has never been broken down.** The reading of the code (findings V5) is:
- `import_needles` returns `None` for Python and Go, so `narrow` gives up.
- The impact query then builds the whole call index: every symbol and every call in the repository, sorted.

  See `crates/barnhouse-knowledge/src/native.rs` (the call-index build) and `crates/barnhouse-database/src/search_store.rs`
  (`current_calls` / symbol reads). Git's share is known from 39a/41e.

## Step 1 — the patch (implementer)
1. Start from the existing patches:
   - `docs/performance/results/2026-12-12-phase39a-profiling.patch`
   - `docs/performance/results/phase41d/instrument-build-graph.patch`

   Read how `scripts/scale-benchmark.py --profile` reads per-step times, and emit them **in that format**.
2. **What the 39a patch does** (scout, 2026-12-19). It is 475 lines across 11 files and adds `barnhouse_shared::prof::span(label)`, which
   is active only when `BH_PROF` is set. Each span prints `PROF\t<depth>\t<label>\t<ms with 2 decimals>` on stderr when it is dropped.
   Git calls are labelled `git <first three args>`. `discover.filter_calls` prints a **count**, which `profile_lines` would read as
   milliseconds, so rename or drop that line. The patch predates Phases 40–41: expect conflicts. Port the helper and place the spans by hand.
3. Add spans for:
   - **config loads:** 5 call sites of `config::load` in `crates/barnhouse-application/src/edit_context.rs`, in `locate`, `compute`,
     `compaction_notes`, `file_context` and `deliver`;
   - **database opens:** 5 call sites, in `compute` (2), `compaction_notes`, `gather_session_end` and `give`;
   - **each Git process,** by subcommand;
   - **the refresh;**
   - **`build_graph`;**
   - **the call-index build:** `call_index` in `crates/barnhouse-knowledge/src/native.rs` reads **all** rows through `current_symbols` and
     `current_calls` (`search_store.rs`; no name filter), whereas `narrow` uses the `_named` variants. Give separate spans to reading
     symbols, reading calls, and `build_calls`;
   - **the impact traversal;**
   - **rendering.**
4. Commit the patch to a branch for the record, and write it to `docs/performance/results/phase42p1/hook-breakdown.patch`.
   Do not merge any code.

## Step 2 — timing (clerk, timing lane, nothing else building)
- Build the patched binary from the branch in a scratch worktree with its own `CARGO_TARGET_DIR`. Record its sha256.
- **Repositories.** They are pinned in the header of `scripts/scale-benchmark.py`, not in `benchmark.sh`:
  - Django: `django/django` at `56b3b1bf02099ec86c6a4ef7ed17dd674689cedd`;
  - Terraform: `hashicorp/terraform` at `ff79b3b490ca06ec4acc0003212f46a0e89c9008`.

  Clone each from GitHub into the scratchpad and check out the pin. `--repo` copies the clone (`cloned_repo`), so the source stays clean.
- **Runs.** `scripts/scale-benchmark.py --profile --git-state refreshed --samples 90`, once with `--repo <django> --edit-ext .py` and once
  with `--repo <terraform> --edit-ext .go`. Run each twice.
- Table: per step, p50 ms and share of the hook p50, for Django and Terraform.

## Decision rule (written 2026-12-19, before measuring)
- If **the call-index build (symbols + calls + sort) is ≥ 30% of the hook p50** on Django **or** Terraform: open 42P4. The architect writes
  the half-narrow design, which keeps the import graph whole but reads only the named calls and symbols, with byte-identical results.
- If **config loads plus database opens are ≥ 10%**: propose a follow-up task to load config once per hook.
- If neither: record the breakdown, close 42P4 as "dropped by 42P1's rule", and report the largest step for the user.
- Near the threshold (within 1.5×, i.e. 20–30% or 6.7–10%): escalate to the architect with the numbers.

## Done when
Report `docs/performance/phase42p1-hook-breakdown-<date>.md` with the binary (path, commit, sha256), the commands, the raw JSON paths,
the table, the rule's outcome, and what was **not** measured (e.g. Linux, cold caches). Board row `measured`.
