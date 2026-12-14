//! Terse text for clients that also receive `structuredContent` (ADR 0029):
//! one line per result and a footer, written from the same (slimmed) JSON
//! so the two never disagree. Older clients get the JSON as text.

use std::fmt::Write as _;

use serde_json::{Value, json};

fn str_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

fn lines_of(v: &Value) -> Option<String> {
    let l = v.get("lines")?.as_array()?;
    let (a, b) = (l.first()?.as_u64()?, l.get(1)?.as_u64()?);
    Some(if a == b {
        format!("L{a}")
    } else {
        format!("L{a}-{b}")
    })
}

/// Marks that change how far to trust an item.
fn marks(v: &Value) -> String {
    let mut t = Vec::new();
    if let Some(class) = str_of(v, "evidence").filter(|c| *c != "observed" && *c != "derived") {
        t.push(class.to_owned());
    }
    if let Some(f) = str_of(v, "freshness") {
        t.push(f.to_owned());
    }
    if let Some(b) = str_of(v, "backend") {
        t.push(format!("via {b}"));
    }
    if t.is_empty() {
        String::new()
    } else {
        format!(" ({})", t.join(", "))
    }
}

/// Warnings and the cursor for the next page.
fn footer(s: &mut String, v: &Value, count: usize, noun: &str) {
    let _ = write!(s, "{noun}: {count}");
    if let Some(b) = v.get("budget") {
        match b.get("total").and_then(Value::as_u64) {
            Some(total) => {
                let _ = write!(s, " of {total}");
            }
            None => s.push_str(" (at least; total unknown)"),
        }
    }
    if let Some(c) = str_of(v, "next_cursor") {
        let _ = write!(s, "; more with cursor \"{c}\"");
    }
    s.push('\n');
    for w in v
        .get("warnings")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        let _ = writeln!(s, "warning: {w}");
    }
}

/// A symbol summary is `kind qualified.name — signature` and its ref ends in
/// `#qualified.name`: drop the name from the summary. A file summary is
/// `language file (parsed)` (the usual status; there is no `indexed`): drop it (other
/// statuses are worth reading).
fn without_repeated_name(at: &str, summary: &str) -> String {
    if summary
        .strip_suffix(" file (parsed)")
        .is_some_and(|lang| !lang.contains(' '))
    {
        return String::new();
    }
    if let Some((kind, rest)) = summary.split_once(' ') {
        for (i, _) in at.match_indices('#') {
            let name = &at[i + 1..];
            if let Some(after) = rest.strip_prefix(name)
                && (after.is_empty() || after.starts_with(' '))
            {
                return format!("{kind}{after}");
            }
        }
    }
    summary.to_owned()
}

/// Search and lookup pages: `ref L1-9 summary (marks)`.
pub fn evidence_page(v: &Value) -> String {
    let mut s = String::new();
    let items = v.get("items").and_then(Value::as_array);
    for item in items.into_iter().flatten() {
        let at = match (str_of(item, "native_ref"), str_of(item, "repository_id")) {
            (Some(r), _) => r.to_owned(),
            (None, Some(repo)) => match str_of(item, "path") {
                Some(p) => format!("{repo}:{p}"),
                None => repo.to_owned(),
            },
            (None, None) => continue,
        };
        let lines = lines_of(item).map(|l| format!(" {l}")).unwrap_or_default();
        let summary = str_of(item, "summary").unwrap_or_default();
        let summary = without_repeated_name(&at, summary);
        let sep = if summary.is_empty() { "" } else { " " };
        let _ = writeln!(s, "{at}{lines}{sep}{summary}{}", marks(item));
    }
    footer(&mut s, v, items.map_or(0, Vec::len), "results");
    s
}

fn node(v: &Value) -> String {
    let repo = str_of(v, "repository_id").unwrap_or_default();
    match str_of(v, "kind") {
        Some("symbol") => match str_of(v, "path") {
            Some(p) => format!(
                "{repo}:{p}#{}",
                str_of(v, "qualified_name").unwrap_or_default()
            ),
            None => format!("{repo}#{}", str_of(v, "qualified_name").unwrap_or_default()),
        },
        Some("external") => format!("external:{}", str_of(v, "native_ref").unwrap_or_default()),
        _ => format!("{repo}:{}", str_of(v, "path").unwrap_or_default()),
    }
}

