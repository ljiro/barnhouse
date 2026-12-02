# ADR 0017: Shareable memory files

- Status: accepted
- Date: 2026-12-02

## Context

Approved memories lived only in one workspace's database. A team needs to
share them and review changes to them the way it reviews code. Writing into a
registered repository conflicts with "never modify source files" unless the
user asks for it explicitly. The user chose both: a default directory in the
workspace, and any directory given to an explicit command.

## Decision

1. **Where.** `barnhouse memory export` writes to
   `<workspace>/.barnhouse-context/memories/` (which can be versioned as its
   own Git repository) or to `--dir <DIR>`, which may be inside a repository.
   Only this command writes there; nothing writes memory files implicitly,
   and agents have no tool for it (no MCP export or import). Directories
   inside `.barnhouse/` are refused.
2. **Format.** One `<lineage-id>.md` per approved memory: TOML front matter
   between `+++` lines (id, version, type, category, scope, confidence,
   supersedes, author, approver and time, sources with recorded file hashes),
   then `# <title>` and the content. Rendering is deterministic: the same
   version always produces the same bytes. Unknown front-matter keys are
   errors, so typos are not silently dropped. Session-scoped memories are not
   exported.
3. **Identity.** The file name and `id` are the lineage id. Importing a
   memory new to a workspace keeps that lineage id, so later exports from any
   workspace write the same file.
4. **Export never loses changes.** A file is rewritten only when it differs
   and its content is a settled (approved, superseded or rejected) version
   known here. A file this workspace does not know (edited, or exported
   elsewhere and not imported) is left alone and reported; a file holding an
   open proposal is kept until it is approved or rejected. `--prune` removes
   only files of memories known here and no longer approved. `--check`
   writes nothing and exits 14 when the directory differs.
5. **Import only proposes.** Each file is validated as a new memory would be
   (bounds, sources, credential screening) and compared with this workspace:
   identical to the approved version → `unchanged`; to an open proposal →
   `already_proposed`; to a superseded or rejected version → `outdated`; to a
   different memory → `duplicate`; otherwise a proposal (`proposed`, or
   `proposed_change` — a new version of the lineage that leaves the approved
   version in place until a human approves it). Proposals are authored by
   `barnhouse:import`. Recorded file hashes that differ from this workspace's
   index are reported as warnings; the proposal cites the current index.
   Invalid files are reported and do not stop the others (exit code 2).
   Files without front matter (a README) are ignored. Symlinks and files
   over 64 KiB are not read.

## Consequences

- Sharing is a Git workflow the team already has: export, commit, review,
  pull, import, approve.
- Two workspaces that create the same knowledge independently produce two
  lineages; import reports the second as a duplicate rather than merging.
- No new migration: memory records already carried everything the files
  need.
