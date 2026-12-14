//! The "when to use Barnhouse" block that `setup --instructions` writes into
//! an agent's rules file (`CLAUDE.md`, `AGENTS.md`, `GEMINI.md`,
//! `.cursor/rules/barnhouse.mdc`).
//!
//! The block sits between two marker lines. Setup adds, replaces or removes
//! only what is between them (and the one blank line it put before them);
//! every other byte of the file is kept. Files with unbalanced or repeated
//! markers are refused.

use std::path::Path;

use crate::error::{AppError, AppResult};

/// First marker line (matched by prefix, so the explanation can change).
pub const BEGIN_PREFIX: &str = "<!-- barnhouse:begin";
const BEGIN: &str = "<!-- barnhouse:begin (written by `barnhouse setup --instructions`; \
`setup --remove` deletes only what is between the markers) -->";
/// Last marker line.
pub const END: &str = "<!-- barnhouse:end -->";

/// Cursor rules need front matter; this one applies the rule to every chat.
pub const CURSOR_FRONT_MATTER: &str = "---\n\
description: When to use Barnhouse's cross-repository code index and approved engineering memory\n\
alwaysApply: true\n\
---\n\n";

/// Result of editing a file's block.
pub(super) struct Edited {
    pub after: String,
    /// The file holds nothing but what setup created: delete it.
    pub delete: bool,
}

fn render_block(body: &str, nl: &str) -> String {
    let mut s = String::new();
    for line in [BEGIN].into_iter().chain(body.lines()).chain([END]) {
        s.push_str(line);
        s.push_str(nl);
    }
    s
}

/// Byte range of the marked block (whole lines, with the end line's
/// terminator), `None` when there are no markers.
pub(super) fn find_block(path: &Path, text: &str) -> AppResult<Option<(usize, usize)>> {
    let mut begin = None;
    let mut end = None;
    let (mut begins, mut ends) = (0, 0);
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed.starts_with(BEGIN_PREFIX) && trimmed.ends_with("-->") {
            begins += 1;
            begin.get_or_insert(offset);
        } else if trimmed == END {
            ends += 1;
            end.get_or_insert(offset + line.len());
        }
        offset += line.len();
    }
    match (begins, ends, begin, end) {
        (0, 0, ..) => Ok(None),
        (1, 1, Some(b), Some(e)) if b < e => Ok(Some((b, e))),
        _ => Err(AppError::InvalidInput(format!(
            "{} has {begins} Barnhouse begin and {ends} end marker line(s) (expected one of each, \
             begin first); fix or delete them by hand",
            path.display()
        ))),
    }
}

/// Add or replace the block (`body = Some`), or remove it (`None`).
/// `front` is written first into a file that is empty or new.
pub(super) fn edit(
    path: &Path,
    before: &str,
    body: Option<&str>,
    front: Option<&str>,
) -> AppResult<Edited> {
    let region = find_block(path, before)?;
    let nl = if before.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let after = match (body, region) {
        (Some(b), Some((s, e))) => {
            format!("{}{}{}", &before[..s], render_block(b, nl), &before[e..])
        }
        (Some(b), None) => {
            let mut s = before.to_owned();
            if s.is_empty() {
                s.push_str(front.unwrap_or(""));
            } else {
                if !s.ends_with('\n') {
                    s.push_str(nl);
                }
                s.push_str(nl);
            }
            s.push_str(&render_block(b, nl));
            s
        }
        (None, Some((s, e))) => {
            let head = &before[..s];
            // The blank line setup put before the block goes with it.
            let head = head
                .strip_suffix("\r\n\r\n")
                .map(|h| &head[..h.len() + 2])
                .or_else(|| head.strip_suffix("\n\n").map(|h| &head[..h.len() + 1]))
                .unwrap_or(head);
            format!("{head}{}", &before[e..])
        }
        (None, None) => before.to_owned(),
    };
    let delete = body.is_none()
        && region.is_some()
        && (after.trim().is_empty() || front.is_some_and(|f| after.trim_end() == f.trim_end()));
    Ok(Edited { after, delete })
}
