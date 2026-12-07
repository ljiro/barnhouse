-- Barnhouse migration 0017: which indexed files a query must check itself.
-- Additive only. A file is verified (0) when a full index run read it while
-- Git tracked it and reported no change: a later change then shows up in
-- `git status`. All others, including every row written before this
-- migration, are compared with the working tree before each query.

ALTER TABLE snapshot_files ADD COLUMN unverified INTEGER NOT NULL DEFAULT 1
    CHECK (unverified IN (0, 1));

CREATE INDEX idx_snapshot_files_unverified ON snapshot_files (snapshot_id)
    WHERE unverified = 1;
