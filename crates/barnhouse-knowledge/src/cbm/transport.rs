//! Invocation of the user's own `codebase-memory-mcp` executable.
//!
//! Every call is a one-shot `codebase-memory-mcp cli --quiet --json <tool>
//! --args-file <file>` process: argument vectors only (no shell), a bounded
//! response, a timeout, and cancellation. Only the read-only tools in
//! [`READ_ONLY_TOOLS`] can be called; the check runs before any process starts.

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use barnhouse_domain::knowledge::{BackendError, BackendResult};
use barnhouse_shared::CancelToken;
use barnhouse_shared::process::{Limits, ProcessError, run_bounded};
use serde_json::Value;

/// Tools the adapter may call. All are read-only queries; indexing,
/// deletion, ADR writes, trace ingestion and agent-config installers are
/// deliberately absent.
pub const READ_ONLY_TOOLS: [&str; 4] = [
    "list_projects",
    "index_status",
    "search_graph",
    "trace_path",
];

/// Largest accepted response (stdout) in bytes.
pub const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
const MAX_STDERR_BYTES: usize = 64 * 1024;
const MAX_MESSAGE_CHARS: usize = 300;

/// Raw access to a codebase-memory-mcp installation.
pub trait CbmTransport {
    /// Output of `codebase-memory-mcp --version`.
    fn version(&self, cancel: &CancelToken) -> BackendResult<String>;
    /// Run `tool` with JSON arguments; returns the raw MCP result envelope.
    fn run_tool(&self, tool: &str, args_json: &str, cancel: &CancelToken) -> BackendResult<String>;
}

/// Calls a read-only tool and returns its payload object.
pub fn call_tool(
    transport: &dyn CbmTransport,
    tool: &str,
    args: &Value,
    cancel: &CancelToken,
) -> BackendResult<Value> {
    if !READ_ONLY_TOOLS.contains(&tool) {
        return Err(BackendError::InvalidRequest(format!(
            "codebase-memory tool `{tool}` is not on the read-only allowlist"
        )));
    }
    if args.get("persistence").is_some() {
        return Err(BackendError::InvalidRequest(
            "`persistence` writes into repositories and is never passed".into(),
        ));
    }
    let raw = transport.run_tool(tool, &args.to_string(), cancel)?;
    parse_envelope(&raw)
}

/// Extract the payload from an MCP tool result envelope
/// (`{"content":[{"type":"text","text":…}],"structuredContent":…,"isError":…}`).
pub fn parse_envelope(raw: &str) -> BackendResult<Value> {
    let envelope: Value = serde_json::from_str(raw.trim())
        .map_err(|e| BackendError::Contract(format!("response is not JSON: {e}")))?;
    let is_error = envelope
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let text = envelope
        .get("content")
        .and_then(Value::as_array)
        .and_then(|c| c.first())
        .and_then(|c| c.get("text"))
        .and_then(Value::as_str);
    let payload = match envelope.get("structuredContent") {
        Some(v) if v.is_object() => v.clone(),
        _ => match text {
            Some(t) => serde_json::from_str(t).unwrap_or_else(|_| Value::String(t.to_owned())),
            None if is_error => Value::Null,
            None => {
                return Err(BackendError::Contract(
                    "result envelope has neither structuredContent nor text content".into(),
                ));
            }
        },
    };
    if is_error {
        let message = payload
            .get("error")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| payload.as_str().map(str::to_owned))
            .or_else(|| text.map(str::to_owned))
            .unwrap_or_else(|| "unspecified tool error".to_owned());
        return Err(BackendError::Backend(bounded_message(&message)));
    }
    if !payload.is_object() {
        return Err(BackendError::Contract(
            "expected a JSON object payload (format=json)".into(),
        ));
    }
    Ok(payload)
}

/// Whether a tool error means the project is not indexed.
pub fn is_not_indexed(error: &BackendError) -> bool {
    matches!(error, BackendError::Backend(m)
        if m.contains("not indexed") || m.contains("project not found"))
}

