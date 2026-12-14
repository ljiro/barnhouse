//! Markdown rendering of a task recovery brief, bounded in size so it fits
//! agent context limits (e.g. hook-injected context).

use std::fmt::Write as _;

use barnhouse_domain::agent::{RecoveryBrief, RepositoryState};

fn short(id: &str) -> &str {
    &id[id.len().saturating_sub(8)..]
}

/// The `YYYY-MM-DD` start of an RFC 3339 time.
fn date(rfc3339: &str) -> &str {
    rfc3339.get(..10).unwrap_or(rfc3339)
}

fn state(s: &RepositoryState) -> String {
    if let Some(e) = &s.error {
        return format!("unavailable ({e})");
    }
    let c = s.changes;
    let changes = if c.is_clean() {
        "clean".to_owned()
    } else {
        format!(
            "{} staged, {} unstaged, {} untracked",
            c.staged, c.unstaged, c.untracked
        )
    };
    format!(
        "{}@{} ({changes})",
        s.branch.as_deref().unwrap_or("(detached)"),
        s.head_commit
            .as_deref()
            .map_or("-", |h| &h[..h.len().min(12)])
    )
}

/// Render a brief in at most `max_chars` characters; lower-priority sections
/// are cut first and the cut is stated.
pub fn render_recovery(b: &RecoveryBrief, max_chars: usize) -> String {
    let t = &b.task;
    let mut head = String::new();
    let _ = writeln!(head, "# Barnhouse task: {}", t.title);
    let _ = writeln!(
        head,
        "\nTask `{}` · {}{} · repositories: {}",
        short(&t.id.to_string()),
        t.status,
        if b.focused { " · focused" } else { "" },
        if t.repositories.is_empty() {
            "all".to_owned()
        } else {
            t.repositories
                .iter()
                .map(|r| r.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        }
    );
    if let Some(d) = &t.description {
        let _ = writeln!(head, "\n{}", d.trim());
    }
    match &b.latest_checkpoint {
        Some(c) => {
            let _ = writeln!(
                head,
                "\n## Latest checkpoint ({} by {}; {} in total)\n\n{}",
                date(&c.created_at.to_rfc3339()),
                c.created_by,
                b.checkpoint_count,
                c.summary.trim()
            );
            if !c.next_steps.is_empty() {
                let _ = writeln!(head, "\nNext steps:");
                for s in &c.next_steps {
                    let _ = writeln!(head, "- {s}");
                }
            }
        }
        None => {
            let _ = writeln!(head, "\nNo checkpoint yet.");
        }
    }

    let mut repos = String::new();
    if !b.repositories.is_empty() {
        let _ = writeln!(repos, "\n## Repositories now");
        for r in &b.repositories {
            let moved = match &r.at_checkpoint {
                Some(c) if r.head_moved => format!(" — HEAD moved since checkpoint ({})", state(c)),
                _ => String::new(),
            };
            let _ = writeln!(repos, "- {}: {}{moved}", r.repository_id, state(&r.now));
        }
    }

    let mut files = String::new();
    if !b.changed_files.is_empty() {
        let since = if b.latest_checkpoint.is_some() {
            "since the checkpoint"
        } else {
            "for this task"
        };
        let _ = writeln!(files, "\n## Files changed {since}");
        for c in &b.changed_files {
            let _ = writeln!(files, "- {}:{} ({}×)", c.repository_id, c.path, c.count);
        }
        if b.changed_files_truncated {
            let _ = writeln!(files, "- … more not listed");
        }
    }

    let mut memories = String::new();
    if !b.memories.is_empty() {
        let _ = writeln!(memories, "\n## Task memories");
        for m in &b.memories {
            let _ = writeln!(
                memories,
                "- {} ({}, {}) `memory:{}`",
                m.title,
                m.memory_type,
                m.status,
                short(&m.id.to_string())
            );
        }
    }

    let footer = format!(
        "\nRecord progress with barnhouse_task_checkpoint (CLI: `barnhouse task checkpoint`); \
         compile code context with barnhouse_context_compile, task_ref `{}`.\n",
        short(&t.id.to_string())
    );

    let mut out = head;
    let cut = "\n… (brief shortened to fit)\n";
    for section in [repos, files, memories] {
        if out.chars().count() + section.chars().count() + footer.chars().count() + cut.len()
            <= max_chars
        {
            out.push_str(&section);
        } else if !section.is_empty() {
            out.push_str(cut);
            break;
        }
    }
    out.push_str(&footer);
    if out.chars().count() > max_chars {
        out = out
            .chars()
            .take(max_chars.saturating_sub(cut.len()))
            .collect();
        out.push_str(cut);
    }
    out
}

#[cfg(test)]
mod tests {
    use barnhouse_domain::agent::*;
    use barnhouse_domain::memory::Actor;
    use barnhouse_domain::{RepositoryId, WorkingTreeChanges, WorkspaceId};
    use barnhouse_shared::{Timestamp, Uid};

    use super::*;

    fn brief(files: usize) -> RecoveryBrief {
        let now = Timestamp::now();
        let repo = RepositoryId::new("api").unwrap();
        let st = |head: &str| RepositoryState {
            repository_id: repo.clone(),
            branch: Some("main".into()),
            head_commit: Some(head.into()),
            changes: WorkingTreeChanges::default(),
            error: None,
        };
        let task = Task {
            id: Uid::new(),
            workspace_id: WorkspaceId::new("w").unwrap(),
            title: "Add pagination".into(),
            description: Some("Paginate users".into()),
            status: TaskStatus::InProgress,
            outcome: None,
            repositories: vec![repo.clone()],
            created_by: Actor::human("lead"),
            created_at: now,
            updated_at: now,
            completed_at: None,
        };
        RecoveryBrief {
            focused: true,
            latest_checkpoint: Some(Checkpoint {
                id: Uid::new(),
                task_id: task.id,
                session_id: None,
                summary: "Route accepts page".into(),
                next_steps: vec!["Tests".into()],
                repositories: vec![st("aaa")],
                created_by: Actor::human("lead"),
                created_at: now,
            }),
            checkpoint_count: 2,
            changed_files: (0..files)
                .map(|i| FileChange {
                    session_id: Uid::new(),
                    task_id: Some(task.id),
                    repository_id: repo.clone(),
                    path: format!("src/file{i}.ts"),
                    tool: None,
                    count: 1,
                    first_at: now,
                    last_at: now,
                })
                .collect(),
            changed_files_truncated: false,
            repositories: vec![RepositoryDrift {
                repository_id: repo.clone(),
                at_checkpoint: Some(st("aaa")),
                now: st("bbb"),
                head_moved: true,
            }],
            memories: vec![],
            generated_at: now,
            task,
        }
    }

    #[test]
    fn renders_all_sections() {
        let b = brief(2);
        let md = render_recovery(&b, 10_000);
        let id = b.task.id.to_string();
        let tail = &id[id.len() - 8..];
        assert!(md.contains(&format!("task_ref `{tail}`")), "{md}");
        assert!(!md.contains(&id), "the full id is not printed: {md}");
        let day = b.generated_at.to_rfc3339();
        assert!(md.contains(&format!("({} by", &day[..10])), "{md}");
        assert!(!md.contains(&day), "no full timestamp: {md}");
        for want in [
            "# Barnhouse task: Add pagination",
            "focused",
            "Route accepts page",
            "- Tests",
            "HEAD moved",
            "api:src/file1.ts",
            "barnhouse_task_checkpoint",
            "task_ref `",
        ] {
            assert!(md.contains(want), "missing {want}: {md}");
        }
    }

    #[test]
    fn stays_within_the_limit() {
        let b = brief(2_000);
        let md = render_recovery(&b, 2_000);
        assert!(md.chars().count() <= 2_000, "{}", md.chars().count());
        assert!(md.contains("shortened"));
        assert!(md.contains("Route accepts page"));
    }
}
