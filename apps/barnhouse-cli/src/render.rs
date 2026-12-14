//! Text rendering shared by the CLI commands: no services, no I/O.

use std::fmt::Write as _;

use barnhouse_application::trim::{Budgeted, Trimmed, trim_trace};
use barnhouse_application::{EvidencePage, IndexOutcome, RepositoryView, TraceReport};

use crate::output::Output;

pub(crate) fn index_status_text(
    statuses: &[barnhouse_application::RepositoryIndexStatus],
) -> String {
    let mut s = String::new();
    for st in statuses {
        let f = &st.freshness;
        let state = serde_json::to_value(f.state)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default();
        match &st.current {
            Some(c) => {
                let _ = writeln!(
                    s,
                    "{:<20} {:<13} {}@{}  {} files  {} symbols  indexed {}",
                    st.repository_id,
                    state,
                    c.branch.as_deref().unwrap_or("(detached)"),
                    short(c.commit_sha.as_deref()),
                    c.file_count,
                    c.symbol_count,
                    c.completed_at.map(|t| t.to_string()).unwrap_or_default()
                );
                for cov in &st.coverage {
                    let errors = if cov.with_errors > 0 {
                        format!(", {} with errors", cov.with_errors)
                    } else {
                        String::new()
                    };
                    let _ = writeln!(
                        s,
                        "    {:<12} {:>6} files {:>6} parsed{errors} {:>7} symbols",
                        cov.language.as_str(),
                        cov.files,
                        cov.parsed,
                        cov.symbols
                    );
                }
            }
            None => {
                let _ = writeln!(s, "{:<20} {:<13} -", st.repository_id, state);
            }
        }
        if f.state != barnhouse_application::FreshnessState::Fresh
            || f.detail.contains("uncommitted")
        {
            let _ = writeln!(s, "    {}", f.detail);
        }
        if st.queued > 0 {
            let _ = writeln!(s, "    {} path(s) queued for refresh", st.queued);
        }
        if let Some(l) = &st.latest_run {
            let _ = writeln!(
                s,
                "    last run {} at {}{}",
                l.status,
                l.started_at,
                l.error
                    .as_deref()
                    .map(|e| format!(": {e}"))
                    .unwrap_or_default()
            );
        }
    }
    if statuses.is_empty() {
        s.push_str("No repositories registered.\n");
    }
    s
}

pub(crate) fn index_report_text(report: &barnhouse_application::IndexReport) -> String {
    let mut s = String::new();
    for r in &report.results {
        let outcome = match r.outcome {
            IndexOutcome::Completed => "completed",
            IndexOutcome::Cancelled => "cancelled",
            IndexOutcome::Skipped => "skipped",
            IndexOutcome::Failed => "FAILED",
        };
        let secs = r.duration_ms as f64 / 1000.0;
        match &r.snapshot {
            Some(snap) => {
                let c = r.counters;
                let _ = writeln!(
                    s,
                    "{:<20} {:<10} {} files, {} symbols ({} parsed, {} reused, {} deleted, {} metadata-only) in {secs:.1}s",
                    r.repository_id,
                    outcome,
                    snap.file_count,
                    snap.symbol_count,
                    c.parsed,
                    c.reused,
                    c.deleted,
                    c.skipped
                );
            }
            None => {
                let _ = writeln!(s, "{:<20} {:<10}", r.repository_id, outcome);
            }
        }
        if let Some(m) = &r.message {
            let _ = writeln!(s, "    {m}");
        }
    }
    if report.results.is_empty() {
        s.push_str("No repositories registered. Add one with `barnhouse repo add <path>`.\n");
    }
    s
}

pub(crate) fn refresh_report_text(report: &barnhouse_application::RefreshReport) -> String {
    use barnhouse_application::RefreshOutcome as O;
    let mut s = String::new();
    for r in &report.repositories {
        let outcome = match r.outcome {
            O::Refreshed => "refreshed",
            O::Idle => "idle",
            O::Deferred => "deferred",
            O::Pending => "pending",
            O::FullIndex => "full index",
            O::Skipped => "skipped",
            O::Failed => "FAILED",
        };
        let _ = writeln!(
            s,
            "{:<20} {:<10} {} refreshed, {} removed, {} queued in {}ms",
            r.repository_id,
            outcome,
            r.refreshed.len(),
            r.removed.len(),
            r.queued,
            r.duration_ms
        );
        if let Some(m) = &r.message {
            let _ = writeln!(s, "    {m}");
        }
    }
    if report.repositories.is_empty() {
        s.push_str("Nothing to refresh.\n");
    }
    if report.ignored > 0 {
        let _ = writeln!(
            s,
            "{} path(s) outside registered repositories ignored",
            report.ignored
        );
    }
    s
}

