# ADR 0045: Group files in the compaction note; no hook memory index

- Status: accepted
- Date: 2026-12-09
- Phase: 35d (part)

## Context

Phase 31 left "a compact index in hooks" and 35d added "path prefix written
once". Looking at what hooks print:

- **Before an edit** prints each applicable memory with up to 400
  characters of content. That is the knowledge itself, not an index;
  replacing it with titles would withhold the text the hook exists to give.
- **After an edit** already groups dependents by repository and directory
  (`- repo:dir/ — imports: a.ts:3, b.ts:9`), so a prefix is already written
  once per group.
- **PreCompact** prints references by id: the task, the memories given
  (`"title" [memory id]`), packet ids and the files edited. The memory part
  is already an index. The files part wrote `repo:` and the directory on
  every path.

## Decisions

1. **Files edited are grouped** by repository and directory:
   `backend:src/users/ a.ts, b.ts; web:app/ c.tsx`. Entries keep their
   order of first appearance, the 20-file cap and "and N more" are
   unchanged, paths still pass through `one_line`.
2. **The memory line is reworded** ("Memories given: … (`barnhouse_memory_get`
   by id)"). Ids and titles are unchanged.
3. **No change** to before-edit memory text, after-edit text or packets.
   Packet text is not touched, so output above the footer is as before and
   no config option is needed. Fingerprints are untouched (they do not
   include the note).

## Results

Text only, `ceil(chars / 3.5)` (ADR 0024), from the old and new formats
applied to sample paths (not a measured session):

| Sample | Before | After |
|---|---|---|
| 20 files in 3 directories, 2 repositories | 519 chars, 149 tokens | 201 chars, 58 tokens |
| 3 files in one directory | 90 chars, 26 tokens | 55 chars, 16 tokens |
| Memory line wording | 66 chars | 51 chars |

The saving grows with files per directory and path length; a single edited
file saves nothing (it gains a space). The note is printed once per
compaction, so the total effect per session is tens of tokens. The
after-edit hook and the edit-context benchmark (co-change recall) are not
touched. Effect on agents is unmeasured.

## Not done

A titles-only memory index before edits (would lose memory text) and a
path prefix in packet text (already grouped by file, ADR 0026).