/// One trace edge with the lines it was seen at.
struct Edge {
    from: String,
    to: String,
    relationship: String,
    depth: u64,
    marks: String,
    lines: Vec<String>,
}

impl Edge {
    fn at(&self) -> String {
        if self.lines.is_empty() {
            String::new()
        } else {
            format!(" {}", self.lines.join(", "))
        }
    }
}

/// Trace and impact: `from -> to RELATIONSHIP d1 L3, L5 (marks)`; steps that
/// differ only by line share a line, and consecutive edges that share an
/// endpoint, relationship and depth are listed under it:
/// `to <- RELATIONSHIP d1:` then one indented `from L3` per edge (or
/// `from -> RELATIONSHIP d1:` and the targets, whichever endpoint has fewer
/// distinct nodes).
pub fn trace(v: &Value) -> String {
    let mut s = String::new();
    let steps = v.get("steps").and_then(Value::as_array);
    // In first-seen order.
    let mut edges: Vec<Edge> = Vec::new();
    for step in steps.into_iter().flatten() {
        let e = step.get("evidence").cloned().unwrap_or(Value::Null);
        let (from, to) = (node(&step["from"]), node(&step["to"]));
        let relationship = str_of(step, "relationship").unwrap_or_default();
        let depth = step.get("depth").and_then(Value::as_u64).unwrap_or(0);
        let mut m = marks(&e);
        if let Some(path) = str_of(step, "path_evidence").filter(|c| *c != "derived") {
            let _ = write!(m, " (path {path})");
        }
        let line = lines_of(&e);
        match edges.iter_mut().find(|x| {
            x.from == from
                && x.to == to
                && x.relationship == relationship
                && x.depth == depth
                && x.marks == m
        }) {
            Some(x) => x.lines.extend(line),
            None => edges.push(Edge {
                from,
                to,
                relationship: relationship.to_owned(),
                depth,
                marks: m,
                lines: line.into_iter().collect(),
            }),
        }
    }
    let distinct = |f: fn(&Edge) -> &str| {
        edges
            .iter()
            .map(f)
            .collect::<std::collections::HashSet<_>>()
            .len()
    };
    let by_to = distinct(|e| &e.to) <= distinct(|e| &e.from);
    let pivot = |e: &Edge| -> (String, String, u64) {
        let node = if by_to { &e.to } else { &e.from };
        (node.clone(), e.relationship.clone(), e.depth)
    };
    let mut i = 0;
    while i < edges.len() {
        let key = pivot(&edges[i]);
        let run = edges[i..].iter().take_while(|e| pivot(e) == key).count();
        let group = &edges[i..i + run];
        if run == 1 {
            let e = &group[0];
            let _ = writeln!(
                s,
                "{} -> {} {} d{}{}{}",
                e.from,
                e.to,
                e.relationship,
                e.depth,
                e.at(),
                e.marks
            );
        } else {
            let arrow = if by_to { "<-" } else { "->" };
            let _ = writeln!(s, "{} {arrow} {} d{}:", key.0, key.1, key.2);
            for e in group {
                let other = if by_to { &e.from } else { &e.to };
                let _ = writeln!(s, "  {other}{}{}", e.at(), e.marks);
            }
        }
        i += run;
    }
    footer(&mut s, v, steps.map_or(0, Vec::len), "steps");
    for n in v
        .get("notes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        let _ = writeln!(s, "note: {n}");
    }
    s
}

/// Said on the footer when a trace stopped at its step limit.
pub fn limit_hint(steps: usize, limit: u32) -> Option<&'static str> {
    (steps >= limit as usize)
        .then_some(" (limit; raise `limit` ≤200, lower `depth` or narrow the target)")
}

/// Put `hint` at the end of the `steps: N` footer line.
pub fn with_footer_hint(text: &str, hint: &str) -> String {
    let mut out = String::with_capacity(text.len() + hint.len());
    let mut done = false;
    for line in text.split_inclusive('\n') {
        match line.strip_suffix('\n') {
            Some(l) if !done && l.starts_with("steps: ") => {
                done = true;
                out.push_str(l);
                out.push_str(hint);
                out.push('\n');
            }
            _ => out.push_str(line),
        }
    }
    out
}

