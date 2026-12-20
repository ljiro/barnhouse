//! Rendering of hook text: no I/O, no store access.

use std::collections::BTreeSet;

use barnhouse_shared::Uid;

use super::{CitedMemory, Dependent, FileContext};

/// Memory text shown per memory.
pub(super) const MEMORY_TEXT_CHARS: usize = 400;

/// Files as `repo:dir/ a, b; repo:other/ c`: the repository and directory
/// are written once per group, groups in order of first appearance.
pub(super) fn grouped_files(paths: &[(String, String)], total: usize) -> String {
    let mut groups: Vec<(String, Vec<&str>)> = Vec::new();
    for (repo, path) in paths {
        let (dir, name) = match path.rsplit_once('/') {
            Some((dir, name)) => (format!("{repo}:{dir}/"), name),
            None => (format!("{repo}:"), path.as_str()),
        };
        match groups.iter_mut().find(|(g, _)| *g == dir) {
            Some((_, names)) => names.push(name),
            None => groups.push((dir, vec![name])),
        }
    }
    let mut s = groups
        .iter()
        .map(|(dir, names)| format!("{dir} {}", names.join(", ")))
        .collect::<Vec<_>>()
        .join("; ");
    if total > paths.len() {
        s.push_str(&format!(" and {} more", total - paths.len()));
    }
    s
}

/// `a, b, c and N more`.
pub(super) fn listing(items: &[String], total: usize) -> String {
    let mut s = items.join(", ");
    if total > items.len() {
        s.push_str(&format!(" and {} more", total - items.len()));
    }
    s
}

pub(super) fn shorten(text: &str, max: usize) -> String {
    let flat = one_line(text);
    let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    barnhouse_shared::text::truncate_chars(&flat, max).into_owned()
}

pub(crate) use barnhouse_shared::text::one_line;

/// [`one_line`], capped at `max` characters.
pub(super) fn note_value(text: &str, max: usize) -> String {
    let flat = one_line(text);
    barnhouse_shared::text::truncate_chars(&flat, max).into_owned()
}

pub(super) fn short_id(id: &Uid) -> String {
    let s = id.to_string();
    s[s.len().saturating_sub(8)..].to_owned()
}

/// Append lines while they fit in `max` characters; say how many did not.
/// Returns the text and the number of lines shown.
pub(super) fn fit(
    header: String,
    lines: Vec<String>,
    max: usize,
    more_hint: &str,
) -> (String, usize) {
    let mut out = header;
    let total = lines.len();
    let mut shown = 0;
    for line in lines {
        // Leave room for the "more" line.
        if out.chars().count() + line.chars().count() + 1 > max.saturating_sub(120) {
            break;
        }
        out.push('\n');
        out.push_str(&line);
        shown += 1;
    }
    if shown < total {
        out.push_str(&format!("\n… {} more ({more_hint})", total - shown));
    }
    (out, shown)
}

pub(super) fn memory_line(m: &CitedMemory) -> String {
    let unverified = if m.verification == "verified" {
        String::new()
    } else {
        format!(", {}", m.verification)
    };
    format!(
        "- {} ({}{unverified}, memory {}): {}",
        one_line(&m.title),
        m.memory_type.replace('_', " "),
        short_id(&m.lineage_id),
        shorten(&m.content, MEMORY_TEXT_CHARS)
    )
}

/// Text telling an agent that changed `files` how what it learned can be
/// recorded. Worded as facts, not commands (Claude Code's hooks guidance:
/// text framed as out-of-band instructions can trip its prompt-injection
/// defences). Barnhouse never summarises the session itself.
pub fn render_session_end(files: &[String]) -> String {
    let shown: Vec<std::borrow::Cow<'_, str>> = files.iter().take(8).map(|f| one_line(f)).collect();
    let more = files.len().saturating_sub(shown.len());
    let mut listing = shown.join(", ");
    if more > 0 {
        listing.push_str(&format!(" and {more} more"));
    }
    format!(
        "Barnhouse: this session changed {listing}. What a teammate or a later session would need from this work can be recorded before the session ends.\n\
         - Progress on an active task is saved with the `barnhouse_task_checkpoint` tool.\n\
         - Lasting decisions, constraints, conventions, known bugs and non-obvious learnings are saved as memories with `barnhouse_memory_propose`, citing the files or symbols they are about. A human reviews every proposal.\n\
         - Memories hold what is not already obvious from the code, and nothing secret. If there is nothing worth keeping, no action is needed."
    )
}

