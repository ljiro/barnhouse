//! Parser for `git status --porcelain=v2 --branch -z`.

use barnhouse_domain::WorkingTreeChanges;
use barnhouse_domain::ports::GitError;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ParsedStatus {
    pub head_commit: Option<String>,
    pub branch: Option<String>,
    pub detached: bool,
    pub upstream: Option<String>,
    pub ahead: Option<u32>,
    pub behind: Option<u32>,
    pub changes: WorkingTreeChanges,
}

fn invalid(msg: impl Into<String>) -> GitError {
    GitError::InvalidOutput(msg.into())
}

/// Parse NUL-separated porcelain v2 output. Only counts are retained; file
/// names are skipped and never logged.
pub fn parse_status_v2(raw: &[u8]) -> Result<ParsedStatus, GitError> {
    let mut out = ParsedStatus::default();
    let mut records = raw.split(|b| *b == 0).filter(|r| !r.is_empty());
    while let Some(record) = records.next() {
        let text = String::from_utf8_lossy(record);
        if let Some(header) = text.strip_prefix("# ") {
            let (key, value) = header.split_once(' ').unwrap_or((header, ""));
            match key {
                "branch.oid" => {
                    if value != "(initial)" {
                        out.head_commit = Some(value.to_owned());
                    }
                }
                "branch.head" => {
                    if value == "(detached)" {
                        out.detached = true;
                    } else {
                        out.branch = Some(value.to_owned());
                    }
                }
                "branch.upstream" => out.upstream = Some(value.to_owned()),
                "branch.ab" => {
                    let mut parts = value.split(' ');
                    let ahead = parts.next().and_then(|p| p.strip_prefix('+'));
                    let behind = parts.next().and_then(|p| p.strip_prefix('-'));
                    out.ahead = ahead.and_then(|a| a.parse().ok());
                    out.behind = behind.and_then(|b| b.parse().ok());
                    if out.ahead.is_none() || out.behind.is_none() {
                        return Err(invalid(format!("bad branch.ab header `{value}`")));
                    }
                }
                _ => {}
            }
            continue;
        }
        let kind = record[0];
        match kind {
            b'1' | b'2' => {
                let xy = record
                    .get(2..4)
                    .ok_or_else(|| invalid("truncated change record"))?;
                if xy[0] != b'.' {
                    out.changes.staged += 1;
                }
                if xy[1] != b'.' {
                    out.changes.unstaged += 1;
                }
                if kind == b'2' {
                    // Renames/copies carry the original path as an extra record.
                    records.next();
                }
            }
            b'u' => out.changes.conflicted += 1,
            b'?' => out.changes.untracked += 1,
            b'!' => {}
            other => {
                return Err(invalid(format!(
                    "unknown status record type `{}`",
                    other as char
                )));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn z(parts: &[&str]) -> Vec<u8> {
        let mut v = Vec::new();
        for p in parts {
            v.extend_from_slice(p.as_bytes());
            v.push(0);
        }
        v
    }

    #[test]
    fn parses_clean_branch_with_upstream() {
        let raw = z(&[
            "# branch.oid 1111111111111111111111111111111111111111",
            "# branch.head main",
            "# branch.upstream origin/main",
            "# branch.ab +2 -3",
        ]);
        let s = parse_status_v2(&raw).unwrap();
        assert_eq!(
            s.head_commit.as_deref(),
            Some("1111111111111111111111111111111111111111")
        );
        assert_eq!(s.branch.as_deref(), Some("main"));
        assert_eq!(s.upstream.as_deref(), Some("origin/main"));
        assert_eq!((s.ahead, s.behind), (Some(2), Some(3)));
        assert!(s.changes.is_clean());
    }

    #[test]
    fn parses_initial_and_detached() {
        let s = parse_status_v2(&z(&["# branch.oid (initial)", "# branch.head main"])).unwrap();
        assert_eq!(s.head_commit, None);
        let s = parse_status_v2(&z(&["# branch.oid abc", "# branch.head (detached)"])).unwrap();
        assert!(s.detached);
        assert_eq!(s.branch, None);
    }

    #[test]
    fn counts_changes_and_skips_rename_origin() {
        let raw = z(&[
            "# branch.oid abc",
            "# branch.head main",
            "1 M. N... 100644 100644 100644 a b staged.txt",
            "1 .M N... 100644 100644 100644 a b unstaged.txt",
            "1 MM N... 100644 100644 100644 a b both.txt",
            "2 R. N... 100644 100644 100644 a b R100 new name.txt",
            "old name.txt",
            "u UU N... 100644 100644 100644 100644 a b c conflict.txt",
            "? untracked file.txt",
            "! ignored.txt",
        ]);
        let s = parse_status_v2(&raw).unwrap();
        assert_eq!(s.changes.staged, 3);
        assert_eq!(s.changes.unstaged, 2);
        assert_eq!(s.changes.conflicted, 1);
        assert_eq!(s.changes.untracked, 1);
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse_status_v2(&z(&["X what"])).is_err());
        assert!(parse_status_v2(&z(&["# branch.ab nonsense"])).is_err());
        assert!(parse_status_v2(&z(&["1 M"])).is_err());
    }
}
