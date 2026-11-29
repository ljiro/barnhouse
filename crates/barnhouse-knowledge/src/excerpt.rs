//! Bounded, repository-confined source excerpts read at query time.

use std::path::Path;

use barnhouse_domain::knowledge::{BackendError, BackendResult};

use crate::native::MAX_SNIPPET_FILE_BYTES;

/// A line range of a file as it is in the working tree now.
pub(crate) struct Excerpt {
    pub text: String,
    /// 1-based inclusive range actually returned.
    pub lines: (u32, u32),
    /// The whole file, for content-hash comparison.
    pub bytes: Vec<u8>,
}

/// Read up to `max_lines` of `rel_path` under `root`, starting at the
/// range's first line (the whole file head when `range` is `None`).
/// Paths are resolved through `PathScope`, so `..` and symlink escapes are
/// refused. `Ok(None)` when the file does not exist.
pub(crate) fn read(
    root: &Path,
    rel_path: &str,
    range: Option<(u32, u32)>,
    max_lines: u32,
) -> BackendResult<Option<Excerpt>> {
    let scope = barnhouse_workspace::PathScope::new(root)
        .map_err(|e| BackendError::Backend(e.to_string()))?;
    let abs = scope
        .resolve(rel_path)
        .map_err(|e| BackendError::InvalidRequest(e.to_string()))?;
    let meta = match std::fs::metadata(&abs) {
        Ok(m) if m.is_file() => m,
        _ => return Ok(None),
    };
    if meta.len() > MAX_SNIPPET_FILE_BYTES {
        return Err(BackendError::InvalidRequest(format!(
            "{rel_path} is larger than {MAX_SNIPPET_FILE_BYTES} bytes"
        )));
    }
    let bytes =
        std::fs::read(&abs).map_err(|e| BackendError::Backend(format!("{rel_path}: {e}")))?;
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text.lines().collect();
    let (start, end) = range.unwrap_or((1, u32::try_from(lines.len()).unwrap_or(u32::MAX).max(1)));
    let start = start.max(1);
    let end = end
        .max(start)
        .min(start.saturating_add(max_lines.max(1) - 1));
    let from = (start - 1) as usize;
    let to = (end as usize).min(lines.len());
    let excerpt = lines.get(from..to).unwrap_or_default().join("\n");
    Ok(Some(Excerpt {
        text: excerpt,
        lines: (start, u32::try_from(to).unwrap_or(u32::MAX).max(start)),
        bytes,
    }))
}