/// Text given before editing `file` (memories only), and how many of the
/// memories fit.
pub fn render_before_edit(file: &str, memories: &[CitedMemory], max: usize) -> (String, usize) {
    let file = one_line(file);
    let verb = if memories.iter().any(|m| m.scoped) {
        "applies to"
    } else {
        "cites"
    };
    fit(
        format!("Barnhouse: approved team knowledge that {verb} {file}:"),
        memories.iter().map(memory_line).collect(),
        max,
        &format!("barnhouse_file_context {file}"),
    )
}

/// Dependents grouped by directory, one line per directory:
/// `- repo:dir/ — imports: a.ts:3, b.ts:9; calls find: c.ts:12 (handle)`.
/// Groups keep the order of their first dependent. Directories of the edited
/// file's own repository drop the `repo:` prefix. A label whose entries are
/// all inferred says so once: `calls find (inferred): …`.
pub(super) fn dependent_groups(
    file_repo: &str,
    file_path: &str,
    deps: &[Dependent],
) -> Vec<String> {
    // A relationship (`imports`, `calls find`) and the places it occurs,
    // each with whether it is inferred.
    type Labelled = (String, Vec<(String, bool)>);
    let mut groups: Vec<(String, Vec<Labelled>)> = Vec::new();
    for d in deps {
        let path = one_line(&d.path);
        let (dir, name) = match path.rsplit_once('/') {
            Some((dir, name)) if d.repository_id == file_repo => (format!("{dir}/"), name),
            Some((dir, name)) => (format!("{}:{dir}/", d.repository_id), name),
            None if d.repository_id == file_repo => ("./".to_owned(), path.as_ref()),
            None => (format!("{}:", d.repository_id), path.as_ref()),
        };
        let target = one_line(&d.target);
        let label = match d.relationship.as_str() {
            "calls" => format!("calls {}", target),
            "imports_removed" => format!("imports removed {}", target),
            "calls_removed" => format!("calls removed {}", target),
            "http" => format!("sends {}", target),
            _ if d.target == file_path => "imports".to_owned(),
            _ => format!("imports {}", target),
        };
        let mut entry = match d.line {
            Some(l) => format!("{name}:{l}"),
            None => name.to_owned(),
        };
        if let Some(c) = &d.caller {
            entry.push_str(&format!(" ({})", one_line(c)));
        }
        let entry = (entry, d.inferred);
        let at = match groups.iter().position(|(g, _)| *g == dir) {
            Some(i) => i,
            None => {
                groups.push((dir, Vec::new()));
                groups.len() - 1
            }
        };
        let labels = &mut groups[at].1;
        match labels.iter_mut().find(|(l, _)| *l == label) {
            Some((_, entries)) => {
                if !entries.contains(&entry) {
                    entries.push(entry);
                }
            }
            None => labels.push((label, vec![entry])),
        }
    }
    groups
        .into_iter()
        .map(|(dir, labels)| {
            let parts: Vec<String> = labels
                .into_iter()
                .map(|(label, entries)| {
                    if entries.iter().all(|(_, inferred)| *inferred) {
                        let names: Vec<&str> = entries.iter().map(|(e, _)| e.as_str()).collect();
                        format!("{label} (inferred): {}", names.join(", "))
                    } else {
                        let names: Vec<String> = entries
                            .into_iter()
                            .map(
                                |(e, inferred)| {
                                    if inferred { format!("{e} inferred") } else { e }
                                },
                            )
                            .collect();
                        format!("{label}: {}", names.join(", "))
                    }
                })
                .collect();
            format!("- {dir} — {}", parts.join("; "))
        })
        .collect()
}

