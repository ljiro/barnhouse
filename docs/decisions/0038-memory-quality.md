# ADR 0038: Memory quality

- Status: accepted (compact memory index off by default)
- Date: 2026-12-07
- Phase: 31

## Context

Nothing told an author that a proposal repeated or opposed an existing
memory. Package-scoped memories applied to the whole repository: packets
ignored the package path.

## Decisions

1. **Hints, never verdicts.** `propose` and `update` add to `warnings` up to
   three approved or proposed memories that look alike (title and content
   word overlap, raised by shared cited files), labelled "possibly
   duplicate" or "possibly conflicting" (opposing wording or different
   numbers). Word overlap cannot establish a contradiction. Memories of two
   different repositories are not compared. Nothing is blocked.
2. **Lint is advice**: very short or very long content, content repeating
   the title, dated wording, constraints, API contracts and known bugs
   without a file or symbol, package conventions without package scope.
3. **`memory audit`** is read-only and exits non-zero only with `--strict`.
4. **Package scope is honoured.** A packet includes a package memory only
   when a code candidate lies in its package (without code in the request,
   the repository decides, as before). Before an edit, package memories
   covering the file are given after the citing ones; the heading then says
   "applies to" instead of "cites". `barnhouse check` still goes by
   citations only.
5. **Globs** reuse the package path: a value with `*` is a glob (`*` within
   a name, `**` across directories; matching a directory covers what is
   below it). No migration; export and import carry the string unchanged.
6. **Compact index** (`[context] memory_index`, default off): memories that
   are not binding are one line each (title, type, verification, id); the
   stored packet holds no text for them. Hooks are unchanged.

## Measurements

Similarity, on 36 labelled pairs (`fixtures/memory-quality/pairs.json`,
`cargo test -p barnhouse-application labelled_pairs -- --nocapture`):

| Set | Any hint P / R | Duplicate P / R | Conflict P / R |
|---|---|---|---|
| tune (18) | 12/12, 12/12 | 5/5, 5/6 | 6/7, 6/6 |
| held out (18) | 9/9, 9/12 | 3/3, 3/6 | 6/6, 6/6 |

The pairs were written by the implementer, for this phase, and are short;
thresholds were not changed after the first run. Treat the numbers as a
regression check, not as accuracy on real memories. Paraphrased duplicates
are the main miss.

Latency of `memory propose` with 1,000 memories (release, 30 runs, two
rounds): median 7.9–10.8 ms before, 39.8–41.6 ms after (p90 53–55 ms).
`memory audit` over the same corpus: 684 ms (it compares every pair).

Compact index: 66 approved memories seeded from this repository's ADRs, 40
commit subjects as tasks, `o200k_base`, mean per packet:

| Budget | Index | Packet | Memory section | Memories | Code items |
|---|---|---|---|---|---|
| 2,000 | off | 1,641 | 875 | 4.7 | 15.4 |
| 2,000 | on | 1,553 | 782 | 7.8 | 16.9 |
| 8,000 | off | 4,302 | 3,191 | 17.4 | 24.8 |
| 8,000 | on | 2,201 | 1,089 | 18.2 | 25.1 |

Smaller, but not measured: whether agents fetch the text they then need.
Hence off by default.

Edit-time benchmark: co-change recall unchanged (TypeScript 12/79, Python
20/54). That corpus has no memories, so it does not exercise package
memories in hooks.

## Consequences

Existing package memories appear in fewer packets and in more before-edit
messages. A directory whose name contains `*` would now be read as a glob.
Before an edit only the 200 most recently changed package memories of the
repository are considered.
