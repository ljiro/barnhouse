//! `barnhouse memory ...` — argument translation and rendering only.

use std::fmt::Write as _;

use barnhouse_application::{
    AppError, AppResult, LocalMemoryService, MemoryChanges, MemoryService, build_scope,
    parse_source,
};
use barnhouse_database::SqliteStoreProvider;
use barnhouse_domain::RepositoryId;
use barnhouse_domain::memory::{
    Actor, DecisionKind, MemoryCategory, MemoryDraft, MemoryQuery, MemoryRecord, MemorySource,
    MemoryStatus, MemoryType, SourceKind,
};
use barnhouse_workspace::WorkspaceLayout;

use crate::cli::{MemoryCommand, MemoryContentArgs};
use crate::exit::Exit;
use crate::output::Output;

fn service() -> LocalMemoryService<SqliteStoreProvider> {
    LocalMemoryService::new(SqliteStoreProvider)
}

fn parse<T>(value: &str, f: fn(&str) -> Option<T>, what: &str) -> AppResult<T> {
    f(value).ok_or_else(|| AppError::InvalidInput(format!("unknown {what} `{value}`")))
}

fn parse_all<T>(values: &[String], f: fn(&str) -> Option<T>, what: &str) -> AppResult<Vec<T>> {
    values.iter().map(|v| parse(v, f, what)).collect()
}

fn content(args: &MemoryContentArgs) -> AppResult<Option<String>> {
    match (&args.content, &args.content_file) {
        (Some(c), _) => Ok(Some(c.clone())),
        (None, Some(path)) => {
            let meta = std::fs::metadata(path)
                .map_err(|e| AppError::InvalidInput(format!("{}: {e}", path.display())))?;
            if meta.len() > 64 * 1024 {
                return Err(AppError::InvalidInput(format!(
                    "{} is larger than 64 KiB; memories hold distilled knowledge",
                    path.display()
                )));
            }
            std::fs::read_to_string(path)
                .map(Some)
                .map_err(|e| AppError::InvalidInput(format!("{}: {e}", path.display())))
        }
        (None, None) => Ok(None),
    }
}

fn sources(raw: &[String], note: Option<&String>) -> AppResult<Vec<MemorySource>> {
    let mut out = raw
        .iter()
        .map(|s| parse_source(s))
        .collect::<AppResult<Vec<_>>>()?;
    if let Some(n) = note {
        out.push(MemorySource {
            kind: Some(SourceKind::Note),
            note: Some(n.clone()),
            ..MemorySource::default()
        });
    }
    Ok(out)
}

fn short(id: &barnhouse_shared::Uid) -> String {
    let s = id.to_string();
    s[s.len() - 8..].to_owned()
}

fn line(m: &MemoryRecord) -> String {
    format!(
        "{}  v{:<2} {:<10} {:<23} {:<10} {}",
        short(&m.id),
        m.version,
        m.status.as_str(),
        m.memory_type.as_str(),
        m.verification.as_str(),
        m.title
    )
}

fn source_label(s: &MemorySource) -> String {
    let repo = s
        .repository_id
        .as_ref()
        .map(RepositoryId::as_str)
        .unwrap_or_default();
    match s.kind() {
        SourceKind::File => {
            let lines = s.lines.map(|(a, b)| {
                if a == b {
                    format!(":{a}")
                } else {
                    format!(":{a}-{b}")
                }
            });
            format!(
                "file    {repo}:{}{}",
                s.path.as_deref().unwrap_or_default(),
                lines.unwrap_or_default()
            )
        }
        SourceKind::Symbol => format!(
            "symbol  {repo}:{}#{}",
            s.path.as_deref().unwrap_or_default(),
            s.symbol.as_deref().unwrap_or_default()
        ),
        SourceKind::Commit => format!(
            "commit  {repo}@{}",
            s.commit_sha.as_deref().unwrap_or_default()
        ),
        SourceKind::Url => format!("url     {}", s.uri.as_deref().unwrap_or_default()),
        SourceKind::Memory => format!("memory  {}", s.uri.as_deref().unwrap_or_default()),
        SourceKind::Note => format!("note    {}", s.note.as_deref().unwrap_or_default()),
    }
}

fn detail(m: &MemoryRecord) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "{}", m.title);
    let _ = writeln!(
        s,
        "  id           {}  (short {}, lineage {})",
        m.id,
        short(&m.id),
        m.lineage_id
    );
    let _ = writeln!(s, "  version      {}  {}", m.version, m.status);
    let _ = writeln!(s, "  type         {}  ({})", m.memory_type, m.category);
    let scope = match m.scope.repository_id() {
        Some(r) => format!("{} {r}", m.scope.kind_str()),
        None => m.scope.kind_str().to_owned(),
    };
    let _ = writeln!(s, "  scope        {scope}");
    let _ = writeln!(s, "  verification {}", m.verification);
    if let Some(c) = m.confidence {
        let _ = writeln!(s, "  confidence   {c}");
    }
    let _ = writeln!(s, "  author       {}", m.author);
    if let Some(d) = &m.decision {
        let _ = writeln!(
            s,
            "  decided      {} by {}{}",
            d.at,
            d.by,
            d.reason
                .as_deref()
                .map(|r| format!(": {r}"))
                .unwrap_or_default()
        );
    }
    let _ = writeln!(s);
    for l in m.content.lines() {
        let _ = writeln!(s, "  {l}");
    }
    if !m.sources.is_empty() {
        let _ = writeln!(s, "\n  sources");
        for src in &m.sources {
            let _ = writeln!(s, "    {}", source_label(src));
        }
    }
    s
}