/// Shorten and screen a message that came from the external process.
pub(crate) fn bounded_message(message: &str) -> String {
    if !barnhouse_shared::secrets::find_secrets(message).is_empty() {
        return "(message withheld: it looks like it contains credentials)".to_owned();
    }
    let line = message.lines().next().unwrap_or_default().trim();
    let mut out: String = line.chars().take(MAX_MESSAGE_CHARS).collect();
    if line.chars().count() > MAX_MESSAGE_CHARS {
        out.push('…');
    }
    out
}

/// The real transport: spawns the configured executable.
#[derive(Debug, Clone)]
pub struct CliTransport {
    /// The resolved program, or why it could not be resolved.
    program: Result<PathBuf, String>,
    timeout: Duration,
}

impl CliTransport {
    /// Resolve `command` (an absolute path, or a bare name on `PATH`).
    pub fn resolve(command: &str, timeout: Duration) -> Result<Self, String> {
        let program = resolve_program(command, std::env::var_os("PATH"))?;
        Ok(Self {
            program: Ok(program),
            timeout,
        })
    }

    /// Like [`CliTransport::resolve`], but a missing executable becomes an
    /// `Unavailable` answer to every call instead of an error now.
    pub fn new(command: &str, timeout: Duration) -> Self {
        Self {
            program: resolve_program(command, std::env::var_os("PATH")),
            timeout,
        }
    }

    pub fn program(&self) -> Option<&Path> {
        self.program.as_deref().ok()
    }

    fn run(
        &self,
        args: &[OsString],
        cancel: &CancelToken,
    ) -> BackendResult<(bool, String, String)> {
        let program = self
            .program
            .as_ref()
            .map_err(|reason| BackendError::Unavailable(reason.clone()))?;
        let mut cmd = Command::new(program);
        cmd.args(args);
        let limits = Limits {
            stdout: Some(MAX_RESPONSE_BYTES),
            stderr: Some(MAX_STDERR_BYTES),
        };
        let is_cancelled = || cancel.is_cancelled();
        let done =
            run_bounded(cmd, limits, self.timeout, Some(&is_cancelled)).map_err(|e| match e {
                ProcessError::Spawn(e) => {
                    BackendError::Unavailable(format!("cannot run {}: {e}", program.display()))
                }
                ProcessError::Wait(e) => {
                    BackendError::Backend(format!("waiting for the process: {e}"))
                }
                ProcessError::Timeout => BackendError::Timeout(self.timeout.as_secs()),
                ProcessError::Cancelled => BackendError::Cancelled,
            })?;
        let (status, out, err) = (done.status.success(), done.stdout, done.stderr);
        if done.stdout_truncated {
            return Err(BackendError::Contract(format!(
                "response exceeds {MAX_RESPONSE_BYTES} bytes"
            )));
        }
        Ok((
            status,
            String::from_utf8_lossy(&out).into_owned(),
            String::from_utf8_lossy(&err).into_owned(),
        ))
    }
}

impl CbmTransport for CliTransport {
    fn version(&self, cancel: &CancelToken) -> BackendResult<String> {
        let (ok, out, err) = self.run(&["--version".into()], cancel)?;
        if !ok {
            return Err(BackendError::Unavailable(format!(
                "`--version` failed: {}",
                bounded_message(&err)
            )));
        }
        Ok(out.trim().to_owned())
    }

    fn run_tool(&self, tool: &str, args_json: &str, cancel: &CancelToken) -> BackendResult<String> {
        let mut file = tempfile::Builder::new()
            .prefix("barnhouse-cbm-")
            .suffix(".json")
            .tempfile()
            .map_err(|e| BackendError::Backend(format!("cannot create an arguments file: {e}")))?;
        file.write_all(args_json.as_bytes())
            .and_then(|()| file.flush())
            .map_err(|e| BackendError::Backend(format!("cannot write the arguments file: {e}")))?;
        let args: Vec<OsString> = vec![
            "cli".into(),
            "--quiet".into(),
            "--json".into(),
            tool.into(),
            "--args-file".into(),
            file.path().as_os_str().to_owned(),
        ];
        let (ok, out, err) = self.run(&args, cancel)?;
        if out.trim().is_empty() {
            let detail = if err.trim().is_empty() {
                format!("`{tool}` returned no output")
            } else {
                bounded_message(&err)
            };
            return Err(if ok {
                BackendError::Contract(detail)
            } else {
                BackendError::Backend(detail)
            });
        }
        Ok(out)
    }
}

