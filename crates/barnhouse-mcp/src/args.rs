//! Tool arguments. Unknown fields are rejected; JSON Schemas are generated
//! from these types, so the published schema and the parser cannot drift.

use barnhouse_domain::agent::TaskStatus;
use barnhouse_domain::context::FeedbackRating;
use barnhouse_domain::knowledge::Direction;
use barnhouse_domain::memory::{MemoryCategory, MemoryStatus, MemoryType};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::Deserialize;
use serde_json::Value;

pub(crate) const SCOPE_KINDS: [&str; 5] = ["workspace", "repository", "package", "task", "session"];

fn names<T>(all: &[T], f: fn(&T) -> &'static str) -> Vec<&'static str> {
    all.iter().map(f).collect()
}

fn one_of(values: Vec<&'static str>) -> Schema {
    json_schema!({ "type": "string", "enum": values })
}

fn many_of(values: Vec<&'static str>) -> Schema {
    json_schema!({ "type": "array", "items": { "type": "string", "enum": values } })
}

fn direction(_: &mut SchemaGenerator) -> Schema {
    let mut s = one_of(names(Direction::ALL, Direction::as_str));
    s.insert("default".into(), "outgoing".into());
    s
}

fn status_about(_: &mut SchemaGenerator) -> Schema {
    one_of(vec!["workspace", "repositories", "index", "backends"])
}

fn trace_direction(_: &mut SchemaGenerator) -> Schema {
    one_of(vec!["outgoing", "incoming", "both", "impact"])
}

fn memory_type(_: &mut SchemaGenerator) -> Schema {
    one_of(names(MemoryType::ALL, MemoryType::as_str))
}

fn memory_types(_: &mut SchemaGenerator) -> Schema {
    many_of(names(MemoryType::ALL, MemoryType::as_str))
}

fn category(_: &mut SchemaGenerator) -> Schema {
    one_of(names(MemoryCategory::ALL, MemoryCategory::as_str))
}

fn categories(_: &mut SchemaGenerator) -> Schema {
    many_of(names(MemoryCategory::ALL, MemoryCategory::as_str))
}

fn statuses(_: &mut SchemaGenerator) -> Schema {
    many_of(names(MemoryStatus::ALL, MemoryStatus::as_str))
}

fn scope(_: &mut SchemaGenerator) -> Schema {
    one_of(SCOPE_KINDS.to_vec())
}

fn scopes(_: &mut SchemaGenerator) -> Schema {
    many_of(SCOPE_KINDS.to_vec())
}

fn rating(_: &mut SchemaGenerator) -> Schema {
    one_of(names(FeedbackRating::ALL, FeedbackRating::as_str))
}

fn task_status(_: &mut SchemaGenerator) -> Schema {
    one_of(names(TaskStatus::ALL, TaskStatus::as_str))
}

fn task_statuses(_: &mut SchemaGenerator) -> Schema {
    many_of(names(TaskStatus::ALL, TaskStatus::as_str))
}

// First calls are small; results say how to page or widen (ADR 0029).
fn default_task_limit() -> u32 {
    20
}

fn default_limit() -> u32 {
    10
}

fn default_trace_limit() -> u32 {
    20
}

fn default_depth() -> u8 {
    2
}

fn outgoing() -> Direction {
    Direction::Outgoing
}

fn yes() -> bool {
    true
}

fn learned() -> MemoryCategory {
    MemoryCategory::Learned
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoArgs {}

/// What `barnhouse_status` reports.
#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum StatusAbout {
    #[default]
    Workspace,
    Repositories,
    Index,
    Backends,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StatusArgs {
    /// `workspace` (default), `repositories` (one with `repository`), `index` or `backends`.
    #[serde(default)]
    #[schemars(schema_with = "status_about")]
    pub about: StatusAbout,
    /// With `repositories`: one repository's full Git status.
    #[serde(default)]
    pub repository: Option<String>,
    /// With `index`: these repository ids only.
    #[serde(default)]
    pub repositories: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchArgs {
    /// Words to match (all must), or with `exact` a qualified name such as `UserService.create`.
    pub query: String,
    /// Match file paths instead of symbols.
    #[serde(default)]
    pub files: bool,
    /// Exact, case-sensitive qualified-name lookup.
    #[serde(default)]
    pub exact: bool,
    #[serde(default)]
    pub repositories: Vec<String>,
    /// Symbol kinds, e.g. `function`, `class`.
    #[serde(default)]
    pub kinds: Vec<String>,
    /// Languages, e.g. `typescript`.
    #[serde(default)]
    pub languages: Vec<String>,
    /// Repository-relative path prefix.
    #[serde(default)]
    pub path_prefix: Option<String>,
    /// Page size (1-200, default 10).
    #[serde(default)]
    pub limit: Option<u32>,
    /// `next_cursor` from a previous page.
    #[serde(default)]
    pub cursor: Option<String>,
}

/// `barnhouse_trace` directions; `impact` is what depends on the targets,
/// transitively.
#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TraceDirection {
    #[default]
    Outgoing,
    Incoming,
    Both,
    Impact,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TraceToolArgs {
    /// `repo:path`, `repo:path#Symbol`, `repo#Symbol` or an unambiguous `Symbol`; several only with `impact`.
    pub targets: Vec<String>,
    /// `outgoing` (default: what it uses), `incoming`, `both`, or `impact` (what depends on it, transitively).
    #[serde(default)]
    #[schemars(schema_with = "trace_direction")]
    pub direction: TraceDirection,
    /// Hops to follow (1-5).
    #[serde(default = "default_depth")]
    pub depth: u8,
    /// Maximum steps (1-200).
    #[serde(default = "default_trace_limit")]
    pub limit: u32,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RepositoryArgs {
    /// Registered repository id.
    pub repository: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IndexStatusArgs {
    /// Repository ids; empty means all registered repositories.
    #[serde(default)]
    pub repositories: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchSymbolsArgs {
    /// Search text; all words must match.
    pub query: String,
    /// Restrict to these repository ids.
    #[serde(default)]
    pub repositories: Vec<String>,
    /// Symbol kinds, e.g. `function`, `class`.
    #[serde(default)]
    pub kinds: Vec<String>,
    /// Languages, e.g. `typescript`.
    #[serde(default)]
    pub languages: Vec<String>,
    /// Repository-relative path prefix.
    #[serde(default)]
    pub path_prefix: Option<String>,
    /// Page size (1-200).
    #[serde(default = "default_limit")]
    pub limit: u32,
    /// `next_cursor` from a previous page.
    #[serde(default)]
    pub cursor: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchFilesArgs {
    /// Words to match in file paths.
    pub query: String,
    #[serde(default)]
    pub repositories: Vec<String>,
    #[serde(default)]
    pub path_prefix: Option<String>,
    /// Page size (1-200).
    #[serde(default = "default_limit")]
    pub limit: u32,
    #[serde(default)]
    pub cursor: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LookupSymbolArgs {
    /// Qualified name as shown in search results, e.g. `UserService.create`.
    pub qualified_name: String,
    /// Repository id, when the name is ambiguous.
    #[serde(default)]
    pub repository: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TraceArgs {
    /// `repo:path`, `repo:path#Symbol`, `repo#Symbol` or an unambiguous `Symbol`.
    pub target: String,
    #[serde(default = "outgoing")]
    #[schemars(schema_with = "direction")]
    pub direction: Direction,
    /// Hops to follow (1-5).
    #[serde(default = "default_depth")]
    pub depth: u8,
    /// Maximum steps (1-200).
    #[serde(default = "default_trace_limit")]
    pub limit: u32,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImpactArgs {
    /// Files or symbols that change (same syntax as `barnhouse_dependency_trace`).
    pub targets: Vec<String>,
    /// Hops to follow (1-5).
    #[serde(default = "default_depth")]
    pub depth: u8,
    /// Maximum steps (1-200).
    #[serde(default = "default_trace_limit")]
    pub limit: u32,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FileContextArgs {
    /// The file: `repo:path` or an absolute path inside a registered repository.
    pub path: String,
    /// Also list what depends on the file (importers, callers of changed
    /// symbols, HTTP clients of its routes). Default true.
    #[serde(default = "default_true")]
    pub dependents: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemorySearchArgs {
    /// Words to match in title and content (stemmed); omit to list.
    #[serde(default)]
    pub query: Option<String>,
    /// Defaults to approved memories only.
    #[serde(default)]
    #[schemars(schema_with = "statuses")]
    pub statuses: Vec<MemoryStatus>,
    #[serde(default)]
    #[schemars(schema_with = "memory_types")]
    pub types: Vec<MemoryType>,
    #[serde(default)]
    #[schemars(schema_with = "categories")]
    pub categories: Vec<MemoryCategory>,
    #[serde(default)]
    #[schemars(schema_with = "scopes")]
    pub scopes: Vec<String>,
    #[serde(default)]
    pub repositories: Vec<String>,
    /// Page size (1-200).
    #[serde(default = "default_limit")]
    pub limit: u32,
    #[serde(default)]
    pub cursor: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryGetArgs {
    /// Memory id, lineage id or the last 6+ characters of either.
    pub id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryProposeArgs {
    #[schemars(schema_with = "memory_type")]
    pub memory_type: MemoryType,
    pub title: String,
    /// Distilled knowledge (at most 8000 characters); never transcripts or credentials.
    pub content: String,
    /// `observed` must cite indexed sources; `derived` follows from sources; `learned` otherwise.
    #[serde(default = "learned")]
    #[schemars(schema_with = "category")]
    pub category: MemoryCategory,
    /// Inferred from `repository`, `package_path`, `task` and `session` when omitted.
    #[serde(default)]
    #[schemars(schema_with = "scope")]
    pub scope: Option<String>,
    #[serde(default)]
    pub repository: Option<String>,
    #[serde(default)]
    pub package_path: Option<String>,
    #[serde(default)]
    pub task: Option<String>,
    #[serde(default)]
    pub session: Option<String>,
    /// Evidence: `repo:path[:start[-end]]`, `repo:path#Symbol`, `repo@commit`, `https://…`, `memory:<id>`.
    #[serde(default)]
    pub sources: Vec<String>,
    /// Free-text note recorded as a source.
    #[serde(default)]
    pub note: Option<String>,
    /// 0-1; omit rather than guess.
    #[serde(default)]
    pub confidence: Option<f64>,
    /// Memory this one should replace once a human approves it.
    #[serde(default)]
    pub supersedes: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryUpdateArgs {
    /// Memory id, lineage id or the last 6+ characters of either.
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default)]
    #[schemars(schema_with = "optional_category")]
    pub category: Option<MemoryCategory>,
    #[serde(default)]
    pub confidence: Option<f64>,
    #[serde(default)]
    pub clear_confidence: bool,
    /// Replaces all sources when given.
    #[serde(default)]
    pub sources: Option<Vec<String>>,
}

fn optional_category(g: &mut SchemaGenerator) -> Schema {
    category(g)
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ContextCompileArgs {
    /// What you are about to do, in natural language (at most 4000 characters).
    pub task: String,
    /// Restrict to these repository ids; empty means all indexed repositories.
    #[serde(default)]
    pub repositories: Vec<String>,
    /// Estimated-token budget (default: the workspace's `context.default_token_budget`).
    #[serde(default)]
    pub token_budget: Option<u32>,
    /// Known starting points: `repo:path`, `repo:path#Symbol`, `repo#Symbol`.
    #[serde(default)]
    pub seeds: Vec<String>,
    #[serde(default = "yes")]
    pub include_code: bool,
    #[serde(default = "yes")]
    pub include_memories: bool,
    /// Follow imports one hop from the strongest code hits.
    #[serde(default = "yes")]
    pub include_dependencies: bool,
    /// External task id; task-scoped memories are included.
    #[serde(default)]
    pub task_ref: Option<String>,
    /// Session id; session-scoped memories are included.
    #[serde(default)]
    pub session_ref: Option<String>,
    /// Recorded with the packet.
    #[serde(default)]
    pub agent_role: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ContextExpandArgs {
    /// Packet id (or its last 6+ characters).
    pub packet_id: String,
    /// Extra tokens; default doubles the budget.
    #[serde(default)]
    pub extra_tokens: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PacketArgs {
    /// Packet id (or its last 6+ characters).
    pub packet_id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ContextFeedbackArgs {
    /// Packet id (or its last 6+ characters).
    pub packet_id: String,
    /// Item key from the packet (e.g. `symbol:repo:path#Name`), or what was missing.
    pub item_key: String,
    #[schemars(schema_with = "rating")]
    pub rating: FeedbackRating,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskListArgs {
    /// Default: open, in_progress and blocked.
    #[serde(default)]
    #[schemars(schema_with = "task_statuses")]
    pub statuses: Vec<TaskStatus>,
    /// 1-200.
    #[serde(default = "default_task_limit")]
    pub limit: u32,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskRefArgs {
    /// Task id or its last 6+ characters; omit for the focused task.
    #[serde(default)]
    pub task_id: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskIdArgs {
    /// Task id or its last 6+ characters.
    pub task_id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskCreateArgs {
    /// At most 200 characters.
    pub title: String,
    /// At most 4000 characters.
    #[serde(default)]
    pub description: Option<String>,
    /// Repository ids; empty means the whole workspace.
    #[serde(default)]
    pub repositories: Vec<String>,
    /// Also mark it in progress and focus it.
    #[serde(default)]
    pub start: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskUpdateArgs {
    /// Task id or its last 6+ characters.
    pub task_id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    #[schemars(schema_with = "task_status")]
    pub status: Option<TaskStatus>,
    /// What came of the task (at most 4000 characters).
    #[serde(default)]
    pub outcome: Option<String>,
    /// Mark it in progress and focus it (hook-reported work is attributed to the focused task).
    #[serde(default)]
    pub start: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskCheckpointArgs {
    /// Task id or its last 6+ characters; omit for the focused task.
    #[serde(default)]
    pub task_id: Option<String>,
    /// What is done and what was learned (at most 4000 characters, no credentials).
    pub summary: String,
    /// Up to 20 next steps.
    #[serde(default)]
    pub next_steps: Vec<String>,
}

/// The input schema of `T`: an object schema without generator metadata,
/// trimmed for the tool list every session loads (ADR 0029).
pub(crate) fn schema<T: JsonSchema>() -> Value {
    let mut v = serde_json::to_value(schemars::schema_for!(T)).unwrap_or_default();
    if let Some(obj) = v.as_object_mut() {
        obj.remove("$schema");
        obj.remove("title");
        obj.remove("description");
        if let Some(Value::Object(props)) = obj.get_mut("properties") {
            for prop in props.values_mut() {
                if let Some(p) = prop.as_object_mut() {
                    tidy_property(p);
                }
            }
        }
    }
    v
}

/// `Option` fields: absence is the default, so `null` is not offered (it
/// would contradict enum schemas); empty-list defaults and number formats
/// say nothing; a documented range `(1-200)` becomes `minimum`/`maximum`.
fn tidy_property(p: &mut serde_json::Map<String, Value>) {
    if let Some(Value::Array(types)) = p.get("type") {
        let named: Vec<Value> = types.iter().filter(|t| *t != "null").cloned().collect();
        if named.len() == 1 {
            p.insert("type".into(), named[0].clone());
        }
    }
    let empty_default = match p.get("default") {
        Some(Value::Null) => true,
        Some(Value::Array(a)) => a.is_empty(),
        _ => false,
    };
    if empty_default {
        p.remove("default");
    }
    p.remove("format");
    let range = p
        .get("description")
        .and_then(Value::as_str)
        .and_then(range_in);
    if let Some((min, max, rest)) = range {
        p.insert("minimum".into(), min.into());
        p.insert("maximum".into(), max.into());
        if rest.is_empty() {
            p.remove("description");
        } else {
            p.insert("description".into(), rest.into());
        }
    }
}

/// `Page size (1-200).` → (1, 200, "Page size."); `1-200.` → (1, 200, "").
fn range_in(text: &str) -> Option<(u64, u64, String)> {
    let start = text.find(|c: char| c.is_ascii_digit())?;
    let tail = &text[start..];
    let dash = tail.find('-')?;
    let min: u64 = tail[..dash].parse().ok()?;
    let digits = tail[dash + 1..]
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(tail.len() - dash - 1);
    let max: u64 = tail[dash + 1..dash + 1 + digits].parse().ok()?;
    let end = start + dash + 1 + digits;
    let before = text[..start].trim_end_matches('(').trim_end();
    let after = text[end..].trim_start_matches(')');
    let rest = format!("{before}{after}").trim().to_owned();
    let rest = if rest == "." { String::new() } else { rest };
    Some((min, max, rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_move_from_descriptions_to_bounds() {
        assert_eq!(
            range_in("Page size (1-200)."),
            Some((1, 200, "Page size.".into()))
        );
        assert_eq!(range_in("1-200."), Some((1, 200, String::new())));
        assert_eq!(
            range_in("Hops to follow (1-5)."),
            Some((1, 5, "Hops to follow.".into()))
        );
        assert_eq!(range_in("A memory id."), None);
    }

    #[test]
    fn schemas_carry_no_nullable_unions_formats_or_empty_defaults() {
        let s = schema::<SearchSymbolsArgs>();
        let text = s.to_string();
        assert!(!text.contains("\"null\""), "{text}");
        assert!(!text.contains("format"), "{text}");
        assert!(!text.contains("\"default\":[]"), "{text}");
        assert_eq!(s["properties"]["limit"]["minimum"], 1);
        assert_eq!(s["properties"]["limit"]["maximum"], 200);
        assert_eq!(s["properties"]["limit"]["default"], 10);
        assert_eq!(s["properties"]["path_prefix"]["type"], "string");
    }
}
