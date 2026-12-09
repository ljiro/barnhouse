//! Opt-in diagnostics for lock contention (active only with
//! `BARNHOUSE_DIAG_FILE`; see `barnhouse-observability`). Without it nothing
//! is timed, formatted or written.
//!
//! Records are `tracing` events on the `barnhouse::diag` target, which the
//! observability layer appends to the file as one JSON line each.

use std::ops::Deref;
use std::panic::Location;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Waits and holds shorter than this are not recorded: 250 ms, or
/// `BARNHOUSE_DIAG_MIN_MS` (read once per process).
pub(crate) fn slow() -> Duration {
    static SLOW: OnceLock<Duration> = OnceLock::new();
    *SLOW.get_or_init(|| {
        let ms = std::env::var("BARNHOUSE_DIAG_MIN_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(250);
        Duration::from_millis(ms)
    })
}

/// Whether `BARNHOUSE_DIAG_FILE` is set (read once per process).
pub(crate) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("BARNHOUSE_DIAG_FILE").is_some())
}

/// The command line after the program name, at most two words
/// (e.g. `hook after-edit`).
pub(crate) fn command() -> String {
    std::env::args()
        .skip(1)
        .take(2)
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn millis(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

/// Timing of one write transaction, recorded when dropped.
pub(crate) struct Timing {
    pub(crate) site: &'static Location<'static>,
    pub(crate) wait: Duration,
    pub(crate) acquired: Instant,
}

impl Timing {
    pub(crate) fn record_wait(&self) {
        if self.wait >= slow() {
            tracing::debug!(
                target: "barnhouse::diag",
                kind = "tx_wait",
                pid = std::process::id(),
                cmd = %command(),
                op = %self.site,
                wait_ms = millis(self.wait),
                "write transaction waited for the lock"
            );
        }
    }

    pub(crate) fn record_hold(&self) {
        let hold = self.acquired.elapsed();
        if hold >= slow() {
            tracing::debug!(
                target: "barnhouse::diag",
                kind = "tx_hold",
                pid = std::process::id(),
                cmd = %command(),
                op = %self.site,
                wait_ms = millis(self.wait),
                hold_ms = millis(hold),
                "write transaction held the lock"
            );
        }
    }
}

/// A write transaction that records how long it waited and was held when
/// diagnostics are on (the [`Timing`] records on drop, so a commit's own
/// time counts). Derefs to [`rusqlite::Transaction`].
pub(crate) struct WriteTx<'a> {
    tx: rusqlite::Transaction<'a>,
    _timing: Option<Timing>,
}

impl Drop for Timing {
    fn drop(&mut self) {
        self.record_hold();
    }
}

impl<'a> WriteTx<'a> {
    pub(crate) fn new(tx: rusqlite::Transaction<'a>, timing: Option<Timing>) -> Self {
        if let Some(t) = &timing {
            t.record_wait();
        }
        Self {
            tx,
            _timing: timing,
        }
    }

    pub(crate) fn rollback(self) -> rusqlite::Result<()> {
        let Self { tx, _timing } = self;
        tx.rollback()
    }

    pub(crate) fn commit(self) -> rusqlite::Result<()> {
        let Self { tx, _timing } = self;
        tx.commit()
    }
}

impl<'a> Deref for WriteTx<'a> {
    type Target = rusqlite::Transaction<'a>;

    fn deref(&self) -> &Self::Target {
        &self.tx
    }
}

/// A busy/locked error that ended a wait or statement.
pub(crate) fn record_busy(op: &dyn std::fmt::Display, elapsed: Option<Duration>, error: &str) {
    tracing::debug!(
        target: "barnhouse::diag",
        kind = "busy_timeout",
        pid = std::process::id(),
        cmd = %command(),
        op = %op,
        elapsed_ms = elapsed.map(millis),
        error,
        "database busy"
    );
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::sync::{Arc, Mutex};

    use barnhouse_domain::ports::OpenMode;

    use crate::store::SqliteStore;

    use super::*;

    #[derive(Clone, Default)]
    struct Sink(Arc<Mutex<Vec<u8>>>);

    impl Write for Sink {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Sink {
        type Writer = Sink;

        fn make_writer(&'a self) -> Sink {
            self.clone()
        }
    }

    /// Run `f` with the diag target captured; returns the JSON lines.
    fn capture(f: impl FnOnce()) -> Vec<serde_json::Value> {
        let sink = Sink::default();
        let subscriber = tracing_subscriber::fmt()
            .json()
            .with_max_level(tracing::Level::DEBUG)
            .with_writer(sink.clone())
            .finish();
        tracing::subscriber::with_default(subscriber, f);
        let text = String::from_utf8(sink.0.lock().unwrap().clone()).unwrap();
        text.lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    fn store() -> (tempfile::TempDir, SqliteStore) {
        let dir = tempfile::tempdir().unwrap();
        let store =
            SqliteStore::open(&dir.path().join("db.sqlite"), OpenMode::CreateIfMissing).unwrap();
        (dir, store)
    }

    fn hold_long(store: &SqliteStore, diag: bool) {
        let tx = store.write_tx_at(diag, Location::caller()).unwrap();
        std::thread::sleep(slow() + Duration::from_millis(50));
        tx.commit().unwrap();
    }

    #[test]
    fn a_long_hold_is_recorded_only_with_diagnostics_on() {
        let (_dir, store) = store();
        assert!(capture(|| hold_long(&store, false)).is_empty());
        let records = capture(|| hold_long(&store, true));
        assert_eq!(records.len(), 1, "{records:?}");
        let fields = &records[0]["fields"];
        assert_eq!(fields["kind"], "tx_hold");
        assert_eq!(fields["pid"], std::process::id());
        assert!(fields["hold_ms"].as_u64().unwrap() >= 250, "{fields}");
        assert!(
            fields["op"].as_str().unwrap().contains("diag.rs"),
            "{fields}"
        );
    }

    #[test]
    fn a_quick_transaction_records_nothing() {
        let (_dir, store) = store();
        let records = capture(|| {
            store
                .write_tx_at(true, Location::caller())
                .unwrap()
                .commit()
                .unwrap();
        });
        assert!(records.is_empty(), "{records:?}");
    }

    #[test]
    fn a_busy_timeout_and_the_wait_are_recorded() {
        let (dir, holder) = store();
        let waiter =
            SqliteStore::open(&dir.path().join("db.sqlite"), OpenMode::ExistingOnly).unwrap();
        waiter
            .conn
            .busy_timeout(Duration::from_millis(300))
            .unwrap();
        let held = holder.write_tx_at(false, Location::caller()).unwrap();
        let records = capture(|| {
            assert!(waiter.write_tx_at(true, Location::caller()).is_err());
        });
        drop(held);
        assert_eq!(records.len(), 1, "{records:?}");
        let fields = &records[0]["fields"];
        assert_eq!(fields["kind"], "busy_timeout");
        assert!(fields["elapsed_ms"].as_u64().unwrap() >= 250, "{fields}");
    }
}
