//! `barnhouse shell`: a prompt with slash commands; results print inline,
//! in the style of chat-based terminal tools, but deterministic and
//! model-free. Plain text (no slash) searches symbols. History is kept in
//! memory only.

use std::io::{self, BufRead, Write};

use barnhouse_application::{
    ActivityService, AgentService, ContextService, KnowledgeService, MemoryService, SearchRequest,
    SearchTarget,
};
use barnhouse_context::{render_markdown, render_recovery};
use barnhouse_domain::context::ContextRequest;
use barnhouse_domain::knowledge::Direction;
use barnhouse_domain::memory::{DecisionKind, MemoryStatus};
use barnhouse_domain::ports::{GitInspector, StoreProvider};
use barnhouse_shared::CancelToken;
use ratatui::text::Line;
use rustyline::completion::{Completer, Pair};
use rustyline::highlight::Highlighter;
use rustyline::hint::Hinter;
use rustyline::validate::Validator;
use rustyline::{Context, Editor, Helper};

use crate::data::{Services, local_user};
use crate::views::{self, Lines};

/// Commands, their arguments and what they do (also drives completion).
pub const COMMANDS: &[(&str, &str, &str)] = &[
    (
        "/overview",
        "",
        "workspace, repositories, index freshness, backends",
    ),
    (
        "/map",
        "[--evidence]",
        "repositories and the links between them",
    ),
    (
        "/link",
        "<from> <to>",
        "evidence for the links from one repository to another",
    ),
    (
        "/search",
        "<text>",
        "search symbols (plain text does the same)",
    ),
    ("/files", "<text>", "search file paths"),
    (
        "/trace",
        "<target> [in|out|both]",
        "follow imports or calls (repo:path, repo:path#Symbol)",
    ),
    ("/impact", "<target>", "what depends on a file or symbol"),
    (
        "/memories",
        "[pending|approved|all]",
        "list memories (default: approved)",
    ),
    ("/memory", "<id>", "one memory with sources and history"),
    (
        "/approve",
        "<id> [reason]",
        "approve a proposed memory (you are the deciding human)",
    ),
    ("/reject", "<id> <reason>", "reject a proposed memory"),
    ("/tasks", "", "open tasks; * marks the focused one"),
    (
        "/task",
        "[id]",
        "a task with checkpoints and changed files (default: focused)",
    ),
    (
        "/recover",
        "[id]",
        "the recovery brief an agent gets at session start",
    ),
    ("/sessions", "", "agent sessions reported by hooks"),
    (
        "/activity",
        "[n]",
        "what agents asked for, were given, read and edited (default 30)",
    ),
    ("/packets", "", "context packets compiled recently"),
    (
        "/packet",
        "<id>",
        "what a packet handed over, item by item, and why",
    ),
    ("/context", "<task>", "compile a context packet for a task"),
    (
        "/explain",
        "<packet id>",
        "why a packet contains what it does",
    ),
    ("/ui", "", "open the full-screen dashboard"),
    ("/clear", "", "clear the screen"),
    ("/help", "", "this list"),
    ("/quit", "", "leave (also /exit, Ctrl-D)"),
];

/// What a command produced.
#[derive(Debug)]
pub enum Outcome {
    Lines(Lines),
    Clear,
    OpenDashboard,
    Quit,
}

pub fn help() -> Lines {
    let mut out = vec![views::title("Commands")];
    for (cmd, args, what) in COMMANDS {
        out.push(Line::from(vec![
            ratatui::text::Span::raw(format!("  {:<11}{:<26}", cmd, args)),
            views::dim(*what),
        ]));
    }
    out
}

fn usage(cmd: &str) -> Outcome {
    let args = COMMANDS
        .iter()
        .find(|(c, _, _)| *c == cmd)
        .map_or("", |(_, a, _)| *a);
    Outcome::Lines(views::error(format!("usage: {cmd} {args}")))
}

fn lines<T, E: std::fmt::Display>(r: Result<T, E>, f: impl FnOnce(T) -> Lines) -> Outcome {
    Outcome::Lines(match r {
        Ok(v) => f(v),
        Err(e) => views::error(e.to_string()),
    })
}

/// A short status line shown when the shell starts.
pub fn banner<P, G>(s: &Services<P, G>) -> Lines
where
    P: StoreProvider<Store: barnhouse_domain::ports::AllStores> + Clone,
    G: GitInspector + Clone,
{
    let snap = s.snapshot();
    let mut parts = Vec::new();
    if let Ok(o) = &snap.overview {
        parts.push(format!("workspace {}", o.workspace.id));
        parts.push(format!("{} repositories", o.configured_repositories));
    }
    if let Ok(m) = &snap.map {
        parts.push(format!("{} links", m.links.len()));
    }
    if let Ok(p) = &snap.proposed
        && !p.items.is_empty()
    {
        parts.push(format!("{} memories awaiting approval", p.items.len()));
    }
    if let Some(b) = &snap.focused_brief {
        parts.push(format!("focused task: {}", b.task.title));
    }
    vec![
        views::title("Barnhouse shell"),
        Line::from(views::dim(parts.join(" · "))),
        Line::from(views::dim(
            "Type /help for commands, plain text to search symbols, /quit to leave.",
        )),
    ]
}

