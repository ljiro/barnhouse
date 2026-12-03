//! Views shared by the dashboard and the shell: workspace data rendered as
//! styled lines. The dashboard shows them in panes; the shell prints them
//! inline (with ANSI colours on a terminal, plain otherwise).

use barnhouse_application::{
    BackendStatus, EvidencePage, MemoryDetail, RepositoryIndexStatus, RepositoryView, TaskDetail,
    TaskList, TraceReport, WorkspaceOverview,
};
use barnhouse_domain::agent::AgentSession;
use barnhouse_domain::knowledge::{BackendHealth, NodeRef};
use barnhouse_domain::map::{LinkKind, RepositoryLink, WorkspaceMap};
use barnhouse_domain::memory::{MemoryRecord, MemoryStatus};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

pub type Lines = Vec<Line<'static>>;

pub fn title(s: impl Into<String>) -> Line<'static> {
    Line::from(Span::styled(
        s.into(),
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    ))
}

pub fn dim(s: impl Into<String>) -> Span<'static> {
    Span::styled(s.into(), Style::default().fg(Color::DarkGray))
}

fn accent(s: impl Into<String>) -> Span<'static> {
    Span::styled(s.into(), Style::default().fg(Color::Yellow))
}

fn good(s: impl Into<String>) -> Span<'static> {
    Span::styled(s.into(), Style::default().fg(Color::Green))
}

fn bad(s: impl Into<String>) -> Span<'static> {
    Span::styled(s.into(), Style::default().fg(Color::Red))
}

pub fn error(message: impl Into<String>) -> Lines {
    vec![Line::from(bad(format!("error: {}", message.into())))]
}

pub fn plain(text: &str) -> Lines {
    text.lines().map(|l| Line::from(l.to_owned())).collect()
}

fn short(s: &str) -> String {
    s[s.len().saturating_sub(8)..].to_owned()
}

fn commit(c: Option<&str>) -> String {
    c.map_or("-".into(), |c| c[..c.len().min(10)].to_owned())
}

fn label<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// Markdown (packets, recovery briefs) with headings and code highlighted.
pub fn markdown(md: &str) -> Lines {
    let mut out = Vec::new();
    let mut code = false;
    for l in md.lines() {
        if l.starts_with("```") {
            code = !code;
            out.push(Line::from(dim(l.to_owned())));
        } else if code {
            out.push(Line::from(Span::styled(
                l.to_owned(),
                Style::default().fg(Color::Gray),
            )));
        } else if l.starts_with('#') {
            out.push(title(l.trim_start_matches('#').trim().to_owned()));
        } else {
            out.push(Line::from(l.to_owned()));
        }
    }
    out
}