/// A memory source in `memory propose --source` syntax.
fn source_ref(src: &Value) -> Option<String> {
    if let Some(uri) = str_of(src, "uri") {
        return Some(uri.to_owned());
    }
    let repo = str_of(src, "repository_id");
    let path = str_of(src, "path");
    let base = match (repo, path) {
        (Some(r), Some(p)) => format!("{r}:{p}"),
        (Some(r), None) => r.to_owned(),
        _ => return str_of(src, "note").map(|n| format!("note: {n}")),
    };
    Some(match (str_of(src, "symbol"), lines_of(src)) {
        (Some(sym), _) => format!("{base}#{sym}"),
        (None, Some(l)) => format!("{base}:{}", l.trim_start_matches('L')),
        (None, None) => base,
    })
}

/// `memory_search` items reduced to what an agent uses; `memory_get` has
/// the full record.
pub fn memory_list(v: &Value) -> Value {
    let items: Vec<Value> = v
        .get("items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|m| {
            // Status always: approved and proposed must never be confused.
            let mut out = json!({
                "id": m["id"],
                "type": m["memory_type"],
                "status": m["status"],
                "title": m["title"],
                "content": m["content"],
            });
            if m["lineage_id"] != m["id"] {
                out["lineage_id"] = m["lineage_id"].clone();
            }
            if str_of(m, "verification") != Some("verified") {
                out["verification"] = m["verification"].clone();
            }
            if !m["confidence"].is_null() {
                out["confidence"] = m["confidence"].clone();
            }
            let sources: Vec<String> = m
                .get("sources")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(source_ref)
                .collect();
            if !sources.is_empty() {
                out["sources"] = json!(sources);
            }
            out
        })
        .collect();
    let mut out = json!({ "items": items });
    if let Some(c) = v.get("next_cursor").filter(|c| !c.is_null()) {
        out["next_cursor"] = c.clone();
    }
    if let Some(n) = v.get("note").filter(|n| !n.is_null()) {
        out["note"] = n.clone();
    }
    out
}

/// The last 8 characters of an id: memory lookups accept the last 6 or more.
fn short_id(id: &str) -> &str {
    id.char_indices().rev().nth(7).map_or(id, |(i, _)| &id[i..])
}

/// `- title (type, status, verification) [id]: content · sources`.
pub fn memories(v: &Value) -> String {
    let mut s = String::new();
    let items = v.get("items").and_then(Value::as_array);
    for m in items.into_iter().flatten() {
        let mut tags = vec![str_of(m, "type").unwrap_or_default().replace('_', " ")];
        for k in ["status", "verification"] {
            if let Some(t) = str_of(m, k) {
                tags.push(t.to_owned());
            }
        }
        let sources = m
            .get("sources")
            .and_then(Value::as_array)
            .map(|a| {
                let refs: Vec<&str> = a.iter().filter_map(Value::as_str).collect();
                format!(" · sources: {}", refs.join(", "))
            })
            .unwrap_or_default();
        let _ = writeln!(
            s,
            "- {} ({}) [{}]: {}{sources}",
            str_of(m, "title").unwrap_or_default(),
            tags.join(", "),
            short_id(str_of(m, "id").unwrap_or_default()),
            str_of(m, "content").unwrap_or_default().trim()
        );
    }
    if let Some(n) = str_of(v, "note") {
        let _ = writeln!(s, "note: {n}");
    }
    footer(&mut s, v, items.map_or(0, Vec::len), "memories");
    s
}

/// `YYYY-MM-DD` of an RFC 3339 timestamp.
fn date(v: &Value, key: &str) -> Option<String> {
    str_of(v, key).map(|t| t.get(..10).unwrap_or(t).to_owned())
}

