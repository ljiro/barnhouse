//! [`ReviewSource`] backed by the GitHub CLI (`gh api`). Read-only: one GET
//! request for the repository's recent pull-request review comments, run
//! without a shell in the repository directory (so `gh` resolves the
//! repository from its remotes) and with prompts disabled. Authentication is
//! the user's own `gh` login; Barnhouse never sees the token.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use barnhouse_domain::ports::{ReviewComment, ReviewError, ReviewSource};
use serde::Deserialize;
use wait_timeout::ChildExt;

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);
/// A page of 100 comments is far below this.
const MAX_OUTPUT_BYTES: u64 = 16 * 1024 * 1024;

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
        let mut child = Command::new(&self.program)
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
                let _ = p.take(MAX_OUTPUT_BYTES + 1).read_to_end(&mut buf);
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
        let status = match child.wait_timeout(self.timeout) {
            Ok(Some(s)) => s,
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(ReviewError::Timeout {
                    command,
                    seconds: self.timeout.as_secs(),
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
        if stdout.len() as u64 > MAX_OUTPUT_BYTES {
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
}
