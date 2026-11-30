# ADR 0008: Optional read-only codebase-memory-mcp backend

- Status: accepted
- Date: 2026-11-30

## Context

codebase-memory-mcp (CBM) is a mature code-intelligence engine with far wider
language coverage and a call graph (see
`docs/architecture/COMPETITIVE_ASSESSMENT_CODEBASE_MEMORY.md`). Barnhouse is
the memory, context and session layer over pluggable `KnowledgeBackend`s and
should use CBM when the user already runs it. CBM must never be required, and
Barnhouse must not modify repositories, agent configuration or CBM's own state.

## Decision

1. **Transport: one-shot CLI processes.** Each call is
   `<command> cli --quiet --json <tool> --args-file <tmpfile>`: argument
   vectors only (no shell), stdin closed, a per-call timeout
   (`knowledge.codebase_memory.timeout_seconds`), cancellation, at most 8 MiB
   of output, and stderr screened for credentials and cut to one line. The
   arguments file avoids CBM's stdin gating and shell quoting. MCP stdio
   transport is not implemented.
2. **The user's executable only.** `knowledge.codebase_memory.command` is an
   absolute path or a bare name looked up on `PATH`; relative paths are
   rejected. Barnhouse never bundles, downloads or installs CBM.
3. **Read-only allowlist**, enforced before any process starts:
   `list_projects`, `index_status`, `search_graph`, `trace_path`. Indexing,
   deletion, ADR writes, trace ingestion, Cypher queries and installers are
   not callable; `persistence` (which writes into repositories) is never
   passed. Repositories must be indexed with CBM by the user.
4. **Bindings are discovered, not stored.** A repository binds to the CBM
   project whose `root_path` canonicalizes to the same directory (ties: the
   smallest project name). No `backend_bindings` table or migration: a
   stored copy could only go stale.
5. **Version gate.** `--version` is probed once per process. Below 0.12.1
   (the version whose payloads were verified) is unavailable; a newer series
   is usable but degraded, and every payload is validated (columns by name; a
   missing column is a contract error, not a silent empty result).
6. **Capabilities:** symbol search (BM25), symbol lookup (exact
   file-relative names), snippets (located by CBM, read by Barnhouse from the
   working tree through `PathScope`), dependency trace and impact (call graph,
   symbol targets only). Not offered: file search, text search, change
   detection, coverage, indexing.
7. **Backend-neutral references.** CBM qualified names
   (`project.path.segments.Name`) map to `repo:path#Name` using CBM's own
   module rule (extension stripped, trailing `index`/`__init__` dropped), so
   the same symbol has the same key whichever backend found it.
8. **Provenance.** Search hits are observed definitions without a
   confidence. Call-graph steps carry CBM's resolution class and confidence:
   `lsp`/`language_rule` → derived, `heuristic`/`unresolved`/none → inferred.
   Steps beyond hop 1 are labelled `CALLS*n` (reachability), since CBM does
   not report the intermediate edge. Trace rows have no file path, so steps
   point at external CBM nodes. Freshness is CBM's own verdict: current →
   fresh; stale only because of uncommitted tracked changes → dirty; other
   stale → stale; otherwise unknown.
9. **Routing** (`barnhouse-application::backends`): `knowledge.backends`
   gives the priority order; native is always the last resort. Symbol search
   sends each repository to the first usable backend that has it indexed.
   Other requests go to the first backend supporting the capability; a
   backend that answers *unsupported* or *not indexed* passes the request on,
   so file-level import traces and kind/language-filtered searches reach the
   native backend. `barnhouse eval --backends` pins the order to compare
   backends on one dataset.

## Consequences

- Without CBM, behaviour is unchanged. With CBM, non-TS/JS repositories get
  symbols, snippets and call graphs in context packets.
- A one-shot process per call costs process start-up (and CBM may start or
  join its per-account daemon, which is CBM's behaviour). No latency figures
  are claimed; measure with `barnhouse eval`.
- Fixtures were constructed from CBM source, not recorded from a binary;
  `scripts/record-cbm-fixtures.sh` re-records them from an installed release.
  CBM's formats evolve quickly, so the compatibility table in
  `docs/integrations/codebase-memory.md` must be updated per verified version.
