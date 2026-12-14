//! `barnhouse check` and `barnhouse changes` — argument translation and
//! rendering only.

use std::fmt::Write as _;

use barnhouse_application::changes::{
    Change, ChangeService, ChangesRequest, LocalChangeService, RepositoryChanges,
};
use barnhouse_application::edit_context::Dependent;
use barnhouse_application::{
    AppError, AppResult, CheckReport, CheckRequest, CheckService, CitedState, Finding, FindingKind,
    LocalCheckService, Severity,
};
use barnhouse_database::SqliteStoreProvider;
use barnhouse_domain::RepositoryId;
use barnhouse_domain::ports::FileStatus;
use barnhouse_repositories::GitCli;
use barnhouse_shared::CancelToken;
use barnhouse_workspace::WorkspaceLayout;

use crate::cli::{ChangesArgs, CheckArgs};
use crate::exit::Exit;
use crate::output::Output;

/// Consumers listed per finding in text output.
const SHOWN_CONSUMERS: usize = 5;

pub fn run(
    args: &CheckArgs,
    layout: &WorkspaceLayout,
    git: &GitCli,
    out: &Output,
) -> AppResult<Exit> {
    let fail_on = args
        .fail_on
        .as_deref()
        .map(|s| {
            Severity::parse(s).ok_or_else(|| {
                AppError::InvalidInput(format!("unknown severity `{s}` (use high, medium or low)"))
            })
        })
        .transpose()?;
    let repositories = repository_ids(&args.repos)?;
    let report = LocalCheckService::new(SqliteStoreProvider, git.clone()).check(
        layout,
        &CheckRequest {
            base: args.base.clone(),
            repositories,
            memory_dirs: args.memories.clone(),
            consumers: !args.no_consumers,
        },
        &CancelToken::new(),
    )?;
    if args.markdown && !out.is_json() {
        out.raw(&markdown(&report));
    } else {
        out.success(&report, || text(&report));
    }
    Ok(match fail_on {
        Some(s) if report.at_least(s) > 0 => Exit::CheckFailed,
        _ if report.any_repository_failed() => Exit::Git,
        _ => Exit::Success,
    })
}

fn status(s: FileStatus) -> &'static str {
    match s {
        FileStatus::Added => "added",
        FileStatus::Modified => "modified",
        FileStatus::Deleted => "deleted",
    }
}

fn kind_label(f: &Finding) -> String {
    match &f.memory {
        Some(m) => m.memory_type.as_str().replace('_', " "),
        None => "consumers".into(),
    }
}

fn cited_note(state: CitedState) -> &'static str {
    match state {
        CitedState::Changed => {
            "the cited file changed since the memory recorded it; check it still holds"
        }
        CitedState::Deleted => "the cited file was deleted; the memory may be obsolete",
        CitedState::Unchanged | CitedState::Unknown => "",
    }
}

fn consumer_line(d: &Dependent) -> String {
    let at = match d.line {
        Some(l) => format!("{}:{}:{l}", d.repository_id, d.path),
        None => format!("{}:{}", d.repository_id, d.path),
    };
    let guess = if d.inferred { " (inferred)" } else { "" };
    match d.relationship.as_str() {
        "calls" => format!("{at} calls {}{guess}", d.target),
        "http" => format!("{at} sends {}{guess}", d.target),
        _ => format!("{at} imports {}{guess}", d.target),
    }
}

fn short(id: &barnhouse_shared::Uid) -> String {
    let s = id.to_string();
    s[s.len().saturating_sub(8)..].to_owned()
}

fn header(r: &CheckReport) -> String {
    let mut s = String::new();
    for repo in &r.repositories {
        match (&repo.error, &repo.compared_to) {
            (Some(e), _) => {
                let _ = writeln!(s, "{}: not checked: {e}", repo.repository_id);
            }
            (None, c) => {
                let against = match (&r.base, c) {
                    (Some(b), Some(c)) => format!("{b} (fork point {})", &c[..c.len().min(10)]),
                    (None, Some(c)) => format!("HEAD {}", &c[..c.len().min(10)]),
                    _ => "HEAD".into(),
                };
                let _ = writeln!(
                    s,
                    "{}: {} changed file(s) compared with {against}",
                    repo.repository_id,
                    repo.changed.len()
                );
            }
        }
    }
    s
}

fn totals(r: &CheckReport) -> String {
    format!(
        "{} finding(s): {} high, {} medium, {} low",
        r.findings.len(),
        r.counts.high,
        r.counts.medium,
        r.counts.low
    )
}