/// Run one input line.
pub fn execute<P, G>(s: &Services<P, G>, input: &str) -> Outcome
where
    P: StoreProvider<Store: barnhouse_domain::ports::AllStores> + Clone,
    G: GitInspector + Clone,
{
    let input = input.trim();
    if input.is_empty() {
        return Outcome::Lines(Vec::new());
    }
    let (cmd, rest) = match input.strip_prefix('/') {
        Some(c) => {
            let (c, r) = c.split_once(char::is_whitespace).unwrap_or((c, ""));
            (format!("/{c}"), r.trim())
        }
        None => ("/search".to_owned(), input),
    };
    let l = &s.layout;
    let cancel = CancelToken::new();
    match cmd.as_str() {
        "/help" | "/?" => Outcome::Lines(help()),
        "/quit" | "/exit" | "/q" => Outcome::Quit,
        "/clear" => Outcome::Clear,
        "/ui" => Outcome::OpenDashboard,
        "/overview" | "/status" => {
            let snap = s.snapshot();
            let counts = (
                snap.proposed.as_ref().map_or(0, |m| m.items.len()),
                snap.approved.as_ref().map_or(0, |m| m.items.len()),
                snap.tasks.as_ref().map_or(0, |t| t.items.len()),
            );
            Outcome::Lines(views::overview(
                &snap.overview,
                &snap.repositories,
                &snap.index,
                &snap.backends,
                counts,
            ))
        }
        "/map" => lines(s.knowledge.map(l), |m| views::map(&m, rest == "--evidence")),
        "/link" => {
            let mut parts = rest.split_whitespace();
            let (Some(from), Some(to)) = (parts.next(), parts.next()) else {
                return usage("/link");
            };
            lines(s.knowledge.map(l), |m| {
                let found: Lines = m
                    .links
                    .iter()
                    .filter(|k| k.from.as_str() == from && k.to.as_str() == to)
                    .flat_map(views::link_evidence)
                    .collect();
                if found.is_empty() {
                    vec![Line::from(views::dim(format!(
                        "no links from {from} to {to}"
                    )))]
                } else {
                    found
                }
            })
        }
        "/search" | "/files" => {
            if rest.is_empty() {
                return usage(&cmd);
            }
            let req = SearchRequest {
                text: rest.to_owned(),
                target: if cmd == "/files" {
                    SearchTarget::Files
                } else {
                    SearchTarget::Symbols
                },
                repositories: Vec::new(),
                kinds: Vec::new(),
                languages: Vec::new(),
                path_prefix: None,
                limit: 20,
                cursor: None,
            };
            lines(s.knowledge.search(l, &req, &cancel), |p| views::search(&p))
        }
        "/trace" => {
            let mut parts = rest.split_whitespace();
            let Some(target) = parts.next() else {
                return usage("/trace");
            };
            let direction = match parts.next() {
                None | Some("out") => Direction::Outgoing,
                Some("in") => Direction::Incoming,
                Some("both") => Direction::Both,
                Some(_) => return usage("/trace"),
            };
            lines(
                s.knowledge.trace(l, target, direction, 3, 50, &cancel),
                |r| views::trace(&r),
            )
        }
        "/impact" => {
            if rest.is_empty() {
                return usage("/impact");
            }
            let targets: Vec<String> = rest.split_whitespace().map(str::to_owned).collect();
            lines(s.knowledge.impact(l, &targets, 3, 50, &cancel), |r| {
                views::trace(&r)
            })
        }
        "/memories" => {
            let statuses = match rest {
                "" | "approved" => vec![MemoryStatus::Approved],
                "pending" | "proposed" => vec![MemoryStatus::Proposed],
                "all" => MemoryStatus::ALL.to_vec(),
                _ => return usage("/memories"),
            };
            lines(s.memories(statuses, 50), |m| views::memory_list(&m.items))
        }
        "/memory" => {
            if rest.is_empty() {
                return usage("/memory");
            }
            lines(s.memory.get(l, rest), |d| views::memory_detail(&d))
        }
        "/approve" | "/reject" => {
            let (id, reason) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            let reason = Some(reason.trim().to_owned()).filter(|r| !r.is_empty());
            if id.is_empty() || (cmd == "/reject" && reason.is_none()) {
                return usage(&cmd);
            }
            let kind = if cmd == "/approve" {
                DecisionKind::Approve
            } else {
                DecisionKind::Reject
            };
            lines(s.memory.decide(l, &local_user(), id, kind, reason), |m| {
                vec![views::memory_line(&m)]
            })
        }
        "/tasks" => lines(s.agent.list_tasks(l, &[], 100), |t| views::tasks(&t)),
        "/task" => lines(
            s.agent.get_task(l, Some(rest).filter(|r| !r.is_empty())),
            |d| views::task_detail(&d),
        ),
        "/recover" => lines(
            s.agent.recover(l, Some(rest).filter(|r| !r.is_empty())),
            |b| views::markdown(&render_recovery(&b, 20_000)),
        ),
        "/sessions" => lines(s.agent.sessions(l, false, 50), |x| views::sessions(&x)),
        "/context" => {
            if rest.is_empty() {
                return usage("/context");
            }
            lines(
                s.context.compile(l, ContextRequest::new(rest), &cancel),
                |p| views::markdown(&render_markdown(&p)),
            )
        }
        "/explain" | "/packet" => {
            if rest.is_empty() {
                return usage(&cmd);
            }
            lines(s.context.explain(l, rest), |e| {
                views::packet_explanation(&e)
            })
        }
        "/packets" => lines(s.activity.packets(l, 30), |p| {
            if p.is_empty() {
                vec![Line::from(views::dim("no packets yet — /context <task>"))]
            } else {
                p.iter().map(views::packet_line).collect()
            }
        }),
        "/activity" => {
            let n = if rest.is_empty() {
                30
            } else {
                match rest.parse::<u32>() {
                    Ok(n) if (1..=1000).contains(&n) => n,
                    _ => return usage("/activity"),
                }
            };
            // Oldest first, like a log.
            lines(s.activity.recent(l, None, None, n), |mut a| {
                a.reverse();
                views::activity(&a)
            })
        }
        other => Outcome::Lines(views::error(format!(
            "unknown command `{other}`; type /help"
        ))),
    }
}

