//! [`ReviewSource`] backed by the GitHub CLI (`gh api`). Read-only: one GET
//! request for the repository's recent pull-request review comments, run
//! without a shell in the repository directory (so `gh` resolves the
//! repository from its remotes) and with prompts disabled. Authentication is
//! the user's own `gh` login; Barnhouse never sees the token.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use barnhouse_domain::ports::{ReviewComment, ReviewError, ReviewSource};
use barnhouse_shared::process::{Limits, ProcessError, run_bounded};
use serde::Deserialize;

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);
/// A page of 100 comments is far below this.
const MAX_OUTPUT_BYTES: usize = 16 * 1024 * 1024;
const MAX_STDERR_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone)]
pub struct GhCli {
    program: PathBuf,
    timeout: Duration,
}

impl Default for GhCli {
    fn default() -> Self {
        Self::new()
    }
}

impl GhCli {
    pub fn new() -> Self {
        Self::with_program("gh")
    }

    pub fn with_program(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            timeout: DEFAULT_TIMEOUT,
        }
    }
}

#[derive(Deserialize)]
struct ApiUser {
    #[serde(rename = "type", default)]
    kind: Option<String>,
}

#[derive(Deserialize)]
struct ApiComment {
    html_url: String,
    #[serde(default)]
    pull_request_url: Option<String>,
    path: String,
    #[serde(default)]
    line: Option<u32>,
    #[serde(default)]
    start_line: Option<u32>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    user: Option<ApiUser>,
    #[serde(default)]
    in_reply_to_id: Option<u64>,
}

/// Parse a `GET /repos/{owner}/{repo}/pulls/comments` response.
pub fn parse_review_comments(json: &[u8]) -> Result<Vec<ReviewComment>, ReviewError> {
    let items: Vec<ApiComment> =
        serde_json::from_slice(json).map_err(|e| ReviewError::InvalidOutput(e.to_string()))?;
    Ok(items
        .into_iter()
        .map(|c| ReviewComment {
            pull_request: c
                .pull_request_url
                .as_deref()
                .and_then(|u| u.rsplit('/').next())
                .and_then(|n| n.parse().ok()),
            url: c.html_url,
            path: c.path,
            start_line: c.start_line,
            line: c.line,
            body: c.body.unwrap_or_default(),
            from_bot: c
                .user
                .and_then(|u| u.kind)
                .is_some_and(|k| k.eq_ignore_ascii_case("bot")),
            is_reply: c.in_reply_to_id.is_some(),
        })
        .collect())
}