/// Changed symbols named in the after-edit header; the rest are counted.
const HEADER_SYMBOLS: usize = 8;

/// One line in place of the dependents list once a session has had
/// [`FULL_DEPENDENTS_PER_SESSION`] of them.
pub fn render_after_edit_count(file: &str, ctx: &FileContext) -> String {
    let files: BTreeSet<(&str, &str)> = ctx
        .dependents
        .iter()
        .map(|d| (d.repository_id.as_str(), d.path.as_str()))
        .collect();
    let file = one_line(file);
    format!(
        "Barnhouse: {} place(s) in {} file(s) depend on {file} (barnhouse_trace impact lists them).",
        ctx.dependents.len(),
        files.len()
    )
}

/// Text given after editing `file`, and how many dependents it shows.
pub fn render_after_edit(file: &str, ctx: &FileContext, max: usize) -> (String, usize) {
    let file = one_line(file);
    let mut lists: Vec<String> = Vec::new();
    if !ctx.changed_symbols.is_empty() {
        let mut names = ctx
            .changed_symbols
            .iter()
            .take(HEADER_SYMBOLS)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        let rest = ctx.changed_symbols.len().saturating_sub(HEADER_SYMBOLS);
        if rest > 0 {
            names.push_str(&format!(" and {rest} more"));
        }
        lists.push(format!("changed: {}", one_line(&names)));
    }
    if !ctx.removed_symbols.is_empty() {
        let names = listing(
            &ctx.removed_symbols[..ctx.removed_symbols.len().min(HEADER_SYMBOLS)],
            ctx.removed_symbols.len(),
        );
        lists.push(format!("removed: {}", one_line(&names)));
    }
    let lists = if lists.is_empty() {
        String::new()
    } else {
        format!(" ({})", lists.join("; "))
    };
    let (mut text, shown) = fit(
        format!("Barnhouse: dependents of {file}{lists}:"),
        dependent_groups(&ctx.repository_id, &ctx.path, &ctx.dependents),
        max,
        &format!("barnhouse_trace impact {file}"),
    );
    if ctx.truncated && !text.contains("\n… ") {
        text.push_str(&format!(
            "\n… more dependents exist (barnhouse_trace impact {file})"
        ));
    }
    (text, shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn old_shorten(text: &str, max: usize) -> String {
        let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if flat.chars().count() <= max {
            return flat;
        }
        let cut: String = flat.chars().take(max.saturating_sub(1)).collect();
        format!("{cut}…")
    }

    fn old_note_value(text: &str, max: usize) -> String {
        let flat = one_line(text);
        if flat.chars().count() <= max {
            return flat.into_owned();
        }
        let cut: String = flat.chars().take(max.saturating_sub(1)).collect();
        format!("{cut}…")
    }

    #[test]
    fn shorten_flattens_non_whitespace_controls() {
        assert_eq!(shorten("a\x1b[31m b\0c", 300), "a [31m b c");
        assert!(!shorten("x\x1b", 10).contains('\x1b'));
    }

    #[test]
    fn memory_line_has_no_control_characters() {
        let m = CitedMemory {
            id: Uid::new(),
            lineage_id: Uid::new(),
            memory_type: "decision".into(),
            title: "t\x1bt".into(),
            content: "a\x1bb\0c".into(),
            verification: "verified".into(),
            scoped: false,
        };
        let line = memory_line(&m);
        assert!(!line.chars().any(char::is_control), "{line:?}");
        assert!(line.ends_with(": a b c"), "{line:?}");
    }

    #[test]
    fn truncation_matches_the_old_bodies() {
        let inputs = [
            String::new(),
            "  a \n b\t c ".into(),
            "é".repeat(9),
            "é".repeat(10),
            "é".repeat(11),
            "日本 語\n".repeat(20),
        ];
        for i in &inputs {
            for max in [0, 1, 2, 10, 300] {
                assert_eq!(shorten(i, max), old_shorten(i, max), "{i:?} {max}");
                assert_eq!(note_value(i, max), old_note_value(i, max), "{i:?} {max}");
            }
        }
    }
}
