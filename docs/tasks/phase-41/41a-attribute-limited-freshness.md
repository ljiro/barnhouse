# 41a — Finish decision 6: attribute-limited freshness

Agent: **Sonnet**. Size M. No migration. Read [README](README.md) first.

## State

Decision 6 was approved and built; the user stopped it mid-way on 2026-12-14. The work is secured as **one WIP commit `b4a0fcf`** on branch
`phase-dec6` (based on `02cd6c8`; worktree `<scratchpad>/wt-dec6`, recreate it with `git worktree add <path> phase-dec6` if it is gone). Not
reviewed, not timed. Its files are:
- `crates/barnhouse-repositories/src/{lib.rs,flag_cache.rs,tests.rs}`
- `crates/barnhouse-application/src/{index.rs,index_tests.rs}`
- `crates/barnhouse-domain/src/ports.rs`
- `scripts/scale-benchmark.py`

**Verified 2026-12-14 by the orchestrator:** fmt, clippy `-D warnings` and `cargo test --workspace` pass on those edits (721 tests, 0 failed), and so
does the concurrency test (5 of 5).

## What it does

Today, when any attributes file assigns `filter`, `ident` or `working-tree-encoding`, every query and hook compares **every** tracked file with
the working tree. That covers every Git LFS repository. The comparison loads every current file version and `lstat`s every file.

The candidate adds `GitInspector::attribute_reach(root, reported) -> AttributeReach { Nothing | Files(paths) | Everything }`:
- It lists the tracked files carrying such an attribute with
  `git ls-files -z -- . ':(exclude,attr:!filter !ident !working-tree-encoding)'`.
- The answer is cached in the flag cache under a digest of the attribute files' texts.
- Anything it cannot vouch for is `Everything`, which is today's behaviour.

## Review checklist (do this before committing; write the answers in the report)

1. **Pathspec semantics.** In this machine's Git (`git --version`), test in temp repos exactly what `:(attr:!filter)`, `:(attr:filter)`,
   `:(attr:-filter)` and `:(attr:filter=lfs)` match, for attributes that are set, unset (`-filter`), unspecified, given a value, or given an empty value.
   Confirm that the exclude form lists **every** file where any of the three attributes is set, unset or valued, and only those.
   State the minimum Git version for `attr:` pathspecs and what happens on an older Git. It must fall back to `Everything`.
2. **Attribute sources.** Every source Git consults must either be in the cache digest or force `Everything`:
   - nested `.gitattributes` files
   - `.git/info/attributes`
   - `core.attributesFile` (global)
   - `$XDG_CONFIG_HOME/git/attributes`
   - macros (`[attr]` lines)
   - attributes files that are not tracked yet but were reported by the edit

   Write a test for each source that can change the answer. A source missing from the digest makes stale cache hits possible.
3. **Content-hiding test with real Git** (mandatory). Configure a `filter.<name>.clean`/`smudge` in the temp repository's config, add
   `*.bin filter=<name>` and commit. Change a matched file so that `git status` stays clean (same size, mtime restored).
   Barnhouse must still detect the change. An unmatched file in the same repository is **not** compared; assert this through the returned candidate
   set, not through timing.
4. **Concurrency:** the cache write is atomic and keyed, as ADR 0061 requires.
5. Hot path: the pre-query sync makes at most one extra Git call, and only when an attribute can hide a change.

If any point fails and cannot be fixed within this task, keep `Everything` for that case and say so.

## Commits

Replace the WIP commit with clean ones on the same branch (`git reset --soft 02cd6c8`, then commit in pieces; the branch is local and unpushed):
1. "Make freshness checks compare only files whose attributes can hide a change". Code and tests, nothing else.
2. "Document Phase 41a: ADR 0066, attribute-limited freshness". `docs/decisions/0066-attribute-limited-freshness.md`, the changelog fragment
   `changelog.d/41a.md`, and the `IMPLEMENTATION_STATUS.md` freshness row. The orchestrator adds the row in `docs/decisions/README.md`.
3. Set your row in `docs/tasks/BOARD.md` to `committed`.

## Check

Gate (README) and the concurrency test 5×. Do not time. 41c times it, using the `--gitattributes-filter` option the candidate added to
`scripts/scale-benchmark.py`. Check that option keeps the existing metric names unchanged.