impl ReviewSource for GhCli {
    fn review_comments(&self, root: &Path, limit: u32) -> Result<Vec<ReviewComment>, ReviewError> {
        let per_page = limit.clamp(1, 100).to_string();
        let args = [
            "api",
            "--method",
            "GET",
            "repos/{owner}/{repo}/pulls/comments",
            "-f",
            "sort=created",
            "-f",
            "direction=desc",
            "-F",
        ];
        let page = format!("per_page={per_page}");
        let command = format!("gh {} {page}", args.join(" "));
        let mut cmd = Command::new(&self.program);
        cmd.args(args)
            .arg(&page)
            .current_dir(root)
            .env("GH_PROMPT_DISABLED", "1")
            .env("NO_COLOR", "1")
            .env("GH_NO_UPDATE_NOTIFIER", "1");
        let limits = Limits {
            stdout: Some(MAX_OUTPUT_BYTES),
            stderr: Some(MAX_STDERR_BYTES),
        };
        let done = run_bounded(cmd, limits, self.timeout, None).map_err(|e| match e {
            ProcessError::Spawn(e) if e.kind() == std::io::ErrorKind::NotFound => {
                ReviewError::NotInstalled
            }
            ProcessError::Spawn(e) | ProcessError::Wait(e) => ReviewError::Failed {
                command: command.clone(),
                message: e.to_string(),
            },
            ProcessError::Timeout | ProcessError::Cancelled => ReviewError::Timeout {
                command: command.clone(),
                seconds: self.timeout.as_secs(),
            },
        })?;
        let status = done.status;
        let stdout = done.stdout;
        let stderr = String::from_utf8_lossy(&done.stderr).trim().to_owned();
        if !status.success() {
            return Err(ReviewError::Failed {
                command,
                message: if stderr.is_empty() {
                    format!("exit status {status}")
                } else {
                    stderr
                },
            });
        }
        if done.stdout_truncated {
            return Err(ReviewError::InvalidOutput("response too large".into()));
        }
        let mut comments = parse_review_comments(&stdout)?;
        comments.truncate(limit as usize);
        Ok(comments)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn parses_comments_without_identities() {
        let json = br#"[
          {"id": 1, "html_url": "https://github.com/o/r/pull/7#discussion_r1",
           "pull_request_url": "https://api.github.com/repos/o/r/pulls/7",
           "path": "src/a.ts", "line": 12, "start_line": 10, "body": "Use the pool.",
           "user": {"login": "someone", "type": "User"}},
          {"id": 2, "html_url": "https://github.com/o/r/pull/7#discussion_r2",
           "path": "src/a.ts", "line": null, "body": "ok", "in_reply_to_id": 1,
           "user": {"login": "ci", "type": "Bot"}}
        ]"#;
        let c = parse_review_comments(json).unwrap();
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].pull_request, Some(7));
        assert_eq!((c[0].start_line, c[0].line), (Some(10), Some(12)));
        assert!(!c[0].from_bot && !c[0].is_reply);
        assert!(c[1].from_bot && c[1].is_reply);
        assert!(!format!("{c:?}").contains("someone"));
        assert!(parse_review_comments(b"{}").is_err());
    }

    /// Run `call` again while the fake program is "Text file busy" (ETXTBSY):
    /// a parallel test's `fork` can briefly hold the script's write handle.
    #[cfg(unix)]
    fn when_not_busy<T>(call: impl Fn() -> Result<T, ReviewError>) -> Result<T, ReviewError> {
        for _ in 0..40 {
            match call() {
                Err(e) if e.to_string().contains("Text file busy") => {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                other => return other,
            }
        }
        call()
    }

    #[cfg(unix)]
    #[test]
    fn runs_gh_api_without_a_shell() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("gh");
        // Echo the arguments back inside a valid response.
        std::fs::write(
            &fake,
            "#!/bin/sh\nprintf '[{\"html_url\":\"https://x/1\",\"path\":\"%s\",\"body\":\"b\"}]' \"$4\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let c =
            when_not_busy(|| GhCli::with_program(&fake).review_comments(dir.path(), 5)).unwrap();
        assert_eq!(c[0].path, "repos/{owner}/{repo}/pulls/comments");

        std::fs::write(&fake, "#!/bin/sh\necho 'not logged in' >&2\nexit 4\n").unwrap();
        let err = when_not_busy(|| GhCli::with_program(&fake).review_comments(dir.path(), 5))
            .unwrap_err();
        assert!(err.to_string().contains("not logged in"), "{err}");
        let err = GhCli::with_program(dir.path().join("missing"))
            .review_comments(dir.path(), 5)
            .unwrap_err();
        assert!(matches!(err, ReviewError::NotInstalled));
    }

    /// The pre-42Q4 body of `review_comments` (own thread drains, `take`
    /// without draining the rest, unbounded `wait` after a kill), kept to
    /// show that the shared runner answers identically on every case that
    /// does not overflow a pipe.
    #[cfg(unix)]
    fn old_review_comments(
        program: &Path,
        root: &Path,
        timeout: Duration,
        limit: u32,
    ) -> Result<Vec<ReviewComment>, ReviewError> {
        use std::io::Read as _;
        use std::process::Stdio;
        use wait_timeout::ChildExt as _;
        let per_page = limit.clamp(1, 100).to_string();
        let args = [
            "api",
            "--method",
            "GET",
            "repos/{owner}/{repo}/pulls/comments",
            "-f",
            "sort=created",
            "-f",
            "direction=desc",
            "-F",
        ];
        let page = format!("per_page={per_page}");
        let command = format!("gh {} {page}", args.join(" "));
        let mut child = Command::new(program)
            .args(args)
            .arg(&page)
            .current_dir(root)
            .env("GH_PROMPT_DISABLED", "1")
            .env("NO_COLOR", "1")
            .env("GH_NO_UPDATE_NOTIFIER", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    ReviewError::NotInstalled
                } else {
                    ReviewError::Failed {
                        command: command.clone(),
                        message: e.to_string(),
                    }
                }
            })?;
        let out_pipe = child.stdout.take();
        let err_pipe = child.stderr.take();
        let out_thread = std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(p) = out_pipe {
                let _ = p.take(MAX_OUTPUT_BYTES as u64 + 1).read_to_end(&mut buf);
            }
            buf
        });
        let err_thread = std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(p) = err_pipe {
                let _ = p.take(64 * 1024).read_to_end(&mut buf);
            }
            buf
        });
        let status = match child.wait_timeout(timeout) {
            Ok(Some(s)) => s,
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(ReviewError::Timeout {
                    command,
                    seconds: timeout.as_secs(),
                });
            }
            Err(e) => {
                return Err(ReviewError::Failed {
                    command,
                    message: e.to_string(),
                });
            }
        };
        let stdout = out_thread.join().unwrap_or_default();
        let stderr = String::from_utf8_lossy(&err_thread.join().unwrap_or_default())
            .trim()
            .to_owned();
        if !status.success() {
            return Err(ReviewError::Failed {
                command,
                message: if stderr.is_empty() {
                    format!("exit status {status}")
                } else {
                    stderr
                },
            });
        }
        if stdout.len() as u64 > MAX_OUTPUT_BYTES as u64 {
            return Err(ReviewError::InvalidOutput("response too large".into()));
        }
        let mut comments = parse_review_comments(&stdout)?;
        comments.truncate(limit as usize);
        Ok(comments)
    }

    #[cfg(unix)]
    fn fake(dir: &Path, script: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(format!("gh-{}", script.len()));
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[cfg(unix)]
    #[test]
    fn matches_the_old_body_on_every_non_overflowing_case() {
        let dir = tempfile::tempdir().unwrap();
        let one = r#"printf '[{"html_url":"u","path":"é/ü.rs","body":"日本語"}]'"#;
        let cases = [
            one,
            "printf '[]'",
            "printf ''",
            "printf 'not json'",
            "echo 'not logged in' >&2; exit 4",
            "exit 2",
            "printf '  spaced  \\n' >&2; exit 1",
            "kill -9 $$",
            "exec sleep 30",
        ];
        for script in cases {
            let program = fake(dir.path(), script);
            let timeout = Duration::from_millis(if script.contains("sleep") {
                300
            } else {
                10_000
            });
            let mut gh = GhCli::with_program(&program);
            gh.timeout = timeout;
            let new = when_not_busy(|| gh.review_comments(dir.path(), 5));
            let old = when_not_busy(|| old_review_comments(&program, dir.path(), timeout, 5));
            assert_eq!(format!("{new:?}"), format!("{old:?}"), "{script}");
        }
        let missing = dir.path().join("missing");
        assert_eq!(
            format!(
                "{:?}",
                GhCli::with_program(&missing).review_comments(dir.path(), 5)
            ),
            format!(
                "{:?}",
                old_review_comments(&missing, dir.path(), Duration::from_secs(1), 5)
            ),
        );
    }

    #[cfg(unix)]
    #[test]
    fn output_over_the_cap_is_drained_and_reported_as_too_large() {
        let dir = tempfile::tempdir().unwrap();
        // 16 MiB + 1 on stdout: the reader must keep draining so `head`
        // finishes and the exit status is 0, not a broken pipe.
        let program = fake(dir.path(), "head -c 16777217 /dev/zero");
        let err = when_not_busy(|| GhCli::with_program(&program).review_comments(dir.path(), 5))
            .unwrap_err();
        assert!(
            matches!(err, ReviewError::InvalidOutput(ref m) if m == "response too large"),
            "{err}"
        );
        // Exactly the cap is not "too large": it fails to parse instead.
        let program = fake(dir.path(), "head -c 16777216 /dev/zero; true");
        let err = when_not_busy(|| GhCli::with_program(&program).review_comments(dir.path(), 5))
            .unwrap_err();
        assert!(
            matches!(err, ReviewError::InvalidOutput(ref m) if m != "response too large"),
            "{err}"
        );
        // A noisy stderr (> 64 KiB) no longer blocks or breaks the pipe.
        let program = fake(dir.path(), "head -c 300000 /dev/zero >&2; exit 5");
        let err = when_not_busy(|| GhCli::with_program(&program).review_comments(dir.path(), 5))
            .unwrap_err();
        assert!(matches!(err, ReviewError::Failed { .. }), "{err}");
    }
}
