use crate::index::{
    BaselineFile, IndexCounters, LanguageCoverage, NewSnapshot, SnapshotEntry, SnapshotStatus,
    SnapshotSummary, StoredFile,
};
use crate::repository::RepositoryId;

use super::store::StoreError;

/// Persistence for index snapshots. One writer per repository at a time
/// (callers hold a per-repository lock).
pub trait IndexStore {
    /// Before a repository's first index: if no repository has any indexed
    /// data yet, drop the two read-only lookup indexes of the after-edit hook
    /// (`idx_symbol_calls_callee`, `idx_file_imports_stem`) so the bulk load
    /// does not maintain them, and return `true`; the caller must call
    /// [`end_bulk_load`](Self::end_bulk_load) afterwards, whatever the
    /// outcome. When data exists, only make sure the indexes exist (a run
    /// that died between the two calls is healed here) and return `false`.
    /// The indexes only speed queries up; without them every result is the
    /// same, only slower. Defaults to doing nothing.
    fn begin_bulk_load(&self) -> Result<bool, StoreError> {
        Ok(false)
    }

    /// (Re)create the indexes [`begin_bulk_load`](Self::begin_bulk_load)
    /// dropped. Idempotent.
    fn end_bulk_load(&self) -> Result<(), StoreError> {
        Ok(())
    }

    /// Record a new running snapshot and job. Any other `running` snapshot of
    /// the repository is marked `interrupted` (its process died).
    fn begin_snapshot(&self, snapshot: &NewSnapshot) -> Result<(), StoreError>;

    /// File versions to compare against: the current complete snapshot plus
    /// newer incomplete snapshots (so interrupted work is reused). For each
    /// path the most recently observed version wins.
    fn baseline(&self, repository: &RepositoryId) -> Result<Vec<BaselineFile>, StoreError>;

    /// Queue repository paths for re-indexing. Re-queuing a path supersedes
    /// its earlier entry (new id).
    fn enqueue_refresh(
        &self,
        repository: &RepositoryId,
        paths: &[String],
    ) -> Result<(), StoreError>;

    /// Oldest queued entries of a repository as `(id, path)`.
    fn queued_refresh(
        &self,
        repository: &RepositoryId,
        limit: u32,
    ) -> Result<Vec<(i64, String)>, StoreError>;

    /// Remove queue entries by id (entries re-queued since keep their place).
    fn dequeue_refresh(&self, ids: &[i64]) -> Result<(), StoreError>;

    /// Remove a repository's entries with ids up to `max_id` (a full run
    /// observed every file). Returns the number removed.
    fn dequeue_refresh_through(
        &self,
        repository: &RepositoryId,
        max_id: i64,
    ) -> Result<u64, StoreError>;

    /// Number of queued paths per repository (only repositories with any).
    fn queued_refresh_counts(&self) -> Result<Vec<(RepositoryId, u64)>, StoreError>;

    /// Per repository with queued paths: how many, and when the oldest was
    /// queued (`doctor` reads this to find a refresh backlog).
    fn queued_refresh_oldest(
        &self,
    ) -> Result<Vec<(RepositoryId, u64, barnhouse_shared::Timestamp)>, StoreError>;

    /// The complete snapshot that was current before the current one (its
    /// file versions are retained), if any.
    fn previous_snapshot(
        &self,
        repository: &RepositoryId,
    ) -> Result<Option<SnapshotSummary>, StoreError>;

    /// Files of the repository's current snapshot only, sorted by path.
    fn current_versions(&self, repository: &RepositoryId) -> Result<Vec<BaselineFile>, StoreError>;

    /// The files of [`current_versions`](Self::current_versions) in no
    /// particular order, for callers that only build maps or sets from them
    /// (a snapshot holds one version of a path: checked when it completes).
    /// Defaults to the sorted list.
    fn current_versions_unordered(
        &self,
        repository: &RepositoryId,
    ) -> Result<Vec<BaselineFile>, StoreError> {
        self.current_versions(repository)
    }

