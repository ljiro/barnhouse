# Using codebase-memory-mcp with Barnhouse

Barnhouse can use your own installation of
[codebase-memory-mcp](https://github.com/DeusData/codebase-memory-mcp) (MIT) as
an additional, **read-only** knowledge backend. It is optional: without it
Barnhouse uses its native TypeScript/JavaScript and Python index. Barnhouse never bundles,
installs, updates or configures codebase-memory-mcp. Design: ADR 0008.

The workspace map (`barnhouse map`) is built from the native index only;
codebase-memory-mcp results are not used for it.

## Setup

1. Install codebase-memory-mcp (0.12.1 or later) and index your repositories
   **with codebase-memory-mcp itself**, for example
   `codebase-memory-mcp cli index_repository --repo-path /path/to/repo`.
   Barnhouse does not index through it.
2. Enable it in `.barnhouse/config.toml` (Barnhouse never edits this for you):

   ```toml
   [knowledge]
   backends = ["codebase-memory", "native"]   # priority order; native is always the fallback

   [knowledge.codebase_memory]
   command = "codebase-memory-mcp"   # absolute path, or a bare name on PATH
   timeout_seconds = 30              # per call, 1–600
   ```
3. Check it: `barnhouse backends` lists each backend's health, version,
   capabilities and the repositories it has indexed; `barnhouse doctor` shows
   a `backend.codebase_memory` check (a warning, never a failure, when it
   cannot be used).

A repository is matched to the codebase-memory project whose root directory is
the same directory. Repositories it does not know stay on the native backend.

## What it is used for

| Barnhouse capability | codebase-memory-mcp tool | Notes |
|---|---|---|
| Symbol search | `search_graph` (`query`, BM25) | Searches with `--kind` or `--language` go to native |
| Symbol lookup | `search_graph` (`name_pattern`) | Exact file-relative names (`UserService.list`) |
| Snippets | location from `search_graph` | Text is read by Barnhouse from the working tree |
| Trace, impact | `trace_path` (`include_evidence`) | Symbol targets only; file targets go to native |
| Freshness | `index_status` (`verbose`) | codebase-memory's own verdict |
| Bindings | `list_projects` | Matched by root directory, not stored |

Only these four tools are ever run, as one-shot `cli --quiet --json <tool>
--args-file <file>` processes without a shell. Barnhouse never calls
`index_repository`, `delete_project`, `manage_adr`, `ingest_traces`,
`query_graph`, `install`/`uninstall`, and never passes `persistence`.
codebase-memory-mcp may start or join its own per-account daemon when called;
that is its behaviour, and its index stays in its own cache directory.

## Provenance in results

- Search and lookup hits: `observed`, method `codebase-memory index`, no
  confidence.
- Call-graph steps: `derived` when codebase-memory resolved the call with an
  LSP or language rule, `inferred` for heuristic or unresolved calls, with the
  confidence it reports. Hops beyond the first are `CALLS*n` (reachable in n
  hops); intermediate edges are not reported.
- Freshness: `current` → fresh; stale only because of uncommitted tracked
  changes → dirty; other stale → stale; anything else → unknown.

## Comparing backends

```sh
barnhouse eval dataset.json --backends native
barnhouse eval dataset.json --backends codebase-memory,native
```

The report lists the order used and the backends that contributed evidence.
No comparison results are published; numbers describe your dataset and machine.

## Compatibility

| codebase-memory-mcp | Status | Evidence |
|---|---|---|
| < 0.12.1 | Refused (unavailable) | Payload formats not verified |
| 0.12.1 | Supported | Payload shapes read from source at commit `d5e39e5`; fixtures constructed from that source, **not yet recorded from a running binary** |
| 0.12.x > 0.12.1 | Accepted | Same series; payloads validated at runtime |
| ≥ 0.13 | Degraded (usable, warned) | Unverified; contract errors are reported, never silently empty |

To verify a release, record responses with
`scripts/record-cbm-fixtures.sh <project> <search-text> <function-qn>`, compare
them with `crates/barnhouse-knowledge/fixtures/codebase-memory/`, and update
this table.
