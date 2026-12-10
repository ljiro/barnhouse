-- Barnhouse migration 0018: a refresh changes the current file list in place.
-- Additive only; no row of `snapshot_files` is touched.
--
-- Until now every snapshot owned a complete file list (`snapshot_files` keyed
-- by the snapshot id), so refreshing one edited file copied every unchanged
-- row and deleted the released snapshot's rows. A file list (a "membership")
-- is now keyed by the id of the snapshot that created it, and several
-- snapshots can share it:
--   * `membership_id`: whose `snapshot_files` rows hold this snapshot's
--     files. A full index run owns its list (`membership_id = id`); a refresh
--     takes over its base's list and changes only the refreshed paths.
--   * `refreshed_from`: the snapshot a refresh started from (NULL for a full
--     run). The base's file list is that of the refresh minus what it added
--     plus what it removed, from `snapshot_changes` (one level: the last
--     refresh of a list).
-- Existing snapshots own their lists, so the backfill touches only
-- `index_snapshots` (a few dozen rows per repository) and nothing is
-- re-indexed.

ALTER TABLE index_snapshots ADD COLUMN membership_id TEXT;
ALTER TABLE index_snapshots ADD COLUMN refreshed_from TEXT;

UPDATE index_snapshots SET membership_id = id;

CREATE INDEX idx_snapshots_membership ON index_snapshots (membership_id);

-- The file list of the current snapshot, so reads reach it from the
-- repository row without going through every snapshot that shares the list
-- (up to SNAPSHOT_HISTORY of them after many refreshes).
ALTER TABLE repositories ADD COLUMN current_membership_id TEXT;

UPDATE repositories SET current_membership_id = current_snapshot_id;

-- What the refresh that produced `snapshot_id` changed in its file list:
-- file versions it added, and those it removed (with the row they had).
-- Removed versions stay in `files` until the next refresh of the list.
CREATE TABLE snapshot_changes (
    snapshot_id TEXT NOT NULL REFERENCES index_snapshots (id) ON DELETE CASCADE,
    file_id     INTEGER NOT NULL REFERENCES files (id),
    op          TEXT NOT NULL CHECK (op IN ('added', 'removed')),
    mtime_ns    INTEGER,
    size_bytes  INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (snapshot_id, file_id)
) STRICT, WITHOUT ROWID;

CREATE INDEX idx_snapshot_changes_file ON snapshot_changes (file_id);
