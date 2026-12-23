//! Stable process exit codes (documented in docs/api/cli.md).

use std::process::ExitCode;

use barnhouse_application::{AppError, ErrorKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Exit {
    Success = 0,
    Internal = 1,
    /// Also used by clap for usage errors.
    InvalidInput = 2,
    InvalidConfig = 3,
    NotAWorkspace = 4,
    AlreadyExists = 5,
    Storage = 6,
    /// `doctor` found failing checks, or `memory audit --strict` found something.
    Unhealthy = 7,
    Io = 8,
    NotFound = 9,
    /// Git is unavailable or a Git command failed.
    Git = 10,
    /// Another Barnhouse process holds a required lock.
    Busy = 11,
    /// At least one repository failed to index.
    IndexIncomplete = 12,
    /// A knowledge backend failed or is unavailable.
    Backend = 13,
    /// `memory export --check` found the directory out of date.
    Drift = 14,
    /// `check --fail-on` found findings at or above the threshold.
    CheckFailed = 15,
    /// A workspace found from the working directory is not owned by the user
    /// or not trusted (`barnhouse workspace trust`).
    Untrusted = 16,
    /// Interrupted by the user (Ctrl-C).
    Cancelled = 130,
}

impl From<Exit> for ExitCode {
    fn from(e: Exit) -> Self {
        ExitCode::from(e as u8)
    }
}

pub fn for_error(err: &AppError) -> Exit {
    match err.kind() {
        ErrorKind::InvalidInput => Exit::InvalidInput,
        ErrorKind::InvalidConfig => Exit::InvalidConfig,
        ErrorKind::NotAWorkspace => Exit::NotAWorkspace,
        ErrorKind::NotFound => Exit::NotFound,
        ErrorKind::Git => Exit::Git,
        ErrorKind::Busy => Exit::Busy,
        ErrorKind::Backend => Exit::Backend,
        ErrorKind::AlreadyExists => Exit::AlreadyExists,
        ErrorKind::Storage => Exit::Storage,
        ErrorKind::Io => Exit::Io,
        ErrorKind::Internal => Exit::Internal,
        ErrorKind::Untrusted => Exit::Untrusted,
    }
}
