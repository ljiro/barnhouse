use crate::event::Event;
use crate::repository::RepositoryId;
use crate::workspace::WorkspaceId;

use super::store::StoreError;

/// Persistence for engineering memory. Versions are immutable; decisions
/// are applied atomically with their audit events.
pub trait MemoryStore {
    /// Insert a new version (with its sources) and an event in one transaction.
    fn insert_memory(
        &self,
        record: &crate::memory::MemoryRecord,
        event: &Event,
    ) -> Result<(), StoreError>;

    fn get_memory(
        &self,
        id: &barnhouse_shared::Uid,
    ) -> Result<Option<crate::memory::MemoryRecord>, StoreError>;

    /// Version or lineage ids equal to `fragment`, or ending with it (short
    /// ids are the last characters, which are random in UUIDv7; prefixes are
    /// timestamps and not distinctive). Fragments shorter than 6 match nothing.
    fn find_memory_ids(&self, fragment: &str) -> Result<Vec<barnhouse_shared::Uid>, StoreError>;

    /// All versions of a lineage, oldest first.
    fn lineage(
        &self,
        lineage_id: &barnhouse_shared::Uid,
    ) -> Result<Vec<crate::memory::MemoryRecord>, StoreError>;

    /// Approve or reject a proposed version. Approval fails with
    /// [`StoreError::Conflict`] if the lineage's approved version is no longer
    /// the proposal's base; it supersedes the previously approved version and,
    /// if requested, the approved version of another lineage.
    fn decide_memory(
        &self,
        id: &barnhouse_shared::Uid,
        decision: crate::memory::DecisionKind,
        record: &crate::memory::MemoryDecisionRecord,
        event: &Event,
    ) -> Result<crate::memory::MemoryRecord, StoreError>;

    fn search_memories(
        &self,
        workspace_id: &WorkspaceId,
        query: &crate::memory::MemoryQuery,
    ) -> Result<Vec<crate::memory::MemoryRecord>, StoreError>;

    /// [`MemoryStore::search_memories`] with each record's BM25 score
    /// (negative; lower is better; `0.0` when the query has no text).
    fn search_memories_scored(
        &self,
        workspace_id: &WorkspaceId,
        query: &crate::memory::MemoryQuery,
    ) -> Result<Vec<(crate::memory::MemoryRecord, f64)>, StoreError>;

    fn set_memory_verification(
        &self,
        id: &barnhouse_shared::Uid,
        verification: crate::memory::MemoryVerification,
        at: barnhouse_shared::Timestamp,
    ) -> Result<(), StoreError>;

    /// Approved memories with a source citing `path` in `repository`, or
    /// naming one of `symbols` there without a path. Most recently updated first.
    fn memories_citing(
        &self,
        workspace_id: &WorkspaceId,
        repository: &RepositoryId,
        path: &str,
        symbols: &[String],
        limit: u32,
    ) -> Result<Vec<crate::memory::MemoryRecord>, StoreError>;
}
