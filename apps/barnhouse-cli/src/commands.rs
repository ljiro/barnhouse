use std::fmt::Write as _;
use std::io::{IsTerminal, Write as _};
use std::path::PathBuf;

use barnhouse_application::Services;
use barnhouse_application::trim::{Budgeted, Trimmed, trim_page, trim_trace};
use barnhouse_application::{
    AppError, AppResult, CheckStatus, DatabaseService, IndexOutcome, IndexRequest, IndexService,
    InitializeWorkspace, LocalDatabaseService, LocalWorkspaceService, RegisterRepository,
    RepositoryService, RepositoryView, WorkspaceService, doctor,
};
use barnhouse_application::{
    EvidencePage, KnowledgeService, SearchRequest, SearchTarget, TraceReport,
};
use barnhouse_database::SqliteStoreProvider;
use barnhouse_repositories::GitCli;
use barnhouse_shared::CancelToken;
use barnhouse_workspace::WorkspaceLayout;

use crate::cli::{
    Cli, Command, ConfigCommand, DbCommand, DirectionArg, IndexCommand, McpCommand, RepoCommand,
    WorkspaceCommand,
};
use crate::exit::Exit;
use crate::output::Output;

/// Every service the CLI uses, bound to the located workspace.
pub(crate) type CliServices = Services<SqliteStoreProvider, GitCli>;

/// Locate the workspace and build its services around `git` (built once in
/// `main`: the hook process shares one `git status`, see
/// [`GitCli::reusing_status`]).
fn services(cli: &Cli, git: &GitCli) -> AppResult<CliServices> {
    Ok(Services::new(
        locate(cli)?,
        SqliteStoreProvider,
        git.clone(),
    ))
}

/// Install a Ctrl-C handler: the first press requests cancellation (jobs stop
/// at a consistent point); a second press exits immediately.
fn cancel_on_ctrl_c() -> CancelToken {
    let token = CancelToken::new();
    let handler_token = token.clone();
    let result = ctrlc::set_handler(move || {
        if handler_token.is_cancelled() {
            std::process::exit(130);
        }
        handler_token.cancel();
        eprintln!("\ncancelling... (press Ctrl-C again to exit immediately)");
    });
    if let Err(e) = result {
        tracing::debug!(error = %e, "could not install Ctrl-C handler");
    }
    token
}

