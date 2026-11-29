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
        AppError::Store {
            message: source.to_string(),
            source,
        }
    }
}

impl AppError {
    pub fn store(context: impl Into<String>, source: StoreError) -> Self {
        AppError::Store {
            message: format!("{}: {source}", context.into()),
            source,
        }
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
            AppError::Store { source, .. } => match source {
                StoreError::Conflict(_) => ErrorKind::AlreadyExists,
                _ => ErrorKind::Storage,
            },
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
