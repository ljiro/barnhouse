# ADR 0039: Affected tests, users of removed code, and not doing 23e

- Status: accepted (23e not adopted)
- Date: 2026-12-08
- Phase: 30b–c

## Context

Agents had no way to ask which tests a change touches. After an edit that
removed or renamed a definition, the dependents list could not name what
still used the old name: the current index cannot resolve a name that no
longer exists. Roadmap 23e (replace the importer list with a count when no
exported definition changed) waited for a replay of real commits.

## Decisions

> **Amended (2026-12-10, [ADR 0050](0050-documentation-files-in-affected-tests.md)):**
> documentation files not beside tests no longer give "run everything".

1. **Affected tests are conservative.** `impact --tests` (and
   `barnhouse_trace` with `tests`) follows reverse static imports from the
   working tree's changes. Anything the graph cannot answer for (deletions,
   manifests and configuration, files not fully parsed, documentation
   included, truncation, a stale index) gives "run everything" with the
   reason. The list is never trimmed by `max_tokens`.
2. **Users of removed code are matched by name and marked inferred.** A
   definition counts as removed when the previous version of the file had it
   and the current one neither defines, exports nor imports the name, and
   both versions parse cleanly. `impact` is not asked about removed names.
   - A name defined elsewhere in the repository is not matched by calls.
   - Methods, and calls on an object, count only from files that import the
     edited file (or share its Go package).
   - Names a file binds to something else (a default or aliased import, a
     package's function) are ignored.
   - At most 8 names and 20 places; beyond that the list says it is cut.
3. **Only rows naming a removed definition are read**, and only when
   something was removed. The previous file version is read once.
4. **23e is not adopted.** The condition was that importers of a file whose
   exports did not change are among the commit's other files less than 5% of
   the time. Measured: 8.4% (431 of 5,160; 95% interval resampling commits
   6.8–10.1%). The rate differs widely by repository (chi 0.5%, ky 26%).

## Results

[Report](../performance/result-contracts-2026-12-08.md). The removed-code
lines changed 5 of 937 replayed edits (4 more co-changed files named, 5 more
places listed). At 100,000 files a rename edit's hook is about 96 ms slower
(831 → 927 ms median); other edits are unchanged. When affected tests gave a
list, it held 91% of the tests the commit changed, so it is not safe as the
only test run. Offline measurements only; no effect on agent task success
was measured.

## Not done

- Users through a re-exporting file are found for imports, not for method
  calls. Deleted or moved files are not covered.
- A removal is seen only against the previous index: a second edit of the
  same file no longer reports it.
- A bare call to a removed top-level name (a callback, a builtin) can be a
  false match.
- No index on call names; the lookup scans the stored calls.
