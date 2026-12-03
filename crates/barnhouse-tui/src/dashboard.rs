//! `barnhouse ui`: a full-screen dashboard of the workspace.
//!
//! Keys: `1`-`8` or Tab switch views · `↑`/`↓` (`k`/`j`) select ·
//! `PgUp`/`PgDn` scroll details · `r` refresh · `q` quit. Explore: `/`
//! search, `Enter` trace outgoing, `i` incoming. Memory: `t` proposed ↔
//! approved, `a` approve, `x` reject. Context: recent packets, `/` compile
//! one. Activity: live timeline of agent work, `p` pause. Graph: `g` on an
//! Explore result opens its neighbourhood; `Enter` re-centres on the
//! selected neighbour, `Backspace` goes back.

use std::io;
use std::time::Duration;

use barnhouse_application::{
    ActivityService, AgentService, ContextService, EvidencePage, KnowledgeService, MemoryService,
};
use barnhouse_context::{render_markdown, render_recovery};
use barnhouse_domain::context::ContextRequest;
use barnhouse_domain::knowledge::Direction;
use barnhouse_domain::memory::{DecisionKind, MemoryRecord, MemoryStatus};
use barnhouse_domain::ports::{GitInspector, StoreProvider};
use barnhouse_shared::CancelToken;
use ratatui::Frame;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, List, ListItem, ListState, Paragraph, Tabs, Wrap};

use crate::data::{ACTIVITY_SHOWN, SearchRequest, SearchTarget, Services, Snapshot, local_user};
use crate::views::{self, Lines};

pub const TABS: [&str; 8] = [
    "Overview", "Map", "Explore", "Memory", "Tasks", "Context", "Activity", "Graph",
];
/// The Graph view's tab index.
const GRAPH: usize = 7;
/// How often the dashboard looks for new activity.
pub const TICK: Duration = Duration::from_millis(1000);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    Normal,
    /// Typing a search query, a context task or a rejection reason.
    Input {
        purpose: Purpose,
        buffer: String,
    },
    /// Waiting for `y` to approve the memory with this id.
    ConfirmApprove(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Search,
    Context,
    Reject,
}

pub struct App<'a, P, G> {
    services: &'a Services<P, G>,
    pub snapshot: Snapshot,
    pub tab: usize,
    pub mode: Mode,
    pub quit: bool,
    pub message: Option<(String, bool)>,
    lists: [ListState; 8],
    scroll: u16,
    search: Option<EvidencePage>,
    detail: Lines,
    show_approved: bool,
    /// Live activity updates are paused.
    pub paused: bool,
    /// The Graph view's neighbourhood, and the centres visited before it.
    pub graph: Option<barnhouse_application::graph::Graph>,
    graph_history: Vec<String>,
}

impl<P, G> std::fmt::Debug for App<'_, P, G> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("App")
            .field("tab", &self.tab)
            .field("mode", &self.mode)
            .finish()
    }
}