pub fn overview(
    ov: &Result<WorkspaceOverview, String>,
    repos: &Result<Vec<RepositoryView>, String>,
    index: &Result<Vec<RepositoryIndexStatus>, String>,
    backends: &Result<Vec<BackendStatus>, String>,
    counts: (usize, usize, usize),
) -> Lines {
    let mut out = Vec::new();
    match ov {
        Ok(o) => {
            out.push(title(format!(
                "Workspace {} ({})",
                o.workspace.id, o.workspace.name
            )));
            out.push(Line::from(vec![
                dim("root "),
                Span::raw(o.workspace.root_path.display().to_string()),
                dim(format!(
                    "  schema v{}/{}  {} events",
                    o.schema.current_version, o.schema.latest_version, o.event_count
                )),
            ]));
            for w in &o.warnings {
                out.push(Line::from(accent(format!("warning: {w}"))));
            }
        }
        Err(e) => out.extend(error(e)),
    }
    let (proposed, approved, open_tasks) = counts;
    out.push(Line::from(vec![
        dim("memory "),
        Span::raw(format!("{approved} approved, ")),
        if proposed > 0 {
            accent(format!("{proposed} awaiting approval"))
        } else {
            Span::raw("0 awaiting approval")
        },
        dim(format!("   tasks {open_tasks} open")),
    ]));
    out.push(Line::default());
    out.push(title("Repositories"));
    match (repos, index) {
        (Ok(repos), index) => {
            if repos.is_empty() {
                out.push(Line::from(dim(
                    "none registered — `barnhouse repo add <path>`",
                )));
            }
            for r in repos {
                let st = index
                    .as_ref()
                    .ok()
                    .and_then(|i| i.iter().find(|s| s.repository_id == r.id));
                let fresh = st.map(|s| label(&s.freshness.state)).unwrap_or_default();
                let fresh_span = match fresh.as_str() {
                    "fresh" => good(format!("{fresh:<13}")),
                    "" => dim(format!("{:<13}", "-")),
                    _ => accent(format!("{fresh:<13}")),
                };
                let (branch, dirty) = match &r.git {
                    Some(g) => (
                        g.branch.clone().unwrap_or_else(|| "(detached)".into()),
                        !g.changes.is_clean(),
                    ),
                    None => ("-".into(), false),
                };
                let counts = st
                    .and_then(|s| s.current.as_ref())
                    .map(|c| format!("{:>6} files {:>7} symbols", c.file_count, c.symbol_count))
                    .unwrap_or_default();
                out.push(Line::from(vec![
                    Span::styled(
                        format!("  {:<18}", r.id),
                        Style::default().add_modifier(Modifier::BOLD),
                    ),
                    fresh_span,
                    Span::raw(format!(
                        "{:<16} {:<11}",
                        branch,
                        commit(r.git.as_ref().and_then(|g| g.head_commit.as_deref()))
                    )),
                    if dirty {
                        accent("dirty ")
                    } else {
                        dim("clean ")
                    },
                    dim(counts),
                ]));
                // Why the index is not fresh, and what is waiting.
                if let Some(s) = st {
                    let mut notes = Vec::new();
                    if let Some(n) = s.changed_files.filter(|n| *n > 0) {
                        notes.push(format!("{n} changed since indexing"));
                    }
                    if s.queued > 0 {
                        notes.push(format!("{} queued for refresh", s.queued));
                    }
                    if !notes.is_empty() {
                        out.push(Line::from(accent(format!("      {}", notes.join(", ")))));
                    }
                }
                if let Some(p) = &r.problem {
                    out.push(Line::from(bad(format!("      ! {p}"))));
                }
            }
        }
        (Err(e), _) => out.extend(error(e)),
    }
    out.push(Line::default());
    out.push(title("Knowledge backends"));
    match backends {
        Ok(list) => {
            for b in list {
                let health = match &b.health {
                    BackendHealth::Available => good("available"),
                    BackendHealth::Degraded(r) => accent(format!("degraded: {r}")),
                    BackendHealth::Unavailable(r) => bad(format!("unavailable: {r}")),
                };
                out.push(Line::from(vec![
                    Span::raw(format!("  {:<18}", b.descriptor.id)),
                    health,
                    dim(format!("  {}", b.descriptor.version)),
                ]));
            }
        }
        Err(e) => out.extend(error(e)),
    }
    out
}

fn kind_label(k: LinkKind) -> &'static str {
    match k {
        LinkKind::PackageImport => "package",
        LinkKind::HttpCall => "http",
    }
}

pub fn link_line(l: &RepositoryLink) -> Line<'static> {
    Line::from(vec![
        Span::styled(
            format!("{} → {}", l.from, l.to),
            Style::default().add_modifier(Modifier::BOLD),
        ),
        dim(format!("  {:<8}", kind_label(l.kind))),
        Span::raw(l.label.clone()),
        dim(format!("  ×{}", l.count)),
    ])
}

/// Repositories, then every link (inferred), with evidence when `detail`.
pub fn map(m: &WorkspaceMap, detail: bool) -> Lines {
    let mut out = map_repositories(m);
    out.push(Line::default());
    out.push(title("Links (from → to, inferred)"));
    if m.links.is_empty() {
        out.push(Line::from(dim("  none found")));
    }
    for l in &m.links {
        let mut line = link_line(l);
        line.spans.insert(0, Span::raw("  "));
        out.push(line);
        if detail {
            out.extend(link_evidence(l).into_iter().skip(1));
        }
    }
    out.push(Line::default());
    for n in &m.notes {
        out.push(Line::from(dim(format!("note: {n}"))));
    }
    out
}