    /// [`current_versions`](Self::current_versions) restricted to `paths`,
    /// without reading the rest of the snapshot.
    fn current_versions_of(
        &self,
        repository: &RepositoryId,
        paths: &[String],
    ) -> Result<Vec<BaselineFile>, StoreError>;

    /// Files of the current snapshot that a query must compare with the
    /// working tree: those not written as
    /// [`SnapshotEntry::Verified`], and those at `paths`.
    fn versions_to_check(
        &self,
        repository: &RepositoryId,
        paths: &[String],
    ) -> Result<Vec<BaselineFile>, StoreError>;

    /// Files of any snapshot that still keeps its file list (the current and
    /// previous complete ones), sorted by path.
    fn snapshot_versions(
        &self,
        snapshot: &barnhouse_shared::Uid,
    ) -> Result<Vec<BaselineFile>, StoreError>;

    /// Add files to a running snapshot in one transaction.
    fn write_entries(
        &self,
        snapshot: &NewSnapshot,
        entries: &[SnapshotEntry],
    ) -> Result<(), StoreError>;

    /// Verify consistency, mark the snapshot complete, switch the repository's
    /// current snapshot atomically, and prune data no longer referenced.
    fn complete_snapshot(
        &self,
        snapshot: &NewSnapshot,
        counters: &IndexCounters,
    ) -> Result<SnapshotSummary, StoreError>;

    /// Re-index `paths` of the current snapshot `base`: change its file list
    /// in place and make a new, complete snapshot current, all in one write
    /// transaction (a failure leaves the repository exactly as it was).
    /// Cost is proportional to the paths, not to the repository. The
    /// snapshot's commit must still be `base`'s; only `paths` may differ
    /// from `base`, with `entries` as their new versions (none for a path
    /// that is gone). The list of `base` stays readable through
    /// [`previous_snapshot`](Self::previous_snapshot) until the next refresh.
    fn refresh(
        &self,
        snapshot: &NewSnapshot,
        counters: &IndexCounters,
        base: &barnhouse_shared::Uid,
        paths: &[String],
        entries: &[SnapshotEntry],
    ) -> Result<SnapshotSummary, StoreError>;

    /// As [`refresh`](Self::refresh) for a walk of the whole working tree:
    /// `paths` are those the walk found different from `base` (changed, new,
    /// gone, or now vouched for), `entries` their new versions, and the
    /// snapshot may describe another commit than `base` does (the files were
    /// read from the working tree, as a full run reads them). The snapshot
    /// keeps `base`'s file list, so the cost follows the changes, not the
    /// repository.
    fn refresh_walk(
        &self,
        snapshot: &NewSnapshot,
        counters: &IndexCounters,
        base: &barnhouse_shared::Uid,
        paths: &[String],
        entries: &[SnapshotEntry],
    ) -> Result<SnapshotSummary, StoreError>;

    /// End a snapshot without completing it (`failed` or `cancelled`). The
    /// current snapshot is left untouched.
    fn abandon_snapshot(
        &self,
        snapshot: &NewSnapshot,
        status: SnapshotStatus,
        error: Option<&str>,
        counters: &IndexCounters,
    ) -> Result<(), StoreError>;

    /// The repository's current (last complete) snapshot.
    fn current_snapshot(
        &self,
        repository: &RepositoryId,
    ) -> Result<Option<SnapshotSummary>, StoreError>;

    /// The most recently started snapshot, whatever its status.
    fn latest_snapshot(
        &self,
        repository: &RepositoryId,
    ) -> Result<Option<SnapshotSummary>, StoreError>;

    fn coverage(
        &self,
        snapshot: &barnhouse_shared::Uid,
    ) -> Result<Vec<LanguageCoverage>, StoreError>;

    /// A file in a snapshot with its extraction, if present.
    fn snapshot_file(
        &self,
        snapshot: &barnhouse_shared::Uid,
        path: &str,
    ) -> Result<Option<StoredFile>, StoreError>;

    /// Paths in a snapshot, sorted.
    fn snapshot_paths(&self, snapshot: &barnhouse_shared::Uid) -> Result<Vec<String>, StoreError>;
}