/// Resolve an executable: absolute paths are used as given; bare names are
/// searched on `path_var`. Relative paths with separators are refused.
pub fn resolve_program(command: &str, path_var: Option<OsString>) -> Result<PathBuf, String> {
    let command = command.trim();
    if command.is_empty() {
        return Err("no command configured".into());
    }
    let as_path = Path::new(command);
    if as_path.is_absolute() {
        return if is_executable(as_path) {
            Ok(as_path.to_path_buf())
        } else {
            Err(format!("{command} is not an executable file"))
        };
    }
    if command.contains('/') || command.contains('\\') {
        return Err(format!(
            "`{command}` must be an absolute path or a bare name on PATH"
        ));
    }
    path_var
        .as_ref()
        .into_iter()
        .flat_map(std::env::split_paths)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(command))
        .find(|p| is_executable(p))
        .ok_or_else(|| {
            format!("`{command}` was not found on PATH; install it or set knowledge.codebase_memory.command")
        })
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

/// The pre-42Q4 `run` (own reader threads, `try_wait` polling, unbounded
/// `wait` after a kill) against the shared runner, case by case.
#[cfg(all(test, unix))]
mod differential {
    #![allow(clippy::unwrap_used)]

    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;
    use std::process::{Child, Stdio};
    use std::thread;
    use std::time::Instant;

    use super::*;

    const POLL: Duration = Duration::from_millis(10);