/// `- id [status] title (repos) updated date`, `*` marks the focused task.
pub fn task_list(v: &Value) -> String {
    let mut s = String::new();
    let focus = str_of(v, "focused_task_id");
    let items = v.get("items").and_then(Value::as_array);
    for t in items.into_iter().flatten() {
        let id = str_of(t, "id").unwrap_or_default();
        let repos: Vec<&str> = string_list(t, "repositories");
        let repos = if repos.is_empty() {
            String::new()
        } else {
            format!(" ({})", repos.join(", "))
        };
        let _ = writeln!(
            s,
            "{} {} [{}] {}{repos}, updated {}",
            if focus == Some(id) { "*" } else { "-" },
            short_id(id),
            str_of(t, "status").unwrap_or_default(),
            str_of(t, "title").unwrap_or_default(),
            date(t, "updated_at").unwrap_or_default()
        );
    }
    let _ = writeln!(s, "tasks: {}", items.map_or(0, Vec::len));
    s
}

fn string_list<'a>(v: &'a Value, key: &str) -> Vec<&'a str> {
    v.get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

/// One task: header, checkpoints with their next steps, files grouped by
/// directory, and a session count.
pub fn task_detail(v: &Value) -> String {
    let mut s = String::new();
    let t = &v["task"];
    let _ = write!(
        s,
        "{} [{}] {}",
        short_id(str_of(t, "id").unwrap_or_default()),
        str_of(t, "status").unwrap_or_default(),
        str_of(t, "title").unwrap_or_default()
    );
    if v["focused"] == json!(true) {
        s.push_str(" (focused)");
    }
    s.push('\n');
    let repos = string_list(t, "repositories");
    if !repos.is_empty() {
        let _ = writeln!(s, "repositories: {}", repos.join(", "));
    }
    for (label, key) in [("description", "description"), ("outcome", "outcome")] {
        if let Some(text) = str_of(t, key).map(str::trim).filter(|x| !x.is_empty()) {
            let _ = writeln!(s, "{label}: {text}");
        }
    }
    let checkpoints = v.get("checkpoints").and_then(Value::as_array);
    for c in checkpoints.into_iter().flatten() {
        let _ = writeln!(
            s,
            "checkpoint {}: {}",
            date(c, "created_at").unwrap_or_default(),
            str_of(c, "summary").unwrap_or_default().trim()
        );
        let next = string_list(c, "next_steps");
        if !next.is_empty() {
            let _ = writeln!(s, "  next: {}", next.join("; "));
        }
    }
    let shown = checkpoints.map_or(0, Vec::len);
    let count = v["checkpoint_count"].as_u64().unwrap_or(0);
    if count > shown as u64 {
        let _ = writeln!(s, "({shown} of {count} checkpoints shown)");
    }
    // Aggregated per session: a file can appear once for each.
    let mut files: Vec<(&str, &str)> = Vec::new();
    for f in v
        .get("file_changes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let at = (
            str_of(f, "repository_id").unwrap_or_default(),
            str_of(f, "path").unwrap_or_default(),
        );
        if !files.contains(&at) {
            files.push(at);
        }
    }
    if !files.is_empty() {
        let _ = writeln!(s, "files: {}", grouped_files(&files));
    }
    let sessions = v.get("sessions").and_then(Value::as_array);
    let n = sessions.map_or(0, Vec::len);
    if n > 0 {
        let last = sessions
            .into_iter()
            .flatten()
            .filter_map(|x| date(x, "last_seen_at"))
            .max()
            .unwrap_or_default();
        let _ = writeln!(
            s,
            "{n} session{}, last {last}",
            if n == 1 { "" } else { "s" }
        );
    }
    s
}

/// `repo:dir/ a, b; repo:other/ c`: the repository and directory once per
/// group, groups in order of first appearance.
fn grouped_files(paths: &[(&str, &str)]) -> String {
    let mut groups: Vec<(String, Vec<&str>)> = Vec::new();
    for (repo, path) in paths {
        let (dir, name) = match path.rsplit_once('/') {
            Some((dir, name)) => (format!("{repo}:{dir}/"), name),
            None => (format!("{repo}:"), *path),
        };
        match groups.iter_mut().find(|(g, _)| *g == dir) {
            Some((_, names)) => names.push(name),
            None => groups.push((dir, vec![name])),
        }
    }
    groups
        .iter()
        .map(|(dir, names)| format!("{dir} {}", names.join(", ")))
        .collect::<Vec<_>>()
        .join("; ")
}

