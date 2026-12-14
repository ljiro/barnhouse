//! Markdown rendering of a context packet for agents and humans.

use std::fmt::Write as _;

use barnhouse_domain::context::{ContextItem, ContextPacket, ItemKind};

fn short(id: &str) -> &str {
    &id[id.len().saturating_sub(8)..]
}

fn fence_language(path: &str) -> &'static str {
    match path.rsplit_once('.').map(|(_, e)| e) {
        Some("ts" | "mts" | "cts") => "ts",
        Some("tsx") => "tsx",
        Some("js" | "mjs" | "cjs") => "js",
        Some("jsx") => "jsx",
        Some("json") => "json",
        Some("md") => "markdown",
        Some("py") => "python",
        Some("rs") => "rust",
        Some("go") => "go",
        _ => "",
    }
}

/// What a packet's lines may leave out because the packet says it once.
#[derive(Default)]
struct Ctx {
    /// Every item is from this repository, named once near the top: paths
    /// are written without the `repo:` prefix.
    single_repo: Option<String>,
    /// `` `repo` (freshness) `` as the packet's staleness warning names it:
    /// items with that freshness need no mark of their own.
    warned: Vec<String>,
}

impl Ctx {
    fn of(p: &ContextPacket) -> Self {
        let mut repos = p
            .items
            .iter()
            .filter_map(|i| i.evidence.as_ref())
            .map(|e| e.repository_id.as_str());
        let single_repo = repos
            .next()
            .filter(|first| repos.all(|r| r == *first))
            .map(str::to_owned);
        let warned = p
            .items
            .iter()
            .filter_map(|i| i.evidence.as_ref())
            .filter(|e| e.freshness.as_str() != "fresh")
            .map(|e| format!("`{}` ({})", e.repository_id, e.freshness))
            .filter(|w| p.warnings.iter().any(|x| x.contains(w.as_str())))
            .collect();
        Self {
            single_repo,
            warned,
        }
    }

    /// `repo:` for paths, unless the packet names the repository once.
    fn repo_prefix(&self, repo: &str) -> String {
        if self.single_repo.is_some() {
            String::new()
        } else {
            format!("{repo}:")
        }
    }
}

fn location(item: &ContextItem, ctx: &Ctx) -> String {
    match &item.evidence {
        Some(e) => {
            let r = ctx.repo_prefix(e.repository_id.as_str());
            match (&e.path, e.lines) {
                (Some(p), Some((a, b))) if a == b => format!("{r}{p}:{a}"),
                (Some(p), Some((a, b))) => format!("{r}{p}:{a}-{b}"),
                (Some(p), None) => format!("{r}{p}"),
                (None, _) => e.repository_id.to_string(),
            }
        }
        None => item.key.clone(),
    }
}

/// What the agent should weigh beyond the reasons: only marks that change
/// how far to trust an item (scores stay in the JSON and `explain`).
fn marks(item: &ContextItem, ctx: &Ctx) -> String {
    let mut t = Vec::new();
    if let Some(e) = &item.evidence {
        if e.evidence.as_str() != "observed" {
            t.push(e.evidence.as_str());
        }
        // The packet's warning already says it once per repository.
        if e.freshness.as_str() != "fresh"
            && !ctx
                .warned
                .contains(&format!("`{}` ({})", e.repository_id, e.freshness))
        {
            t.push(e.freshness.as_str());
        }
    }
    if item.mandatory {
        t.push("mandatory");
    }
    if t.is_empty() {
        String::new()
    } else {
        format!(" ({})", t.join(", "))
    }
}

/// `repo:path` of a code item, the key of its file group.
fn file_of(item: &ContextItem, ctx: &Ctx) -> String {
    match &item.evidence {
        Some(e) => match &e.path {
            Some(p) => format!("{}{p}", ctx.repo_prefix(e.repository_id.as_str())),
            None => e.repository_id.to_string(),
        },
        None => item.key.clone(),
    }
}

fn lines_label(item: &ContextItem) -> String {
    match item.evidence.as_ref().and_then(|e| e.lines) {
        Some((a, b)) if a == b => format!("L{a} "),
        Some((a, b)) => format!("L{a}-{b} "),
        None => String::new(),
    }
}

