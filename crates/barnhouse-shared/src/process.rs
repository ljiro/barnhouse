//! One bounded way to run a child process: both pipes drained on worker
//! threads (so a chatty child never blocks on a full pipe, and an oversize
//! answer is cut off without a broken pipe), a timeout, optional
//! cancellation, and a bounded wait after a kill.
//!
//! The caller builds the [`Command`] (program, arguments, environment,
//! working directory); this module sets stdin to null and both output
//! streams to pipes, and never goes through a shell.

use std::io::Read;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use wait_timeout::ChildExt;

/// How long to wait for a killed child to be reaped. A process stuck in
/// uninterruptible I/O can ignore a kill; the caller gets its timeout error
/// anyway and the zombie is left to the system.
pub const REAP_TIMEOUT: Duration = Duration::from_secs(5);

/// How often a cancellable wait looks at the cancellation flag.
const POLL: Duration = Duration::from_millis(10);

/// Most bytes kept from each stream; `None` keeps everything. Bytes beyond
/// the limit are read and discarded so the child never blocks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Limits {
    pub stdout: Option<usize>,
    pub stderr: Option<usize>,
}

/// A child that exited by itself.
#[derive(Debug)]
pub struct Bounded {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// More than the limit was written to stdout; the rest was discarded.
    pub stdout_truncated: bool,
    /// More than the limit was written to stderr; the rest was discarded.
    pub stderr_truncated: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum ProcessError {
    /// The program could not be started (`kind() == NotFound`: not installed).
    #[error("cannot start the process: {0}")]
    Spawn(std::io::Error),
    /// Waiting for the child failed; it was killed.
    #[error("waiting for the process: {0}")]
    Wait(std::io::Error),
    /// The child outlived the timeout; it was killed.
    #[error("the process did not finish in time")]
    Timeout,
    /// `cancel` returned true; the child was killed.
    #[error("the process was cancelled")]
    Cancelled,
}

/// Run `cmd` to completion. On timeout, cancellation or a wait error the
/// child is killed and reaped for at most [`REAP_TIMEOUT`]; its pipe readers
/// are left to finish on their own.
pub fn run_bounded(
    mut cmd: Command,
    limits: Limits,
    timeout: Duration,
    cancel: Option<&dyn Fn() -> bool>,
) -> Result<Bounded, ProcessError> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(ProcessError::Spawn)?;
    let out = child.stdout.take().map(|s| reader(s, limits.stdout));
    let err = child.stderr.take().map(|s| reader(s, limits.stderr));
    let status = wait(&mut child, timeout, cancel)?;
    let (stdout, stdout_truncated) = out.and_then(|h| h.join().ok()).unwrap_or_default();
    let (stderr, stderr_truncated) = err.and_then(|h| h.join().ok()).unwrap_or_default();
    Ok(Bounded {
        status,
        stdout,
        stderr,
        stdout_truncated,
        stderr_truncated,
    })
}

fn reader<R: Read + Send + 'static>(
    mut stream: R,
    limit: Option<usize>,
) -> JoinHandle<(Vec<u8>, bool)> {
    thread::spawn(move || {
        let mut kept = Vec::new();
        let mut truncated = false;
        let mut chunk = [0u8; 16 * 1024];
        loop {
            let n = match stream.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            let room = limit.map_or(n, |l| l.saturating_sub(kept.len()).min(n));
            kept.extend_from_slice(&chunk[..room]);
            truncated |= room < n;
        }
        (kept, truncated)
    })
}

fn wait(
    child: &mut Child,
    timeout: Duration,
    cancel: Option<&dyn Fn() -> bool>,
) -> Result<ExitStatus, ProcessError> {
    let deadline = Instant::now() + timeout;
    loop {
        let slice = match cancel {
            None => timeout,
            Some(_) => POLL.min(deadline.saturating_duration_since(Instant::now())),
        };
        match child.wait_timeout(slice) {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {}
            Err(e) => {
                kill(child);
                return Err(ProcessError::Wait(e));
            }
        }
        if cancel.is_some_and(|c| c()) {
            kill(child);
            return Err(ProcessError::Cancelled);
        }
        if cancel.is_none() || Instant::now() >= deadline {
            kill(child);
            return Err(ProcessError::Timeout);
        }
    }
}

