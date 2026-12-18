# ADR 0066: Freshness compares only the files conversion attributes reach

- Status: implemented (0.2.0, unreleased); timed in 41c and kept
- Date: 2026-12-15
- Phase: 41 (41a, finishing decision 6)

## Context

`git status` can miss a change where a conversion attribute (`filter`, `ident`,
`working-tree-encoding`) rewrites content between the working tree and the
blob. Before this ADR, if any attributes file assigned one of them, every
query and hook compared every tracked file with the working tree (all current
file versions loaded, every file `lstat`ed). That covered every Git LFS
repository, whose `.gitattributes` has one `filter=lfs` line for a few files.

## Decision

1. `GitInspector::attribute_reach(root, reported)` returns `AttributeReach`:
   `Nothing`, `Files(paths)` or `Everything`. The default implementation maps
   `can_hide_changes` to `Everything`/`Nothing`.
2. `GitCli` reads every attributes source (tracked and reported `.gitattributes`
   files, `.git/info/attributes`, the system and user files, including
   `core.attributesFile` and the XDG file) and, if no line assigns a
   conversion, answers `Nothing`. Otherwise it lists the tracked files that
   carry one with
   `git ls-files -z -- . ':(exclude,attr:!filter !ident !working-tree-encoding)'`.
   Git evaluates macros, nested files and precedence. The list is a superset
   of the files that can convert (`-filter` is listed too), never a subset.
3. The list is cached in the flag cache (ADR 0061) beside the index hash, with
   a blake3 digest of the attributes files' paths and bytes. It is stored only
   if the index and those files did not change while Git ran.
4. `Everything` (today's behaviour) for anything not vouched for: a tracked
   attributes file missing or unreadable, a path that is not UTF-8, attributes
   read from a tree (`attr.tree`, `GIT_ATTR_SOURCE`), and a Git that rejects
   attribute pathspecs (the error makes callers check every file).
5. `sync` checks the files Git reports, those it hides and the reached files.
   The fast verification set (`verifiable`) leaves the reached files out.

## Evidence

Pathspec behaviour on Git 2.56.1 (temp repository, one file per case):
`:(attr:filter)` matches set, `:(attr:-filter)` unset, `:(attr:filter=lfs)` a
value, `:(attr:filter=)` the empty value, `:(attr:!filter)` only unspecified.
The exclude form lists exactly the files `git check-attr` reports with any of
the three attributes not `unspecified` (set, unset, valued or empty); a test
compares the two on a repository with nested files, macros and each case.
`attr:` pathspec magic exists since Git 2.13; an older Git exits with "Invalid
pathspec magic" (tested with a wrapper that fails on `attr:`), which becomes
`Everything`.

Tests: reach equals `check-attr` for set, unset, valued, empty, macro, nested
and negated cases; each source (nested, private, `core.attributesFile`, XDG,
macros, reported untracked file, `attr.tree`) changes the answer or forces
`Everything`; one Git call per index and attributes state; a damaged cache file
is a miss; a real-Git content-hiding test (`filter` with `clean`, and `ident`)
that changes a matched file with a clean `git status` and asserts that exactly
the matched file is checked and found, not `README.md` or `.gitattributes`.

## Consequences

- Timed in 41c with `scripts/scale-benchmark.py --gitattributes-filter` (raw JSON in
  [`results/phase-41-timed/`](../performance/results/phase-41-timed/), `41a-*`). On the filter workload `search` is 24–50% faster and the
  after-edit hook 25–41%. Costs on that workload: no-op index +8–13%, first search after a commit +9–12%, cold-index RSS +27% at 100,000
  files. Kept: the control clause failed only on small improvements ([Phase 41 outcome](../architecture/ROADMAP_HISTORY.md)).
- Unmatched files in such repositories rely on `git status` as for any other
  repository.
- At most one extra Git call per index or attributes change, and only where an
  attribute can hide a change; otherwise the cost is reading the attributes
  files, as before.
- `attr.tree` repositories keep checking everything.
- Known limits (review, 2026-12-15): an attributes file that is ignored, untracked and not reported by
  `git status` is not in the digest, although Git reads it (this predates 41a); and the index hash is memoized per
  status window, so a `git add` of a new matching file inside that window can be missed, as with `git status` itself.
