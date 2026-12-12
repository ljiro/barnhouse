//! The environment switches of the opt-in diagnostics, read once per process
//! and shared by every crate that records them (database lock waits and
//! holds, index-lock waits and holds). Without `BARNHOUSE_DIAG_FILE` nothing
//! is timed, formatted or written.

use std::sync::OnceLock;
use std::time::Duration;

/// Names the file diagnostic records are appended to; setting it turns the
/// diagnostics on (see `barnhouse-observability`).
pub const FILE_ENV: &str = "BARNHOUSE_DIAG_FILE";

/// Waits and holds shorter than this many milliseconds are not recorded.
pub const MIN_MS_ENV: &str = "BARNHOUSE_DIAG_MIN_MS";

const DEFAULT_MIN_MS: u64 = 250;

/// Whether `BARNHOUSE_DIAG_FILE` is set.
pub fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os(FILE_ENV).is_some())
}

/// Waits and holds shorter than this are not recorded: 250 ms, or
/// `BARNHOUSE_DIAG_MIN_MS`.
pub fn slow() -> Duration {
    static SLOW: OnceLock<Duration> = OnceLock::new();
    *SLOW.get_or_init(|| {
        let ms = std::env::var(MIN_MS_ENV)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(DEFAULT_MIN_MS);
        Duration::from_millis(ms)
    })
}

/// The command line after the program name, at most two words (e.g.
/// `hook after-edit`).
pub fn command() -> String {
    std::env::args()
        .skip(1)
        .take(2)
        .collect::<Vec<_>>()
        .join(" ")
}
