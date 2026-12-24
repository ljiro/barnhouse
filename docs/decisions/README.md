# Architecture decision records

One file per decision, numbered in the order taken; never renumber. A new ADR takes the next number (**0077**). Status is quoted from each record's header; read the record for the current detail. Phase is shown where the record names one.

| # | Title | Status | Phase |
|---|---|---|---|
| [0001](0001-rust-first-modular-monolith.md) | Rust-first modular monolith | accepted | — |
| [0002](0002-sqlite-rusqlite-bundled.md) | SQLite via rusqlite (bundled), synchronous API | accepted | — |
| [0003](0003-config-versioning.md) | Strict, versioned TOML configuration | accepted | — |
| [0004](0004-repository-registration.md) | Repository registration and Git access | accepted | — |
| [0005](0005-index-storage-and-change-detection.md) | Index storage, change detection and extraction confidence | accepted | — |
| [0006](0006-engineering-memory-model.md) | Engineering memory model | accepted | — |
| [0007](0007-context-compiler.md) | Deterministic context compiler | accepted | — |
| [0008](0008-codebase-memory-adapter.md) | Optional read-only codebase-memory-mcp backend | accepted | — |
| [0009](0009-mcp-server.md) | Barnhouse MCP server | accepted | — |
| [0010](0010-tasks-sessions-hooks.md) | Tasks, checkpoints, agent sessions and Claude Code hooks | accepted | — |
| [0011](0011-workspace-map-and-terminal-interfaces.md) | Workspace map and terminal interfaces | accepted | — |
| [0012](0012-agent-activity.md) | Agent activity timeline | accepted | — |
| [0013](0013-content-terms-and-ranking.md) | Content-terms index and retrieval ranking | accepted | — |
| [0014](0014-python-and-call-graphs.md) | Native Python parsing and call graphs | accepted (supersedes the "native indexer scope (frozen)" rule in | — |
| [0015](0015-always-fresh-index.md) | Always-fresh index | accepted | — |
| [0016](0016-edit-time-context.md) | Edit-time and prompt-time context | accepted | — |
| [0017](0017-shareable-memory.md) | Shareable memory files | accepted | — |
| [0018](0018-knowledge-capture.md) | Knowledge capture | accepted | — |
| [0019](0019-check.md) | Checking changes against team knowledge | accepted | — |
| [0020](0020-setup-and-releases.md) | Agent setup and releases | accepted | — |
| [0021](0021-go.md) | Native Go support | accepted | — |
| [0022](0022-graph-view-and-session-attribution.md) | Graph view and session attribution | accepted | — |
| [0023](0023-change-intelligence.md) | Change intelligence between index snapshots | accepted | — |
| [0024](0024-token-accounting.md) | Honest token accounting and delivery fixes | accepted | — |
| [0025](0025-signature-skeleton.md) | Signature lines for code that does not fit | accepted | — |
| [0026](0026-compact-packet-rendering.md) | Compact packet rendering | accepted | — |
| [0027](0027-shortened-symbols.md) | Shortened long symbols | accepted | — |
| [0028](0028-denser-after-edit-context.md) | Denser after-edit context | accepted | — |
| [0029](0029-lean-mcp-results.md) | Lean MCP results | accepted | — |
| [0030](0030-merged-tools.md) | Fewer, merged MCP tools | accepted; old names removed in 0.2.0 | — |
| [0031](0031-compaction-notes.md) | Compaction notes | accepted | — |
| [0032](0032-covering-symbols-keep-their-files-rank.md) | A covering symbol keeps its file's rank | accepted | — |
| [0033](0033-honest-evaluation.md) | Honest evaluation | accepted | — |
| [0034](0034-current-only-search-index.md) | Full-text index of current file versions only | accepted | — |
| [0035](0035-similar-past-commits.md) | Similar past commits (opt-in) | accepted; removed in 0.2.0 by [0063](0063-remove-unadopted-features.md) | 29a |
| [0036](0036-one-pass-selection-and-retrieval-experiments.md) | One-pass selection, and the other Phase 29 experiments | accepted; test links and the history gate removed in 0.2.0 by [0063](0063-remove-unadopted-features.md) | 29 |
| [0037](0037-result-budgets-and-trace-paths.md) | Result budgets, ranked candidates and trace paths | accepted | 30a |
| [0038](0038-memory-quality.md) | Memory quality | accepted (compact memory index off by default) | 31 |
| [0039](0039-affected-tests-and-removed-code.md) | Affected tests, users of removed code, and not doing 23e | accepted (23e not adopted) | 30b–c |
| [0040](0040-scale-and-robustness.md) | Scale and robustness | accepted (after-edit target not met) | 28 |
| [0041](0041-one-git-status-per-edit-hook.md) | One `git status` per edit hook | accepted (after-edit target not met) | 34a |
| [0042](0042-background-activity-hooks.md) | Record reads, searches and commands in the background | accepted (not verified in a live session) | 34b |
| [0043](0043-centred-snippets-and-shown-lines.md) | Count shown lines, and offer snippets centred on the task | accepted for the metric; centred snippets opt-in, measured: no change; centred snippets removed in 0.2.0 by [0063](0063-remove-unadopted-features.md) | 35 (35b and the session benchmark) |
| [0044](0044-early-stop.md) | End a packet below a share of the top score | implemented; opt-in when written, **on by default since [ADR 0059](0059-early-stop-default.md)**; measured offline (tokens down, recall unchanged) | 35 (35c) |
| [0045](0045-compaction-note-grouping.md) | Group files in the compaction note; no hook memory index | accepted | 35d (part) |
| [0046](0046-smaller-tool-list.md) | A smaller tool list | accepted | 35 (35e) |
| [0047](0047-compile-reads-what-it-shows.md) | Context compile reads what it shows | accepted | 34c |
| [0048](0048-one-status-per-query.md) | One `git status` per query; no parallel stats | accepted | 34d |
| [0049](0049-retry-reads-on-schema-change.md) | Retry full-text reads that race a schema change | accepted | — |
| [0050](0050-documentation-files-in-affected-tests.md) | Documentation files no longer force "run everything" | implemented (default); measured offline by commit replay | 35 (35d leftover) |
| [0051](0051-change-frequency-prior.md) | Change-frequency prior (opt-in, not confirmed) | implemented, opt-in (`[context.ranking] change_frequency`, default 0); **not confirmed on the frozen sets**; removed in 0.2.0 by [0063](0063-remove-unadopted-features.md) | 37 (37a) |
| [0052](0052-memory-usage-counts.md) | Memory usage counts in audit and index order | implemented | 37 (37c) |
| [0053](0053-one-transaction-per-hook.md) | One write transaction per hook | implemented; no latency change measured; Windows lock failures not seen in 5 of 5 CI runs since | 38 (38a) |
| [0054](0054-memory-search-any-word-and-ranked-packet-memories.md) | Any-word memory search; ranked packet memories rejected | any-word fallback implemented (default); `memory_bm25` built, measured, **not merged** | 37 (37b) |
| [0055](0055-snapshot-file-list-membership.md) | Snapshot file-list membership — a refresh changes the list in place | implemented (default); migration 0018 | 38 (38c-2) |
| [0056](0056-agent-access-prior.md) | Agent-access prior (opt-in, no evidence of benefit) | implemented, opt-in (`[context.ranking] agent_access`, default 0); **benefit not shown** (not measurable offline; no real activity logs were available to replay); removed in 0.2.0 by [0063](0063-remove-unadopted-features.md) | 37 (37d) |
| [0057](0057-ranked-packet-memories-second-try.md) | Ranked packet memories, second try: rejected again | negative result; nothing merged, packets unchanged | 37 (37b-2); follows ADR 0054 |
| [0058](0058-lookup-indexes-and-first-open.md) | Lookup indexes (migration 0019); the slow first open; the journal gap | implemented; migration 0019 | 38 (38d) |
| [0059](0059-early-stop-default.md) | Early stop is on by default | implemented (default); `early_stop = false` restores full packets | 38 |
| [0060](0060-subagent-aware-deliveries.md) | Deliveries are remembered per agent (migration 0020) | implemented; migration 0020 | 39 (39b) |
| [0061](0061-git-flag-cache.md) | Git's index-derived flags are kept between processes | implemented | 39 (39e) |
| [0062](0062-in-place-walks.md) | A full walk changes the current file list in place | implemented (default); no migration | 39 (39f) |
| [0063](0063-remove-unadopted-features.md) | Remove measured, never-adopted opt-in features | implemented; keys accepted and ignored; no migration | 40 (decision 4) |
| [0064](0064-foreign-key-child-indexes.md) | Foreign key child columns need indexes (migration 0022) | implemented; migration 0022 | 40 (40j correction) |
| [0065](0065-config-version-2.md) | Configuration version 2 drops the ignored keys; explicit `config migrate` | implemented; version 1 files load as before; nothing migrates by itself | 40 (decision 5) |
| [0066](0066-attribute-limited-freshness.md) | Freshness checks compare only files whose attributes can hide a change | implemented on `main`; timed in 41c and kept (filter workload: search −24..−50%, after-edit −25..−41%; costs: no-op index +8..13%, first search +9..12%, cold RSS +27% at 100,000 files) | 41a |
| [0067](0067-agent-instructions-and-orientation.md) | MCP instructions, session orientation and rules-file instructions | implemented; token costs measured, effect on agent behaviour **not measured** | 40 (decisions 1, 2, 3, 7) |
| [0068](0068-defer-hook-lookup-indexes-on-first-index.md) | The first index of a new workspace builds the hook lookup indexes after the load | implemented, no migration; timed in 41f: cold index at 100,000 files 23.6 → 19.4 s, hooks, search and compile within noise | 41f |
| [0069](0069-search-skips-the-untracked-scan.md) | `search` does not scan for untracked files before it answers | implemented; timed 2026-12-18: `search` p50 Django 190 → 138 ms (stale-stat copy) and 77 → 29 ms (after one `git status`), Terraform 179 → 137 and 63 → 23 ms, synthetic 10,000 files 31.6 → 27.2 ms (no regression); [report](../performance/phase41e-c2-timed-2026-12-18.md) | 41e (C2) |
| [0070](0070-compact-freshness-path-set.md) | The freshness check's tracked-path set is a compact sorted buffer | implemented; cold RSS at 100,000 files 39.3 → 35.3 MB (v0.1.0: 30.6 MB); freshness result identical (differential test) | 41f |
| [0071](0071-grouping-aware-packet-estimates.md) | Packet item estimates that know the grouping (`[context] grouped_estimate`) | not adopted 2026-12-19: pooled eval of 360 tasks shows no gain (recall@10 −0.003 at 2,000 tokens, identical at 8,000); code not merged | 41h |
| [0072](0072-mcp-prompts.md) | MCP prompts: `recover`, `checkpoint`, `start-task`, `before-edit` | implemented 2026-12-20; agent benefit not measured | 42C3 |
| [0073](0073-user-scope-stays-pinned.md) | User-scope installs stay pinned until workspaces are trusted | accepted 2026-12-21 | 42C4 |
| [0074](0074-half-narrow-python-impact.md) | Half-narrow Python impact queries for the after-edit hook | accepted 2026-12-21; Django hook -61.8% in the best case | 42P4 |
| [0075](0075-workspace-trust.md) | A workspace found from the working directory is used only if it is owned and trusted | accepted 2026-12-23; 42C8a (trust core) and 42C8b (opt-in `--per-project`) implemented 2026-12-24; no owner check on Windows | 42C8 |
| [0076](0076-share-go-import-rows.md) | Share import rows across the edges of a Go import (`Rc<ImportRow>`) | accepted 2026-12-24; Terraform `.go` hook 151.1 → 117.7 ms (−22%); Django and Go `impact` guards not tripped | 42P9 |