pub(crate) fn backends_text(list: &[barnhouse_application::BackendStatus]) -> String {
    use barnhouse_domain::knowledge::BackendHealth;
    let mut s = String::new();
    for (i, b) in list.iter().enumerate() {
        let health = match &b.health {
            BackendHealth::Available => "available".to_owned(),
            BackendHealth::Degraded(r) => format!("degraded: {r}"),
            BackendHealth::Unavailable(r) => format!("unavailable: {r}"),
        };
        let _ = writeln!(
            s,
            "{}. {} ({}) {} — {health}",
            i + 1,
            b.descriptor.id,
            b.descriptor.display_name,
            b.descriptor.version
        );
        let caps: Vec<String> = b
            .descriptor
            .capabilities
            .keys()
            .map(ToString::to_string)
            .collect();
        let _ = writeln!(s, "   capabilities: {}", caps.join(", "));
        if b.repositories.is_empty() {
            let _ = writeln!(s, "   repositories: none indexed");
        } else {
            let repos: Vec<String> = b
                .repositories
                .iter()
                .map(|r| {
                    if r.external_ref == r.repository {
                        r.repository.clone()
                    } else {
                        format!("{} ({})", r.repository, r.external_ref)
                    }
                })
                .collect();
            let _ = writeln!(s, "   repositories: {}", repos.join(", "));
        }
    }
    s
}

pub(crate) fn map_text(map: &barnhouse_domain::map::WorkspaceMap) -> String {
    let mut s = String::from("Repositories\n");
    for r in &map.repositories {
        if !r.indexed {
            let _ = writeln!(s, "  {:<18} not indexed", r.id);
            continue;
        }
        let _ = writeln!(
            s,
            "  {:<18} {:<12} {:>6} files {:>7} symbols  {} endpoints, {} HTTP calls{}",
            r.id,
            short(r.commit_sha.as_deref()),
            r.files,
            r.symbols,
            r.endpoints,
            r.http_calls,
            if r.packages.is_empty() {
                String::new()
            } else {
                format!("  packages: {}", r.packages.join(", "))
            }
        );
    }
    s.push_str("\nLinks (from → to, inferred)\n");
    if map.links.is_empty() {
        s.push_str("  none found\n");
    }
    for l in &map.links {
        let (kind, unit) = match l.kind {
            barnhouse_domain::map::LinkKind::PackageImport => ("package", "import"),
            barnhouse_domain::map::LinkKind::HttpCall => ("http", "call"),
        };
        let _ = writeln!(
            s,
            "  {} → {}  {kind:<7} {}  ({} {unit}{})",
            l.from,
            l.to,
            l.label,
            l.count,
            if l.count == 1 { "" } else { "s" }
        );
        for e in l.evidence.iter().take(3) {
            let target = match (&e.target_path, e.target_line) {
                (Some(p), Some(n)) => format!(" → {}:{p}:{n}", l.to),
                (Some(p), None) => format!(" → {}:{p}", l.to),
                _ => String::new(),
            };
            let _ = writeln!(
                s,
                "      {}:{}:{}  {}{target}",
                l.from, e.path, e.line, e.detail
            );
        }
    }
    for n in &map.notes {
        let _ = writeln!(s, "note: {n}");
    }
    s
}

pub(crate) fn evidence_line(e: &barnhouse_domain::knowledge::EvidenceItem) -> String {
    let location = match (&e.path, e.lines) {
        (Some(p), Some((a, b))) if a == b => format!("{}:{p}:{a}", e.repository_id),
        (Some(p), Some((a, b))) => format!("{}:{p}:{a}-{b}", e.repository_id),
        (Some(p), None) => format!("{}:{p}", e.repository_id),
        (None, _) => e.repository_id.to_string(),
    };
    let mut tags = vec![e.evidence.as_str().to_owned()];
    if e.freshness != barnhouse_domain::knowledge::EvidenceFreshness::Fresh {
        tags.push(e.freshness.as_str().to_owned());
    }
    format!("{location}  {}  [{}]", e.summary, tags.join(", "))
}

pub(crate) fn node_label(n: &barnhouse_domain::knowledge::NodeRef) -> String {
    use barnhouse_domain::knowledge::NodeRef;
    match n {
        NodeRef::File {
            repository_id,
            path,
        } => format!("{repository_id}:{path}"),
        NodeRef::Symbol {
            repository_id,
            qualified_name,
            path,
        } => match path {
            Some(p) => format!("{repository_id}:{p}#{qualified_name}"),
            None => format!("{repository_id}#{qualified_name}"),
        },
        NodeRef::External { native_ref, .. } => native_ref.clone(),
    }
}

/// What is printed for `data`, to measure it against `--max-tokens`.
pub(crate) fn rendered<T: serde::Serialize>(
    out: &Output,
    data: &T,
    human: impl FnOnce() -> String,
) -> String {
    if out.is_json() {
        serde_json::to_string_pretty(data).unwrap_or_default()
    } else {
        human()
    }
}

