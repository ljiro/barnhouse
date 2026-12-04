//! Reading recent commits: `git log` arguments and the output parser.
//!
//! Output format (`--name-only -z --encoding=UTF-8` with `LOG_FORMAT`),
//! checked on Git 2.56:
//! every field is NUL-terminated, so the stream is a sequence of tokens:
//!
//! ```text
//! \x1e<sha> \0 <unix secs> \0 <subject> \0 <body> \0 \0 \n<path> \0 <path> \0 ...
//! ```
//!
//! The first four tokens come from the format; Git then ends the header with
//! its own `-z` terminator (an empty token) and prefixes the first path with
//! a newline. Commits without paths have no path tokens. Subjects and bodies
//! cannot contain NUL, so they are read by position and may contain anything
//! else (tabs, newlines, `\x1e`). A path token starting with `\x1e` followed
//! by a valid commit id would be read as the next commit; Git paths named
//! that way are not supported.

use barnhouse_domain::ports::{COMMIT_PATHS_MAX, CommitRecord, GitError};

/// The `git log` format; see the module documentation.
pub const LOG_FORMAT: &str = "--format=%x1e%H%x00%ct%x00%s%x00%b%x00";

/// Arguments after the global `-c` options `run` adds; `revision` must be a
/// full commit id (see [`valid_sha`]).
pub fn log_args(revision: &str, limit: u32) -> Vec<String> {
    [
        "-c",
        "log.showSignature=false",
        "log",
        "--no-merges",
        &format!("--max-count={limit}"),
        "--no-show-signature",
        "--no-notes",
        "--no-color",
        // Re-encode messages to UTF-8 whatever the repository's
        // `i18n.logOutputEncoding` (UTF-16 would put NULs in the stream).
        "--encoding=UTF-8",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
        "--name-only",
        "-z",
        LOG_FORMAT,
        "--end-of-options",
        revision,
        "--",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

const RECORD_START: u8 = 0x1e;

/// A full commit id: 40 (SHA-1) or 64 (SHA-256) lowercase hex characters.
pub(crate) fn valid_sha(s: &[u8]) -> bool {
    (s.len() == 40 || s.len() == 64) && s.iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_header(token: &[u8]) -> bool {
    token.first() == Some(&RECORD_START)
}

/// Parse `git log` output in the [`LOG_FORMAT`] layout.
pub fn parse_log(out: &[u8]) -> Result<Vec<CommitRecord>, GitError> {
    let mut tokens: Vec<&[u8]> = out.split(|b| *b == 0).collect();
    // Output ends with NUL, leaving an empty final piece.
    if tokens.last().is_some_and(|t| t.is_empty()) {
        tokens.pop();
    }
    let mut tokens = tokens.into_iter().peekable();
    let mut commits = Vec::new();
    let bad = |what: &str| GitError::InvalidOutput(format!("git log: {what}"));
    while let Some(header) = tokens.next() {
        let sha = header
            .strip_prefix(&[RECORD_START])
            .ok_or_else(|| bad("expected a commit header"))?;
        if !valid_sha(sha) {
            return Err(bad("invalid commit id"));
        }
        let sha = String::from_utf8_lossy(sha).into_owned();
        let committed_at = tokens
            .next()
            .and_then(|t| std::str::from_utf8(t).ok())
            .and_then(|t| t.parse::<i64>().ok())
            .ok_or_else(|| bad("invalid commit date"))?;
        let subject = tokens.next().ok_or_else(|| bad("missing subject"))?;
        let body = tokens.next().ok_or_else(|| bad("missing body"))?;
        // Git's own header terminator.
        if tokens.peek().is_some_and(|t| t.is_empty()) {
            tokens.next();
        }
        let mut raw_paths = Vec::new();
        while let Some(t) = tokens.next_if(|t| !(is_header(t) && valid_sha(&t[1..]))) {
            let t = if raw_paths.is_empty() {
                t.strip_prefix(b"\n").unwrap_or(t)
            } else {
                t
            };
            if !t.is_empty() {
                raw_paths.push(t);
            }
        }
        let paths = if raw_paths.len() > COMMIT_PATHS_MAX {
            Vec::new()
        } else {
            raw_paths
                .into_iter()
                .filter_map(|p| std::str::from_utf8(p).ok())
                .filter(|p| is_valid_relative_path(p) && !is_secret_path(p))
                .map(str::to_owned)
                .collect()
        };
        commits.push(CommitRecord {
            sha,
            committed_at,
            subject: String::from_utf8_lossy(subject).trim().to_owned(),
            body: String::from_utf8_lossy(body).trim_end().to_owned(),
            paths,
        });
    }
    Ok(commits)
}

/// Same rule as `barnhouse_indexer::is_valid_relative_path` (this crate does
/// not depend on the indexer; `log_tests` checks they agree).
pub(crate) fn is_valid_relative_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.contains('\0')
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

fn is_secret_path(path: &str) -> bool {
    is_secret_file(path.rsplit('/').next().unwrap_or(path))
}

/// Same rule as `barnhouse_indexer::is_secret_file` (this crate does not
/// depend on the indexer; `log_tests` checks they agree).
pub(crate) fn is_secret_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let exact = [
        ".env",
        ".npmrc",
        ".pypirc",
        ".netrc",
        "_netrc",
        ".git-credentials",
        ".htpasswd",
        "credentials",
        "credentials.json",
        "id_rsa",
        "id_dsa",
        "id_ecdsa",
        "id_ed25519",
    ];
    if exact.contains(&lower.as_str()) {
        return true;
    }
    if let Some(rest) = lower.strip_prefix(".env.") {
        return !matches!(
            rest,
            "example" | "sample" | "template" | "dist" | "defaults"
        );
    }
    if lower.starts_with("secrets.") || lower.starts_with("secret.") {
        return true;
    }
    let secret_exts = [
        ".pem",
        ".key",
        ".p12",
        ".pfx",
        ".jks",
        ".keystore",
        ".kdbx",
        ".tfstate",
        ".tfvars",
        ".asc",
        ".gpg",
    ];
    secret_exts.iter().any(|ext| lower.ends_with(ext))
}