/// The repositories of a map with what was found in each.
pub fn map_repositories(m: &WorkspaceMap) -> Lines {
    let mut out = vec![title("Repositories")];
    for r in &m.repositories {
        if !r.indexed {
            out.push(Line::from(vec![
                Span::raw(format!("  {:<18}", r.id)),
                accent("not indexed"),
            ]));
            continue;
        }
        let mut spans = vec![
            Span::styled(
                format!("  {:<18}", r.id),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            dim(format!(
                "{} endpoints, {} HTTP calls",
                r.endpoints, r.http_calls
            )),
        ];
        if !r.packages.is_empty() {
            spans.push(dim("  packages "));
            spans.push(Span::raw(r.packages.join(", ")));
        }
        out.push(Line::from(spans));
    }
    out
}

pub fn link_evidence(l: &RepositoryLink) -> Lines {
    let mut out = vec![link_line(l)];
    out.push(Line::from(dim(format!(
        "      {} · confidence {:.1} · {} site{}",
        l.evidence_class,
        l.confidence,
        l.count,
        if l.count == 1 { "" } else { "s" }
    ))));
    for e in &l.evidence {
        let target = match (&e.target_path, e.target_line) {
            (Some(p), Some(n)) => format!("  → {}:{p}:{n}", l.to),
            (Some(p), None) => format!("  → {}:{p}", l.to),
            _ => String::new(),
        };
        out.push(Line::from(vec![
            Span::raw(format!("      {}:{}:{}", l.from, e.path, e.line)),
            dim(format!("  {}", e.detail)),
            Span::styled(target, Style::default().fg(Color::Green)),
        ]));
    }
    if (l.count as usize) > l.evidence.len() {
        out.push(Line::from(dim(format!(
            "      … {} more",
            l.count as usize - l.evidence.len()
        ))));
    }
    out
}

pub fn search(page: &EvidencePage) -> Lines {
    let mut out = Vec::new();
    if page.items.is_empty() {
        out.push(Line::from(dim("no results")));
    }
    for (i, e) in page.items.iter().enumerate() {
        out.push(search_line(i, e));
    }
    for w in &page.warnings {
        out.push(Line::from(accent(format!("warning: {w}"))));
    }
    out
}

pub fn search_line(i: usize, e: &barnhouse_domain::knowledge::EvidenceItem) -> Line<'static> {
    let location = match (&e.path, e.lines) {
        (Some(p), Some((a, _))) => format!("{}:{p}:{a}", e.repository_id),
        (Some(p), None) => format!("{}:{p}", e.repository_id),
        (None, _) => e.repository_id.to_string(),
    };
    let mut spans = vec![
        dim(format!("{:>3} ", i + 1)),
        Span::styled(location, Style::default().fg(Color::Green)),
        Span::raw(format!("  {}", e.summary)),
        dim(format!("  [{}]", e.evidence.as_str())),
    ];
    if e.freshness.as_str() != "fresh" {
        spans.push(accent(format!(" {}", e.freshness.as_str())));
    }
    Line::from(spans)
}

fn node(n: &NodeRef) -> String {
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

pub fn trace(r: &TraceReport) -> Lines {
    let mut out = vec![Line::from(dim(format!("backend {}", r.backend)))];
    if r.steps.is_empty() {
        out.push(Line::from(dim("no relationships found")));
    }
    for s in &r.steps {
        out.push(Line::from(vec![
            dim(format!("{}{} ", "  ".repeat(usize::from(s.depth)), s.depth)),
            Span::raw(node(&s.from)),
            dim(" → "),
            Span::styled(node(&s.to), Style::default().fg(Color::Green)),
            dim(format!(
                "  {} [{}]",
                s.relationship,
                s.evidence.evidence.as_str()
            )),
        ]));
    }
    for n in &r.notes {
        out.push(Line::from(dim(format!("note: {n}"))));
    }
    for w in &r.warnings {
        out.push(Line::from(accent(format!("warning: {w}"))));
    }
    out
}

pub fn memory_line(m: &MemoryRecord) -> Line<'static> {
    let status = match m.status {
        MemoryStatus::Approved => good(format!("{:<10}", m.status.as_str())),
        MemoryStatus::Proposed => accent(format!("{:<10}", m.status.as_str())),
        _ => dim(format!("{:<10}", m.status.as_str())),
    };
    Line::from(vec![
        dim(format!("{} ", short(&m.id.to_string()))),
        status,
        dim(format!("{:<23} ", m.memory_type.as_str())),
        Span::raw(m.title.clone()),
    ])
}

