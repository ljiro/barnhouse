# ADR 0018: Knowledge capture

- Status: accepted
- Date: 2026-12-03

## Context

Memories only existed if someone wrote them, so most team knowledge never
reached Barnhouse. Much of it already exists in writing: agent guidance
files, contributing guides, ADRs and pull-request review comments. Agents
also learn things during a session and then stop. The user approved three
sources: local documents, review comments (other people's words, read over
the network through `gh`), and an opt-in nudge when a session ends. Batch
approval tooling was not chosen for this phase.

## Decision

1. **Everything captured is a proposal.** Authored by `barnhouse:capture:docs`
   or `barnhouse:capture:reviews`; a human approves or rejects it. Each
   proposal passes the same validation as any memory (bounds, sources,
   credential screening); a section or comment that fails is reported as
   skipped, never stored.
2. **Documents** (`barnhouse memory capture docs [--repo R]... [--dry-run]`),
   read-only from registered repositories through `PathScope` (symlinks and
   files over 256 KiB are not read):
   - `CLAUDE.md`, `AGENTS.md`, `CONTRIBUTING.md` (root, `.github/`, `docs/`):
     one `repository_convention` per `##` section (headings in code fences
     are ignored), titled `<heading> (<file>)`.
   - ADRs in `docs/adr`, `docs/adrs`, `docs/decisions`,
     `docs/architecture/decisions`, `doc/adr`, `adr`, `decisions` (not
     recursive; READMEs, indexes and templates skipped; at most 500): one
     `architecture_decision` per file holding its `## Decision…` section, or
     the whole text without one. ADRs whose status is superseded,
     deprecated or rejected are skipped.
   - Sections under 20 or over 8,000 characters are skipped.
   - Each cites the file and line range; `observed` when the file is
     indexed (verifiable), otherwise `learned`.
3. **Review comments** (`barnhouse memory capture reviews --repo R
   [--limit N] [--dry-run]`): one `gh api` GET of the repository's 100 most
   recent pull-request review comments, run without a shell in the
   repository directory with prompts disabled, a 60 s timeout and a 16 MiB
   output cap. Authentication is the user's `gh` login. Kept: comments that
   open a thread, are written by a person, have at least 60 characters, and
   are not nits or code suggestions; at most `--limit` (default 10) new
   proposals per run. Each `implementation_learning` cites the comment URL
   and, when still known, the commented lines. **Reviewer identities are
   not read into the result or stored.**
4. **Idempotent.** A section is recognised by repository, path and title; a
   comment by its URL, across all statuses. Unchanged → `unchanged`,
   waiting → `pending`, rejected before → `rejected` (not proposed again);
   a changed section becomes a new proposed version of its memory, leaving
   the approved version in place.
5. **Session-end nudge** (`context.session_end_nudge = true`, off by
   default; the settings generator adds the `Stop` hook only then): when
   Claude Code is about to stop in a session that changed files, the hook
   answers once with `{"decision":"block","reason":…}` asking the agent to
   checkpoint and propose memories through the MCP tools. Never while
   `stop_hook_active` is true, never twice per session (recorded in
   `context_deliveries`), and visible on the activity timeline. The agent
   writes the proposals; Barnhouse never reads or summarises the
   transcript or the last message.

## Consequences

- Dry run on this repository: 19 documents read, 21 proposals (17 ADR
  decisions, 4 guidance sections; median 1,673 characters); a second run
  proposed nothing (all pending).
- Review capture is the only Barnhouse command that causes network traffic,
  and only through the user's `gh`, only when run.
- The nudge only helps when the Barnhouse MCP server is connected; otherwise
  the agent has no tool to propose with.
- No migration: captured memories are ordinary memory records.