/// Reasons that say how an item relates to the task (imports, citations,
/// seeds, scope, content). Those that only explain its score (which search
/// terms matched, ranking multipliers) stay in the JSON and `explain`.
fn shown_reasons(item: &ContextItem) -> Vec<String> {
    item.reasons
        .iter()
        .filter(|r| {
            !r.starts_with("symbol search: ")
                && !r.starts_with("memory matches: ")
                && !r.starts_with("repository matches fewer task terms")
        })
        .map(|r| match r.find(" (×") {
            Some(at) if r.ends_with(')') => r[..at].to_owned(),
            _ => r.clone(),
        })
        .collect()
}

fn why(item: &ContextItem) -> String {
    why_except(item, &[])
}

/// [`why`] without reasons already given on the file's heading.
fn why_except(item: &ContextItem, given: &[String]) -> String {
    let reasons: Vec<String> = shown_reasons(item)
        .into_iter()
        .filter(|r| !given.contains(r))
        .collect();
    if reasons.is_empty() {
        String::new()
    } else {
        format!(" — {}", compact_reasons(&reasons))
    }
}

/// Reasons with a shared `label: value` prefix merged, in first-seen order:
/// `symbol search: a; symbol search: b` → `symbol search: a, b`.
pub fn compact_reasons(reasons: &[String]) -> String {
    let mut groups: Vec<(&str, Vec<&str>)> = Vec::new();
    for r in reasons {
        match r.split_once(": ") {
            Some((label, value)) => match groups.iter_mut().find(|(l, _)| *l == label) {
                Some((_, values)) => values.push(value),
                None => groups.push((label, vec![value])),
            },
            None => groups.push((r.as_str(), Vec::new())),
        }
    }
    groups
        .into_iter()
        .map(|(label, values)| {
            if values.is_empty() {
                label.to_owned()
            } else {
                format!("{label}: {}", values.join(", "))
            }
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// One item as it appears in the packet: memories with their heading, code
/// as a row under its file's heading (the heading is not part of it), files
/// and signature-only items as list lines. Item costs are estimated on this
/// text, so the budget covers what the agent actually reads.
pub fn render_item(item: &ContextItem) -> String {
    render_item_in(item, &Ctx::default())
}

fn render_item_in(item: &ContextItem, ctx: &Ctx) -> String {
    let mut s = String::new();
    let summary = item
        .evidence
        .as_ref()
        .map(|e| e.summary.as_str())
        .unwrap_or_default();
    if item.outline {
        // One line: where it is and what it is.
        let _ = if summary.is_empty() {
            writeln!(s, "- {}", location(item, ctx))
        } else {
            writeln!(s, "- {} — {summary}", location(item, ctx))
        };
        return s;
    }
    match item.kind {
        ItemKind::Memory => {
            let Some(m) = &item.memory else {
                return s;
            };
            if m.content.is_empty() {
                let _ = writeln!(
                    s,
                    "- {} ({}, {}) `memory:{}`",
                    m.title,
                    m.memory_type,
                    m.verification,
                    short(&m.lineage_id.to_string())
                );
                return s;
            }
            let _ = writeln!(
                s,
                "\n### {} — {} (v{}, {}, {})",
                m.title, m.memory_type, m.version, m.category, m.verification
            );
            let _ = writeln!(
                s,
                "`memory:{}`{}{}",
                short(&m.lineage_id.to_string()),
                marks(item, ctx),
                why(item)
            );
            let _ = writeln!(s, "\n{}", m.content.trim());
        }
        ItemKind::Symbol => s.push_str(&code_row(item, &[], ctx)),
        ItemKind::File => {
            let _ = writeln!(
                s,
                "- {}{}{}",
                location(item, ctx),
                marks(item, ctx),
                why(item)
            );
        }
    }
    s
}

/// A code item as a row under its file's heading, leaving out reasons the
/// heading already gives.
fn code_row(item: &ContextItem, given: &[String], ctx: &Ctx) -> String {
    let mut s = String::new();
    let summary = item
        .evidence
        .as_ref()
        .map(|e| e.summary.as_str())
        .unwrap_or_default();
    // `kind Name — signature`: the signature is the snippet's first line.
    let what = summary.split(" — ").next().unwrap_or(summary);
    let one_line = item
        .snippet
        .as_deref()
        .map(str::trim)
        // Inline code cannot hold a backtick: fence those.
        .filter(|t| !t.is_empty() && !t.contains('\n') && !t.contains('`'));
    match (one_line, &item.snippet) {
        (Some(code), _) => {
            let _ = writeln!(
                s,
                "- {}{what} `{code}`{}{}",
                lines_label(item),
                marks(item, ctx),
                why_except(item, given)
            );
        }
        (None, Some(snippet)) => {
            let lang = item
                .evidence
                .as_ref()
                .and_then(|e| e.path.as_deref())
                .map_or("", fence_language);
            let _ = writeln!(
                s,
                "- {}{what}{}{}\n```{lang}\n{}\n```",
                lines_label(item),
                marks(item, ctx),
                why_except(item, given),
                snippet.trim_end()
            );
        }
        (None, None) => {
            let _ = writeln!(
                s,
                "- {}{summary}{}{}",
                lines_label(item),
                marks(item, ctx),
                why_except(item, given)
            );
        }
    }
    s
}

/// A signature-only item under its file's heading: lines and summary only.
fn outline_row(item: &ContextItem, ctx: &Ctx) -> String {
    let summary = item
        .evidence
        .as_ref()
        .map(|e| e.summary.as_str())
        .unwrap_or_default();
    format!(
        "- {}{summary}{} (signature only)\n",
        lines_label(item),
        marks(item, ctx)
    )
}

/// Longest task text echoed in the packet's title, in characters.
const TITLE_CHARS: usize = 100;

/// The packet's title text: the task, trimmed and cut at [`TITLE_CHARS`]
/// characters (on a character boundary) with `…`. The agent sent the task
/// and has it already.
pub fn title(task: &str) -> String {
    let task = task.trim();
    match task.char_indices().nth(TITLE_CHARS) {
        Some((at, _)) => format!("{}…", task[..at].trim_end()),
        None => task.to_owned(),
    }
}

/// Render a packet. Snippets are included when present. What varies
/// between compiles of the same task on the same index (the packet id and
/// the token count) comes last, so the text before it is stable.
pub fn render_markdown(p: &ContextPacket) -> String {
    let ctx = Ctx::of(p);
    let mut s = String::new();
    let _ = writeln!(s, "# Context: {}", title(&p.request.task));
    let repos = p
        .repositories
        .iter()
        .map(|r| r.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let _ = match &ctx.single_repo {
        // Every item is from one repository: name it once, drop the prefix.
        Some(only) if p.repositories.iter().all(|r| r.as_str() == only) => {
            writeln!(s, "\nRepository: {only}")
        }
        Some(only) => writeln!(s, "\nRepositories: {repos}; paths below are in {only}"),
        None if p.repositories.is_empty() => writeln!(s, "\nRepositories: none"),
        None => writeln!(s, "\nRepositories: {repos}"),
    };

    let (indexed, full): (Vec<&ContextItem>, Vec<&ContextItem>) = p
        .items
        .iter()
        .filter(|i| i.kind == ItemKind::Memory && !i.outline)
        .partition(|i| i.memory.as_ref().is_some_and(|m| m.content.is_empty()));
    if !full.is_empty() || !indexed.is_empty() {
        let _ = writeln!(s, "\n## Engineering memory");
        for item in full {
            s.push_str(&render_item_in(item, &ctx));
        }
        if !indexed.is_empty() {
            let _ = writeln!(s, "\nIndex only; read one with `barnhouse_memory_get`:");
            for item in indexed {
                s.push_str(&render_item_in(item, &ctx));
            }
        }
    }

    // Code grouped by file, files in the order of their best item.
    let mut groups: Vec<(String, Vec<&ContextItem>)> = Vec::new();
    for item in p
        .items
        .iter()
        .filter(|i| i.kind == ItemKind::Symbol && !i.outline)
    {
        let file = file_of(item, &ctx);
        match groups.iter_mut().find(|(f, _)| *f == file) {
            Some((_, items)) => items.push(item),
            None => groups.push((file, vec![item])),
        }
    }
    // Signature-only items of a file that has a heading go under it.
    let mut outlined: Vec<&ContextItem> = Vec::new();
    let mut under: Vec<Vec<&ContextItem>> = vec![Vec::new(); groups.len()];
    for item in p.items.iter().filter(|i| i.outline) {
        let file = file_of(item, &ctx);
        match groups.iter().position(|(f, _)| *f == file) {
            Some(at) if item.evidence.as_ref().is_some_and(|e| e.path.is_some()) => {
                under[at].push(item);
            }
            _ => outlined.push(item),
        }
    }
    if !groups.is_empty() {
        let _ = writeln!(s, "\n## Code");
        for ((file, items), outs) in groups.into_iter().zip(under) {
            // Reasons every item of the file shares go on its heading.
            let shared: Vec<String> = shown_reasons(items[0])
                .into_iter()
                .filter(|r| items.iter().all(|i| shown_reasons(i).contains(r)))
                .collect();
            if shared.is_empty() {
                let _ = writeln!(s, "\n### {file}");
            } else {
                let _ = writeln!(s, "\n### {file} — {}", compact_reasons(&shared));
            }
            for item in items {
                s.push_str(&code_row(item, &shared, &ctx));
            }
            for item in outs {
                s.push_str(&outline_row(item, &ctx));
            }
        }
    }

    let files: Vec<&ContextItem> = p
        .items
        .iter()
        .filter(|i| i.kind == ItemKind::File && !i.outline)
        .collect();
    if !files.is_empty() {
        let _ = writeln!(s, "\n## Related files");
        for item in files {
            s.push_str(&render_item_in(item, &ctx));
        }
    }

    if !outlined.is_empty() {
        let _ = writeln!(
            s,
            "\n## Also relevant (signature only; read the file for more)"
        );
        for item in outlined {
            s.push_str(&render_item_in(item, &ctx));
        }
    }

    if p.excluded_total > 0 {
        // What was cut for space may be worth asking for; duplicates and
        // candidates below the limit are only counted.
        let over: Vec<&str> = p
            .excluded
            .iter()
            .filter(|e| e.reason == "budget")
            .map(|e| {
                let key = e.key.as_str();
                key.strip_prefix("symbol:")
                    .or_else(|| key.strip_prefix("file:"))
                    .unwrap_or(key)
            })
            .collect();
        // The packet id is in the footer; the heading names the tool and
        // stays the same for every compile of the task.
        let _ = writeln!(
            s,
            "\n## Not included ({}) — barnhouse_context_explain lists them",
            p.excluded_total
        );
        if !over.is_empty() {
            let shown = over.iter().take(3).copied().collect::<Vec<_>>().join(", ");
            let more = over.len().saturating_sub(3);
            let _ = writeln!(
                s,
                "- over budget: {shown}{}",
                if more > 0 {
                    format!(" and {more} more")
                } else {
                    String::new()
                }
            );
        }
    }
    if !p.warnings.is_empty() {
        let _ = writeln!(s, "\n## Warnings");
        for w in &p.warnings {
            let _ = writeln!(s, "- {w}");
        }
    }
    let _ = writeln!(
        s,
        "\nPacket `{}` · ~{} of {} tokens",
        short(&p.id.to_string()),
        p.estimated_tokens,
        p.token_budget
    );
    s
}

#[cfg(test)]
mod tests {
    use super::{TITLE_CHARS, compact_reasons, title};

    #[test]
    fn long_titles_are_cut_on_a_character_boundary() {
        assert_eq!(title("  fix the bug \n"), "fix the bug");
        let long = "é".repeat(TITLE_CHARS + 50);
        let t = title(&long);
        assert_eq!(t.chars().count(), TITLE_CHARS + 1);
        assert!(t.ends_with('…'));
        assert_eq!(title(&"a".repeat(TITLE_CHARS)), "a".repeat(TITLE_CHARS));
    }

    #[test]
    fn reasons_sharing_a_label_are_merged() {
        let r: Vec<String> = [
            "symbol search: list",
            "imported by a.ts",
            "symbol search: users",
            "imports b.ts",
            "imports c.ts",
            "seed",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        assert_eq!(
            compact_reasons(&r),
            "symbol search: list, users; imported by a.ts; imports b.ts; imports c.ts; seed"
        );
    }
}
