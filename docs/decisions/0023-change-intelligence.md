# ADR 0023: Change intelligence between index snapshots

- Status: accepted
- Date: 2026-12-03

## Context

Indexing already compared each run with the previous one, but only as
counts (parsed, reused, deleted). Edit-time context (ADR 0016) compared one
file's definitions with its previous index, and `check` (ADR 0019) works
from Git. Nothing answered "what changed in this repository since it was
last indexed, at symbol level, and what depends on it" (Target Architecture
§E, Phase 21).

## Decision

1. **Compare snapshots, not Git.** `LocalChangeService::changes`
   (`barnhouse-application::changes`) compares each repository's previous
   complete snapshot with its current one, through the new port
   `IndexStore::snapshot_versions`. Indexing keeps the file lists of both;
   if a snapshot that recorded files has none left (released by `db
   maintain`), the repository is not compared and a warning says so, rather
   than every file reading as added. This covers uncommitted work that was
   indexed and needs no Git access.
2. **Files by content hash; symbols by definition hash.** A file is added,
   removed or modified by path and content hash. For each changed file,
   definitions (API endpoints excluded) are compared by qualified name and
   the hash of their source, so a function that only moved is not reported.
   A type's hash covers its members, so a modified type with a changed
   member is reported only if its own declaration header (signature) also
   changed. When the parser version differs between the two snapshots, a
   warning says symbol changes may come from the parser.
3. **Dependents on request, bounded.** With `dependents`, the importers of
   each modified file and the callers of its modified symbols are looked up
   through the knowledge router (the same lookup as edit-time context), for
   at most 100 files and 50 symbols per file. Every cut is a warning.
4. **Removed code is not traced, and the report says so.** Calls are
   resolved against the current index, where a removed definition no longer
   exists; asking for its callers fails the whole lookup. Rather than guess
   by name, the report warns how many removed symbols and files were not
   traced.
5. A failure reading one repository's snapshots becomes that repository's
   warning; cancellation stops before the next comparison or trace and is
   reported as a warning.
6. Surfaces: `barnhouse changes [--repo R]... [--dependents]` (text or
   `--json`).

## Consequences

- Answers are only as fresh as the last two index runs: running `index`
  twice with no edits in between leaves nothing to report.
- Callers of removed or renamed symbols, the most likely breakages, still
  need a text search. Resolving them by name would need unresolved call
  sites in the index.
- Each dependents lookup rebuilds the workspace map (as `check` does);
  with many modified files this is the cost to cut first, by building the
  map once per run.
- Definitions are keyed by qualified name; same-named definitions in one
  file (overloads) collapse into one.
- No new tables or migrations; the cost is two file-list reads plus one
  stored-file read per changed file and side.
