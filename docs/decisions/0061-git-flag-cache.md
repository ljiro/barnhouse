# ADR 0061: Git's index-derived flags are kept between processes

- Status: implemented
- Date: 2026-12-13
- Phase: 39 (39e)

## Context

Every pre-query sync and after-edit hook asked Git for the files `git status`
may hide (`ls-files -v`) and for the tracked `.gitattributes` files, 28 ms of
Git at 100,000 files (Phase 39a). Both answers are functions of the index file.

## Decision

1. `GitInspector::caching_flags(dir)` returns a handle that stores those two
   answers in `dir` (the workspace cache directory) in one file per repository
   root, keyed on a blake3 hash of the whole `.git/index` (not its mtime).
2. A result is stored only if the index still hashes to the key afterwards;
   writes use a temporary file and a rename; a missing or malformed file is a
   miss.
3. Not cached: `git var -l`, the attributes files' content, the ordinary
   (unflagged) file list. They depend on configuration or the working tree,
   which change without the index changing (ADR 0041 freshness stays).
4. No cache where `.git` is not a directory (worktrees, submodules) or a split
   index exists.
5. Only `sync` uses it; `index` does not.

## Consequences

- Measured ([report](../performance/phase39e-flag-cache-2026-12-13.md)):
  after-edit hook -7 ms at 10,000 files, -13 ms at 100,000; clean `search`
  -5 and -14 ms. The second `search` after a commit is 16 ms slower at
  100,000 files (a cache miss costs two hashes and a write).
- A new file in the workspace cache directory; safe to delete.