fn write_lines(out: &mut impl Write, l: &[Line<'_>], color: bool) -> io::Result<()> {
    if l.is_empty() {
        return Ok(());
    }
    let text = if color {
        views::to_ansi(l)
    } else {
        views::to_plain(l)
    };
    writeln!(out, "{text}\n")
}

/// Read commands from `input` (one per line) and print results to `out`,
/// without a prompt. Used when stdin is not a terminal.
pub fn run_batch<P, G>(
    s: &Services<P, G>,
    input: impl BufRead,
    out: &mut impl Write,
    color: bool,
) -> io::Result<()>
where
    P: StoreProvider<Store: barnhouse_domain::ports::AllStores> + Clone,
    G: GitInspector + Clone,
{
    for line in input.lines() {
        match execute(s, &line?) {
            Outcome::Lines(l) => write_lines(out, &l, color)?,
            Outcome::Quit => break,
            Outcome::Clear => {}
            Outcome::OpenDashboard => write_lines(
                out,
                &views::error("/ui needs an interactive terminal"),
                color,
            )?,
        }
    }
    Ok(())
}

struct Complete;

impl Completer for Complete {
    type Candidate = Pair;

    fn complete(
        &self,
        line: &str,
        pos: usize,
        _: &Context<'_>,
    ) -> rustyline::Result<(usize, Vec<Pair>)> {
        let head = &line[..pos];
        if !head.starts_with('/') || head.contains(char::is_whitespace) {
            return Ok((pos, Vec::new()));
        }
        let pairs = COMMANDS
            .iter()
            .filter(|(c, _, _)| c.starts_with(head))
            .map(|(c, args, _)| Pair {
                display: format!("{c} {args}"),
                replacement: format!("{c} "),
            })
            .collect();
        Ok((0, pairs))
    }
}

impl Hinter for Complete {
    type Hint = String;
}
impl Highlighter for Complete {}
impl Validator for Complete {}
impl Helper for Complete {}

/// The interactive prompt. `dashboard` opens the full-screen view (`/ui`).
pub fn run_interactive<P, G>(
    s: &Services<P, G>,
    dashboard: &mut dyn FnMut() -> io::Result<()>,
) -> io::Result<()>
where
    P: StoreProvider<Store: barnhouse_domain::ports::AllStores> + Clone,
    G: GitInspector + Clone,
{
    let mut editor: Editor<Complete, rustyline::history::MemHistory> = Editor::with_history(
        rustyline::Config::default(),
        rustyline::history::MemHistory::new(),
    )
    .map_err(io::Error::other)?;
    editor.set_helper(Some(Complete));
    let mut stdout = io::stdout();
    write_lines(&mut stdout, &banner(s), true)?;
    loop {
        let line = match editor.readline("barnhouse› ") {
            Ok(l) => l,
            Err(rustyline::error::ReadlineError::Interrupted) => continue,
            Err(rustyline::error::ReadlineError::Eof) => break,
            Err(e) => return Err(io::Error::other(e)),
        };
        if !line.trim().is_empty() {
            let _ = editor.add_history_entry(line.as_str());
        }
        match execute(s, &line) {
            Outcome::Lines(l) => write_lines(&mut stdout, &l, true)?,
            Outcome::Clear => {
                write!(stdout, "\x1b[2J\x1b[H")?;
                stdout.flush()?;
            }
            Outcome::OpenDashboard => dashboard()?,
            Outcome::Quit => break,
        }
    }
    Ok(())
}