fn text(r: &CheckReport) -> String {
    let mut s = header(r);
    for f in &r.findings {
        let _ = writeln!(
            s,
            "\n{:<6}  {}:{} ({})",
            f.severity.as_str(),
            f.repository_id,
            f.path,
            status(f.status)
        );
        match (&f.memory, f.kind) {
            (Some(m), _) => {
                let _ = writeln!(
                    s,
                    "        {} \"{}\" [memory {}{}]",
                    kind_label(f),
                    m.title,
                    short(&m.lineage_id),
                    if m.from == "workspace" {
                        String::new()
                    } else {
                        format!(", {}", m.from)
                    }
                );
                let _ = writeln!(s, "        {}", m.content);
                let note = cited_note(m.cited);
                if !note.is_empty() {
                    let _ = writeln!(s, "        note: {note}");
                }
            }
            (None, FindingKind::Consumers) | (None, FindingKind::Memory) => {
                let _ = writeln!(
                    s,
                    "        used in other repositories ({}{}):",
                    f.consumers.len(),
                    if f.truncated { "+" } else { "" }
                );
                for d in f.consumers.iter().take(SHOWN_CONSUMERS) {
                    let _ = writeln!(s, "          {}", consumer_line(d));
                }
                if f.consumers.len() > SHOWN_CONSUMERS {
                    let _ = writeln!(
                        s,
                        "          … {} more (--json)",
                        f.consumers.len() - SHOWN_CONSUMERS
                    );
                }
            }
        }
    }
    for w in &r.warnings {
        let _ = writeln!(s, "warning: {w}");
    }
    let _ = writeln!(s, "\n{}", totals(r));
    s
}

fn repository_ids(repos: &[String]) -> AppResult<Vec<RepositoryId>> {
    repos
        .iter()
        .map(|r| {
            RepositoryId::new(r)
                .map_err(|e| AppError::InvalidInput(format!("invalid repository `{r}`: {e}")))
        })
        .collect()
}

pub fn changes(
    args: &ChangesArgs,
    layout: &WorkspaceLayout,
    git: &GitCli,
    out: &Output,
) -> AppResult<Exit> {
    let report = LocalChangeService::new(SqliteStoreProvider, git.clone()).changes(
        layout,
        &ChangesRequest {
            repositories: repository_ids(&args.repos)?,
            dependents: args.dependents,
        },
        &CancelToken::new(),
    )?;
    out.success(&report, || changes_text(&report));
    Ok(Exit::Success)
}

fn change_label(c: Change) -> &'static str {
    match c {
        Change::Added => "added",
        Change::Removed => "removed",
        Change::Modified => "modified",
    }
}

fn snapshot_label(s: &barnhouse_domain::index::SnapshotSummary) -> String {
    let at = s.completed_at.unwrap_or(s.started_at);
    let commit = s
        .commit_sha
        .as_deref()
        .map(|c| format!(" {}", &c[..c.len().min(10)]))
        .unwrap_or_default();
    format!("{at}{commit}{}", if s.dirty { " (dirty)" } else { "" })
}

fn changes_text(report: &[RepositoryChanges]) -> String {
    let mut s = String::new();
    for r in report {
        match (&r.from, &r.to) {
            (Some(f), Some(t)) => {
                let _ = writeln!(
                    s,
                    "{}: {} file(s), {} symbol(s) changed since the previous index\n  from {}\n  to   {}",
                    r.repository_id,
                    r.files.len(),
                    r.symbols.len(),
                    snapshot_label(f),
                    snapshot_label(t)
                );
            }
            _ => {
                let _ = writeln!(s, "{}:", r.repository_id);
            }
        }
        for f in &r.files {
            let _ = writeln!(s, "  {:<8}  {}", change_label(f.change), f.path);
            for sym in r.symbols.iter().filter(|x| x.path == f.path) {
                let _ = writeln!(
                    s,
                    "      {:<8}  {} ({})",
                    change_label(sym.change),
                    sym.qualified_name,
                    sym.kind.as_str()
                );
            }
        }
        if !r.dependents.is_empty() {
            let _ = writeln!(s, "  dependents ({}):", r.dependents.len());
            for d in &r.dependents {
                let _ = writeln!(s, "    {}", consumer_line(d));
            }
        }
        for w in &r.warnings {
            let _ = writeln!(s, "  warning: {w}");
        }
        s.push('\n');
    }
    if report.is_empty() {
        s.push_str("no repositories registered\n");
    }
    s
}

fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

fn markdown(r: &CheckReport) -> String {
    let mut s = String::from("## Barnhouse check\n\n");
    for line in header(r).lines() {
        let _ = writeln!(s, "- {}", cell(line));
    }
    let _ = writeln!(s, "\n**{}**\n", totals(r));
    if !r.findings.is_empty() {
        s.push_str("| Severity | File | What | Details |\n|---|---|---|---|\n");
        for f in &r.findings {
            let (what, details) = match &f.memory {
                Some(m) => {
                    let note = cited_note(m.cited);
                    (
                        format!("{}: {}", kind_label(f), m.title),
                        if note.is_empty() {
                            m.content.clone()
                        } else {
                            format!("{} — _{note}_", m.content)
                        },
                    )
                }
                None => (
                    format!(
                        "used by {} place(s) in other repositories",
                        f.consumers.len()
                    ),
                    f.consumers
                        .iter()
                        .take(SHOWN_CONSUMERS)
                        .map(consumer_line)
                        .collect::<Vec<_>>()
                        .join("; "),
                ),
            };
            let _ = writeln!(
                s,
                "| {} | `{}:{}` ({}) | {} | {} |",
                f.severity.as_str(),
                f.repository_id,
                f.path,
                status(f.status),
                cell(&what),
                cell(&details)
            );
        }
    }
    for w in &r.warnings {
        let _ = writeln!(s, "\n> warning: {}", cell(w));
    }
    s
}
