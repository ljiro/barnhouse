//! Graph views (ADR 0022): the neighbourhood of a file or symbol (what it
//! depends on and what depends on it) and the repository graph, as data for
//! the terminal (text, dashboard) and Graphviz DOT. Built from the knowledge
//! service's traces and the workspace map; nothing new is stored.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use barnhouse_domain::knowledge::{Direction, NodeRef, TraceStep};
use barnhouse_domain::map::WorkspaceMap;
use barnhouse_shared::CancelToken;
use barnhouse_workspace::WorkspaceLayout;
use serde::Serialize;

use crate::error::AppResult;
use crate::knowledge::KnowledgeService;

/// Edges kept per direction.
pub const MAX_EDGES: u32 = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    Repository,
    File,
    Symbol,
    /// A package outside the workspace, or a backend-only node.
    External,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GraphNode {
    /// Target string usable with `trace`/`graph` (`repo:path`,
    /// `repo:path#Symbol`, a repository id, or the backend's reference).
    pub id: String,
    pub label: String,
    pub kind: NodeKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GraphEdge {
    pub from: String,
    pub to: String,
    /// `IMPORTS`, `CALLS`, `package`, `http`, …
    pub relationship: String,
    /// Distance from the centre (neighbourhoods); 1 for the repository graph.
    pub depth: u8,
    /// `derived`, `inferred`, …
    pub evidence: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    /// Repository graph: number of import or call sites.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Graph {
    /// The node the neighbourhood is around; `None` for the repository graph.
    pub center: Option<String>,
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    /// An edge list was cut at [`MAX_EDGES`].
    pub truncated: bool,
    pub notes: Vec<String>,
}

impl Graph {
    pub fn node(&self, id: &str) -> Option<&GraphNode> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// Edges into the centre's side (callers, importers), nearest first.
    pub fn incoming(&self) -> Vec<&GraphEdge> {
        let Some(c) = &self.center else {
            return vec![];
        };
        self.side(c, false)
    }

    /// Edges out of the centre's side (callees, imports), nearest first.
    pub fn outgoing(&self) -> Vec<&GraphEdge> {
        let Some(c) = &self.center else {
            return vec![];
        };
        self.side(c, true)
    }

    /// Edges reachable from the centre in one direction, ordered by depth.
    fn side(&self, center: &str, out: bool) -> Vec<&GraphEdge> {
        let mut reached = vec![center.to_owned()];
        let mut result: Vec<&GraphEdge> = Vec::new();
        for depth in 1..=u8::MAX {
            let layer: Vec<&GraphEdge> = self
                .edges
                .iter()
                .filter(|e| e.depth == depth)
                .filter(|e| {
                    let near = if out { &e.from } else { &e.to };
                    reached.contains(near)
                })
                .filter(|e| !result.iter().any(|r| std::ptr::eq(*r, *e)))
                .collect();
            if layer.is_empty() {
                break;
            }
            for e in &layer {
                reached.push(if out { e.to.clone() } else { e.from.clone() });
            }
            result.extend(layer);
        }
        result
    }
}

/// The target string and label of a trace node.
pub fn node_of(n: &NodeRef) -> GraphNode {
    match n {
        NodeRef::File {
            repository_id,
            path,
        } => GraphNode {
            id: format!("{repository_id}:{path}"),
            label: format!("{repository_id}:{path}"),
            kind: NodeKind::File,
        },
        NodeRef::Symbol {
            repository_id,
            qualified_name,
            path,
        } => GraphNode {
            id: match path {
                Some(p) => format!("{repository_id}:{p}#{qualified_name}"),
                None => format!("{repository_id}#{qualified_name}"),
            },
            label: qualified_name.clone(),
            kind: NodeKind::Symbol,
        },
        NodeRef::External { native_ref, .. } => GraphNode {
            id: native_ref.clone(),
            label: native_ref
                .strip_prefix("package:")
                .unwrap_or(native_ref)
                .to_owned(),
            kind: NodeKind::External,
        },
    }
}

fn edge_of(s: &TraceStep) -> GraphEdge {
    GraphEdge {
        from: node_of(&s.from).id,
        to: node_of(&s.to).id,
        relationship: s.relationship.clone(),
        depth: s.depth,
        evidence: s.evidence.evidence.to_string(),
        line: s.evidence.lines.map(|(l, _)| l),
        count: None,
    }
}

/// What `target` depends on and what depends on it, `depth` steps each way.
pub fn neighbourhood(
    knowledge: &impl KnowledgeService,
    layout: &WorkspaceLayout,
    target: &str,
    depth: u8,
    cancel: &CancelToken,
) -> AppResult<Graph> {
    let out = knowledge.trace(
        layout,
        target,
        Direction::Outgoing,
        depth,
        MAX_EDGES,
        cancel,
    )?;
    let inc = knowledge.trace(
        layout,
        target,
        Direction::Incoming,
        depth,
        MAX_EDGES,
        cancel,
    )?;
    let truncated = out.steps.len() >= MAX_EDGES as usize || inc.steps.len() >= MAX_EDGES as usize;
    let mut nodes: BTreeMap<String, GraphNode> = BTreeMap::new();
    let mut edges: Vec<GraphEdge> = Vec::new();
    let mut center = None;
    for s in out.steps.iter().chain(&inc.steps) {
        let (from, to) = (node_of(&s.from), node_of(&s.to));
        if s.depth == 1 && center.is_none() {
            // The centre is the start of the first outgoing step or the end
            // of the first incoming one, in the backend's normalized form.
            center = Some(if out.steps.first().is_some_and(|f| std::ptr::eq(f, s)) {
                from.id.clone()
            } else {
                to.id.clone()
            });
        }
        nodes.entry(from.id.clone()).or_insert(from);
        nodes.entry(to.id.clone()).or_insert(to);
        let e = edge_of(s);
        if !edges.contains(&e) {
            edges.push(e);
        }
    }
    let center = center.unwrap_or_else(|| target.to_owned());
    if !nodes.contains_key(&center) {
        let kind = if center.contains('#') {
            NodeKind::Symbol
        } else {
            NodeKind::File
        };
        nodes.insert(
            center.clone(),
            GraphNode {
                id: center.clone(),
                label: center.rsplit('#').next().unwrap_or(&center).to_owned(),
                kind,
            },
        );
    }
    let mut notes = out.notes;
    for n in inc
        .notes
        .into_iter()
        .chain(out.warnings)
        .chain(inc.warnings)
    {
        if !notes.contains(&n) {
            notes.push(n);
        }
    }
    Ok(Graph {
        center: Some(center),
        nodes: nodes.into_values().collect(),
        edges,
        truncated,
        notes,
    })
}

/// Repositories and the inferred links between them.
pub fn repository_graph(map: &WorkspaceMap) -> Graph {
    let nodes = map
        .repositories
        .iter()
        .map(|r| GraphNode {
            id: r.id.to_string(),
            label: r.id.to_string(),
            kind: NodeKind::Repository,
        })
        .collect();
    let edges = map
        .links
        .iter()
        .map(|l| GraphEdge {
            from: l.from.to_string(),
            to: l.to.to_string(),
            relationship: format!("{} {}", l.kind.as_str(), l.label),
            depth: 1,
            evidence: l.evidence_class.clone(),
            line: None,
            count: Some(l.count),
        })
        .collect();
    Graph {
        center: None,
        nodes,
        edges,
        truncated: false,
        notes: map.notes.clone(),
    }
}

fn dot_quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Graphviz DOT. Inferred edges are dashed; the centre is bold.
pub fn to_dot(g: &Graph) -> String {
    let mut s = String::from(
        "digraph barnhouse {\n  rankdir=LR;\n  node [shape=box, fontname=\"Helvetica\"];\n",
    );
    for n in &g.nodes {
        let shape = match n.kind {
            NodeKind::Repository => "folder",
            NodeKind::File => "note",
            NodeKind::Symbol => "box",
            NodeKind::External => "ellipse",
        };
        let bold = if g.center.as_deref() == Some(n.id.as_str()) {
            ", style=bold"
        } else {
            ""
        };
        let _ = writeln!(
            s,
            "  {} [label={}, shape={shape}{bold}];",
            dot_quote(&n.id),
            dot_quote(&n.label)
        );
    }
    for e in &g.edges {
        let label = match e.count {
            Some(c) => format!("{} ×{c}", e.relationship),
            None => e.relationship.clone(),
        };
        let style = if e.evidence == "inferred" {
            ", style=dashed"
        } else {
            ""
        };
        let _ = writeln!(
            s,
            "  {} -> {} [label={}{style}];",
            dot_quote(&e.from),
            dot_quote(&e.to),
            dot_quote(&label)
        );
    }
    s.push_str("}\n");
    s
}

/// A neighbourhood as two trees (each step under the node it continues
/// from), or the repository graph as links.
pub fn render_text(g: &Graph) -> String {
    fn tree(
        g: &Graph,
        node: &str,
        depth: u8,
        incoming: bool,
        seen: &mut Vec<String>,
        out: &mut String,
    ) -> usize {
        let mut n = 0;
        let next: Vec<&GraphEdge> = g
            .edges
            .iter()
            .filter(|e| {
                e.depth == depth
                    && if incoming {
                        e.to == node
                    } else {
                        e.from == node
                    }
            })
            .collect();
        for e in next {
            let other = if incoming { &e.from } else { &e.to };
            let at = e.line.map(|l| format!(" :{l}")).unwrap_or_default();
            let _ = writeln!(
                out,
                "{}{} {other}  {}{at}  [{}]",
                "  ".repeat(usize::from(depth)),
                if incoming { "←" } else { "→" },
                e.relationship,
                e.evidence
            );
            n += 1;
            if !seen.contains(other) {
                seen.push(other.clone());
                n += tree(g, other, depth + 1, incoming, seen, out);
            }
        }
        n
    }
    let mut s = String::new();
    match &g.center {
        Some(c) => {
            let _ = writeln!(s, "{c}");
            for (incoming, title) in [(true, "Used by"), (false, "Uses")] {
                let mut body = String::new();
                let n = tree(g, c, 1, incoming, &mut vec![c.clone()], &mut body);
                let _ = writeln!(s, "\n{title} ({n}):");
                s.push_str(if n == 0 { "  nothing found\n" } else { &body });
            }
        }
        None => {
            let _ = writeln!(s, "{} repositories, {} links", g.nodes.len(), g.edges.len());
            for e in &g.edges {
                let _ = writeln!(
                    s,
                    "  {} → {}  {} ×{}  [{}]",
                    e.from,
                    e.to,
                    e.relationship,
                    e.count.unwrap_or(0),
                    e.evidence
                );
            }
            for n in &g.nodes {
                if !g.edges.iter().any(|e| e.from == n.id || e.to == n.id) {
                    let _ = writeln!(s, "  {} (no links)", n.id);
                }
            }
        }
    }
    if g.truncated {
        let _ = writeln!(s, "… cut at {} edges per direction", MAX_EDGES);
    }
    s
}

#[cfg(test)]
#[path = "graph_tests.rs"]
mod tests;