pub fn memory_list(items: &[MemoryRecord]) -> Lines {
    if items.is_empty() {
        return vec![Line::from(dim("no memories"))];
    }
    items.iter().map(memory_line).collect()
}

pub fn memory_detail(d: &MemoryDetail) -> Lines {
    let m = &d.memory;
    let mut out = vec![title(m.title.clone())];
    out.push(Line::from(vec![
        dim("id "),
        Span::raw(m.id.to_string()),
        dim(format!("  v{} ", m.version)),
        Span::raw(m.status.as_str().to_owned()),
    ]));
    out.push(Line::from(vec![
        dim("type "),
        Span::raw(format!("{} ({})", m.memory_type, m.category)),
        dim("  scope "),
        Span::raw(m.scope.kind_str().to_owned()),
        dim("  verification "),
        Span::raw(m.verification.as_str().to_owned()),
    ]));
    out.push(Line::from(vec![
        dim("author "),
        Span::raw(m.author.to_string()),
    ]));
    if let Some(dec) = &m.decision {
        out.push(Line::from(vec![
            dim("decided "),
            Span::raw(format!("{} by {}", dec.at, dec.by)),
        ]));
    }
    out.push(Line::default());
    out.extend(plain(&m.content));
    if !m.sources.is_empty() {
        out.push(Line::default());
        out.push(title("Sources"));
        for s in &m.sources {
            let text = match (&s.repository_id, &s.path, &s.symbol, &s.uri, &s.note) {
                (Some(r), Some(p), Some(sym), _, _) => format!("{r}:{p}#{sym}"),
                (Some(r), Some(p), None, _, _) => format!("{r}:{p}"),
                (_, _, _, Some(u), _) => u.clone(),
                (_, _, _, _, Some(n)) => format!("note: {n}"),
                (Some(r), None, _, _, _) => {
                    format!("{r}@{}", s.commit_sha.as_deref().unwrap_or_default())
                }
                _ => "-".into(),
            };
            out.push(Line::from(format!("  {text}")));
        }
    }
    if d.history.len() > 1 {
        out.push(Line::default());
        out.push(title("History"));
        for v in &d.history {
            out.push(memory_line(v));
        }
    }
    out
}

pub fn task_line(t: &barnhouse_domain::agent::Task, focused: bool) -> Line<'static> {
    Line::from(vec![
        if focused {
            accent("* ")
        } else {
            Span::raw("  ")
        },
        dim(format!("{} ", short(&t.id.to_string()))),
        Span::raw(format!("{:<12}", t.status.as_str())),
        Span::raw(t.title.clone()),
    ])
}

pub fn tasks(list: &TaskList) -> Lines {
    if list.items.is_empty() {
        return vec![Line::from(dim(
            "no open tasks — `barnhouse task create <title> --start`",
        ))];
    }
    list.items
        .iter()
        .map(|t| task_line(t, list.focused_task_id == Some(t.id)))
        .collect()
}

pub fn task_detail(d: &TaskDetail) -> Lines {
    let t = &d.task;
    let mut out = vec![task_line(t, d.focused)];
    if let Some(desc) = &t.description {
        out.extend(plain(desc));
    }
    out.push(Line::default());
    out.push(title(format!("Checkpoints ({})", d.checkpoint_count)));
    for c in &d.checkpoints {
        out.push(Line::from(vec![
            dim(format!("  {}  {}  ", c.created_at, c.created_by)),
            Span::raw(c.summary.lines().next().unwrap_or_default().to_owned()),
        ]));
    }
    out.push(Line::default());
    out.push(title(format!("Changed files ({})", d.file_changes.len())));
    for c in d.file_changes.iter().take(30) {
        out.push(Line::from(format!(
            "  {}:{} ({}×)",
            c.repository_id, c.path, c.count
        )));
    }
    out
}

