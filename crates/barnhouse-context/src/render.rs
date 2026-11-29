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

/// Render a packet. Snippets are included when present.
pub fn render_markdown(p: &ContextPacket) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "# Context: {}", p.request.task.trim());
    let _ = writeln!(
        s,
        "\nPacket `{}` · ~{} of {} tokens ({}) · repositories: {}",
        short(&p.id.to_string()),
        p.estimated_tokens,
        p.token_budget,
        p.token_estimation,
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

    let memories: Vec<&ContextItem> = p
        .items
        .iter()
        .filter(|i| i.kind == ItemKind::Memory)
        .collect();
    if !memories.is_empty() {
        let _ = writeln!(s, "\n## Engineering memory");
        for item in memories {
            let Some(m) = &item.memory else { continue };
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
                    format!(" · why: {}", item.reasons.join("; "))
                }
            );
            let _ = writeln!(s, "\n{}", m.content.trim());
        }
    }

    let code: Vec<&ContextItem> = p
        .items
        .iter()
        .filter(|i| i.kind == ItemKind::Symbol)
        .collect();
    if !code.is_empty() {
        let _ = writeln!(s, "\n## Code");
        for item in code {
            let summary = item
                .evidence
                .as_ref()
                .map(|e| e.summary.as_str())
                .unwrap_or_default();
            let _ = writeln!(s, "\n### {}. {} — {}", item.rank, location(item), summary);
            let _ = writeln!(s, "{} · why: {}", tags(item), item.reasons.join("; "));
            if let Some(snippet) = &item.snippet {
                let lang = item
                    .evidence
                    .as_ref()
                    .and_then(|e| e.path.as_deref())
                    .map_or("", fence_language);
                let _ = writeln!(s, "\n```{lang}\n{}\n```", snippet.trim_end());
            }
        }
    }

    let files: Vec<&ContextItem> = p
        .items
        .iter()
        .filter(|i| i.kind == ItemKind::File)
        .collect();
    if !files.is_empty() {
        let _ = writeln!(s, "\n## Related files");
        for item in files {
            let _ = writeln!(
                s,
                "- {} — {} ({})",
                location(item),
                item.reasons.join("; "),
                tags(item)
            );
        }
    }

    if p.excluded_total > 0 {
        let _ = writeln!(s, "\n## Not included ({})", p.excluded_total);
        for e in p.excluded.iter().take(5) {
            let _ = writeln!(
                s,
                "- {} — {} (~{} tokens, score {:.2})",
                e.key, e.reason, e.estimated_tokens, e.score
            );
        }
        if p.excluded_total as usize > 5 {
            let _ = writeln!(
                s,
                "- … `barnhouse context explain {}` lists the rest",
                short(&p.id.to_string())
            );
        }
    }
    if !p.warnings.is_empty() {
        let _ = writeln!(s, "\n## Warnings");
        for w in &p.warnings {
            let _ = writeln!(s, "- {w}");
        }
    }
    s
}
