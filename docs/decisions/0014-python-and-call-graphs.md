# ADR 0014: Native Python parsing and call graphs

- Status: accepted (supersedes the "native indexer scope (frozen)" rule in
  TARGET_ARCHITECTURE.md for Python and call sites)
- Date: 2026-12-02

## Context

The native index parsed TypeScript/JavaScript only and traced file-level
imports; other languages and call graphs were left to external backends
(codebase-memory-mcp), which have not been validated against a real
installation. Python repositories — the user's included — were therefore
unsearchable beyond file paths, and no backend answered "who calls this?".
Phase 12 was approved with native parsing (option A) over relying on an
external backend (option B).

## Decision

1. **Python extractor** (`tree-sitter-python` 0.25, MIT): functions,
   classes, methods (`__init__` as constructor), module constants and
   variables, class attributes; imports in dotted form with leading dots for
   relative imports (`from . import a, b` → one import per name); FastAPI- and
   Flask-style route decorators as endpoints (`@app.get`, `@router.post`,
   `@app.route(..., methods=[...])`); `requests`/`httpx`/session/client calls
   as HTTP calls (f-strings, base-URL prefixes stripped); content terms from
   identifiers, comments and docstrings (no other strings). Django URL
   configuration is not extracted.
2. **Python import resolution** at query time: relative imports climb from
   the importing package; absolute imports match a module whose dotted path
   equals the specifier or ends with it (so `src/` layouts work), shortest
   path first; `from pkg import name` resolves `name` to a submodule when one
   exists; anything else is an external package.
3. **Call sites for both languages** (migration 0010, `symbol_calls`):
   callee name, receiver text and line, attributed to the innermost
   enclosing function, method, constructor or class. Not stored: built-ins,
   test-framework calls (`expect`, `it`, `describe`, …), calls on built-in
   objects (`console`, `Math`, …) and calls on another call's result. At most
   5,000 per file.
4. **Resolution at query time** (`barnhouse-knowledge::calls`): imported
   names, same-file definitions and wildcard imports; `self`/`this`/`cls`
   methods of the caller's class; module and class receivers — all
   `derived` (confidence 0.9); otherwise the only callable definition with
   that name in the repository, `inferred` (0.5); otherwise unresolved and
   omitted.
5. **Trace semantics**: a function, method, constructor or class traces
   `CALLS` by default; types, interfaces, constants and files trace
   `IMPORTS`; an explicit relationship is always honoured. Impact of a symbol
   reports its callers and the importers of its file.
6. **Workspace map**: a Python import of a top-level package links to the
   repository providing `pkg/__init__.py` (at the root or under `src/`),
   unless the importing repository provides it itself; Python routes and
   HTTP calls join the HTTP links.
7. Parser version bumped (`ecma-6+py-1+…`): existing indexes re-extract on
   their next run.

## Consequences

- Python retrieval on 60 held-out tasks from click, httpx and flask: MRR
  0.086 → 0.431, recall@10 0.17 → 0.73 (grep 0.333 / 0.696); TypeScript
  retrieval unchanged ([report](../performance/python-2026-12-02.md)).
- Index time and database size grow (TypeScript corpus: +11% and +23%).
- Call resolution is syntactic: dynamic dispatch, decorators that wrap
  calls, dependency injection and attribute chains (`self.repo.find`) resolve
  only through the unique-name fallback, and are labelled `inferred`.
- More languages follow the same contract (Phase 19).
