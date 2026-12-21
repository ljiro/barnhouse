use crate::event::Event;
use crate::workspace::WorkspaceId;

use super::store::StoreError;

/// Persistence for compiled context packets (without snippets) and feedback.
pub trait ContextStore {
    /// Store a packet (snippets must already be stripped) and an event.
    fn insert_packet(
        &self,
        packet: &crate::context::ContextPacket,
        event: &Event,
    ) -> Result<(), StoreError>;

    fn get_packet(
        &self,
        id: &barnhouse_shared::Uid,
    ) -> Result<Option<crate::context::ContextPacket>, StoreError>;

    /// Packet ids equal to `fragment` or ending with it (at least 6 characters).
    fn find_packet_ids(&self, fragment: &str) -> Result<Vec<barnhouse_shared::Uid>, StoreError>;

    fn add_feedback(
        &self,
        feedback: &crate::context::ContextFeedback,
        event: &Event,
    ) -> Result<(), StoreError>;

    fn list_feedback(
        &self,
        packet_id: &barnhouse_shared::Uid,
    ) -> Result<Vec<crate::context::ContextFeedback>, StoreError>;

    /// Most recent packets first.
    fn list_packets(
        &self,
        workspace: &WorkspaceId,
        limit: u32,
    ) -> Result<Vec<crate::context::PacketSummary>, StoreError>;

    /// Per memory lineage: deliveries to sessions and `useful`/`irrelevant`
    /// ratings since `since`, from rows already kept. Only lineages with at
    /// least one of either appear, ordered by lineage id. Read-only.
    fn memory_usage(
        &self,
        workspace: &WorkspaceId,
        since: barnhouse_shared::Timestamp,
    ) -> Result<Vec<crate::context::MemoryUsage>, StoreError>;
}
