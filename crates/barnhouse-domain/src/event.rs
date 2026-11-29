//! Append-only audit events.

use std::fmt;

use barnhouse_shared::{Timestamp, Uid};
use serde::{Deserialize, Serialize};

use crate::workspace::WorkspaceId;

/// Kinds of events recorded in the audit log. New variants are added as
/// milestones introduce new state changes; existing names are stable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventType {
    WorkspaceInitialized,
    RepositoryRegistered,
    RepositoryUnregistered,
    MemoryProposed,
    MemoryApproved,
    MemoryRejected,
    ContextCompiled,
    ContextFeedbackRecorded,
}

impl EventType {
    pub fn as_str(&self) -> &'static str {
        match self {
            EventType::WorkspaceInitialized => "workspace_initialized",
            EventType::RepositoryRegistered => "repository_registered",
            EventType::RepositoryUnregistered => "repository_unregistered",
            EventType::MemoryProposed => "memory_proposed",
            EventType::MemoryApproved => "memory_approved",
            EventType::MemoryRejected => "memory_rejected",
            EventType::ContextCompiled => "context_compiled",
            EventType::ContextFeedbackRecorded => "context_feedback_recorded",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "workspace_initialized" => Some(EventType::WorkspaceInitialized),
            "repository_registered" => Some(EventType::RepositoryRegistered),
            "repository_unregistered" => Some(EventType::RepositoryUnregistered),
            "memory_proposed" => Some(EventType::MemoryProposed),
            "memory_approved" => Some(EventType::MemoryApproved),
            "memory_rejected" => Some(EventType::MemoryRejected),
            "context_compiled" => Some(EventType::ContextCompiled),
            "context_feedback_recorded" => Some(EventType::ContextFeedbackRecorded),
            _ => None,
        }
    }
}

impl fmt::Display for EventType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An audit event. Payloads must never contain source contents, credentials or
/// agent transcripts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub id: Uid,
    pub workspace_id: WorkspaceId,
    pub task_id: Option<String>,
    pub event_type: EventType,
    pub payload: serde_json::Value,
    pub created_at: Timestamp,
}

impl Event {
    pub fn new(
        workspace_id: WorkspaceId,
        event_type: EventType,
        payload: serde_json::Value,
    ) -> Self {
        Self {
            id: Uid::new(),
            workspace_id,
            task_id: None,
            event_type,
            payload,
            created_at: Timestamp::now(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_type_string_round_trip() {
        for t in [
            EventType::WorkspaceInitialized,
            EventType::RepositoryRegistered,
            EventType::RepositoryUnregistered,
            EventType::MemoryProposed,
            EventType::MemoryApproved,
            EventType::MemoryRejected,
            EventType::ContextCompiled,
            EventType::ContextFeedbackRecorded,
        ] {
            assert_eq!(EventType::parse(t.as_str()), Some(t));
        }
        assert_eq!(EventType::parse("nope"), None);
    }
}