pub fn run(cmd: &MemoryCommand, layout: &WorkspaceLayout, out: &Output) -> AppResult<Exit> {
    match cmd {
        MemoryCommand::Propose(a) => {
            let text = content(&a.content)?.ok_or_else(|| {
                AppError::InvalidInput("--content or --content-file is required".into())
            })?;
            let supersedes = match &a.supersedes {
                Some(r) => Some(service().get(layout, r)?.memory.lineage_id),
                None => None,
            };
            let draft = MemoryDraft {
                scope: build_scope(
                    a.scope.as_deref(),
                    a.repo.as_deref(),
                    a.package_path.as_deref(),
                    a.task.as_deref(),
                    a.session.as_deref(),
                )?,
                memory_type: parse(&a.memory_type, MemoryType::parse, "memory type")?,
                category: parse(&a.category, MemoryCategory::parse, "category")?,
                title: a.title.clone(),
                content: text,
                confidence: a.confidence,
                sources: sources(&a.sources, a.note.as_ref())?,
                supersedes,
            };
            let author = Actor::human(a.author.clone());
            let mut outcome = service().propose(layout, &author, draft)?;
            if a.approve {
                outcome.memory = service().decide(
                    layout,
                    &author,
                    &outcome.memory.id.to_string(),
                    DecisionKind::Approve,
                    None,
                )?;
            }
            out.success(&outcome, || {
                let mut s = format!(
                    "{} memory {}\n",
                    outcome.memory.status,
                    short(&outcome.memory.id)
                );
                s.push_str(&detail(&outcome.memory));
                for w in &outcome.warnings {
                    let _ = writeln!(s, "warning: {w}");
                }
                s
            });
            Ok(Exit::Success)
        }
        MemoryCommand::Update(a) => {
            let changes = MemoryChanges {
                title: a.title.clone(),
                content: content(&a.content)?,
                category: a
                    .category
                    .as_deref()
                    .map(|c| parse(c, MemoryCategory::parse, "category"))
                    .transpose()?,
                confidence: if a.clear_confidence {
                    Some(None)
                } else {
                    a.confidence.map(Some)
                },
                sources: (!a.sources.is_empty())
                    .then(|| sources(&a.sources, None))
                    .transpose()?,
            };
            let outcome =
                service().update(layout, &Actor::human(a.author.clone()), &a.id, changes)?;
            out.success(&outcome, || {
                let mut s = format!(
                    "proposed version {} ({}); approve it with `barnhouse memory approve {}`\n",
                    outcome.memory.version,
                    short(&outcome.memory.id),
                    short(&outcome.memory.id)
                );
                for w in &outcome.warnings {
                    let _ = writeln!(s, "warning: {w}");
                }
                s
            });
            Ok(Exit::Success)
        }
        MemoryCommand::Approve { id, reason } => {
            decide(layout, out, id, DecisionKind::Approve, reason.clone())
        }
        MemoryCommand::Reject { id, reason } => {
            decide(layout, out, id, DecisionKind::Reject, Some(reason.clone()))
        }
        MemoryCommand::Show { id } => {
            let d = service().get(layout, id)?;
            out.success(&d, || {
                let mut s = detail(&d.memory);
                if d.history.len() > 1 {
                    let _ = writeln!(s, "\n  history");
                    for v in &d.history {
                        let _ = writeln!(s, "    {}", line(v));
                    }
                }
                s
            });
            Ok(Exit::Success)
        }
        MemoryCommand::Search(a) => {
            let statuses = if a.all {
                MemoryStatus::ALL.to_vec()
            } else {
                parse_all(&a.statuses, MemoryStatus::parse, "status")?
            };
            let repositories = a
                .repos
                .iter()
                .map(|r| {
                    RepositoryId::new(r).map_err(|e| {
                        AppError::InvalidInput(format!("invalid repository `{r}`: {e}"))
                    })
                })
                .collect::<AppResult<Vec<_>>>()?;
            let query = MemoryQuery {
                text: (!a.query.is_empty()).then(|| a.query.join(" ")),
                statuses,
                types: parse_all(&a.types, MemoryType::parse, "memory type")?,
                categories: parse_all(&a.categories, MemoryCategory::parse, "category")?,
                scope_kinds: a.scopes.clone(),
                repositories,
                limit: a.limit,
                offset: 0,
            };
            let list = service().search(layout, query, a.cursor.as_deref())?;
            out.success(&list, || {
                let mut s = String::new();
                if list.items.is_empty() {
                    s.push_str("No memories found.\n");
                }
                for m in &list.items {
                    let _ = writeln!(s, "{}", line(m));
                }
                if let Some(c) = &list.next_cursor {
                    let _ = writeln!(s, "… more: --cursor {c}");
                }
                s
            });
            Ok(Exit::Success)
        }
        MemoryCommand::Verify => {
            let report = service().verify(layout)?;
            out.success(&report, || {
                let mut s = format!(
                    "Checked {} memories: {} verified, {} stale, {} without verifiable sources\n",
                    report.checked,
                    report.verified,
                    report.stale.len(),
                    report.unverifiable
                );
                for st in &report.stale {
                    let _ = writeln!(s, "  stale {}  {}", short(&st.id), st.title);
                    for r in &st.reasons {
                        let _ = writeln!(s, "      {r}");
                    }
                }
                s
            });
            Ok(Exit::Success)
        }
    }
}

fn decide(
    layout: &WorkspaceLayout,
    out: &Output,
    id: &str,
    decision: DecisionKind,
    reason: Option<String>,
) -> AppResult<Exit> {
    let m = service().decide(layout, &Actor::human("local-user"), id, decision, reason)?;
    out.success(&m, || format!("{} {}  {}", m.status, short(&m.id), m.title));
    Ok(Exit::Success)
}
