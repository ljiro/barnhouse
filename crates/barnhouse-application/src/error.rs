use barnhouse_config::{ConfigError, Diagnostic};
use barnhouse_domain::ports::{GitError, StoreError};
use barnhouse_workspace::WorkspaceError;
use serde::Serialize;

pub type AppResult<T> = Result<T, AppError>;

/// Stable, machine-readable error categories. Adapters map these to exit
/// codes (CLI) or structured error codes (MCP). Names are part of the
/// public contract; do not rename.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    InvalidInput,
    InvalidConfig,
    NotAWorkspace,
    NotFound,
    AlreadyExists,
    Git,
    /// Another process holds a required lock.
    Busy,
    /// A knowledge backend failed or is unavailable.
    Backend,
    Storage,
    Io,
    Internal,
}

impl ErrorKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ErrorKind::InvalidInput => "invalid_input",
            ErrorKind::InvalidConfig => "invalid_config",
            ErrorKind::NotAWorkspace => "not_a_workspace",
            ErrorKind::NotFound => "not_found",
            ErrorKind::AlreadyExists => "already_exists",
            ErrorKind::Git => "git",
            ErrorKind::Busy => "busy",
            ErrorKind::Backend => "backend",
            ErrorKind::Storage => "storage",
            ErrorKind::Io => "io",
            ErrorKind::Internal => "internal",
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("{0}")]
    InvalidInput(String),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    AlreadyExists(String),
    #[error(transparent)]
    Git(#[from] GitError),
    #[error("{0}")]
    Backend(String),
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error(transparent)]
    Workspace(#[from] WorkspaceError),
    #[error("{message}")]
    Store {
        message: String,
        #[source]
        source: StoreError,
    },
    #[error("{0}")]
    Internal(String),
}

impl From<StoreError> for AppError {
    fn from(source: StoreError) -> Self {
        map_store("", source)
    }
}

/// The one mapping from store errors to application errors. `context` is
/// prefixed to the message when not empty.
fn map_store(context: &str, source: StoreError) -> AppError {
    let with = |m: String| {
        if context.is_empty() {
            m
        } else {
            format!("{context}: {m}")
        }
    };
    match source {
        StoreError::RecordNotFound(what) => AppError::NotFound(with(format!("{what} not found"))),
        StoreError::Conflict(m) => AppError::AlreadyExists(with(m)),
        source => AppError::Store {
            message: with(source.to_string()),
            source,
        },
    }
}

impl AppError {
    /// Map a store error, prefixing `what` (e.g. "loading task") to the message.
    pub fn store_context(what: impl AsRef<str>, source: StoreError) -> Self {
        map_store(what.as_ref(), source)
    }

    pub fn kind(&self) -> ErrorKind {
        match self {
            AppError::InvalidInput(_) => ErrorKind::InvalidInput,
            AppError::NotFound(_) => ErrorKind::NotFound,
            AppError::AlreadyExists(_) => ErrorKind::AlreadyExists,
            AppError::Git(GitError::NotARepository { .. } | GitError::Bare { .. }) => {
                ErrorKind::InvalidInput
            }
            AppError::Git(_) => ErrorKind::Git,
            AppError::Backend(_) => ErrorKind::Backend,
            AppError::Config(ConfigError::Io { .. }) => ErrorKind::Io,
            AppError::Config(_) => ErrorKind::InvalidConfig,
            AppError::Workspace(e) => match e {
                WorkspaceError::NotFound { .. } | WorkspaceError::NotAWorkspace { .. } => {
                    ErrorKind::NotAWorkspace
                }
                WorkspaceError::AlreadyInitialized { .. } => ErrorKind::AlreadyExists,
                WorkspaceError::Locked { .. } | WorkspaceError::ConcurrentModification { .. } => {
                    ErrorKind::Io
                }
                WorkspaceError::IndexInProgress { .. } => ErrorKind::Busy,
                WorkspaceError::NotADirectory { .. }
                | WorkspaceError::NonUtf8 { .. }
                | WorkspaceError::Escape { .. } => ErrorKind::InvalidInput,
                WorkspaceError::Io { .. } => ErrorKind::Io,
            },
            AppError::Store { .. } => ErrorKind::Storage,
            AppError::Internal(_) => ErrorKind::Internal,
        }
    }

    /// Configuration diagnostics, when the error is a validation failure.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        match self {
            AppError::Config(e) => e.diagnostics(),
            _ => &[],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_not_found_maps_to_not_found_with_context() {
        let e = AppError::store_context(
            "task lookup failed",
            StoreError::RecordNotFound("task t1".into()),
        );
        assert_eq!(e.kind(), ErrorKind::NotFound);
        assert_eq!(e.to_string(), "task lookup failed: task t1 not found");
        assert_eq!(
            AppError::from(StoreError::RecordNotFound("memory m".into())).to_string(),
            "memory m not found"
        );
    }

    #[test]
    fn conflict_maps_to_already_exists() {
        let e = AppError::store_context("cannot store", StoreError::Conflict("dup".into()));
        assert_eq!(e.kind(), ErrorKind::AlreadyExists);
        assert_eq!(e.to_string(), "cannot store: dup");
        assert_eq!(
            AppError::from(StoreError::Conflict("dup".into())).kind(),
            ErrorKind::AlreadyExists
        );
    }

    #[test]
    fn other_store_errors_and_missing_database_map_to_storage() {
        for source in [
            StoreError::NotFound { path: "/x".into() },
            StoreError::Backend("boom".into()),
            StoreError::Corrupt("bad".into()),
        ] {
            assert_eq!(
                AppError::store_context("ctx", source).kind(),
                ErrorKind::Storage
            );
        }
        let e = AppError::from(StoreError::NotFound { path: "/x".into() });
        assert_eq!(e.kind(), ErrorKind::Storage);
        assert_eq!(e.to_string(), "database not found at /x");
    }
}