fn index_status_text(statuses: &[barnhouse_application::RepositoryIndexStatus]) -> String {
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

fn index_report_text(report: &barnhouse_application::IndexReport) -> String {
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

fn refresh_report_text(report: &barnhouse_application::RefreshReport) -> String {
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

fn backends_text(list: &[barnhouse_application::BackendStatus]) -> String {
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

fn map_text(map: &barnhouse_domain::map::WorkspaceMap) -> String {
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

fn evidence_line(e: &barnhouse_domain::knowledge::EvidenceItem) -> String {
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

fn node_label(n: &barnhouse_domain::knowledge::NodeRef) -> String {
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
fn rendered<T: serde::Serialize>(out: &Output, data: &T, human: impl FnOnce() -> String) -> String {
    if out.is_json() {
        serde_json::to_string_pretty(data).unwrap_or_default()
    } else {
        human()
    }
}

fn budget_line(budget: Option<Trimmed>) -> String {
    match budget {
        None => String::new(),
        Some(Trimmed {
            shown,
            total: Some(total),
        }) => format!("shown: {shown} of {total}\n"),
        Some(Trimmed { shown, total: None }) => format!("shown: {shown} (total unknown)\n"),
    }
}

fn search_text(page: &Budgeted<EvidencePage>) -> String {
    let mut s = page_text(&page.result);
    // Items the budget left out are not an empty result.
    if page.result.items.is_empty() && page.budget.is_some_and(|b| b.total != Some(0)) {
        s = s.replacen("No results.\n", "", 1);
    }
    s + &budget_line(page.budget)
}

fn page_text(page: &barnhouse_application::EvidencePage) -> String {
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

fn budgeted_trace(
    out: &Output,
    report: TraceReport,
    max_tokens: Option<u32>,
) -> Budgeted<TraceReport> {
    match max_tokens {
        None => report.into(),
        Some(max) => trim_trace(report, max, |r| rendered(out, r, || steps_text(r))),
    }
}

fn steps_text(report: &Budgeted<TraceReport>) -> String {
    let mut s = trace_text(&report.result);
    if report.result.steps.is_empty() && report.budget.is_some_and(|b| b.total != Some(0)) {
        s = s.replacen("No relationships found.\n", "", 1);
    }
    s + &budget_line(report.budget)
}

fn trace_text(report: &barnhouse_application::TraceReport) -> String {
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

fn short(commit: Option<&str>) -> &str {
    commit.map_or("-", |c| &c[..c.len().min(12)])
}

fn describe(v: &RepositoryView) -> String {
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

fn current_dir() -> AppResult<PathBuf> {
    std::env::current_dir()
        .map_err(|e| AppError::InvalidInput(format!("cannot read current directory: {e}")))
}

/// Locate the workspace: explicit `--workspace` (must be initialized), or
/// discovery upward from the current directory.
pub(crate) fn locate(cli: &Cli) -> AppResult<WorkspaceLayout> {
    match &cli.global.workspace {
        Some(path) => Ok(WorkspaceLayout::open_existing(path)?),
        None => Ok(WorkspaceLayout::discover(&current_dir()?)?),
    }
}

/// `initialize` and `tools/list` through the MCP server in this process (no
/// subprocess, no network).
fn mcp_handshake_check(
    layout: &WorkspaceLayout,
    git: &GitCli,
) -> barnhouse_application::workspace::Check {
    use barnhouse_application::workspace::{Check, CheckStatus};
    let tools = barnhouse_mcp::Tools::new(layout.clone(), SqliteStoreProvider, git.clone());
    let mut server = barnhouse_mcp::Server::new(tools, barnhouse_mcp::ServerOptions::default());
    let cancel = barnhouse_shared::CancelToken::new();
    let id = serde_json::json!(1);
    let init = server.handle(
        &id,
        "initialize",
        &serde_json::json!({ "protocolVersion": barnhouse_mcp::LEGACY_VERSIONS[0] }),
        &cancel,
    );
    if init["result"]["serverInfo"]["name"] != "barnhouse" {
        return Check::new(
            "mcp.handshake",
            CheckStatus::Fail,
            format!("initialize failed: {init}"),
        );
    }
    let list = server.handle(&id, "tools/list", &serde_json::json!({}), &cancel);
    match list["result"]["tools"].as_array() {
        Some(t) if !t.is_empty() => Check::new(
            "mcp.handshake",
            CheckStatus::Pass,
            format!("initialize and tools/list work; {} tools", t.len()),
        ),
        _ => Check::new(
            "mcp.handshake",
            CheckStatus::Fail,
            format!("tools/list failed: {list}"),
        ),
    }
}

pub fn run(cli: &Cli, out: &Output, git: &GitCli) -> AppResult<Exit> {
    match &cli.command {
        Command::Init(args) => {
            let root = match (&args.path, &cli.global.workspace) {
                (Some(p), _) | (None, Some(p)) => p.clone(),
                (None, None) => current_dir()?,
            };
            let result = LocalWorkspaceService::new(SqliteStoreProvider).initialize(
                InitializeWorkspace {
                    root,
                    id: args.id.clone(),
                    name: args.name.clone(),
                },
            )?;
            out.success(&result, || {
                let mut s = String::new();
                let verb = if result.resumed {
                    "Completed initialization of"
                } else {
                    "Initialized"
                };
                let _ = writeln!(
                    s,
                    "{verb} workspace `{}` ({}) at {}",
                    result.workspace.id,
                    result.workspace.name,
                    result.workspace.root_path.display()
                );
                let _ = writeln!(s, "  config:   {}", result.config_path.display());
                let _ = writeln!(s, "  database: {}", result.database_path.display());
                for w in &result.warnings {
                    let _ = writeln!(s, "warning: {w}");
                }
                let _ = writeln!(s, "Next: barnhouse repo add <path>");
                s
            });
            Ok(Exit::Success)
        }

        Command::Workspace(WorkspaceCommand::Status) => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let ov = svc.workspace.overview(layout)?;
            out.success(&ov, || {
                let mut s = String::new();
                let _ = writeln!(s, "Workspace  {} ({})", ov.workspace.id, ov.workspace.name);
                let _ = writeln!(s, "Root       {}", ov.workspace.root_path.display());
                let _ = writeln!(s, "Config     {}", ov.config_path.display());
                let _ = writeln!(s, "Database   {}", ov.database_path.display());
                let _ = writeln!(
                    s,
                    "Schema     v{} (latest v{})",
                    ov.schema.current_version, ov.schema.latest_version
                );
                let _ = writeln!(s, "Repos      {} configured", ov.configured_repositories);
                let _ = writeln!(s, "Events     {}", ov.event_count);
                let _ = writeln!(s, "Created    {}", ov.workspace.created_at);
                for w in &ov.warnings {
                    let _ = writeln!(s, "warning: {w}");
                }
                s
            });
            Ok(Exit::Success)
        }

        Command::Repo(RepoCommand::Add(args)) => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let result = svc.repositories.register(
                layout,
                RegisterRepository {
                    path: args.path.clone(),
                    id: args.id.clone(),
                    role: args.role.clone(),
                    languages: args.languages.clone(),
                },
            )?;
            out.success(&result, || {
                let mut s = String::new();
                for w in &result.warnings {
                    let _ = writeln!(s, "warning: {w}");
                }
                let _ = writeln!(s, "Registered `{}`", result.repository.id);
                s.push_str(&describe(&result.repository));
                s
            });
            Ok(Exit::Success)
        }

        Command::Repo(RepoCommand::List) => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let repos = svc.repositories.list(layout)?;
            out.success(&repos, || {
                if repos.is_empty() {
                    return "No repositories registered. Add one with `barnhouse repo add <path>`."
                        .into();
                }
                let mut s = String::new();
                let _ = writeln!(
                    s,
                    "{:<20} {:<12} {:<20} {:<12} {:<8} PATH",
                    "ID", "STATUS", "BRANCH", "HEAD", "CHANGES"
                );
                for v in &repos {
                    let (branch, head, changes) = match &v.git {
                        Some(g) => (
                            g.branch.clone().unwrap_or_else(|| "(detached)".into()),
                            short(g.head_commit.as_deref()).to_owned(),
                            if g.changes.is_clean() {
                                "clean".to_owned()
                            } else {
                                "dirty".to_owned()
                            },
                        ),
                        None => ("-".into(), "-".into(), "-".into()),
                    };
                    let _ = writeln!(
                        s,
                        "{:<20} {:<12} {:<20} {:<12} {:<8} {}",
                        v.id,
                        v.status.as_str(),
                        branch,
                        head,
                        changes,
                        v.path.display()
                    );
                    if let Some(p) = &v.problem {
                        let _ = writeln!(s, "  ! {p}");
                    }
                }
                s
            });
            Ok(Exit::Success)
        }

        Command::Repo(RepoCommand::Status { repo }) => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let view = svc.repositories.status(layout, repo)?;
            out.success(&view, || describe(&view));
            Ok(Exit::Success)
        }

        Command::Repo(RepoCommand::Remove { repo }) => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let view = svc.repositories.unregister(layout, repo)?;
            out.success(&view, || {
                format!(
                    "Unregistered `{}`. Files at {} were not modified.",
                    view.id,
                    view.path.display()
                )
            });
            Ok(Exit::Success)
        }

        Command::Watch { repos, interval_ms } => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let cancel = cancel_on_ctrl_c();
            let interval = std::time::Duration::from_millis((*interval_ms).max(200));
            if !cli.global.quiet && !cli.global.json {
                eprintln!(
                    "watching {} (every {}ms; Ctrl-C to stop)",
                    if repos.is_empty() {
                        "all repositories".to_owned()
                    } else {
                        repos.join(", ")
                    },
                    interval.as_millis()
                );
            }
            let mut last_problem: Option<String> = None;
            while !cancel.is_cancelled() {
                let results =
                    svc.index
                        .sync(layout, repos, std::time::Duration::from_secs(30), &cancel)?;
                for r in &results {
                    use barnhouse_application::SyncOutcome as O;
                    let line = match r.outcome {
                        O::Current => None,
                        O::Refreshed | O::FullIndex => Some(format!(
                            "{} {}: {} changed file(s) re-indexed in {}ms",
                            barnhouse_shared::Timestamp::now().to_rfc3339(),
                            r.repository_id,
                            r.changed,
                            r.duration_ms
                        )),
                        _ => {
                            let problem = format!(
                                "{}: {}",
                                r.repository_id,
                                r.message.as_deref().unwrap_or("not refreshed")
                            );
                            // Report a persisting problem once.
                            (last_problem.as_deref() != Some(problem.as_str())).then(|| {
                                last_problem = Some(problem.clone());
                                problem
                            })
                        }
                    };
                    if let Some(line) = line {
                        if cli.global.json {
                            out.raw(&format!(
                                "{}\n",
                                serde_json::to_string(r)
                                    .map_err(|e| AppError::Internal(e.to_string()))?
                            ));
                        } else if !cli.global.quiet {
                            println!("{line}");
                        }
                    }
                }
                let wake = std::time::Instant::now() + interval;
                while !cancel.is_cancelled() && std::time::Instant::now() < wake {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }
            Ok(Exit::Success)
        }

        Command::Index(args) => match &args.command {
            Some(IndexCommand::Status { repos }) => {
                let svc = services(cli, git)?;
                let layout = &svc.layout;
                let statuses = svc.index.status(layout, repos)?;
                out.success(&statuses, || index_status_text(&statuses));
                Ok(Exit::Success)
            }
            Some(IndexCommand::Refresh {
                paths,
                repos,
                budget_ms,
            }) => {
                let svc = services(cli, git)?;
                let layout = &svc.layout;
                let cwd = std::env::current_dir()
                    .map_err(|e| AppError::Internal(format!("no current directory: {e}")))?;
                // Plain relative paths are relative to the current directory.
                let paths = paths
                    .iter()
                    .map(|p| {
                        let path = std::path::Path::new(p);
                        if path.is_absolute() || p.contains(':') {
                            p.clone()
                        } else {
                            cwd.join(path).display().to_string()
                        }
                    })
                    .collect();
                let report = svc.index.refresh(
                    layout,
                    &barnhouse_application::RefreshRequest {
                        paths,
                        repositories: repos.clone(),
                        budget: budget_ms.map(std::time::Duration::from_millis),
                    },
                    &cancel_on_ctrl_c(),
                )?;
                out.success(&report, || refresh_report_text(&report));
                Ok(
                    if report
                        .repositories
                        .iter()
                        .any(|r| r.outcome == barnhouse_application::RefreshOutcome::Failed)
                    {
                        Exit::IndexIncomplete
                    } else {
                        Exit::Success
                    },
                )
            }
            None => {
                let svc = services(cli, git)?;
                let layout = &svc.layout;
                let cancel = cancel_on_ctrl_c();
                let show_progress =
                    !cli.global.quiet && !cli.global.json && std::io::stderr().is_terminal();
                let progress = |repo: &str, p: barnhouse_indexer::IndexProgress| {
                    if show_progress {
                        eprint!(
                            "\r\x1b[2K  indexing {repo}: {} files ({} parsed, {} reused)",
                            p.seen, p.parsed, p.reused
                        );
                    }
                };
                let report = svc.index.index(
                    layout,
                    &IndexRequest {
                        repositories: args.repos.clone(),
                        full_rebuild: args.full,
                    },
                    &cancel,
                    &progress,
                )?;
                if show_progress {
                    eprint!("\r\x1b[2K");
                }
                out.success(&report, || index_report_text(&report));
                Ok(if report.cancelled {
                    Exit::Cancelled
                } else if report.any_failed() {
                    Exit::IndexIncomplete
                } else {
                    Exit::Success
                })
            }
        },

        Command::Db(DbCommand::Maintain { dry_run }) => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let maintained =
                LocalDatabaseService::new(SqliteStoreProvider).maintain(layout, *dry_run);
            // Edit refreshes that found an index lock held by maintenance
            // (even one that then failed) left their paths for it.
            if let Err(e) = svc.index.refresh(
                layout,
                &barnhouse_application::RefreshRequest::default(),
                &cancel_on_ctrl_c(),
            ) {
                tracing::warn!(error = %e, "refresh after maintenance failed");
            }
            let r = maintained?;
            out.success(&r, || {
                let mb = |b: u64| format!("{:.1} MB", b as f64 / 1_000_000.0);
                let verb = if r.dry_run { "Would remove" } else { "Removed" };
                let mut s = format!(
                    "{verb} {} unreferenced file versions ({} symbols), {} snapshots; released the index of {} snapshots of removed repositories.\n",
                    r.unreferenced_file_versions, r.symbols, r.snapshots, r.released_snapshots
                );
                if r.expired_sessions > 0 {
                    let verb = if r.dry_run { "Would end" } else { "Ended" };
                    s.push_str(&format!("{verb} {} idle sessions.\n", r.expired_sessions));
                }
                let k = r.retention;
                if k != Default::default() {
                    s.push_str(&format!(
                        "{verb} by retention: {} context packets, {} feedback entries, {} events, {} file changes, {} delivery records, {} sessions.\n",
                        k.packets, k.feedback, k.events, k.file_changes, k.deliveries, k.sessions
                    ));
                }
                if !r.dry_run {
                    s.push_str(&format!(
                        "Database: {} → {}\n",
                        mb(r.bytes_before),
                        mb(r.bytes_after)
                    ));
                }
                s
            });
            Ok(Exit::Success)
        }
        Command::Db(DbCommand::Backup { destination }) => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let report =
                LocalDatabaseService::new(SqliteStoreProvider).backup(layout, destination)?;
            out.success(&report, || {
                format!(
                    "Backed up {} to {} ({} bytes)",
                    report.database.display(),
                    report.destination.display(),
                    report.size_bytes
                )
            });
            Ok(Exit::Success)
        }

        Command::Db(DbCommand::Restore { source, yes }) => {
            if !yes {
                return Err(AppError::InvalidInput(
                    "restore replaces the current workspace database (a backup of it is kept); \
                     rerun with --yes to confirm"
                        .into(),
                ));
            }
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let report = LocalDatabaseService::new(SqliteStoreProvider).restore(layout, source)?;
            out.success(&report, || {
                let mut s = format!(
                    "Restored {} from {} (schema v{})",
                    report.database.display(),
                    report.source.display(),
                    report.restored_schema_version
                );
                if let Some(pre) = &report.pre_restore_backup {
                    s.push_str(&format!("\nPrevious database saved to {}", pre.display()));
                }
                s
            });
            Ok(Exit::Success)
        }

        Command::Search(args) => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let req = SearchRequest {
                text: args.query.join(" "),
                target: if args.files {
                    SearchTarget::Files
                } else {
                    SearchTarget::Symbols
                },
                repositories: args.repos.clone(),
                kinds: args.kinds.clone(),
                languages: args.languages.clone(),
                path_prefix: args.path.clone(),
                limit: args.limit,
                cursor: args.cursor.clone(),
            };
            let mut page: Budgeted<EvidencePage> = svc
                .knowledge
                .search(layout, &req, &CancelToken::new())?
                .into();
            if let Some(max) = args.max_tokens {
                let after = |n: u32| {
                    let next = SearchRequest {
                        limit: n,
                        ..req.clone()
                    };
                    svc.knowledge
                        .search(layout, &next, &CancelToken::new())
                        .map(|p| p.next_cursor)
                };
                page = trim_page(page.result, max, req.cursor.is_none(), Some(&after), |p| {
                    rendered(out, p, || search_text(p))
                })?;
            }
            out.success(&page, || search_text(&page));
            Ok(Exit::Success)
        }

        Command::Symbol {
            qualified_name,
            repo,
        } => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let page = svc
                .knowledge
                .lookup(layout, qualified_name, repo.as_deref())?;
            out.success(&page, || page_text(&page));
            Ok(Exit::Success)
        }

        Command::Trace(args) => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let direction = match args.direction {
                DirectionArg::Outgoing => barnhouse_domain::knowledge::Direction::Outgoing,
                DirectionArg::Incoming => barnhouse_domain::knowledge::Direction::Incoming,
                DirectionArg::Both => barnhouse_domain::knowledge::Direction::Both,
            };
            let report = svc.knowledge.trace(
                layout,
                &args.target,
                direction,
                args.depth,
                args.limit,
                &CancelToken::new(),
            )?;
            let report = budgeted_trace(out, report, args.max_tokens);
            out.success(&report, || steps_text(&report));
            Ok(Exit::Success)
        }

        Command::Graph(args) => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let g = match &args.target {
                Some(t) => barnhouse_application::graph::neighbourhood(
                    &svc.knowledge,
                    layout,
                    t,
                    args.depth,
                    &CancelToken::new(),
                )?,
                None => barnhouse_application::graph::repository_graph(&svc.knowledge.map(layout)?),
            };
            if args.dot && !out.is_json() {
                out.raw(&barnhouse_application::graph::to_dot(&g));
            } else {
                out.success(&g, || barnhouse_application::graph::render_text(&g));
            }
            Ok(Exit::Success)
        }
        Command::Impact(args) if args.tests => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let report = svc.knowledge.affected_tests(
                layout,
                &args.targets,
                args.since.as_deref(),
                &cancel_on_ctrl_c(),
            )?;
            out.success(&report, || barnhouse_application::affected::render(&report));
            Ok(Exit::Success)
        }
        Command::Impact(args) => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let report = svc.knowledge.impact(
                layout,
                &args.targets,
                args.depth,
                args.limit,
                &CancelToken::new(),
            )?;
            let report = budgeted_trace(out, report, args.max_tokens);
            out.success(&report, || steps_text(&report));
            Ok(Exit::Success)
        }

        Command::Context(cmd) => {
            let svc = services(cli, git)?;
            crate::context_commands::run(cmd, &svc, out, &cancel_on_ctrl_c())
        }

        Command::Eval {
            dataset,
            budget,
            backends,
        } => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            crate::context_commands::eval(
                dataset,
                *budget,
                backends.as_deref(),
                layout,
                git,
                out,
                &cancel_on_ctrl_c(),
            )
        }

        Command::Backends => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let list = svc.knowledge.backends(layout)?;
            out.success(&list, || backends_text(&list));
            Ok(Exit::Success)
        }

        Command::Mcp(McpCommand::Serve { agent }) => {
            let options = barnhouse_mcp::ServerOptions {
                client_pid: crate::agent_commands::parent_pid(),
                agent: agent.clone(),
            };
            let mut server = match locate(cli) {
                Ok(layout) => {
                    tracing::info!(workspace = %layout.root().display(), "serving MCP on stdio");
                    let tools = barnhouse_mcp::Tools::new(layout, SqliteStoreProvider, git.clone());
                    barnhouse_mcp::Server::new(tools, options)
                }
                // Without a workspace the client would only see "failed to
                // connect". Answer the handshake and explain in every call.
                Err(e) => {
                    let layout = WorkspaceLayout::at(&current_dir()?)?;
                    let tools = barnhouse_mcp::Tools::new(layout, SqliteStoreProvider, git.clone());
                    tracing::warn!(error = %e, "serving MCP without a workspace");
                    barnhouse_mcp::Server::without_workspace(
                        tools,
                        options,
                        format!(
                            "{e}. Run `barnhouse init` in the project directory, or start the server with `--workspace <path>`."
                        ),
                    )
                }
            };
            let stdin = std::io::BufReader::new(std::io::stdin());
            barnhouse_mcp::serve(&mut server, stdin, std::io::stdout().lock())
                .map_err(|e| AppError::Internal(format!("MCP transport: {e}")))?;
            Ok(Exit::Success)
        }

        Command::Map => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let map = svc.knowledge.map(layout)?;
            out.success(&map, || map_text(&map));
            Ok(Exit::Success)
        }

        Command::Activity { limit, follow } => {
            use barnhouse_application::{ActivityService, LocalActivityService};
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let svc = LocalActivityService::new(SqliteStoreProvider);
            let color = !out.is_json() && std::io::stdout().is_terminal();
            let render = |e: &barnhouse_domain::activity::ActivityEntry| {
                let line = [barnhouse_tui::views::activity_line(e)];
                if color {
                    barnhouse_tui::views::to_ansi(&line)
                } else {
                    barnhouse_tui::views::to_plain(&line)
                }
            };
            let mut entries = svc.recent(layout, None, None, *limit)?;
            entries.reverse();
            if !*follow {
                out.success(&entries, || {
                    if entries.is_empty() {
                        return "No agent activity recorded yet.".into();
                    }
                    entries.iter().map(render).collect::<Vec<_>>().join("\n")
                });
                return Ok(Exit::Success);
            }
            let print = |e: &barnhouse_domain::activity::ActivityEntry| -> AppResult<()> {
                let text = if out.is_json() {
                    serde_json::to_string(e).map_err(|x| AppError::Internal(x.to_string()))?
                } else {
                    render(e)
                };
                let mut stdout = std::io::stdout().lock();
                match writeln!(stdout, "{text}").and_then(|()| stdout.flush()) {
                    Err(x) if x.kind() == std::io::ErrorKind::BrokenPipe => std::process::exit(0),
                    other => other.map_err(|x| AppError::Internal(x.to_string())),
                }
            };
            let mut last = entries.last().map(|e| e.id);
            for e in &entries {
                print(e)?;
            }
            loop {
                std::thread::sleep(std::time::Duration::from_secs(1));
                let mut new = svc.recent(layout, last, None, 1_000)?;
                new.reverse();
                for e in &new {
                    print(e)?;
                }
                if let Some(e) = new.last() {
                    last = Some(e.id);
                }
            }
        }

        Command::Ui | Command::Shell => {
            let layout = locate(cli)?;
            let services = barnhouse_tui::Services::new(layout, SqliteStoreProvider, git.clone());
            let io_err = |e: std::io::Error| AppError::Internal(format!("terminal: {e}"));
            let interactive = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
            if matches!(cli.command, Command::Ui) {
                if !interactive {
                    return Err(AppError::InvalidInput(
                        "`barnhouse ui` needs an interactive terminal; use `barnhouse shell` \
                         with piped commands or `barnhouse map`"
                            .into(),
                    ));
                }
                barnhouse_tui::dashboard::run(&services).map_err(io_err)?;
            } else if interactive {
                barnhouse_tui::shell::run_interactive(&services, &mut || {
                    barnhouse_tui::dashboard::run(&services)
                })
                .map_err(io_err)?;
            } else {
                let color = std::io::stdout().is_terminal();
                match barnhouse_tui::shell::run_batch(
                    &services,
                    std::io::stdin().lock(),
                    &mut std::io::stdout().lock(),
                    color,
                ) {
                    // The reader went away (e.g. `| head`): stop quietly.
                    Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => {}
                    other => other.map_err(io_err)?,
                }
            }
            Ok(Exit::Success)
        }

        Command::Task(cmd) => {
            let svc = services(cli, git)?;
            crate::agent_commands::task(cmd, &svc, out)
        }

        Command::Session(cmd) => {
            let svc = services(cli, git)?;
            crate::agent_commands::session(cmd, &svc, out)
        }

        Command::Events(crate::cli::EventsCommand::Ingest) => {
            let svc = services(cli, git)?;
            crate::agent_commands::ingest(&svc, out)
        }

        Command::Hooks(crate::cli::HooksCommand::ClaudeCode(cmd)) => {
            crate::agent_commands::claude_code(cmd, cli.global.workspace.as_deref(), out, git)
        }

        Command::Setup(args) => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            crate::setup_commands::run(args, layout, out)
        }
        Command::Check(args) => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            crate::check_commands::run(args, layout, git, out)
        }
        Command::Changes(args) => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            crate::check_commands::changes(args, layout, git, out)
        }
        Command::Memory(cmd) => {
            let svc = services(cli, git)?;
            crate::memory_commands::run(cmd, &svc, out)
        }

        Command::Config(ConfigCommand::Show) => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let cfg = svc.workspace.config(layout)?;
            if !cli.global.quiet {
                for w in cfg.warnings() {
                    eprintln!("warning: config.toml {w}");
                }
            }
            if out.is_json() {
                out.success(&cfg, String::new);
            } else {
                out.raw(&barnhouse_config::to_toml_string(&cfg)?);
            }
            Ok(Exit::Success)
        }

        Command::Config(ConfigCommand::Schema) => {
            let schema = barnhouse_config::json_schema();
            if out.is_json() {
                out.success(&schema, String::new);
            } else {
                out.raw(&format!(
                    "{}\n",
                    serde_json::to_string_pretty(&schema)
                        .map_err(|e| AppError::Internal(e.to_string()))?
                ));
            }
            Ok(Exit::Success)
        }

        Command::Doctor => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let mut report = doctor(&svc.workspace, &svc.repositories, layout);
            if let Some(check) = crate::setup_commands::integration_check(layout) {
                report.add(check);
            }
            report.add(mcp_handshake_check(layout, git));
            if let Ok(size) = LocalDatabaseService::new(SqliteStoreProvider).size(layout) {
                let mb = |b: u64| format!("{:.1} MB", b as f64 / 1_000_000.0);
                // Worth maintaining when a quarter of the file is reclaimable.
                let heavy = size.free_bytes * 4 > size.bytes
                    || size.unreferenced_file_versions > 1_000
                    || size.released_snapshots > 0;
                report.add(barnhouse_application::workspace::Check::new(
                    "database.size",
                    if heavy {
                        barnhouse_application::workspace::CheckStatus::Warn
                    } else {
                        barnhouse_application::workspace::CheckStatus::Pass
                    },
                    format!(
                        "{} ({} free, {} unreferenced file versions, {} snapshots of removed repositories){}",
                        mb(size.bytes),
                        mb(size.free_bytes),
                        size.unreferenced_file_versions,
                        size.released_snapshots,
                        if heavy {
                            "; run `barnhouse db maintain`"
                        } else {
                            ""
                        }
                    ),
                ));
            }
            out.success(&report, || {
                let mut s = String::new();
                let _ = writeln!(s, "Barnhouse doctor: {}", report.root.display());
                for c in &report.checks {
                    let tag = match c.status {
                        CheckStatus::Pass => "ok  ",
                        CheckStatus::Warn => "warn",
                        CheckStatus::Fail => "FAIL",
                    };
                    let _ = writeln!(s, "  [{tag}] {:<22} {}", c.id, c.detail);
                }
                let _ = writeln!(
                    s,
                    "{}",
                    if report.ok {
                        "Healthy."
                    } else {
                        "Problems found."
                    }
                );
                s
            });
            Ok(if report.ok {
                Exit::Success
            } else {
                Exit::Unhealthy
            })
        }
    }
}
