//! Logging setup. Logs go to **stderr** so stdout stays reserved for command
//! output (including `--json` and, later, the MCP stdio protocol).
//!
//! Policy: never log source contents, credentials, secrets or agent
//! transcripts. Log identifiers, paths, counts and durations instead.

use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::format::FmtSpan;

/// Environment variable that overrides the log filter (same syntax as `RUST_LOG`).
pub const LOG_ENV: &str = "BARNHOUSE_LOG";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verbosity {
    /// Errors only.
    Quiet,
    /// Warnings and errors.
    Normal,
    /// Barnhouse info-level logs.
    Verbose,
    /// Barnhouse debug-level logs.
    Debug,
    /// Everything, including dependencies.
    Trace,
}

impl Verbosity {
    pub fn from_flags(quiet: bool, verbose: u8) -> Self {
        match (quiet, verbose) {
            (true, _) => Verbosity::Quiet,
            (false, 0) => Verbosity::Normal,
            (false, 1) => Verbosity::Verbose,
            (false, 2) => Verbosity::Debug,
            (false, _) => Verbosity::Trace,
        }
    }

    fn default_filter(self) -> &'static str {
        match self {
            Verbosity::Quiet => "error",
            Verbosity::Normal => "warn",
            Verbosity::Verbose => "warn,barnhouse=info",
            Verbosity::Debug => "warn,barnhouse=debug",
            Verbosity::Trace => "trace",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFormat {
    Human,
    Json,
}

/// Install the global subscriber. Safe to call more than once; later calls
/// are ignored (useful in tests).
pub fn init(verbosity: Verbosity, format: LogFormat) {
    let filter = EnvFilter::try_from_env(LOG_ENV)
        .unwrap_or_else(|_| EnvFilter::new(verbosity.default_filter()));
    let builder = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_target(matches!(verbosity, Verbosity::Debug | Verbosity::Trace))
        .with_span_events(FmtSpan::NONE);
    let _ = match format {
        LogFormat::Human => builder.without_time().try_init(),
        LogFormat::Json => builder.json().try_init(),
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verbosity_from_flags() {
        assert_eq!(Verbosity::from_flags(true, 3), Verbosity::Quiet);
        assert_eq!(Verbosity::from_flags(false, 0), Verbosity::Normal);
        assert_eq!(Verbosity::from_flags(false, 1), Verbosity::Verbose);
        assert_eq!(Verbosity::from_flags(false, 2), Verbosity::Debug);
        assert_eq!(Verbosity::from_flags(false, 9), Verbosity::Trace);
    }

    #[test]
    fn init_twice_does_not_panic() {
        init(Verbosity::Quiet, LogFormat::Human);
        init(Verbosity::Debug, LogFormat::Json);
    }
}