pub fn sessions(list: &[AgentSession]) -> Lines {
    if list.is_empty() {
        return vec![Line::from(dim(
            "no agent sessions recorded (Claude Code hooks or `events ingest`)",
        ))];
    }
    list.iter()
        .map(|s| {
            Line::from(vec![
                if s.status.as_str() == "active" {
                    good("● ")
                } else {
                    dim("○ ")
                },
                Span::raw(format!("{:<12} ", s.client.kind)),
                dim(format!("{} ", s.external_id)),
                dim(format!("last seen {}", s.last_seen_at)),
                Span::raw(
                    s.task_id
                        .map(|t| format!("  task {}", short(&t.to_string())))
                        .unwrap_or_default(),
                ),
            ])
        })
        .collect()
}

/// Plain text of lines (no styling), e.g. for tests and pipes.
pub fn to_plain(lines: &[Line<'_>]) -> String {
    lines
        .iter()
        .map(|l| {
            l.spans
                .iter()
                .map(|s| s.content.as_ref())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn sgr(color: Color) -> Option<&'static str> {
    Some(match color {
        Color::Red => "31",
        Color::Green => "32",
        Color::Yellow => "33",
        Color::Cyan => "36",
        Color::Gray => "37",
        Color::DarkGray => "90",
        _ => return None,
    })
}

/// Lines as text with ANSI styling (bold and the colours used above).
pub fn to_ansi(lines: &[Line<'_>]) -> String {
    let mut out = String::new();
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        for s in &l.spans {
            let mut codes = Vec::new();
            if s.style.add_modifier.contains(Modifier::BOLD) {
                codes.push("1");
            }
            if let Some(c) = s.style.fg.and_then(sgr) {
                codes.push(c);
            }
            if codes.is_empty() {
                out.push_str(&s.content);
            } else {
                out.push_str(&format!("\x1b[{}m{}\x1b[0m", codes.join(";"), s.content));
            }
        }
    }
    out
}

fn activity_label(k: barnhouse_domain::activity::ActivityKind) -> Span<'static> {
    use barnhouse_domain::activity::ActivityKind as K;
    let (text, color) = match k {
        K::SessionStarted => ("start", Color::Green),
        K::SessionEnded => ("end  ", Color::DarkGray),
        K::ContextInjected => ("given", Color::Green),
        K::ToolCall => ("call ", Color::Cyan),
        K::FileRead => ("read ", Color::Gray),
        K::FileEdit => ("edit ", Color::Yellow),
        K::ToolUsed => ("used ", Color::DarkGray),
    };
    Span::styled(
        text,
        Style::default().fg(color).add_modifier(Modifier::BOLD),
    )
}

/// `HH:MM:SS` (UTC) of a timestamp.
fn clock(t: &barnhouse_shared::Timestamp) -> String {
    let s = t.to_rfc3339();
    s.get(11..19).unwrap_or(&s).to_owned()
}

/// One timeline entry: time, who, what, on what, with what result.
pub fn activity_line(a: &barnhouse_domain::activity::ActivityEntry) -> Line<'static> {
    let e = &a.entry;
    let mut spans = vec![
        dim(format!("{} ", clock(&e.occurred_at))),
        Span::raw(format!(
            "{:<12} ",
            e.actor.chars().take(12).collect::<String>()
        )),
        activity_label(e.kind),
        Span::raw(" "),
    ];
    if let Some(t) = &e.tool {
        spans.push(Span::raw(format!(
            "{} ",
            t.trim_start_matches("barnhouse_")
        )));
    }
    if let Some(t) = &e.target {
        spans.push(Span::styled(
            format!("{t} "),
            Style::default().fg(Color::Green),
        ));
    }
    if let Some(s) = &e.summary {
        spans.push(dim(format!("“{s}” ")));
    }
    if let Some(n) = e.result_count {
        spans.push(Span::raw(format!("→ {n} ")));
    }
    if e.packet_id.is_some() {
        spans.push(accent("packet "));
    }
    if e.is_error {
        spans.push(bad("failed"));
    }
    Line::from(spans)
}

pub fn activity(entries: &[barnhouse_domain::activity::ActivityEntry]) -> Lines {
    if entries.is_empty() {
        return vec![Line::from(dim(
            "no agent activity yet (MCP tool calls and Claude Code hooks are recorded here)",
        ))];
    }
    entries.iter().map(activity_line).collect()
}

/// Every field of one entry.
pub fn activity_detail(a: &barnhouse_domain::activity::ActivityEntry) -> Lines {
    let e = &a.entry;
    let row = |k: &str, v: String| Line::from(vec![dim(format!("{k:<10}")), Span::raw(v)]);
    let mut out = vec![activity_line(a), Line::default()];
    out.push(row("when", e.occurred_at.to_rfc3339()));
    out.push(row("who", format!("{} via {}", e.actor, e.source.as_str())));
    out.push(row("what", e.kind.as_str().to_owned()));
    if let Some(t) = &e.tool {
        out.push(row("tool", t.clone()));
    }
    if let Some(t) = &e.target {
        out.push(row("target", t.clone()));
    }
    if let Some(s) = &e.summary {
        out.push(row("input", s.clone()));
    }
    if let Some(n) = e.result_count {
        out.push(row("results", n.to_string()));
    }
    if let Some(d) = e.duration_ms {
        out.push(row("took", format!("{d} ms")));
    }
    if let Some(s) = e.session_id {
        out.push(row("session", short(&s.to_string())));
    }
    if let Some(t) = e.task_id {
        out.push(row("task", short(&t.to_string())));
    }
    if let Some(p) = e.packet_id {
        out.push(row("packet", p.to_string()));
    }
    out
}

pub fn packet_line(p: &barnhouse_domain::context::PacketSummary) -> Line<'static> {
    Line::from(vec![
        dim(format!(
            "{} {} ",
            clock(&p.created_at),
            short(&p.id.to_string())
        )),
        Span::raw(format!("{:>3} items ", p.item_count)),
        dim(format!("~{}/{} tok  ", p.estimated_tokens, p.token_budget)),
        Span::raw(p.task.chars().take(60).collect::<String>()),
    ])
}