fn kill(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait_timeout(REAP_TIMEOUT);
}

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn sh(script: &str) -> Command {
        let mut c = Command::new("sh");
        c.args(["-c", script]);
        c
    }

    const LIMITS: Limits = Limits {
        stdout: Some(1024),
        stderr: Some(16),
    };

    #[test]
    fn normal_exit_returns_status_and_both_streams() {
        let r = run_bounded(
            sh("printf out; printf err >&2; exit 3"),
            LIMITS,
            Duration::from_secs(10),
            None,
        )
        .unwrap();
        assert_eq!(r.status.code(), Some(3));
        assert_eq!(
            (r.stdout.as_slice(), r.stderr.as_slice()),
            (&b"out"[..], &b"err"[..])
        );
        assert!(!r.stdout_truncated && !r.stderr_truncated);
    }

    #[test]
    fn exact_limit_is_not_truncated_and_one_more_byte_is() {
        let at = run_bounded(
            sh("head -c 1024 /dev/zero"),
            LIMITS,
            Duration::from_secs(10),
            None,
        )
        .unwrap();
        assert_eq!(at.stdout.len(), 1024);
        assert!(!at.stdout_truncated);
        let over = run_bounded(
            sh("head -c 1025 /dev/zero"),
            LIMITS,
            Duration::from_secs(10),
            None,
        )
        .unwrap();
        assert_eq!(over.stdout.len(), 1024);
        assert!(over.stdout_truncated);
    }

    #[test]
    fn oversize_output_is_drained_without_a_broken_pipe() {
        // 8 MiB far exceeds the pipe buffer; `printf` fails (and the script
        // exits non-zero) if the reader closes early.
        let r = run_bounded(
            sh("head -c 8388608 /dev/zero && printf done >&2 && echo ok >&2"),
            LIMITS,
            Duration::from_secs(30),
            None,
        )
        .unwrap();
        assert!(r.status.success());
        assert_eq!(r.stdout.len(), 1024);
        assert!(r.stdout_truncated);
        assert_eq!(r.stderr, b"doneok\n");
        assert!(!r.stderr_truncated);
    }

    #[test]
    fn oversize_stderr_is_truncated_and_drained() {
        let r = run_bounded(
            sh("head -c 1000000 /dev/zero >&2"),
            LIMITS,
            Duration::from_secs(30),
            None,
        )
        .unwrap();
        assert!(r.status.success());
        assert_eq!(r.stderr.len(), 16);
        assert!(r.stderr_truncated);
    }

    #[test]
    fn unbounded_keeps_everything() {
        let r = run_bounded(
            sh("head -c 300000 /dev/zero"),
            Limits::default(),
            Duration::from_secs(30),
            None,
        )
        .unwrap();
        assert_eq!(r.stdout.len(), 300_000);
        assert!(!r.stdout_truncated);
    }

    #[test]
    fn timeout_kills_and_reaps() {
        let started = Instant::now();
        let err = run_bounded(
            sh("exec sleep 30"),
            LIMITS,
            Duration::from_millis(200),
            None,
        )
        .unwrap_err();
        assert!(matches!(err, ProcessError::Timeout), "{err}");
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn timeout_also_applies_to_a_cancellable_wait() {
        let never = || false;
        let err = run_bounded(
            sh("exec sleep 30"),
            LIMITS,
            Duration::from_millis(200),
            Some(&never),
        )
        .unwrap_err();
        assert!(matches!(err, ProcessError::Timeout), "{err}");
    }

    #[test]
    fn cancellation_kills_promptly() {
        let flag = AtomicBool::new(false);
        let started = Instant::now();
        let cancel = || {
            // Cancel once the child has had a moment to start.
            if started.elapsed() > Duration::from_millis(100) {
                flag.store(true, Ordering::SeqCst);
            }
            flag.load(Ordering::SeqCst)
        };
        let err = run_bounded(
            sh("exec sleep 30"),
            LIMITS,
            Duration::from_secs(30),
            Some(&cancel),
        )
        .unwrap_err();
        assert!(matches!(err, ProcessError::Cancelled), "{err}");
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_missing_program_is_a_spawn_error_with_its_kind() {
        let err = run_bounded(
            Command::new("/nonexistent/barnhouse-no-such-program"),
            LIMITS,
            Duration::from_secs(1),
            None,
        )
        .unwrap_err();
        match err {
            ProcessError::Spawn(e) => assert_eq!(e.kind(), std::io::ErrorKind::NotFound),
            other => panic!("{other}"),
        }
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn cmd(script: &str) -> Command {
        let mut c = Command::new("cmd");
        c.args(["/C", script]);
        c
    }

    #[test]
    fn normal_exit_and_oversize_output() {
        let limits = Limits {
            stdout: Some(4),
            stderr: Some(16),
        };
        let r = run_bounded(
            cmd("echo hello world"),
            limits,
            Duration::from_secs(10),
            None,
        )
        .unwrap();
        assert!(r.status.success());
        assert_eq!(r.stdout.len(), 4);
        assert!(r.stdout_truncated);
    }

    #[test]
    fn timeout_kills_and_cancellation_stops() {
        let err = run_bounded(
            cmd("ping -n 30 127.0.0.1 >nul"),
            Limits::default(),
            Duration::from_millis(300),
            None,
        )
        .unwrap_err();
        assert!(matches!(err, ProcessError::Timeout));
        let always = || true;
        let err = run_bounded(
            cmd("ping -n 30 127.0.0.1 >nul"),
            Limits::default(),
            Duration::from_secs(30),
            Some(&always),
        )
        .unwrap_err();
        assert!(matches!(err, ProcessError::Cancelled));
    }
}
