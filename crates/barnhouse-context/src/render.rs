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

fn location(item: &ContextItem) -> String {
    match &item.evidence {
        Some(e) => match (&e.path, e.lines) {
            (Some(p), Some((a, b))) if a == b => format!("{}:{p}:{a}", e.repository_id),
            (Some(p), Some((a, b))) => format!("{}:{p}:{a}-{b}", e.repository_id),
            (Some(p), None) => format!("{}:{p}", e.repository_id),
            (None, _) => e.repository_id.to_string(),
        },
        None => item.key.clone(),
    }
}

fn tags(item: &ContextItem) -> String {
    let mut t = vec![format!("score {:.2}", item.score.total)];
    if let Some(e) = &item.evidence {
        t.push(e.evidence.as_str().to_owned());
        if e.freshness.as_str() != "fresh" {
            t.push(e.freshness.as_str().to_owned());
        }
    }
    if item.mandatory {
        t.push("mandatory".to_owned());
    }
    t.join(", ")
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

/// One item as it appears in the packet (memories and code under their
/// section heading, files as a list line). Item costs are estimated on this
/// text, so the budget covers what the agent actually reads.
pub fn render_item(item: &ContextItem) -> String {
    let mut s = String::new();
    if item.outline {
        // One line: where it is and what it is.
        let summary = item
            .evidence
            .as_ref()
            .map(|e| e.summary.as_str())
            .filter(|s| !s.is_empty());
        let _ = match summary {
            Some(summary) => writeln!(s, "- {} — {summary}", location(item)),
            None => writeln!(s, "- {}", location(item)),
        };
        return s;
    }
    match item.kind {
        ItemKind::Memory => {
            let Some(m) = &item.memory else {
                return s;
            };
            let _ = writeln!(
                s,
                "\n### {} — {} (v{}, {}, {})",
                m.title, m.memory_type, m.version, m.category, m.verification
            );
            let _ = writeln!(
                s,
                "`memory:{}` · {}{}",
                short(&m.lineage_id.to_string()),
                tags(item),
                if item.reasons.is_empty() {
                    String::new()
                } else {
                    format!(" · why: {}", compact_reasons(&item.reasons))
                }
            );
            let _ = writeln!(s, "\n{}", m.content.trim());
        }
        ItemKind::Symbol => {
            let summary = item
                .evidence
                .as_ref()
                .map(|e| e.summary.as_str())
                .unwrap_or_default();
            let _ = writeln!(s, "\n### {}. {} — {}", item.rank, location(item), summary);
            let _ = writeln!(
                s,
                "{} · why: {}",
                tags(item),
                compact_reasons(&item.reasons)
            );
            if let Some(snippet) = &item.snippet {
                let lang = item
                    .evidence
                    .as_ref()
                    .and_then(|e| e.path.as_deref())
                    .map_or("", fence_language);
                let _ = writeln!(s, "\n```{lang}\n{}\n```", snippet.trim_end());
            }
        }
        ItemKind::File => {
            let _ = writeln!(
                s,
                "- {} — {} ({})",
                location(item),
                compact_reasons(&item.reasons),
                tags(item)
            );
        }
    }
    s
}

/// Render a packet. Snippets are included when present. What varies
/// between compiles of the same task on the same index (the packet id and
/// the token count) comes last, so the text before it is stable.
pub fn render_markdown(p: &ContextPacket) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "# Context: {}", p.request.task.trim());
    let _ = writeln!(
        s,
        "\nRepositories: {}",
        if p.repositories.is_empty() {
            "none".to_owned()
        } else {
            p.repositories
                .iter()
                .map(|r| r.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        }
    );

    for (kind, heading) in [
        (ItemKind::Memory, "Engineering memory"),
        (ItemKind::Symbol, "Code"),
    ] {
        let items: Vec<&ContextItem> = p
            .items
            .iter()
            .filter(|i| i.kind == kind && !i.outline)
            .collect();
        if !items.is_empty() {
            let _ = writeln!(s, "\n## {heading}");
            for item in items {
                s.push_str(&render_item(item));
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
            s.push_str(&render_item(item));
        }
    }

    let outlined: Vec<&ContextItem> = p.items.iter().filter(|i| i.outline).collect();
    if !outlined.is_empty() {
        let _ = writeln!(
            s,
            "\n## Also relevant (signature only; read the file for more)"
        );
        for item in outlined {
            s.push_str(&render_item(item));
        }
    }

    if p.excluded_total > 0 {
        // What was cut for space may be worth asking for; duplicates and
        // candidates below the limit are only counted.
        let over: Vec<&str> = p
            .excluded
            .iter()
            .filter(|e| e.reason == "budget")
            .map(|e| e.key.as_str())
            .collect();
        let _ = writeln!(s, "\n## Not included ({})", p.excluded_total);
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
        // The id is in the footer: keep this line the same for every
        // compile of the task.
        let _ = writeln!(
            s,
            "- `barnhouse context explain` (or `expand`) with the packet id below lists all of them"
        );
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
    use super::compact_reasons;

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
