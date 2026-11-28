# Competitive Assessment: codebase-memory-mcp

- Date: 2026-11-28
- Subject: [DeusData/codebase-memory-mcp](https://github.com/DeusData/codebase-memory-mcp) ("CBM"), commit `559abf7` (2026-11-28), version 0.12.1, MIT
- Barnhouse baseline: `main` at `4f63f78`, 196 tests passing ([IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md))

## 0. Method and evidence levels

The CBM repository was shallow-cloned into an isolated directory and **read,
not built or executed**. Every CBM statement below carries one of these labels:

| Label | Meaning |
|---|---|
| **Documented** | Stated in CBM's README/docs only |
| **Source-verified** | Confirmed by reading CBM source (table DDL, tool registration, hook code, protocol constants) |
| **Not verified** | Behavioural or performance claims we could not check without running it |

No CBM performance figure (e.g. Linux kernel in 3 min on an M3 Pro, <1 ms
Cypher) has been reproduced, and none should be assumed for Barnhouse
workloads (5–20 independent repositories, workspace-local storage).

## 1. Executive summary

CBM is a **large, fast-moving, mature code-intelligence engine**: ~45k lines in
its MCP layer alone, 164 vendored Tree-sitter grammars, a "Hybrid LSP" type
resolver for 13 languages, a call/data-flow/infrastructure graph with ~40 edge
types, a Cypher subset, FTS5 + static-embedding semantic search, change impact,
runtime trace ingestion, a 3D visual UI, and installers for 46 agent surfaces.
Its PR counter is past 3,000.

For **repository intelligence and the knowledge graph** (Barnhouse subsystems A
and B), CBM is far ahead of Barnhouse and will stay ahead. Barnhouse currently
parses TypeScript/JavaScript only and has no graph edges, no search and no MCP
server. **Competing on breadth of indexing would duplicate a well-funded
open-source effort without differentiating Barnhouse.**

CBM does **not** provide (source-verified by its schema and tool list):
structured, versioned, approval-governed engineering memory; task records,
checkpoints or agent-independent session continuity; task-specific context
compilation with a multi-source token budget; retrieval feedback; or a
workspace (multi-repository) unit with workspace-local storage. Those are
exactly Barnhouse's target subsystems C, D and F.

**Recommendation:** reposition Barnhouse as the **memory, context and session
layer that sits on top of interchangeable code-intelligence backends**. Keep the
native indexer as a dependency-free baseline (no expansion to 164 languages),
add an **optional** CBM adapter behind a capability-based `KnowledgeBackend`
interface, and redirect effort from Stage 3 (graph/search breadth) to memory
and context compilation. No existing code, tables or contracts need removal.

## 2. CBM capabilities (Requirement A)

| Area | What CBM provides | Evidence |
|---|---|---|
| Native indexing pipeline | Multi-pass C pipeline (structure → definitions → calls → HTTP links → config → tests); RAM-first with in-memory SQLite, LZ4, spill to disk; modes `full`/`moderate`/`fast`/`cross-repo-intelligence`; async jobs with status polling | Documented; pipeline directories and `index_repository` async/status source-verified |
| Tree-sitter grammars | 164 vendored grammars compiled into the binary; tiered quality scores on 64 repos | Grammar directories source-verified; accuracy tiers **not verified** |
| Semantic type resolution | "Hybrid LSP": C re-implementation of type-resolution algorithms for Python, TS/JS/JSX/TSX, PHP, C#, Go, C, C++, Java, Kotlin, Rust, Ruby, Perl; refines `CALLS`/`CALL_REFERENCE`; ambiguous targets kept as `USAGE` | Documented; `lsp_surface` table source-verified; resolution quality **not verified** |
| SQLite graph storage | One SQLite DB per project at `~/.cache/codebase-memory-mcp/<project>.db` (account-wide, not workspace-local); tables `nodes`, `edges`, `file_hashes`, `index_coverage`, `observed_calls`, `observed_paths`, `project_summaries`, …; WAL | Source-verified (`store.c` DDL and path construction) |
| Cross-project indexing | Each repository is a separate "project"; `cross-repo-intelligence` mode adds `CROSS_*` edges (HTTP, gRPC, GraphQL, tRPC, async, channels) between projects | Documented; mode and edge names source-verified; matching quality **not verified** |
| Graph queries | Read-only openCypher subset (`query_graph`), `trace_path` with modes calls/data_flow/cross_service/topology/deploy/run (depth 1–15), `get_graph_schema`, `get_architecture` (routes, hotspots, Louvain clusters, cycles) | Tool registration source-verified; query semantics **not verified** |
| Semantic retrieval | `search_graph` with `semantic_query`: static int8 token embeddings derived from nomic-embed-code (Apache-2.0) compiled into the binary, 11-signal scoring; BM25 via FTS5 with camelCase tokenizer; regex/structural filters | Documented; vendored model and licence source-verified |
| Change impact | `detect_changes` maps git diff to affected symbols with risk classes and test impact; `compare_graphs` diffs snapshots; experimental Smart CI for C/C++ | Tools source-verified; accuracy **not verified** |
| Agent hooks | Claude Code `SessionStart` (matcher `startup|resume|clear|compact|new`), `SubagentStart`, non-blocking `PreToolUse` on Grep/Glob/Bash injecting graph symbols as `additionalContext`, post-`Read` coverage notes; fail-open, context-only; analogous hooks for Codex, Gemini, Copilot, Qwen and others | Source-verified (`hook_augment.c`, `hookSpecificOutput`/`additionalContext`) |
| Session coordination | Per-account **process** coordination daemon: exact-build admission barrier, shared watchers and index jobs, per-project mutation locks. These sessions are MCP/process lifecycles, not agent work sessions | Documented in detail; daemon session types source-verified |
| ADR management | `manage_adr`: one Markdown decision **document** per project in a sidecar DB (`<db>.adr.db`), section-level writes, length cap (`CBM_ADR_MAX_LENGTH`); indexing extracts ADR metadata and supersession from documentation files | Source-verified |
| Runtime trace ingestion | `ingest_traces` stores observed calls/paths under a run label; endpoints must resolve to indexed symbols | Tables and tool source-verified |
| Visual exploration | CBM Lens (open beta v0.0.1): React/Monaco/Three.js UI on loopback (Explore, Galaxy, Architecture, ADR, Coverage, System), optional in-browser local LLM chat | Documented; not run |
| MCP interface | stdio JSON-RPC 2.0, negotiates protocol versions `2024-11-05` to `2025-11-25`; 17 tools (+ alias `trace_call_path`); `isError` results; CLI mode exposes every tool (`cli <tool> --format json`); tool profiles (`scout`, `analysis`) restrict the tool surface | Source-verified (`mcp.c` constants and tool names) |
| Agent activity | Experimental `agent_events` table (project, run, seq, opaque payload) fed by Claude Code `PostToolUse` for the UI; hidden in normal builds | Source-verified (`ui/activity.c`) |
| Output budgeting | Per-response `max_output_tokens` (4 bytes/token ceiling), compact tree format, semantic truncation with cursors | Documented; parameter present in source |
| Distribution and supply chain | npm, PyPI, Homebrew, Scoop, AUR, winget, Nix, Go; SLSA 3, cosign, VirusTotal, CodeQL | Documented |

### CBM schema: no memory, task or session tables

The complete set of tables created by CBM source is:
`projects, file_hashes, nodes, edges, project_summaries, lsp_surface,
index_coverage, index_coverage_meta, index_unresolved_candidates,
observed_calls, observed_paths, index_checkout, doc_link_candidates,
doc_link_unresolved, store_meta, adr_meta, config, runtime_settings,
runtime_settings_revision, agent_events, agent_retention, agent_retired,
ui_log_retired, activity_meta, daemon_logs`. There are no tables for
memories, memory sources, contracts as records, tasks, checkpoints, agent
sessions, context packets, retrieval events or feedback.

## 3. Capability comparison (Requirement B)

Legend: **Impl** = implemented and tested in Barnhouse; **Partial**; **Missing**.

| Capability | Barnhouse | CBM | Differentiation opportunity | Recommended action |
|---|---|---|---|---|
| Workspace of independent repositories | **Impl**: workspace root, registration in `config.toml`, workspace-local `.barnhouse/` state, overlap and containment checks | Per-account store; repositories are separate projects; no workspace unit | **High**: workspace as the unit of memory and context | Keep and build on it |
| Read-only Git inspection, credential redaction, fsmonitor disabled | **Impl** | Git used for diff/watch; equivalent hardening not verified | Low | Keep |
| File discovery and ignores | **Impl**: gitignore/exclude/global, config names, no symlinks, no nested repos | **More mature**: `.cbmignore`, symlink handling, resource limits | None | Keep native for baseline; do not extend |
| Secret handling | **Impl**: secret-like files never read, hashed or stored | `.env` files indexed as a language; README states environment values are never stored (not verified) | Medium: stricter default | Keep; document as a Barnhouse guarantee that also applies to evidence returned through adapters |
| Incremental, cancellable, resumable snapshots; atomic switch | **Impl** | Incremental reindex, watcher, async jobs, generations | Low | Keep |
| Language coverage | **Partial**: TS/TSX/JS/JSX | **Far ahead**: 164 grammars | None | **Stop expanding native parsers** beyond what context needs; use CBM for breadth |
| Type-aware resolution | Missing | **Far ahead** (13 languages) | None | Consume from CBM |
| Symbols, imports, exports, heritage, HTTP endpoints and client calls | **Partial**: extracted; heritage/client calls not persisted | Far ahead (calls, data flow, IaC, channels) | None | Persist what is extracted (small); no new extraction work |
| Graph storage and traversal, impact | Missing (no edges) | **Far ahead** | None | Minimal native import graph only if needed offline; otherwise CBM |
| Cross-repository dependencies | Missing | Ahead (`CROSS_*` edges) | Low–medium: Barnhouse can fuse backend facts with workspace memory | Consume from CBM; Barnhouse links facts to workspace-scoped memory |
| Lexical search | Missing | Ahead (BM25, camelCase, grep) | None | Minimal native FTS5 for offline context; prefer backend |
| Semantic retrieval | Missing (vector DB is a non-goal) | Ahead (in-binary static embeddings) | None | Consume via adapter when present |
| Change intelligence | **Partial** (snapshot counts) | Ahead (`detect_changes`, `compare_graphs`) | Medium: changes **reported by agents** tied to tasks and memories | Build event-driven change records; use CBM for diff-to-symbol mapping |
| Runtime traces | Missing | Impl | None | Out of scope |
| Visual exploration | Missing | Impl (beta) | None | Defer dashboard; link to CBM Lens if used |
| MCP server | Missing | **Mature** | Medium: Barnhouse tools must be complementary, not duplicates | Build Barnhouse MCP around memory, context and session tools |
| Agent installers and hooks | Missing | **Far ahead** (46 surfaces) | Low for installers; **high** for persisting task state | Do not build an installer matrix; build Claude Code hooks focused on task/session persistence |
| ADR / decisions | Missing | **Partial**: one per-project document with section edits; no per-decision versioning, approval, provenance or cross-repo scope | **High**: structured decisions with provenance, status, supersession, approval and workspace scope | Memory engine (move up) |
| Engineering memory (constraints, conventions, learnings, known bugs, outcomes) | Missing | **Absent** (no tables; instructions/skills are static files) | **High** | Core differentiator: build next |
| OBSERVED / DERIVED / LEARNED classification, verification, supersession | Missing | Absent for memory; edges carry confidence and strategy | **High** | Memory engine |
| Task-specific context compilation | Missing | Absent: tools answer graph questions; no task-to-packet compiler | **High (flagship)** | Context engine |
| Multi-source token budgeting | Missing | **Partial**: per-response output budget only | **High**: one budget across code, memory and contracts, with exclusion reasons | Context engine |
| Agent-independent session continuity | Missing | Absent: compaction hooks re-inject graph guidance; no task state or findings | **High** | Session and task model plus hooks |
| Cross-agent memory portability | Missing | Absent (skills/instructions are per-client files) | **High** | Memory + MCP |
| Retrieval feedback and evaluation | Missing | **Partial**: evaluation *plan* and preprint vs grep; no runtime feedback store | **High**: per-packet feedback, P@5/R@10/MRR on a workspace dataset | Context engine + eval harness |
| Backup/restore, pre-migration backups, migration fixtures | **Impl** | WAL; shared graph artifact (`VACUUM INTO` + zstd) | Low | Keep |
| Distribution and supply chain | Source build only | Far ahead | None | Later (release hardening) |

## 4. Integration feasibility (Requirement C)

| Topic | Finding | Implication for an adapter |
|---|---|---|
| MCP compatibility | stdio JSON-RPC 2.0; protocol versions 2024-11-05 → 2025-11-25; `tools/list` exposes JSON schemas; `isError` results | Barnhouse can act as an MCP **client**. `tools/list` enables capability probing |
| Native executable invocation | Every tool is available as `codebase-memory-mcp cli <tool>` with JSON on stdin and `--format json` (payload) or outer `--json` (full MCP envelope). One-shot CLI sessions do **not** register watchers | **Preferred transport for Barnhouse**: no long-lived session, no watcher side effects |
| Process coordination | All CBM processes must be the **same build** and cache root (admission barrier); a conflicting process fails before doing work and logs to `daemon-conflicts.ndjson`. CLI calls join or briefly start the per-account daemon | Adapter must invoke the **user's installed** binary (configured path, then PATH), never a bundled one; map admission conflicts to `backend_unavailable` |
| Tool contracts | 17 tools; parameters evolve quickly (aliases, deprecated inline JSON, cursors) | Pin a minimum version, probe `tools/list`, and keep recorded JSON fixtures for contract tests; degrade per capability on schema mismatch |
| Multi-repository behaviour | One project per repository, named by CBM; cross-repo edges only after `cross-repo-intelligence` runs | Barnhouse keeps a `repository_id ↔ CBM project` binding; reports "cross-repo not run" instead of claiming no dependencies |
| Index storage | `~/.cache/codebase-memory-mcp/` (account-wide). Repository writes only with `persistence: true` (`.codebase-memory/graph.db.zst`, default off) | Barnhouse never stores CBM data; **never** passes `persistence: true` (would write into repositories); read-only by default |
| Mutating tools | `index_repository`, `delete_project`, `manage_adr` writes, `ingest_traces`; `install`/`uninstall` modify agent configs | Adapter allowlist: read tools only. Indexing via CBM only when explicitly enabled. Never call `delete_project`, `install`, `uninstall` |
| Session management | CBM sessions are process leases, unrelated to agent work sessions | No conflict with Barnhouse sessions; Barnhouse must not attempt to manage CBM's daemon |
| Error handling | Tool errors as MCP `isError` content; CLI exit codes appear coarse (0/1) — not verified in detail | Parse the JSON envelope (`--json`), not exit codes; normalize into `ErrorKind` (`backend_unavailable`, `backend_error`, `not_indexed`) |
| Freshness | `index_status`, `check_index_coverage` ("no recorded gap" ≠ completeness), graph generations | Map to Barnhouse freshness; always surface coverage gaps as warnings |
| Licensing | CBM MIT; embedded nomic-embed-code-derived vectors Apache-2.0; vendored grammars carry their own licences (THIRD_PARTY.md) | Invoking a separately installed binary creates no redistribution obligation. **Do not bundle** CBM. If ever bundled, carry its THIRD_PARTY notices and the Apache-2.0 NOTICE |
| Versioning | 0.x, very high change rate | Treat as an unstable external API; compatibility matrix in docs; capability detection over version checks where possible |
| Cross-platform | Prebuilt macOS (arm64/x86_64), Linux (x86_64/arm64, static variants), Windows (x86_64/arm64) | Adapter only spawns a process: portable. Windows paths need testing |
| Agent-side coexistence | CBM's installer adds its own MCP server and hooks to Claude Code | Barnhouse must coexist: complementary tool names, fail-open hooks, no duplicate graph-context injection |

**Feasible, optional, read-only by default.** The main risks are contract drift
and the exact-build admission barrier; both are handled with capability probing,
recorded fixtures, using the user's own binary and graceful per-capability
degradation.

## 5. KnowledgeBackend abstraction (Requirement D)

Goals: provider-neutral, capability-explicit, no forced stubs, evidence always
carries backend provenance. Lives in `barnhouse-domain::knowledge` (types and
traits only); implementations in infrastructure crates.

### 5.1 Capabilities are data

```rust
pub enum Capability {
    SymbolSearch, TextSearch, FileSearch, SemanticSearch,
    SymbolLookup, FileOutline, Snippet,
    DependencyTrace, CallGraph, ImpactAnalysis, ChangeDetection,
    CrossRepositoryLinks, ApiRoutes, GraphQuery, ArchitectureSummary,
    IndexCoverage, Freshness, Indexing,
}

pub struct BackendDescriptor {
    pub id: BackendId,              // "native", "codebase-memory"
    pub version: String,            // reported by the backend
    pub capabilities: BTreeMap<Capability, CapabilityInfo>,
}

pub struct CapabilityInfo {
    pub languages: LanguageSupport, // All | Only(Vec<Language>)
    pub cross_repository: bool,
    pub limits: Limits,             // max depth, max page size, …
    pub notes: Vec<String>,         // e.g. "heuristic", "requires cross-repo run"
}
```

### 5.2 One small core trait, optional capability traits

```rust
pub trait KnowledgeBackend {
    fn descriptor(&self) -> &BackendDescriptor;
    fn health(&self) -> BackendHealth;                 // available | degraded(reason) | unavailable(reason)
    fn binding(&self, repo: &RepositoryRef) -> Result<Option<BackendBinding>, BackendError>;
    fn freshness(&self, repo: &RepositoryRef) -> Result<BackendFreshness, BackendError>;

    // Capability accessors default to None: a backend implements only what it supports.
    fn symbol_search(&self) -> Option<&dyn SymbolSearch> { None }
    fn text_search(&self) -> Option<&dyn TextSearch> { None }
    fn dependency_trace(&self) -> Option<&dyn DependencyTrace> { None }
    fn impact_analysis(&self) -> Option<&dyn ImpactAnalysis> { None }
    fn snippets(&self) -> Option<&dyn SnippetSource> { None }
    fn change_detection(&self) -> Option<&dyn ChangeDetection> { None }
    fn indexing(&self) -> Option<&dyn BackendIndexing> { None }
    // … one accessor per capability trait
}

pub trait SymbolSearch {
    fn search_symbols(&self, q: &SymbolQuery, cancel: &CancelToken)
        -> Result<Page<EvidenceItem>, BackendError>;
}
pub trait DependencyTrace {
    fn trace(&self, start: &NodeRef, dir: Direction, depth: u8, cancel: &CancelToken)
        -> Result<Page<TraceStep>, BackendError>;
}
```

The descriptor and the accessors must agree (a contract test asserts that
every advertised capability has an accessor and vice versa).

### 5.3 Normalized evidence with backend provenance

```rust
pub struct EvidenceItem {
    pub backend: BackendId,
    pub backend_version: String,
    pub native_ref: Option<String>,   // e.g. CBM qualified name or node id (opaque)
    pub repository_id: RepositoryId,  // via binding
    pub path: Option<String>,
    pub lines: Option<(u32, u32)>,
    pub source_state: SourceState,    // commit/snapshot id or backend generation
    pub evidence: EvidenceClass,      // Observed | Derived | Inferred | Contract
    pub method: String,               // "syntactic", "lsp", "heuristic", "trace", …
    pub confidence: Option<f64>,      // None when the backend gives none; never invented
    pub freshness: Freshness,
    pub summary: String,              // bounded
}
```

Mapping rules for the CBM adapter, for example: runtime traces → `Observed`;
type-resolved `CALLS` → `Derived`; `USAGE` and heuristic route matches →
`Inferred`; OpenAPI/protobuf-derived routes → `Contract`. Confidence is copied
only where CBM provides it.

### 5.4 Routing and configuration

A `KnowledgeRouter` (application layer) holds the ordered backends from config,
picks the first **healthy** backend that advertises the requested capability
for the repository's languages, falls back to the next, and records which
backend produced each item. Context packets list backends used and capabilities
that were unavailable.

```toml
[knowledge]                      # optional; absent = native only
backends = ["codebase-memory", "native"]

[knowledge.codebase_memory]
command = "codebase-memory-mcp"  # absolute path or PATH lookup; never bundled
transport = "cli"                # "cli" (default) | "mcp-stdio"
allow_indexing = false           # true lets Barnhouse call index_repository
timeout_seconds = 30
```

Additive to configuration version 1 (new optional section). The binding table
`backend_bindings(repository_id, backend_id, external_ref, verified_at)` is an
additive migration.

## 6. Differentiation (Requirement E)

| Capability | Present in CBM? (verified) | Genuine difference |
|---|---|---|
| Workspace-wide engineering memory | No memory tables; static skills/instructions per client | Yes |
| Provenance-aware decisions | One ADR document per project with sections; supersession extracted from docs | Yes: per-decision records, provenance, approval status, versions, workspace scope across repositories |
| Task-specific context compilation | No such tool | Yes |
| Context token budgeting | Per-response output cap only | Yes: one budget across code, graph, memory and contracts with explicit exclusions |
| Agent-independent session continuity | Hooks re-inject graph guidance; no task or findings persistence | Yes |
| Cross-agent memory portability | No shared memory store | Yes |
| Memory verification and supersession | Not for memory | Yes: re-verify OBSERVED memory against current sources, mark stale |
| Retrieval feedback and evaluation | Offline evaluation plan and preprint; no runtime feedback | Yes: per-packet feedback and a workspace evaluation dataset |
| Unified context API | Graph-query tools only | Yes: `context_compile/expand/explain` over any backend |

These differences hold at CBM commit `559abf7`; re-verify before each release.

## 7. Recommendation

1. **Position Barnhouse as the memory, context and session layer**, backend-agnostic for code intelligence. Update the target architecture accordingly.
2. **Keep the native indexer** (no deletion, no rewrite) as the zero-dependency baseline. Freeze its scope to what offline context compilation needs: persist already-extracted heritage and API calls, add minimal FTS5 symbol/path search and relative-import resolution. **Do not** add languages, call graphs, IaC, semantic search or a visual explorer natively.
3. **Add an optional CBM adapter** behind `KnowledgeBackend`: CLI transport, the user's own binary, read-only tool allowlist, capability probing, recorded-fixture contract tests.
4. **Reorder the roadmap**: memory engine and context compiler before graph breadth.
5. **Design Barnhouse MCP tools to complement CBM** when both are installed: no duplicate graph tools under different names unless they add workspace scope or memory.

## 8. Phased migration proposal

All phases are additive; none deletes code, tables or contracts.

| Phase | Scope | Risk | Complexity |
|---|---|---|---|
| **0** | This assessment; pause Stage 3 graph/search breadth; keep the two extractor commits | None | Done |
| **1** | `knowledge` domain module: `Capability`, `BackendDescriptor`, `EvidenceItem`, `KnowledgeBackend` and capability traits; contract tests. Update `TARGET_ARCHITECTURE.md`, `MODULE_CONTRACTS.md`, `IMPLEMENTATION_STATUS.md` | Low (types only) | S |
| **2** | `NativeBackend` exposing current capabilities (symbol lookup, freshness, coverage) plus minimal persistence of heritage/API calls and FTS5 symbol/path search (migration 0004, additive) | Low | M |
| **3** | Engineering memory engine: records, sources, OBSERVED/DERIVED/LEARNED, versions, supersession, approval, workspace/repository/package/task/session scopes (migration 0005) | Medium | L |
| **4** | Context compiler over `KnowledgeRouter` + memory: budgeting, dedupe, explain/expand, packet persistence, evaluation harness comparing native, CBM (when available) and grep baselines | Medium | XL |
| **5** | CBM adapter (optional): CLI transport, binding table, capability probing, read-only allowlist, error/freshness mapping, fixture-based contract tests, docs and compatibility matrix | Medium (external drift) | M |
| **6** | Barnhouse MCP server: context, memory, session, feedback tools; search/graph tools routed through backends | Medium | L |
| **7** | Sessions, tasks, checkpoints, agent event model; Claude Code hooks focused on task continuity, coexisting with CBM hooks (verified against current official hook documentation) | Medium | M |

The previously planned "Stage 2: store-interface split and event model" folds
into phases 1, 3 and 7 where those interfaces are first needed.

## 9. Open questions for approval

1. Adopt the repositioning (memory/context/session layer over pluggable code intelligence)?
2. Freeze native indexer scope as described in §7.2?
3. Approve Phase 1 (types-only `KnowledgeBackend` module plus doc updates) as the next step?
4. Should the CBM adapter (Phase 5) move earlier, before the context compiler, so evaluation can include CBM from the start?
