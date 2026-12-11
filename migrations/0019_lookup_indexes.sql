-- Barnhouse migration 0019: two lookup indexes. Additive only; no row changes.
--
-- * `resolve_view` finds the newest complete snapshot of a file list
--   (`WHERE membership_id = ? AND status = 'complete' ORDER BY completed_at
--   DESC, rowid DESC LIMIT 1`); the index lets it read that row directly
--   instead of sorting every snapshot that shares the list.
-- * Per-path commit history lookups (`change_frequency`) find the commits that
--   touched a path; the primary key of `history_commit_files` starts with the
--   commit, so without this index each lookup walks all of them.

CREATE INDEX idx_snapshots_membership_completed
    ON index_snapshots (membership_id, completed_at);

CREATE INDEX idx_history_commit_files_path
    ON history_commit_files (path);