pub(crate) fn budget_line(budget: Option<Trimmed>) -> String {
    match budget {
        None => String::new(),
        Some(Trimmed {
            shown,
            total: Some(total),
        }) => format!("shown: {shown} of {total}\n"),
        Some(Trimmed { shown, total: None }) => format!("shown: {shown} (total unknown)\n"),
    }
}

pub(crate) fn search_text(page: &Budgeted<EvidencePage>) -> String {
    let mut s = page_text(&page.result);
    // Items the budget left out are not an empty result.
    if page.result.items.is_empty() && page.budget.is_some_and(|b| b.total != Some(0)) {
        s = s.replacen("No results.\n", "", 1);
    }
    s + &budget_line(page.budget)
}

pub(crate) fn page_text(page: &barnhouse_application::EvidencePage) -> String {
    let mut s = String::new();
    if page.items.is_empty() {
        s.push_str("No results.\n");
    }
    for item in &page.items {
        let _ = writeln!(s, "{}", evidence_line(item));
    }
    if let Some(c) = &page.next_cursor {
        let _ = writeln!(s, "… more results: --cursor {c}");
    }
    for w in &page.warnings {
        let _ = writeln!(s, "warning: {w}");
    }
    s
}

pub(crate) fn budgeted_trace(
    out: &Output,
    report: TraceReport,
    max_tokens: Option<u32>,
) -> Budgeted<TraceReport> {
    match max_tokens {
        None => report.into(),
        Some(max) => trim_trace(report, max, |r| rendered(out, r, || steps_text(r))),
    }
}

pub(crate) fn steps_text(report: &Budgeted<TraceReport>) -> String {
    let mut s = trace_text(&report.result);
    if report.result.steps.is_empty() && report.budget.is_some_and(|b| b.total != Some(0)) {
        s = s.replacen("No relationships found.\n", "", 1);
    }
    s + &budget_line(report.budget)
}

pub(crate) fn trace_text(report: &barnhouse_application::TraceReport) -> String {
    let mut s = String::new();
    if report.steps.is_empty() {
        s.push_str("No relationships found.\n");
    }
    for step in &report.steps {
        let _ = writeln!(
            s,
            "{:>2}  {} -> {}  {} (line {})  [{}{}]",
            step.depth,
            node_label(&step.from),
            node_label(&step.to),
            step.relationship,
            step.evidence.lines.map_or(0, |l| l.0),
            step.evidence.evidence,
            step.path_evidence
                .filter(|c| *c != step.evidence.evidence)
                .map(|c| format!("; path {c}"))
                .unwrap_or_default()
        );
    }
    if report.total.is_none() && !report.steps.is_empty() {
        s.push_str("… truncated at --limit\n");
    }
    for n in &report.notes {
        let _ = writeln!(s, "note: {n}");
    }
    for w in &report.warnings {
        let _ = writeln!(s, "warning: {w}");
    }
    s
}

pub(crate) fn short(commit: Option<&str>) -> &str {
    commit.map_or("-", |c| &c[..c.len().min(12)])
}

pub(crate) fn describe(v: &RepositoryView) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "Repository  {} ({})", v.id, v.status);
    let _ = writeln!(s, "Path        {}", v.path.display());
    if v.config_path != v.path.display().to_string() {
        let _ = writeln!(s, "Configured  {}", v.config_path);
    }
    if let Some(role) = &v.role {
        let _ = writeln!(s, "Role        {role}");
    }
    if !v.languages.is_empty() {
        let _ = writeln!(s, "Languages   {}", v.languages.join(", "));
    }
    if let Some(g) = &v.git {
        let branch = match (&g.branch, g.detached) {
            (Some(b), _) => b.clone(),
            (None, true) => "(detached)".into(),
            (None, false) => "-".into(),
        };
        let _ = writeln!(s, "Branch      {branch}");
        let _ = writeln!(s, "Head        {}", short(g.head_commit.as_deref()));
        if let Some(up) = &g.upstream {
            let _ = writeln!(
                s,
                "Upstream    {up} (ahead {}, behind {})",
                g.ahead.unwrap_or(0),
                g.behind.unwrap_or(0)
            );
        }
        if let Some(d) = &g.default_branch {
            let _ = writeln!(s, "Default     {d}");
        }
        for r in &g.remotes {
            let _ = writeln!(s, "Remote      {} {}", r.name, r.url);
        }
        let c = g.changes;
        if c.is_clean() {
            let _ = writeln!(s, "Changes     clean");
        } else {
            let _ = writeln!(
                s,
                "Changes     {} staged, {} unstaged, {} untracked, {} conflicted",
                c.staged, c.unstaged, c.untracked, c.conflicted
            );
        }
    }
    let _ = writeln!(s, "Indexed     {}", short(v.indexed_commit.as_deref()));
    if let Some(p) = &v.problem {
        let _ = writeln!(s, "Problem     {p}");
    }
    s
}