/// What a packet handed to the agent, item by item, and why.
pub fn packet_explanation(e: &barnhouse_application::PacketExplanation) -> Lines {
    let p = &e.packet;
    let mut out = vec![
        title(format!(
            "Packet {} · {}",
            short(&p.id.to_string()),
            p.request.task.trim()
        )),
        Line::from(dim(format!(
            "~{} of {} tokens · {} items · {} excluded · backends {}",
            p.estimated_tokens,
            p.token_budget,
            p.items.len(),
            p.excluded_total,
            p.backends.join(", ")
        ))),
        Line::default(),
    ];
    for i in &p.items {
        out.push(Line::from(vec![
            Span::raw(format!("{:>3}. ", i.rank)),
            dim(format!("{:.2} ", i.score.total)),
            Span::styled(i.key.clone(), Style::default().fg(Color::Green)),
            dim(format!("  ~{} tok", i.estimated_tokens)),
        ]));
        if !i.reasons.is_empty() {
            out.push(Line::from(dim(format!("       {}", i.reasons.join("; ")))));
        }
    }
    if !e.feedback.is_empty() {
        out.push(Line::default());
        out.push(title("Feedback"));
        for f in &e.feedback {
            out.push(Line::from(format!(
                "  {} {} by {}",
                f.rating, f.item_key, f.actor
            )));
        }
    }
    out
}

/// A neighbourhood (two trees) or the repository graph.
pub fn graph(g: &barnhouse_application::graph::Graph) -> Lines {
    let text = barnhouse_application::graph::render_text(g);
    let mut lines = Vec::new();
    for (i, l) in text.lines().enumerate() {
        let heading =
            (i == 0 && g.center.is_some()) || l.starts_with("Used by") || l.starts_with("Uses");
        if heading {
            lines.push(title(l.to_owned()));
        } else {
            lines.push(Line::from(l.to_owned()));
        }
    }
    lines
}