    fn reader<R: Read + Send + 'static>(stream: R, limit: usize) -> thread::JoinHandle<Vec<u8>> {
        thread::spawn(move || {
            let mut buf = Vec::new();
            // Read one byte past the limit so oversize output is detectable,
            // then drain the rest so the child never blocks on a full pipe.
            let mut limited = stream.take(limit as u64 + 1);
            let _ = limited.read_to_end(&mut buf);
            let mut rest = limited.into_inner();
            let _ = std::io::copy(&mut rest, &mut std::io::sink());
            buf
        })
    }

    fn wait(child: &mut Child, timeout: Duration, cancel: &CancelToken) -> BackendResult<bool> {
        let deadline = Instant::now() + timeout;
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return Ok(status.success()),
                Ok(None) => {}
                Err(e) => {
                    kill(child);
                    return Err(BackendError::Backend(format!(
                        "waiting for the process: {e}"
                    )));
                }
            }
            if cancel.is_cancelled() {
                kill(child);
                return Err(BackendError::Cancelled);
            }
            if Instant::now() >= deadline {
                kill(child);
                return Err(BackendError::Timeout(timeout.as_secs()));
            }
            thread::sleep(POLL);
        }
    }

    fn kill(child: &mut Child) {
        let _ = child.kill();
        let _ = child.wait();
    }

    fn old_run(
        program: &Path,
        args: &[OsString],
        timeout: Duration,
        cancel: &CancelToken,
    ) -> BackendResult<(bool, String, String)> {
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                BackendError::Unavailable(format!("cannot run {}: {e}", program.display()))
            })?;
        let stdout = child.stdout.take().map(|s| reader(s, MAX_RESPONSE_BYTES));
        let stderr = child.stderr.take().map(|s| reader(s, MAX_STDERR_BYTES));
        let status = wait(&mut child, timeout, cancel)?;
        let out = stdout.and_then(|h| h.join().ok()).unwrap_or_default();
        let err = stderr.and_then(|h| h.join().ok()).unwrap_or_default();
        if out.len() > MAX_RESPONSE_BYTES {
            return Err(BackendError::Contract(format!(
                "response exceeds {MAX_RESPONSE_BYTES} bytes"
            )));
        }
        Ok((
            status,
            String::from_utf8_lossy(&out).into_owned(),
            String::from_utf8_lossy(&err).into_owned(),
        ))
    }

    /// Compact, comparable form of a result. The old reader kept one byte
    /// more than the stderr limit (`take(limit + 1)`); no caller can see it
    /// (`bounded_message` shows one line of at most 300 characters), so stderr
    /// is compared at the limit.
    fn summary(r: BackendResult<(bool, String, String)>) -> String {
        match r {
            Ok((ok, out, err)) => {
                let err: String = err.chars().take(MAX_STDERR_BYTES).collect();
                format!(
                    "ok={ok} out={}:{:x?} err={}:{:x?}",
                    out.len(),
                    &out.as_bytes()[..out.len().min(32)],
                    err.len(),
                    &err.as_bytes()[..err.len().min(32)]
                )
            }
            Err(e) => format!("{e:?}"),
        }
    }

    fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        // Wait out a parallel fork's ETXTBSY.
        for _ in 0..200 {
            match Command::new(&path)
                .arg("--probe")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
            {
                Err(e) if e.raw_os_error() == Some(26) => thread::sleep(Duration::from_millis(10)),
                _ => break,
            }
        }
        path
    }

    #[test]
    fn matches_the_old_runner_case_by_case() {
        let dir = tempfile::tempdir().unwrap();
        let cases: [(&str, &str, u64, bool); 11] = [
            (
                "ok",
                "[ \"$1\" = --probe ] && exit 0; printf 'héllo 日本'",
                10,
                false,
            ),
            ("empty", "[ \"$1\" = --probe ] && exit 0; true", 10, false),
            (
                "fail",
                "[ \"$1\" = --probe ] && exit 0; echo boom >&2; exit 3",
                10,
                false,
            ),
            (
                "signal",
                "[ \"$1\" = --probe ] && exit 0; kill -9 $$",
                10,
                false,
            ),
            (
                "bigerr",
                "[ \"$1\" = --probe ] && exit 0; head -c 300000 /dev/zero >&2; printf x",
                20,
                false,
            ),
            (
                "exact",
                "[ \"$1\" = --probe ] && exit 0; head -c 8388608 /dev/zero | tr '\\0' a",
                30,
                false,
            ),
            (
                "over",
                "[ \"$1\" = --probe ] && exit 0; head -c 8388609 /dev/zero | tr '\\0' a",
                30,
                false,
            ),
            (
                "huge",
                "[ \"$1\" = --probe ] && exit 0; head -c 20000000 /dev/zero | tr '\\0' a",
                30,
                false,
            ),
            (
                "slow",
                "[ \"$1\" = --probe ] && exit 0; exec sleep 5",
                1,
                false,
            ),
            (
                "cancel",
                "[ \"$1\" = --probe ] && exit 0; exec sleep 5",
                20,
                true,
            ),
            (
                "zero",
                "[ \"$1\" = --probe ] && exit 0; exec sleep 5",
                0,
                false,
            ),
        ];
        for (name, body, secs, cancelled) in cases {
            let program = script(dir.path(), name, body);
            let timeout = if name == "slow" {
                Duration::from_millis(300)
            } else if name == "zero" {
                Duration::ZERO
            } else {
                Duration::from_secs(secs)
            };
            let cancel = CancelToken::new();
            if cancelled {
                cancel.cancel();
            }
            let t = CliTransport {
                program: Ok(program.clone()),
                timeout,
            };
            let args: Vec<OsString> = vec!["cli".into()];
            let new = t.run(&args, &cancel);
            let old = old_run(&program, &args, timeout, &cancel);
            assert_eq!(summary(new), summary(old), "{name}");
        }
        let t = CliTransport {
            program: Ok(dir.path().join("missing")),
            timeout: Duration::from_secs(1),
        };
        let old = old_run(
            &dir.path().join("missing"),
            &[],
            Duration::from_secs(1),
            &CancelToken::new(),
        );
        assert_eq!(summary(t.run(&[], &CancelToken::new())), summary(old));
    }
}