/// `workspace_overview` without absolute paths or the migration list.
pub fn overview(v: &Value) -> Value {
    let schema = &v["schema"];
    let mut out = json!({
        "workspace": { "id": v["workspace"]["id"], "name": v["workspace"]["name"] },
        "configured_repositories": v["configured_repositories"],
        "schema": format!(
            "{}/{}",
            schema["current_version"].as_u64().unwrap_or(0),
            schema["latest_version"].as_u64().unwrap_or(0)
        ),
    });
    // Every `repo:path` target needs an id: list them with their index state.
    if let Some(repos) = v["repositories"].as_array() {
        out["repositories"] = repos
            .iter()
            .map(|r| {
                let state = r["indexed_commit"].as_str().map_or_else(
                    || "never indexed".to_owned(),
                    |c| format!("indexed {}", c.get(..7).unwrap_or(c)),
                );
                json!({ "id": r["id"], "state": state })
            })
            .collect();
    }
    if v["warnings"].as_array().is_some_and(|w| !w.is_empty()) {
        out["warnings"] = v["warnings"].clone();
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn evidence_lines_and_footer() {
        let page = json!({
            "items": [
                { "native_ref": "r:a.ts#f", "repository_id": "r", "path": "a.ts", "lines": [3, 9],
                  "evidence": "observed", "summary": "function f — f(x)" },
                { "repository_id": "r", "path": "b.ts", "evidence": "inferred",
                  "freshness": "stale", "summary": "file b.ts" }
            ],
            "next_cursor": "2", "warnings": ["slow backend"]
        });
        assert_eq!(
            evidence_page(&page),
            "r:a.ts#f L3-9 function — f(x)\nr:b.ts file b.ts (inferred, stale)\n\
             results: 2; more with cursor \"2\"\nwarning: slow backend\n"
        );
    }

    #[test]
    fn symbol_name_is_not_repeated() {
        let at = "r:a.ts#A.f";
        assert_eq!(
            without_repeated_name(at, "method A.f — f(x)"),
            "method — f(x)"
        );
        assert_eq!(without_repeated_name(at, "method A.f"), "method");
        // Another symbol sharing the prefix, or no name at all: unchanged.
        assert_eq!(
            without_repeated_name(at, "method A.fx — fx()"),
            "method A.fx — fx()"
        );
        assert_eq!(without_repeated_name("r:a.ts", "ts file"), "ts file");
        assert_eq!(
            without_repeated_name("r:a.ts", "typescript file (parsed)"),
            ""
        );
        assert_eq!(
            without_repeated_name("r:a.ts", "typescript file (unsupported)"),
            "typescript file (unsupported)"
        );
    }

    #[test]
    fn trace_steps_as_lines() {
        let report = json!({ "steps": [{
            "from": { "kind": "file", "repository_id": "r", "path": "a.ts" },
            "to": { "kind": "symbol", "repository_id": "r", "path": "b.ts", "qualified_name": "B.f" },
            "relationship": "CALLS", "depth": 1,
            "evidence": { "lines": [4, 4], "evidence": "inferred" }
        }, {
            "from": { "kind": "file", "repository_id": "r", "path": "a.ts" },
            "to": { "kind": "symbol", "repository_id": "r", "path": "b.ts", "qualified_name": "B.f" },
            "relationship": "CALLS", "depth": 1,
            "evidence": { "lines": [9, 9], "evidence": "inferred" }
        }]});
        assert_eq!(
            trace(&report),
            "r:a.ts -> r:b.ts#B.f CALLS d1 L4, L9 (inferred)\nsteps: 2\n"
        );
        // Edges into one node share a header, in either direction.
        let into = |from: &str, line: u64| {
            json!({
                "from": { "kind": "file", "repository_id": "r", "path": from },
                "to": { "kind": "file", "repository_id": "r", "path": "z.ts" },
                "relationship": "IMPORTS", "depth": 1,
                "evidence": { "lines": [line, line], "evidence": "inferred" }
            })
        };
        assert_eq!(
            trace(&json!({ "steps": [into("a.ts", 3), into("b.ts", 1)] })),
            "r:z.ts <- IMPORTS d1:\n  r:a.ts L3 (inferred)\n  r:b.ts L1 (inferred)\nsteps: 2\n"
        );
        let out = |to: &str| {
            let mut s = into("a.ts", 2);
            s["from"]["path"] = json!("z.ts");
            s["to"]["path"] = json!(to);
            s
        };
        assert_eq!(
            trace(&json!({ "steps": [out("a.ts"), out("b.ts")] })),
            "r:z.ts -> IMPORTS d1:\n  r:a.ts L2 (inferred)\n  r:b.ts L2 (inferred)\nsteps: 2\n"
        );
        let mut weak = report["steps"][0].clone();
        weak["evidence"] = json!({ "evidence": "derived" });
        weak["path_evidence"] = json!("inferred");
        assert_eq!(
            trace(&json!({ "steps": [weak] })),
            "r:a.ts -> r:b.ts#B.f CALLS d1 (path inferred)\nsteps: 1\n"
        );
        let hint = limit_hint(2, 2).unwrap();
        assert!(hint.contains("raise `limit` ≤200"));
        assert!(limit_hint(1, 2).is_none());
        assert_eq!(
            with_footer_hint(
                "a -> b X d1\nsteps: 2; more with cursor \"2\"\nnote: n\n",
                hint
            ),
            format!("a -> b X d1\nsteps: 2; more with cursor \"2\"{hint}\nnote: n\n")
        );
    }

    #[test]
    fn tasks_as_text() {
        let detail = json!({
            "task": { "id": "0192f3a4-7b1c-7d2e-8f30-123456789abc", "title": "Fix routing",
                "status": "in_progress", "description": null, "outcome": null,
                "repositories": ["hono"], "created_at": "2026-12-01T10:00:00Z",
                "updated_at": "2026-12-03T10:00:00Z" },
            "focused": true,
            "checkpoints": [{ "summary": "Router done", "next_steps": ["tests", "docs"],
                "created_at": "2026-12-02T09:00:00Z", "repositories": [] }],
            "checkpoint_count": 3,
            "sessions": [{ "last_seen_at": "2026-12-02T09:00:00Z" },
                         { "last_seen_at": "2026-12-03T09:00:00Z" }],
            "file_changes": [
                { "repository_id": "hono", "path": "src/a.ts" },
                { "repository_id": "hono", "path": "src/b.ts" },
                { "repository_id": "hono", "path": "src/a.ts" },
                { "repository_id": "hono", "path": "README.md" }]
        });
        assert_eq!(
            task_detail(&detail),
            "56789abc [in_progress] Fix routing (focused)\nrepositories: hono\n\
             checkpoint 2026-12-02: Router done\n  next: tests; docs\n\
             (1 of 3 checkpoints shown)\nfiles: hono:src/ a.ts, b.ts; hono: README.md\n\
             2 sessions, last 2026-12-03\n"
        );
        let list = json!({ "items": [detail["task"].clone()],
            "focused_task_id": "0192f3a4-7b1c-7d2e-8f30-123456789abc" });
        assert_eq!(
            task_list(&list),
            "* 56789abc [in_progress] Fix routing (hono), updated 2026-12-03\ntasks: 1\n"
        );
    }

    #[test]
    fn memories_keep_what_agents_use() {
        let list = json!({ "items": [{
            "id": "m1", "lineage_id": "m1", "version": 1, "memory_type": "known_bug",
            "title": "T", "content": "C", "status": "approved", "verification": "stale",
            "confidence": null, "author": { "kind": "human" }, "created_at": "x",
            "sources": [{ "repository_id": "r", "path": "a.ts", "symbol": "f", "content_hash": "h" },
                        { "repository_id": "r", "path": "b.ts", "lines": [2, 5] }]
        }], "next_cursor": null });
        let slim = memory_list(&list);
        assert_eq!(
            slim,
            json!({ "items": [{ "id": "m1", "type": "known_bug", "status": "approved",
                "title": "T", "content": "C",
                "verification": "stale", "sources": ["r:a.ts#f", "r:b.ts:2-5"] }] })
        );
        assert_eq!(
            memories(&slim),
            "- T (known bug, approved, stale) [m1]: C · sources: r:a.ts#f, r:b.ts:2-5\nmemories: 1\n"
        );
        let mut long = slim.clone();
        long["items"][0]["id"] = json!("0192f3a4-7b1c-7d2e-8f30-123456789abc");
        assert!(memories(&long).contains("[56789abc]"));
    }
}