impl<'a, P, G> App<'a, P, G>
where
    P: StoreProvider<Store: barnhouse_domain::ports::AllStores> + Clone,
    G: GitInspector + Clone,
{
    pub fn new(services: &'a Services<P, G>) -> Self {
        let mut app = Self {
            snapshot: services.snapshot(),
            services,
            tab: 0,
            mode: Mode::Normal,
            quit: false,
            message: None,
            lists: Default::default(),
            scroll: 0,
            search: None,
            detail: Vec::new(),
            show_approved: false,
            paused: false,
            graph: None,
            graph_history: Vec::new(),
        };
        for l in &mut app.lists {
            l.select(Some(0));
        }
        app.update_detail();
        app
    }

    fn memories(&self) -> &[MemoryRecord] {
        let list = if self.show_approved {
            &self.snapshot.approved
        } else {
            &self.snapshot.proposed
        };
        list.as_ref().map_or(&[], |m| m.items.as_slice())
    }

    fn list_len(&self) -> usize {
        match self.tab {
            1 => self.snapshot.map.as_ref().map_or(0, |m| m.links.len()),
            2 => self.search.as_ref().map_or(0, |p| p.items.len()),
            3 => self.memories().len(),
            4 => self.snapshot.tasks.as_ref().map_or(0, |t| t.items.len()),
            5 => self.snapshot.packets.as_ref().map_or(0, Vec::len),
            6 => self.snapshot.activity.as_ref().map_or(0, Vec::len),
            GRAPH => self.graph_neighbours().len(),
            _ => 0,
        }
    }

    /// Direct neighbours of the graph's centre: (is incoming, edge).
    fn graph_neighbours(&self) -> Vec<(bool, &barnhouse_application::graph::GraphEdge)> {
        let Some(g) = &self.graph else {
            return vec![];
        };
        let Some(c) = g.center.as_deref() else {
            return vec![];
        };
        g.edges
            .iter()
            .filter(|e| e.depth == 1 && e.to == c)
            .map(|e| (true, e))
            .chain(
                g.edges
                    .iter()
                    .filter(|e| e.depth == 1 && e.from == c)
                    .map(|e| (false, e)),
            )
            .collect()
    }

    /// Centre the Graph view on `target` (remembering the current centre).
    pub fn open_graph(&mut self, target: &str) {
        let s = self.services;
        match barnhouse_application::graph::neighbourhood(
            &s.knowledge,
            &s.layout,
            target,
            2,
            &CancelToken::new(),
        ) {
            Ok(g) => {
                if let Some(c) = self.graph.as_ref().and_then(|g| g.center.clone()) {
                    self.graph_history.push(c);
                }
                self.graph = Some(g);
                self.tab = GRAPH;
                self.lists[GRAPH].select(Some(0));
                self.update_detail();
            }
            Err(e) => self.message = Some((e.to_string(), true)),
        }
    }

    fn graph_back(&mut self) {
        if let Some(prev) = self.graph_history.pop() {
            self.graph = None;
            self.open_graph(&prev);
            // Going back does not add to the history.
            self.graph_history.pop();
        }
    }

    fn explain(&self, packet: &barnhouse_shared::Uid) -> Lines {
        let s = self.services;
        match s.context.explain(&s.layout, &packet.to_string()) {
            Ok(e) => views::packet_explanation(&e),
            Err(e) => views::error(e.to_string()),
        }
    }

    fn selected(&self) -> usize {
        self.lists[self.tab].selected().unwrap_or(0)
    }

    /// Recompute the right-hand pane for the current selection.
    fn update_detail(&mut self) {
        self.scroll = 0;
        let i = self.selected();
        let s = self.services;
        self.detail = match self.tab {
            1 => match &self.snapshot.map {
                Ok(m) => match m.links.get(i) {
                    Some(l) => {
                        let mut out = views::link_evidence(l);
                        out.push(Line::default());
                        out.extend(views::map_repositories(m));
                        out
                    }
                    None => views::map(m, false),
                },
                Err(e) => views::error(e),
            },
            3 => match self.memories().get(i) {
                Some(m) => match s.memory.get(&s.layout, &m.id.to_string()) {
                    Ok(d) => views::memory_detail(&d),
                    Err(e) => views::error(e.to_string()),
                },
                None => vec![Line::from(views::dim(if self.show_approved {
                    "No approved memories."
                } else {
                    "No proposals awaiting approval. Press t for approved memories."
                }))],
            },
            4 => match self
                .snapshot
                .tasks
                .as_ref()
                .ok()
                .and_then(|t| t.items.get(i))
            {
                Some(t) => match s.agent.recover(&s.layout, Some(&t.id.to_string())) {
                    Ok(b) => views::markdown(&render_recovery(&b, 20_000)),
                    Err(e) => views::error(e.to_string()),
                },
                None => vec![Line::from(views::dim(
                    "No open tasks. Create one with `barnhouse task create <title> --start`.",
                ))],
            },
            5 => match self.snapshot.packets.as_ref().ok().and_then(|p| p.get(i)) {
                Some(p) => self.explain(&p.id),
                None => vec![Line::from(views::dim(
                    "No packets yet. Press / and describe a task to compile one.",
                ))],
            },
            6 => match self.snapshot.activity.as_ref().ok().and_then(|a| a.get(i)) {
                Some(a) => {
                    let mut out = views::activity_detail(a);
                    if let Some(p) = a.entry.packet_id {
                        out.push(Line::default());
                        out.push(views::title("What the agent was given"));
                        out.extend(self.explain(&p));
                    }
                    out
                }
                None => views::activity(&[]),
            },
            GRAPH => match &self.graph {
                Some(g) => views::graph(g),
                None => match &self.snapshot.map {
                    Ok(m) => {
                        let mut out = vec![Line::from(views::dim(
                            "Explore: search (/), select a result and press g to see its neighbourhood.",
                        ))];
                        out.push(Line::default());
                        out.extend(views::graph(
                            &barnhouse_application::graph::repository_graph(m),
                        ));
                        out
                    }
                    Err(e) => views::error(e),
                },
            },
            _ => Vec::new(),
        };
    }

    /// Pull activity recorded since the newest entry shown. Returns whether
    /// anything new arrived.
    pub fn tick(&mut self) -> bool {
        if self.paused {
            return false;
        }
        let s = self.services;
        let Ok(current) = &mut self.snapshot.activity else {
            return false;
        };
        let after = current.first().map(|e| e.id);
        let Ok(new) = s.activity.recent(&s.layout, after, None, ACTIVITY_SHOWN) else {
            return false;
        };
        if new.is_empty() {
            return false;
        }
        let added = new.len();
        let packets = new.iter().any(|e| e.entry.packet_id.is_some());
        current.splice(0..0, new);
        current.truncate(ACTIVITY_SHOWN as usize);
        // Keep the selected entry selected unless following the newest.
        if let Some(i) = self.lists[6].selected().filter(|i| *i > 0) {
            self.lists[6].select(Some((i + added).min(current.len() - 1)));
        }
        if packets && let Ok(p) = s.activity.packets(&s.layout, 100) {
            self.snapshot.packets = Ok(p);
        }
        if let Ok(sessions) = s.agent.sessions(&s.layout, false, 50) {
            self.snapshot.sessions = Ok(sessions);
        }
        if self.tab == 6 {
            let scroll = self.scroll;
            self.update_detail();
            self.scroll = scroll;
        }
        true
    }

    pub fn refresh(&mut self) {
        self.snapshot = self.services.snapshot();
        for (i, l) in self.lists.iter_mut().enumerate() {
            if i != 2 {
                l.select(Some(0));
            }
        }
        self.update_detail();
        self.message = Some(("refreshed".into(), false));
    }

    fn set_tab(&mut self, tab: usize) {
        self.tab = tab % TABS.len();
        self.update_detail();
    }

    fn move_selection(&mut self, delta: isize) {
        let len = self.list_len();
        if len == 0 {
            return;
        }
        let i = self.selected() as isize + delta;
        self.lists[self.tab].select(Some(i.clamp(0, len as isize - 1) as usize));
        if !matches!(self.tab, 2 | GRAPH) {
            self.update_detail();
        }
    }

    /// The selected Explore result as a target string.
    fn selected_target(&self) -> Option<String> {
        let item = self
            .search
            .as_ref()
            .and_then(|p| p.items.get(self.selected()))?;
        item.native_ref.clone().or_else(|| {
            item.path
                .as_ref()
                .map(|p| format!("{}:{p}", item.repository_id))
        })
    }

    fn trace_selected(&mut self, direction: Direction) {
        let Some(target) = self.selected_target() else {
            return;
        };
        let s = self.services;
        self.scroll = 0;
        self.detail =
            match s
                .knowledge
                .trace(&s.layout, &target, direction, 3, 50, &CancelToken::new())
            {
                Ok(r) => {
                    let mut l = vec![views::title(format!("{target} ({})", direction.as_str()))];
                    l.extend(views::trace(&r));
                    l
                }
                Err(e) => views::error(e.to_string()),
            };
    }

    fn submit(&mut self, purpose: Purpose, text: String) {
        let s = self.services;
        let text = text.trim().to_owned();
        if text.is_empty() {
            return;
        }
        match purpose {
            Purpose::Search => {
                let req = SearchRequest {
                    text: text.clone(),
                    target: SearchTarget::Symbols,
                    repositories: Vec::new(),
                    kinds: Vec::new(),
                    languages: Vec::new(),
                    path_prefix: None,
                    limit: 50,
                    cursor: None,
                };
                match s.knowledge.search(&s.layout, &req, &CancelToken::new()) {
                    Ok(p) => {
                        self.message = Some((
                            format!(
                                "{} results for `{text}` — Enter traces, i incoming",
                                p.items.len()
                            ),
                            false,
                        ));
                        self.search = Some(p);
                        self.lists[2].select(Some(0));
                        self.detail = Vec::new();
                    }
                    Err(e) => self.message = Some((e.to_string(), true)),
                }
            }
            Purpose::Context => {
                match s
                    .context
                    .compile(&s.layout, ContextRequest::new(text), &CancelToken::new())
                {
                    Ok(p) => {
                        if let Ok(list) = s.activity.packets(&s.layout, 100) {
                            self.snapshot.packets = Ok(list);
                        }
                        self.lists[5].select(Some(0));
                        self.detail = views::markdown(&render_markdown(&p));
                        self.scroll = 0;
                    }
                    Err(e) => self.message = Some((e.to_string(), true)),
                }
            }
            Purpose::Reject => {
                let Some(m) = self.memories().get(self.selected()) else {
                    return;
                };
                let id = m.id.to_string();
                self.decide(&id, DecisionKind::Reject, Some(text));
            }
        }
    }

    fn decide(&mut self, id: &str, kind: DecisionKind, reason: Option<String>) {
        let s = self.services;
        match s.memory.decide(&s.layout, &local_user(), id, kind, reason) {
            Ok(m) => {
                let msg = format!("{} “{}”", m.status, m.title);
                self.refresh();
                self.message = Some((msg, false));
            }
            Err(e) => self.message = Some((e.to_string(), true)),
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.quit = true;
            return;
        }
        match std::mem::replace(&mut self.mode, Mode::Normal) {
            Mode::Input {
                purpose,
                mut buffer,
            } => match key.code {
                KeyCode::Enter => self.submit(purpose, buffer),
                KeyCode::Esc => {}
                KeyCode::Backspace => {
                    buffer.pop();
                    self.mode = Mode::Input { purpose, buffer };
                }
                KeyCode::Char(c) => {
                    buffer.push(c);
                    self.mode = Mode::Input { purpose, buffer };
                }
                _ => self.mode = Mode::Input { purpose, buffer },
            },
            Mode::ConfirmApprove(id) => {
                if key.code == KeyCode::Char('y') {
                    self.decide(&id, DecisionKind::Approve, None);
                } else {
                    self.message = Some(("approval cancelled".into(), false));
                }
            }
            Mode::Normal => self.normal_key(key),
        }
    }

    fn normal_key(&mut self, key: KeyEvent) {
        self.message = None;
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => self.quit = true,
            KeyCode::Char(c @ '1'..='8') => self.set_tab(c as usize - '1' as usize),
            KeyCode::Tab | KeyCode::Right => self.set_tab(self.tab + 1),
            KeyCode::BackTab | KeyCode::Left => self.set_tab(self.tab + TABS.len() - 1),
            KeyCode::Down | KeyCode::Char('j') => self.move_selection(1),
            KeyCode::Up | KeyCode::Char('k') => self.move_selection(-1),
            KeyCode::PageDown => self.scroll = self.scroll.saturating_add(10),
            KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(10),
            KeyCode::Char('r') => self.refresh(),
            KeyCode::Char('/') if matches!(self.tab, 2 | 5) => {
                self.mode = Mode::Input {
                    purpose: if self.tab == 2 {
                        Purpose::Search
                    } else {
                        Purpose::Context
                    },
                    buffer: String::new(),
                };
            }
            KeyCode::Enter if self.tab == 2 => self.trace_selected(Direction::Outgoing),
            KeyCode::Char('i') if self.tab == 2 => self.trace_selected(Direction::Incoming),
            KeyCode::Char('g') if self.tab == 2 => {
                if let Some(t) = self.selected_target() {
                    self.open_graph(&t);
                }
            }
            KeyCode::Enter if self.tab == GRAPH => {
                let next = self
                    .graph_neighbours()
                    .get(self.selected())
                    .map(|(inc, e)| if *inc { e.from.clone() } else { e.to.clone() });
                if let Some(t) = next {
                    self.open_graph(&t);
                }
            }
            KeyCode::Backspace if self.tab == GRAPH => self.graph_back(),
            KeyCode::Char('p') if self.tab == 6 => {
                self.paused = !self.paused;
                self.message = Some((
                    if self.paused {
                        "live updates paused"
                    } else {
                        "live updates on"
                    }
                    .into(),
                    false,
                ));
            }
            KeyCode::Char('t') if self.tab == 3 => {
                self.show_approved = !self.show_approved;
                self.lists[3].select(Some(0));
                self.update_detail();
            }
            KeyCode::Char('a') if self.tab == 3 => match self.memories().get(self.selected()) {
                Some(m) if m.status == MemoryStatus::Proposed => {
                    self.mode = Mode::ConfirmApprove(m.id.to_string());
                }
                Some(_) => self.message = Some(("only proposals can be approved".into(), true)),
                None => {}
            },
            KeyCode::Char('x')
                if self.tab == 3
                    && self
                        .memories()
                        .get(self.selected())
                        .is_some_and(|m| m.status == MemoryStatus::Proposed) =>
            {
                self.mode = Mode::Input {
                    purpose: Purpose::Reject,
                    buffer: String::new(),
                };
            }
            _ => {}
        }
    }

    pub fn draw(&mut self, frame: &mut Frame<'_>) {
        let [top, main, bottom] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Min(3),
            Constraint::Length(1),
        ])
        .areas(frame.area());
        let titles: Vec<Line<'_>> = TABS
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let badge = match i {
                    3 => self.snapshot.proposed.as_ref().map_or(0, |m| m.items.len()),
                    _ => 0,
                };
                if badge > 0 {
                    Line::from(format!("{} {t} ({badge})", i + 1))
                } else {
                    Line::from(format!("{} {t}", i + 1))
                }
            })
            .collect();
        frame.render_widget(
            Tabs::new(titles)
                .select(self.tab)
                .highlight_style(
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                )
                .divider("│"),
            top,
        );
        match self.tab {
            0 => self.draw_overview(frame, main),
            1 => {
                let items: Vec<ListItem<'_>> = match &self.snapshot.map {
                    Ok(m) => m
                        .links
                        .iter()
                        .map(|l| ListItem::new(views::link_line(l)))
                        .collect(),
                    Err(_) => Vec::new(),
                };
                self.split(frame, main, "Links (inferred)", items, "Evidence");
            }
            2 => {
                let items: Vec<ListItem<'_>> = self
                    .search
                    .as_ref()
                    .map(|p| {
                        p.items
                            .iter()
                            .enumerate()
                            .map(|(i, e)| ListItem::new(views::search_line(i, e)))
                            .collect()
                    })
                    .unwrap_or_default();
                self.split(frame, main, "Symbols (/ to search)", items, "Trace");
            }
            3 => {
                let title = if self.show_approved {
                    "Approved (t: proposals)"
                } else {
                    "Awaiting approval (t: approved) · a approve · x reject"
                };
                let items: Vec<ListItem<'_>> = self
                    .memories()
                    .iter()
                    .map(|m| ListItem::new(views::memory_line(m)))
                    .collect();
                self.split(frame, main, title, items, "Memory");
            }
            4 => {
                let items: Vec<ListItem<'_>> = match &self.snapshot.tasks {
                    Ok(t) => t
                        .items
                        .iter()
                        .map(|x| {
                            ListItem::new(views::task_line(x, t.focused_task_id == Some(x.id)))
                        })
                        .collect(),
                    Err(_) => Vec::new(),
                };
                self.split(frame, main, "Tasks (* focused)", items, "Recovery brief");
            }
            5 => {
                let items: Vec<ListItem<'_>> = match &self.snapshot.packets {
                    Ok(p) => p
                        .iter()
                        .map(|x| ListItem::new(views::packet_line(x)))
                        .collect(),
                    Err(_) => Vec::new(),
                };
                self.split(
                    frame,
                    main,
                    "Context packets (/ to compile)",
                    items,
                    "What it contains and why",
                );
            }
            GRAPH => {
                let items: Vec<ListItem<'_>> = self
                    .graph_neighbours()
                    .iter()
                    .map(|(inc, e)| {
                        let (arrow, other) = if *inc {
                            ("←", &e.from)
                        } else {
                            ("→", &e.to)
                        };
                        ListItem::new(Line::from(vec![
                            Span::raw(format!("{arrow} {other} ")),
                            views::dim(format!("{} [{}]", e.relationship, e.evidence)),
                        ]))
                    })
                    .collect();
                let title = match self.graph.as_ref().and_then(|g| g.center.as_deref()) {
                    Some(c) => format!("Neighbours of {c} · Enter re-centre · Backspace back"),
                    None => "Neighbours (Explore: g on a result)".to_owned(),
                };
                self.split(frame, main, &title, items, "Neighbourhood (2 steps)");
            }
            _ => {
                let items: Vec<ListItem<'_>> = match &self.snapshot.activity {
                    Ok(a) => a
                        .iter()
                        .map(|x| ListItem::new(views::activity_line(x)))
                        .collect(),
                    Err(_) => Vec::new(),
                };
                let title = if self.paused {
                    "Agent activity (paused · p resume)"
                } else {
                    "Agent activity (live · p pause)"
                };
                self.split(frame, main, title, items, "Detail");
            }
        }
        self.draw_footer(frame, bottom);
    }

    fn draw_overview(&self, frame: &mut Frame<'_>, area: Rect) {
        let snap = &self.snapshot;
        let counts = (
            snap.proposed.as_ref().map_or(0, |m| m.items.len()),
            snap.approved.as_ref().map_or(0, |m| m.items.len()),
            snap.tasks.as_ref().map_or(0, |t| t.items.len()),
        );
        let mut lines = views::overview(
            &snap.overview,
            &snap.repositories,
            &snap.index,
            &snap.backends,
            counts,
        );
        if let Ok(m) = &snap.map {
            lines.push(Line::default());
            lines.push(views::title(format!(
                "Repository links ({}, inferred; details in 2 Map)",
                m.links.len()
            )));
            if m.links.is_empty() {
                lines.push(Line::from(views::dim("  none found")));
            }
            for l in m.links.iter().take(12) {
                let mut line = views::link_line(l);
                line.spans.insert(0, Span::raw("  "));
                lines.push(line);
            }
        }
        lines.push(Line::default());
        lines.push(views::title(
            "Recent agent activity (details in 7 Activity)",
        ));
        match &snap.activity {
            Ok(a) => lines.extend(views::activity(&a[..a.len().min(8)])),
            Err(e) => lines.extend(views::error(e)),
        }
        lines.push(Line::default());
        lines.push(views::title("Agent sessions"));
        match &snap.sessions {
            Ok(s) => lines.extend(views::sessions(&s[..s.len().min(10)])),
            Err(e) => lines.extend(views::error(e)),
        }
        frame.render_widget(
            Paragraph::new(lines)
                .wrap(Wrap { trim: false })
                .scroll((self.scroll, 0))
                .block(Block::bordered().title("Overview")),
            area,
        );
    }

    fn split(
        &mut self,
        frame: &mut Frame<'_>,
        area: Rect,
        left_title: &str,
        items: Vec<ListItem<'_>>,
        right_title: &str,
    ) {
        let [left, right] =
            Layout::horizontal([Constraint::Percentage(45), Constraint::Percentage(55)])
                .areas(area);
        let empty = items.is_empty();
        let list = List::new(items)
            .block(Block::bordered().title(left_title.to_owned()))
            .highlight_style(
                Style::default()
                    .bg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD),
            )
            .highlight_symbol("› ");
        if empty {
            frame.render_widget(
                Paragraph::new(Line::from(views::dim("nothing here")))
                    .block(Block::bordered().title(left_title.to_owned())),
                left,
            );
        } else {
            frame.render_stateful_widget(list, left, &mut self.lists[self.tab]);
        }
        frame.render_widget(
            Paragraph::new(self.detail.clone())
                .wrap(Wrap { trim: false })
                .scroll((self.scroll, 0))
                .block(Block::bordered().title(right_title.to_owned())),
            right,
        );
    }

    fn draw_footer(&self, frame: &mut Frame<'_>, area: Rect) {
        let line = match &self.mode {
            Mode::Input { purpose, buffer } => {
                let label = match purpose {
                    Purpose::Search => "search: ",
                    Purpose::Context => "task: ",
                    Purpose::Reject => "reason for rejecting: ",
                };
                Line::from(vec![
                    Span::styled(label, Style::default().fg(Color::Yellow)),
                    Span::raw(format!("{buffer}▏")),
                    views::dim("   Enter submit · Esc cancel"),
                ])
            }
            Mode::ConfirmApprove(_) => Line::from(Span::styled(
                "Approve this memory? It becomes trusted knowledge for every agent. y/N",
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            )),
            Mode::Normal => match &self.message {
                Some((m, true)) => {
                    Line::from(Span::styled(m.clone(), Style::default().fg(Color::Red)))
                }
                Some((m, false)) => {
                    Line::from(Span::styled(m.clone(), Style::default().fg(Color::Green)))
                }
                None => Line::from(views::dim(
                    "1-7/Tab views · ↑↓ select · PgUp/PgDn scroll · r refresh · q quit",
                )),
            },
        };
        frame.render_widget(Paragraph::new(line), area);
    }
}

/// Run the dashboard on the terminal until the user quits.
pub fn run<P, G>(services: &Services<P, G>) -> io::Result<()>
where
    P: StoreProvider<Store: barnhouse_domain::ports::AllStores> + Clone,
    G: GitInspector + Clone,
{
    let mut app = App::new(services);
    let mut terminal = ratatui::try_init()?;
    let result = (|| {
        while !app.quit {
            terminal.draw(|f| app.draw(f))?;
            // Wake up periodically to pull new agent activity.
            if !event::poll(TICK)? {
                app.tick();
                continue;
            }
            if let Event::Key(key) = event::read()?
                && key.kind == KeyEventKind::Press
            {
                app.handle_key(key);
            }
        }
        Ok(())
    })();
    ratatui::restore();
    result
}
