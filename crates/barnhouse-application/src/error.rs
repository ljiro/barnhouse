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
    /// A workspace found from the working directory that is not owned by the
    /// user or not trusted (ADR 0075).
    #[serde(rename = "untrusted_workspace")]
    Untrusted,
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
            ErrorKind::Untrusted => "untrusted_workspace",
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
        // The message already says what to do; a context such as "(run
        // `barnhouse doctor`)" would contradict it (doctor does not migrate).
        source @ StoreError::SchemaOutdated { .. } => AppError::Store {
            message: source.to_string(),
            source,
        },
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
                WorkspaceError::NotOwned { .. } | WorkspaceError::NotTrusted { .. } => {
                    ErrorKind::Untrusted
                }
            },
            AppError::Store { .. } => ErrorKind::Storage,
            AppError::Internal(_) => ErrorKind::Internal,
        }
    }

    /// A static, single-line suggestion for fixing the error, when one exists.
    /// Never built from the error's text: messages may carry paths or titles,
    /// hints are fixed strings.
    pub fn hint(&self) -> Option<&'static str> {
        // Messages that already say what to do get no hint.
        match self {
            AppError::Git(GitError::NotInstalled)
            | AppError::Config(
                ConfigError::MissingVersion { .. } | ConfigError::UnsupportedVersion { .. },
            ) => return None,
            // `workspace trust` refuses a workspace that is not owned: do not point at it.
            AppError::Workspace(WorkspaceError::NotOwned { .. }) => {
                return Some(
                    "Barnhouse uses a workspace found from the current directory only if its .barnhouse/ and config.toml belong to you and are not writable by others: fix that (`ls -ld`), or pass `--workspace <path>`; an agent must ask the user before using `--workspace`",
                );
            }
            // The message names the command that migrates; the storage hint
            // (`doctor`, `db restore`) would point the wrong way.
            AppError::Store {
                source: StoreError::SchemaOutdated { .. },
                ..
            } => return None,
            _ => {}
        }
        match self.kind() {
            ErrorKind::Busy => Some(
                "another Barnhouse process (an index run, `db maintain` or `db restore`) holds the lock; wait for it to finish (`barnhouse index status` shows a running index)",
            ),
            ErrorKind::Storage => Some(
                "run `barnhouse doctor`; `barnhouse db restore <backup>` rolls back to a backup",
            ),
            ErrorKind::Git => Some(
                "check that `git` is installed and on PATH (`barnhouse doctor` shows the version)",
            ),
            ErrorKind::InvalidConfig => {
                Some("`barnhouse doctor` lists every problem in the configuration")
            }
            ErrorKind::Backend => {
                Some("`barnhouse doctor` checks the configured knowledge backends")
            }
            ErrorKind::Internal => {
                Some("this is a bug: please report it with the output of `barnhouse doctor`")
            }
            ErrorKind::Untrusted => Some(
                "Barnhouse uses a workspace found from the current directory only if you trust it: review its .barnhouse/config.toml, then run `barnhouse workspace trust` (or pass `--workspace <path>`); an agent must ask the user before trusting a workspace",
            ),
            ErrorKind::Io
            | ErrorKind::NotAWorkspace
            | ErrorKind::InvalidInput
            | ErrorKind::NotFound
            | ErrorKind::AlreadyExists => None,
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
    fn hints_are_static_single_line_and_only_where_designed() {
        let with_hint = [
            AppError::Workspace(WorkspaceError::IndexInProgress {
                repository: "r\nsecret".into(),
            }),
            AppError::from(StoreError::Corrupt("/private/path".into())),
            AppError::Git(GitError::Failed {
                command: "git x".into(),
                message: "/private/path".into(),
            }),
            AppError::Config(ConfigError::Syntax {
                path: "/private/path".into(),
                message: "m".into(),
            }),
            AppError::Backend("/private/path".into()),
            AppError::Internal("/private/path".into()),
            AppError::Workspace(WorkspaceError::NotTrusted {
                root: "/private/path".into(),
                note: None,
            }),
            AppError::Workspace(WorkspaceError::NotOwned {
                path: "/private/path".into(),
                reason: "writable by others".into(),
            }),
        ];
        for e in &with_hint {
            let hint = e
                .hint()
                .unwrap_or_else(|| panic!("{:?} has no hint", e.kind()));
            assert!(!hint.contains('\n') && !hint.contains("private") && !hint.contains("secret"));
        }
        for e in [
            AppError::InvalidInput("x".into()),
            AppError::NotFound("x".into()),
            AppError::AlreadyExists("x".into()),
            AppError::Git(GitError::NotInstalled),
            AppError::Config(ConfigError::MissingVersion { path: "/x".into() }),
            AppError::Workspace(WorkspaceError::Locked { path: "/x".into() }),
            AppError::Workspace(WorkspaceError::NotAWorkspace { path: "/x".into() }),
            AppError::from(StoreError::SchemaOutdated {
                found: 15,
                needed: 22,
            }),
        ] {
            assert_eq!(e.hint(), None, "{:?}", e.kind());
        }
    }

    #[test]
    fn untrusted_workspaces_have_their_own_kind_name_and_hint() {
        let e = AppError::Workspace(WorkspaceError::NotTrusted {
            root: "/w".into(),
            note: Some("trust file ignored".into()),
        });
        assert_eq!(e.kind(), ErrorKind::Untrusted);
        assert_eq!(e.kind().as_str(), "untrusted_workspace");
        assert_eq!(
            serde_json::to_value(e.kind()).unwrap(),
            serde_json::json!("untrusted_workspace")
        );
        assert!(e.hint().unwrap().contains("barnhouse workspace trust"));
        assert!(
            e.to_string()
                .contains("not trusted on this computer; trust file ignored")
        );
    }

    #[test]
    fn the_hint_for_a_workspace_that_is_not_owned_does_not_point_at_trust() {
        let owned = AppError::Workspace(WorkspaceError::NotOwned {
            path: "/w/.barnhouse".into(),
            reason: "writable by others".into(),
        });
        let hint = owned.hint().unwrap();
        assert!(
            hint.contains("`ls -ld`") && hint.contains("--workspace"),
            "{hint}"
        );
        assert!(!hint.contains("anyway"), "{hint}");
        assert!(
            hint.ends_with("an agent must ask the user before using `--workspace`"),
            "{hint}"
        );
        assert!(
            owned
                .to_string()
                .ends_with("an agent must ask the user before using `--workspace`")
                && !owned.to_string().contains("anyway"),
            "{owned}"
        );
        assert!(!hint.contains("workspace trust"), "{hint}");
        let untrusted = AppError::Workspace(WorkspaceError::NotTrusted {
            root: "/w".into(),
            note: None,
        });
        assert!(
            untrusted
                .hint()
                .unwrap()
                .ends_with("an agent must ask the user before trusting a workspace")
        );
    }

    #[test]
    fn schema_outdated_drops_the_context_that_would_contradict_its_message() {
        let source = || StoreError::SchemaOutdated {
            found: 15,
            needed: 22,
        };
        let plain = source().to_string();
        let e = AppError::store_context(
            "cannot open workspace database (run `barnhouse doctor`)",
            source(),
        );
        assert_eq!(e.kind(), ErrorKind::Storage);
        assert_eq!(e.to_string(), plain);
        assert!(!e.to_string().contains("doctor"));
        assert_eq!(AppError::from(source()).to_string(), plain);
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
