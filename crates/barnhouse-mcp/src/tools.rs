//! The tool catalogue and its dispatch to application services. Tools only
//! translate arguments and shape results; all rules live in the services.

use barnhouse_application::edit_context::{FileContext, render_after_edit, render_before_edit};
use barnhouse_application::trim::{Budgeted, trim_file_context, trim_page, trim_trace};
use barnhouse_application::{
    ActivityInput, ActivityService, AgentService, AppError, AppResult, ContextService,
    EvidencePage, IndexService, KnowledgeService, LocalActivityService, LocalAgentService,
    LocalContextService, LocalIndexService, LocalKnowledgeService, LocalMemoryService,
    LocalRepositoryService, LocalWorkspaceService, MemoryChanges, MemoryService, NewTask,
    RepositoryService, SearchRequest, SearchTarget, TaskChanges, TraceReport, WorkspaceService,
    build_scope, parse_source,
};
use barnhouse_domain::RepositoryId;
use barnhouse_domain::agent::TaskStatus;
use barnhouse_domain::context::{ContextPacket, ContextRequest};
use barnhouse_domain::knowledge::Direction;
use barnhouse_domain::memory::{
    Actor, MemoryDraft, MemoryQuery, MemorySource, MemoryStatus, SourceKind,
};
use barnhouse_domain::ports::{GitInspector, StoreProvider};
use barnhouse_shared::CancelToken;
use barnhouse_workspace::WorkspaceLayout;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::args::{self, *};

/// Largest tool result (text form). Larger results are refused with advice
/// to narrow the request instead of being cut mid-document.
pub const MAX_RESULT_BYTES: usize = 512 * 1024;
/// Recovery briefs returned as text.
const RECOVERY_CHARS: usize = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Reads workspace state only.
    Read,
    /// Records proposals, packets or feedback in the Barnhouse database.
    /// Never touches repositories, configuration or approved memories.
    Record,
}

#[derive(Debug)]
pub struct ToolDef {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub access: Access,
    schema: fn() -> Value,
}

/// Tools Claude Code loads upfront instead of through tool search: the
/// entry point and the lookups agents reach for first.
const ALWAYS_LOAD: [&str; 4] = [
    "barnhouse_context_compile",
    "barnhouse_search",
    "barnhouse_trace",
    "barnhouse_file_context",
];

impl ToolDef {
    pub fn to_json(&self) -> Value {
        let read = self.access == Access::Read;
        // The title is given once, at the top level.
        let mut annotations = json!({
            "readOnlyHint": read,
            "openWorldHint": false,
        });
        if !read {
            annotations["destructiveHint"] = false.into();
            annotations["idempotentHint"] = false.into();
        }
        let mut v = json!({
            "name": self.name,
            "title": self.title,
            "description": self.description,
            "inputSchema": (self.schema)(),
            "annotations": annotations,
        });
        if ALWAYS_LOAD.contains(&self.name) {
            v["_meta"] = json!({ "anthropic/alwaysLoad": true });
        }
        v
    }
}

macro_rules! tool {
    ($name:literal, $title:literal, $access:ident, $args:ty, $description:literal) => {
        ToolDef {
            name: $name,
            title: $title,
            description: $description,
            access: Access::$access,
            schema: args::schema::<$args>,
        }
    };
}

/// Every tool, in a stable order. Sessions are reported by hooks or
/// `barnhouse events ingest`, not through MCP. Repository registration, indexing,
/// memory approval/rejection, database and configuration operations are
/// deliberately not exposed: they are for the local human via the CLI.
pub static TOOLS: &[ToolDef] = &[
    tool!(
        "barnhouse_status",
        "Workspace status",
        Read,
        StatusArgs,
        "Workspace status (repositories, warnings), repository Git state, index freshness and coverage, or the code-intelligence backends. Only the user re-indexes (`barnhouse index`)."
    ),
    tool!(
        "barnhouse_workspace_map",
        "Workspace map",
        Read,
        NoArgs,
        "Links between registered repositories: package imports and HTTP calls matched to routes. Inferred, with file and line evidence."
    ),
    tool!(
        "barnhouse_search",
        "Search code",
        Read,
        SearchArgs,
        "Where a function, class, type or route is defined, or which files match a name or path, across all registered repositories; also looks up a symbol by exact qualified name. Ranks definitions, not text matches."
    ),
    tool!(
        "barnhouse_trace",
        "Trace dependencies and impact",
        Read,
        TraceToolArgs,
        "Who calls or imports a file or symbol, what it calls, and what depends on it transitively (impact), across repositories. Skips comments and strings; each step says how it is known."
    ),
    tool!(
        "barnhouse_file_context",
        "Context for a file",
        Read,
        FileContextArgs,
        "Before editing a file: approved memories (decisions, constraints, known bugs) citing it, and what depends on it (importers, callers of changed symbols, HTTP clients of its routes)."
    ),
    tool!(
        "barnhouse_memory_search",
        "Search engineering memory",
        Read,
        MemorySearchArgs,
        "Search decisions, constraints, conventions, contracts, learnings, known bugs and task outcomes. Returns approved memories unless statuses are given."
    ),
    tool!(
        "barnhouse_memory_get",
        "Get a memory",
        Read,
        MemoryGetArgs,
        "One memory with its sources and full version history."
    ),
    tool!(
        "barnhouse_memory_propose",
        "Propose a memory",
        Record,
        MemoryProposeArgs,
        "Propose a new memory; it becomes approved knowledge only when a human approves it. Cite sources; never include credentials or transcripts."
    ),
    tool!(
        "barnhouse_memory_update",
        "Propose a memory revision",
        Record,
        MemoryUpdateArgs,
        "Propose a new version of an existing memory. The approved version stays in force until a human approves the revision."
    ),
    tool!(
        "barnhouse_context_compile",
        "Compile task context",
        Record,
        ContextCompileArgs,
        "For a new task or an unfamiliar area: ranked code with snippets, related files and approved engineering memory within a token budget. Stored for explain, expand and feedback."
    ),
    tool!(
        "barnhouse_context_expand",
        "Expand a context packet",
        Record,
        ContextExpandArgs,
        "Recompile a stored packet's request with a larger budget and list what was added."
    ),
    tool!(
        "barnhouse_context_explain",
        "Explain a context packet",
        Read,
        PacketArgs,
        "Why each item of a stored packet was included (score breakdown and reasons), the strongest exclusions and recorded feedback."
    ),
    tool!(
        "barnhouse_task_list",
        "List tasks",
        Read,
        TaskListArgs,
        "Tasks in this workspace (open, in progress and blocked by default) and which one is focused."
    ),
    tool!(
        "barnhouse_task_get",
        "Get a task",
        Read,
        TaskRefArgs,
        "A task with its checkpoints, agent sessions and the files sessions reported changing. Defaults to the focused task."
    ),
    tool!(
        "barnhouse_task_create",
        "Create a task",
        Record,
        TaskCreateArgs,
        "Record a task. With start, it becomes the focused task that hook-reported work is attributed to."
    ),
    tool!(
        "barnhouse_task_update",
        "Update a task",
        Record,
        TaskUpdateArgs,
        "Change a task's title, description, status or outcome, or start it (in progress and focused). Closing the focused task clears the focus."
    ),
    tool!(
        "barnhouse_task_checkpoint",
        "Checkpoint a task",
        Record,
        TaskCheckpointArgs,
        "Record what is done and what is next, with the current Git state of the task's repositories, so the work can be resumed after compaction or in a new session."
    ),
    tool!(
        "barnhouse_task_recover",
        "Recover a task",
        Read,
        TaskRefArgs,
        "What to resume: the latest checkpoint and next steps, files changed since, how the repositories moved, and task-scoped memories. Defaults to the focused task."
    ),
    tool!(
        "barnhouse_context_feedback",
        "Rate a context item",
        Record,
        ContextFeedbackArgs,
        "Record whether a packet item was useful or irrelevant, or what was missing. Feedback is used by retrieval evaluation."
    ),
];

pub fn find(name: &str) -> Option<&'static ToolDef> {
    TOOLS.iter().find(|t| t.name == name)
}

/// A tool's result before protocol encoding.
#[derive(Debug)]
pub struct Output {
    /// The JSON (or Markdown) text; what clients without
    /// `structuredContent` read.
    pub text: String,
    pub structured: Value,
    pub is_error: bool,
    /// Shorter text for clients that also get `structuredContent`
    /// (ADR 0029).
    pub terse: Option<Box<str>>,
}

impl Output {
    fn data<T: Serialize>(data: &T) -> Output {
        match serde_json::to_value(data) {
            Ok(v) => Output {
                text: serde_json::to_string(&v).unwrap_or_default(),
                structured: v,
                is_error: false,
                terse: None,
            },
            Err(e) => Output::failure("internal", &format!("cannot encode result: {e}")),
        }
    }

    /// Evidence pages and trace reports in their slim form, with terse
    /// text (ADR 0029).
    fn evidence<T: Serialize>(data: &T) -> Output {
        match serde_json::to_value(data) {
            Ok(mut v) => {
                crate::slim::evidence(&mut v);
                let terse = if v.get("steps").is_some() {
                    crate::terse::trace(&v)
                } else {
                    crate::terse::evidence_page(&v)
                };
                Output::json(v, Some(terse))
            }
            Err(e) => Output::failure("internal", &format!("cannot encode result: {e}")),
        }
    }

    /// Terse text written from the structured result.
    fn with_text(mut self, f: fn(&Value) -> String) -> Output {
        self.terse = Some(f(&self.structured).into_boxed_str());
        self
    }

    /// Add a hint to the footer of the terse text.
    fn with_hint(mut self, hint: Option<&str>) -> Output {
        if let (Some(h), Some(t)) = (hint, &self.terse) {
            self.terse = Some(crate::terse::with_footer_hint(t, h).into_boxed_str());
        }
        self
    }

    /// A projection built in the adapter, with optional terse text.
    fn json(v: Value, terse: Option<String>) -> Output {
        Output {
            text: serde_json::to_string(&v).unwrap_or_default(),
            structured: v,
            is_error: false,
            terse: terse.map(String::into_boxed_str),
        }
    }

    /// What a client reads: terse text beside `structuredContent`,
    /// otherwise the JSON text.
    fn read_by(self, structured: bool) -> String {
        match self.terse {
            Some(t) if structured => t.into_string(),
            _ => self.text,
        }
    }

    pub(crate) fn failure(kind: &str, message: &str) -> Output {
        Output {
            text: format!("{kind}: {message}"),
            structured: json!({ "error": { "kind": kind, "message": message } }),
            is_error: true,
            terse: None,
        }
    }

    fn app_error(e: &AppError) -> Output {
        let mut out = Output::failure(e.kind().as_str(), &e.to_string());
        if !e.diagnostics().is_empty() {
            out.structured["error"]["diagnostics"] =
                serde_json::to_value(e.diagnostics()).unwrap_or_default();
        }
        out
    }

    /// Refuse results over [`MAX_RESULT_BYTES`].
    pub(crate) fn bounded(self) -> Output {
        if self.is_error || self.text.len() <= MAX_RESULT_BYTES {
            return self;
        }
        Output::failure(
            "result_too_large",
            &format!(
                "the result is {} bytes, over the {MAX_RESULT_BYTES}-byte limit; narrow the request (lower limit, depth or token budget, or filter by repository)",
                self.text.len()
            ),
        )
    }
}

/// The services behind the tools, bound to one workspace.
#[derive(Debug)]
pub struct Tools<P, G> {
    pub layout: WorkspaceLayout,
    workspace: LocalWorkspaceService<P>,
    repositories: LocalRepositoryService<P, G>,
    index: LocalIndexService<P, G>,
    knowledge: LocalKnowledgeService<P, G>,
    memory: LocalMemoryService<P>,
    context: LocalContextService<P, G>,
    agent: LocalAgentService<P, G>,
    activity: LocalActivityService<P>,
    edit_context: barnhouse_application::edit_context::LocalEditContextService<P, G>,
}

fn parse<T: DeserializeOwned>(arguments: Value) -> Result<T, Output> {
    serde_json::from_value(arguments)
        .map_err(|e| Output::failure("invalid_arguments", &e.to_string()))
}

fn repository_ids(raw: &[String]) -> AppResult<Vec<RepositoryId>> {
    raw.iter()
        .map(|r| {
            RepositoryId::new(r)
                .map_err(|e| AppError::InvalidInput(format!("invalid repository `{r}`: {e}")))
        })
        .collect()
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

fn file_context_output(v: &Budgeted<FileContext>) -> Output {
    // The same text the edit hooks give, without caps.
    let (ctx, budget) = (&v.result, v.budget);
    let file = format!("{}:{}", ctx.repository_id, ctx.path);
    let mut parts = Vec::new();
    if !ctx.memories.is_empty() {
        parts.push(render_before_edit(&file, &ctx.memories, usize::MAX).0);
    }
    if !ctx.dependents.is_empty() {
        parts.push(render_after_edit(&file, ctx, usize::MAX).0);
    }
    parts.extend(ctx.warnings.iter().map(|w| format!("warning: {w}")));
    match budget {
        // Items the budget left out are not an empty result.
        Some(b) if b.total != Some(0) || b.shown > 0 => parts.push(match b.total {
            Some(total) => format!("items: {} of {total}", b.shown),
            None => format!("items: {} (at least; total unknown)", b.shown),
        }),
        _ if parts.is_empty() => parts.push(format!("Nothing cites or depends on {file}.")),
        _ => {}
    }
    let mut out = Output::data(v);
    out.terse = Some(format!("{}\n", parts.join("\n\n")).into_boxed_str());
    out
}

fn zero_budget() -> AppError {
    AppError::InvalidInput("`max_tokens` must be at least 1".into())
}

/// What a client needs to act on a packet without parsing Markdown.
fn packet_summary(p: &ContextPacket, added: Option<&[String]>) -> Value {
    let items: Vec<Value> = p
        .items
        .iter()
        .map(|i| json!({ "rank": i.rank, "key": i.key, "kind": i.kind, "estimated_tokens": i.estimated_tokens }))
        .collect();
    let mut v = json!({
        "packet_id": p.id,
        "parent_id": p.parent_id,
        "estimated_tokens": p.estimated_tokens,
        "token_budget": p.token_budget,
        "backends": p.backends,
        "items": items,
        "excluded_total": p.excluded_total,
        "warnings": p.warnings,
    });
    if let Some(a) = added {
        v["added"] = json!(a);
    }
    v
}

impl<P, G> Tools<P, G>
where
    P: StoreProvider<Store: barnhouse_domain::ports::AllStores> + Clone,
    G: GitInspector + Clone,
{
    pub fn new(layout: WorkspaceLayout, stores: P, git: G) -> Self {
        Self {
            layout,
            workspace: LocalWorkspaceService::new(stores.clone()),
            repositories: LocalRepositoryService::new(stores.clone(), git.clone()),
            index: LocalIndexService::new(stores.clone(), git.clone()),
            knowledge: LocalKnowledgeService::new(stores.clone(), git.clone()),
            memory: LocalMemoryService::new(stores.clone()),
            context: LocalContextService::new(stores.clone(), git.clone()),
            activity: LocalActivityService::new(stores.clone()),
            edit_context: barnhouse_application::edit_context::LocalEditContextService::new(
                stores.clone(),
                git.clone(),
            ),
            agent: LocalAgentService::new(stores, git),
        }
    }

    /// Run a known tool. Argument and service errors become error results
    /// (`isError`), so the calling model can correct itself.
    /// Proposals, packets and feedback are attributed to `agent`.
    /// `structured` says the client gets `structuredContent`, so
    /// `max_tokens` is measured on the terse text rather than the JSON.
    pub fn call(
        &self,
        tool: &ToolDef,
        arguments: Value,
        structured: bool,
        agent: &Actor,
        cancel: &CancelToken,
    ) -> Output {
        let out = match self.dispatch(tool.name, arguments, structured, agent, cancel) {
            Ok(Ok(out)) => out,
            Ok(Err(e)) => Output::app_error(&e),
            Err(out) => out,
        };
        out.bounded()
    }

    fn dispatch(
        &self,
        name: &str,
        a: Value,
        structured: bool,
        agent: &Actor,
        cancel: &CancelToken,
    ) -> Result<AppResult<Output>, Output> {
        let l = &self.layout;
        Ok(match name {
            "barnhouse_status" => {
                let a: StatusArgs = parse(a)?;
                if a.repository.is_some() && a.about != StatusAbout::Repositories {
                    return Ok(Err(AppError::InvalidInput(
                        "`repository` applies to `about: repositories` only".into(),
                    )));
                }
                if !a.repositories.is_empty() && a.about != StatusAbout::Index {
                    return Ok(Err(AppError::InvalidInput(
                        "`repositories` applies to `about: index` only".into(),
                    )));
                }
                match (a.about, a.repository) {
                    (StatusAbout::Workspace, _) => self.workspace.overview(l).and_then(|v| {
                        let v = serde_json::to_value(&v).map_err(|e| {
                            AppError::Internal(format!("cannot encode result: {e}"))
                        })?;
                        Ok(Output::json(crate::terse::overview(&v), None))
                    }),
                    (StatusAbout::Repositories, None) => self
                        .repositories
                        .list(l)
                        .map(|v| Output::data(&json!({ "repositories": v }))),
                    (StatusAbout::Repositories, Some(r)) => {
                        self.repositories.status(l, &r).map(|v| Output::data(&v))
                    }
                    (StatusAbout::Index, _) => self
                        .index
                        .status(l, &a.repositories)
                        .map(|v| Output::data(&json!({ "repositories": v }))),
                    (StatusAbout::Backends, _) => self
                        .knowledge
                        .backends(l)
                        .map(|v| Output::data(&json!({ "backends": v }))),
                }
            }
            "barnhouse_search" => {
                let a: SearchArgs = parse(a)?;
                if a.max_tokens == Some(0) {
                    return Ok(Err(zero_budget()));
                }
                let render = |p: &Budgeted<EvidencePage>| Output::evidence(p).read_by(structured);
                if a.exact {
                    let ignored = [
                        ("files", a.files),
                        ("kinds", !a.kinds.is_empty()),
                        ("languages", !a.languages.is_empty()),
                        ("path_prefix", a.path_prefix.is_some()),
                        ("limit", a.limit.is_some()),
                        ("cursor", a.cursor.is_some()),
                    ]
                    .into_iter()
                    .filter(|&(_, given)| given)
                    .map(|(name, _)| format!("`{name}`"))
                    .collect::<Vec<_>>();
                    if !ignored.is_empty() {
                        return Ok(Err(AppError::InvalidInput(format!(
                            "an exact lookup takes `query` and at most one repository; {} {} not apply",
                            ignored.join(", "),
                            if ignored.len() == 1 { "does" } else { "do" }
                        ))));
                    }
                    if a.repositories.len() > 1 {
                        return Ok(Err(AppError::InvalidInput(
                            "an exact lookup takes at most one repository".into(),
                        )));
                    }
                    self.knowledge
                        .lookup(l, &a.query, a.repositories.first().map(String::as_str))
                        .and_then(|v| match a.max_tokens {
                            None => Ok(Output::evidence(&v)),
                            Some(max) => {
                                trim_page(v, max, true, None, render).map(|v| Output::evidence(&v))
                            }
                        })
                } else {
                    let target = if a.files {
                        if !a.kinds.is_empty() || !a.languages.is_empty() {
                            return Ok(Err(AppError::InvalidInput(
                                "`kinds` and `languages` apply to symbol search, not `files`"
                                    .into(),
                            )));
                        }
                        SearchTarget::Files
                    } else {
                        SearchTarget::Symbols
                    };
                    let req = SearchRequest {
                        text: a.query,
                        target,
                        repositories: a.repositories,
                        kinds: a.kinds,
                        languages: a.languages,
                        path_prefix: a.path_prefix,
                        limit: a.limit.unwrap_or(args::DEFAULT_LIMIT),
                        cursor: a.cursor,
                    };
                    let after = |n: u32| {
                        let page = SearchRequest {
                            limit: n,
                            ..req.clone()
                        };
                        self.knowledge
                            .search(l, &page, cancel)
                            .map(|p| p.next_cursor)
                    };
                    self.knowledge
                        .search(l, &req, cancel)
                        .and_then(|v| match a.max_tokens {
                            None => Ok(Output::evidence(&v)),
                            Some(max) => {
                                trim_page(v, max, req.cursor.is_none(), Some(&after), render)
                                    .map(|v| Output::evidence(&v))
                            }
                        })
                }
            }
            "barnhouse_trace" => {
                let a: TraceToolArgs = parse(a)?;
                if a.max_tokens == Some(0) {
                    return Ok(Err(zero_budget()));
                }
                if a.tests {
                    // Never trimmed: a shortened test list would skip tests.
                    return Ok(self
                        .knowledge
                        .affected_tests(l, &a.targets, a.since.as_deref(), cancel)
                        .map(|v| Output::data(&v)));
                }
                if a.since.is_some() {
                    return Ok(Err(AppError::InvalidInput("`since` needs `tests`".into())));
                }
                let (depth, limit) = (a.depth, a.limit);
                let report = match a.direction {
                    TraceDirection::Impact => {
                        self.knowledge.impact(l, &a.targets, depth, limit, cancel)
                    }
                    direction => {
                        let [target] = a.targets.as_slice() else {
                            return Ok(Err(AppError::InvalidInput(
                                "give one target, or several with `direction: impact`".into(),
                            )));
                        };
                        let direction = match direction {
                            TraceDirection::Incoming => Direction::Incoming,
                            TraceDirection::Both => Direction::Both,
                            _ => Direction::Outgoing,
                        };
                        self.knowledge
                            .trace(l, target, direction, depth, limit, cancel)
                    }
                };
                report.map(|v| {
                    let hint = crate::terse::limit_hint(v.steps.len(), limit);
                    let output = |v: &Budgeted<TraceReport>| Output::evidence(v).with_hint(hint);
                    match a.max_tokens {
                        None => output(&v.into()),
                        Some(max) => output(&trim_trace(v, max, |v| output(v).read_by(structured))),
                    }
                })
            }
            "barnhouse_workspace_map" => {
                parse::<NoArgs>(a)?;
                self.knowledge.map(l).map(|v| Output::data(&v))
            }
            "barnhouse_file_context" => {
                use barnhouse_application::edit_context::EditContextService;
                let a: FileContextArgs = parse(a)?;
                if a.max_tokens == Some(0) {
                    return Ok(Err(zero_budget()));
                }
                self.edit_context
                    .file_context(l, &a.path, a.dependents, cancel)
                    .map(|v| match a.max_tokens {
                        None => file_context_output(&v.into()),
                        Some(max) => file_context_output(&trim_file_context(v, max, |v| {
                            file_context_output(v).read_by(structured)
                        })),
                    })
            }
            "barnhouse_memory_search" => {
                let a: MemorySearchArgs = parse(a)?;
                self.memory_search(a)
            }
            "barnhouse_memory_get" => {
                let a: MemoryGetArgs = parse(a)?;
                self.memory.get(l, &a.id).map(|v| Output::data(&v))
            }
            "barnhouse_memory_propose" => {
                let a: MemoryProposeArgs = parse(a)?;
                self.memory_propose(a, agent)
            }
            "barnhouse_memory_update" => {
                let a: MemoryUpdateArgs = parse(a)?;
                self.memory_update(a, agent)
            }
            "barnhouse_context_compile" => {
                let a: ContextCompileArgs = parse(a)?;
                self.context_compile(a, cancel)
            }
            "barnhouse_context_expand" => {
                let a: ContextExpandArgs = parse(a)?;
                self.context
                    .expand(l, &a.packet_id, a.extra_tokens, cancel)
                    .map(|ex| Output {
                        text: barnhouse_context::render_markdown(&ex.packet),
                        structured: packet_summary(&ex.packet, Some(&ex.added)),
                        is_error: false,
                        terse: None,
                    })
            }
            "barnhouse_context_explain" => {
                let a: PacketArgs = parse(a)?;
                self.context
                    .explain(l, &a.packet_id)
                    .map(|v| Output::data(&v))
            }
            "barnhouse_context_feedback" => {
                let a: ContextFeedbackArgs = parse(a)?;
                self.context
                    .feedback(l, &a.packet_id, &a.item_key, a.rating, a.note, agent)
                    .map(|v| Output::data(&v))
            }
            "barnhouse_task_list" => {
                let a: TaskListArgs = parse(a)?;
                self.agent
                    .list_tasks(l, &a.statuses, a.limit)
                    .map(|v| Output::data(&v).with_text(crate::terse::task_list))
            }
            "barnhouse_task_get" => {
                let a: TaskRefArgs = parse(a)?;
                self.agent
                    .get_task(l, a.task_id.as_deref())
                    .map(|v| Output::data(&v).with_text(crate::terse::task_detail))
            }
            "barnhouse_task_create" => {
                let a: TaskCreateArgs = parse(a)?;
                self.agent
                    .create_task(
                        l,
                        agent,
                        NewTask {
                            title: a.title,
                            description: a.description,
                            repositories: a.repositories,
                            start: a.start,
                        },
                    )
                    .map(|v| Output::data(&v))
            }
            "barnhouse_task_update" => {
                let a: TaskUpdateArgs = parse(a)?;
                let changes = a.title.is_some()
                    || a.description.is_some()
                    || a.status.is_some()
                    || a.outcome.is_some();
                // Starting ends in progress: any other status contradicts it.
                if let (true, Some(s)) = (a.start, a.status)
                    && !matches!(s, TaskStatus::Open | TaskStatus::InProgress)
                {
                    return Ok(Err(AppError::InvalidInput(format!(
                        "`start` makes the task in progress; it cannot also set status {s}"
                    ))));
                }
                // Apply (and validate) the changes first, so a rejected
                // change leaves the task unstarted and a reopen
                // (`status: open`) lets a closed task start.
                if changes {
                    let updated = self.agent.update_task(
                        l,
                        agent,
                        &a.task_id,
                        TaskChanges {
                            title: a.title,
                            description: a.description,
                            status: a.status,
                            outcome: a.outcome,
                        },
                    );
                    if !a.start || updated.is_err() {
                        return Ok(updated.map(|v| Output::data(&v)));
                    }
                }
                if a.start {
                    return Ok(self
                        .agent
                        .start_task(l, agent, &a.task_id)
                        .map(|v| Output::data(&v)));
                }
                // No changes and no start: an update that only bumps the
                // timestamp, as before.
                self.agent
                    .update_task(l, agent, &a.task_id, TaskChanges::default())
                    .map(|v| Output::data(&v))
            }
            "barnhouse_task_checkpoint" => {
                let a: TaskCheckpointArgs = parse(a)?;
                self.agent
                    .checkpoint(l, agent, a.task_id.as_deref(), &a.summary, &a.next_steps)
                    .map(|v| Output::data(&v))
            }
            "barnhouse_task_recover" => {
                let a: TaskRefArgs = parse(a)?;
                self.agent.recover(l, a.task_id.as_deref()).map(|b| Output {
                    text: barnhouse_context::render_recovery(&b, RECOVERY_CHARS),
                    structured: serde_json::to_value(&b).unwrap_or_default(),
                    is_error: false,
                    terse: None,
                })
            }
            other => Err(AppError::Internal(format!("tool `{other}` has no handler"))),
        })
    }

    fn memory_search(&self, a: MemorySearchArgs) -> AppResult<Output> {
        let query = MemoryQuery {
            text: a.query.filter(|q| !q.trim().is_empty()),
            statuses: if a.statuses.is_empty() {
                vec![MemoryStatus::Approved]
            } else {
                a.statuses
            },
            types: a.types,
            categories: a.categories,
            scope_kinds: a.scopes,
            repositories: repository_ids(&a.repositories)?,
            limit: a.limit,
            offset: 0,
            ..MemoryQuery::default()
        };
        let list = self
            .memory
            .search(&self.layout, query, a.cursor.as_deref())?;
        let v = serde_json::to_value(&list)
            .map_err(|e| AppError::Internal(format!("cannot encode result: {e}")))?;
        let slim = crate::terse::memory_list(&v);
        let text = crate::terse::memories(&slim);
        Ok(Output::json(slim, Some(text)))
    }

    fn memory_propose(&self, a: MemoryProposeArgs, agent: &Actor) -> AppResult<Output> {
        let supersedes = match &a.supersedes {
            Some(r) => Some(self.memory.get(&self.layout, r)?.memory.lineage_id),
            None => None,
        };
        let draft = MemoryDraft {
            scope: build_scope(
                a.scope.as_deref(),
                a.repository.as_deref(),
                a.package_path.as_deref(),
                a.task.as_deref(),
                a.session.as_deref(),
            )?,
            memory_type: a.memory_type,
            category: a.category,
            title: a.title,
            content: a.content,
            confidence: a.confidence,
            sources: sources(&a.sources, a.note.as_ref())?,
            supersedes,
        };
        self.memory
            .propose(&self.layout, agent, draft)
            .map(|v| Output::data(&v))
    }

    fn memory_update(&self, a: MemoryUpdateArgs, agent: &Actor) -> AppResult<Output> {
        if a.clear_confidence && a.confidence.is_some() {
            return Err(AppError::InvalidInput(
                "give either confidence or clear_confidence, not both".into(),
            ));
        }
        let changes = MemoryChanges {
            title: a.title,
            content: a.content,
            category: a.category,
            confidence: if a.clear_confidence {
                Some(None)
            } else {
                a.confidence.map(Some)
            },
            sources: a.sources.map(|s| sources(&s, None)).transpose()?,
        };
        self.memory
            .update(&self.layout, agent, &a.id, changes)
            .map(|v| Output::data(&v))
    }

    fn context_compile(&self, a: ContextCompileArgs, cancel: &CancelToken) -> AppResult<Output> {
        let mut req = ContextRequest::new(a.task);
        req.repositories = repository_ids(&a.repositories)?;
        req.token_budget = a.token_budget;
        req.seeds = a.seeds;
        req.include_code = a.include_code;
        req.include_memories = a.include_memories;
        req.include_dependencies = a.include_dependencies;
        req.task_ref = a.task_ref;
        req.session_ref = a.session_ref;
        req.agent_role = a.agent_role;
        let packet = self.context.compile(&self.layout, req, cancel)?;
        Ok(Output {
            text: barnhouse_context::render_markdown(&packet),
            structured: packet_summary(&packet, None),
            is_error: false,
            terse: None,
        })
    }
}

/// What an activity entry says about a call: the input's main value, a
/// target, the number of results and a packet handed over.
#[derive(Debug, Default, PartialEq)]
pub struct CallFacts {
    pub summary: Option<String>,
    pub target: Option<String>,
    pub result_count: Option<u32>,
    pub packet_id: Option<barnhouse_shared::Uid>,
}

fn str_arg(args: &Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .filter(|s| !s.trim().is_empty())
}

/// Facts for the activity timeline. Only short, high-level inputs are kept
/// (queries, task descriptions, titles); content fields never are.
pub fn call_facts(args: &Value, out: &Output) -> CallFacts {
    let summary = ["query", "task", "title", "summary", "qualified_name"]
        .iter()
        .find_map(|k| str_arg(args, k));
    let target = ["target", "id", "task_id", "repository", "item_key"]
        .iter()
        .find_map(|k| str_arg(args, k))
        .or_else(|| {
            args.get("targets").and_then(Value::as_array).map(|t| {
                t.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            })
        });
    let st = &out.structured;
    let result_count = [
        "items",
        "steps",
        "links",
        "repositories",
        "backends",
        "added",
    ]
    .iter()
    .find_map(|k| st.get(k).and_then(Value::as_array))
    .map(|a| u32::try_from(a.len()).unwrap_or(u32::MAX));
    let packet_id = st
        .get("packet_id")
        .and_then(Value::as_str)
        .or_else(|| args.get("packet_id").and_then(Value::as_str))
        .and_then(|p| p.parse().ok());
    CallFacts {
        summary,
        target,
        result_count,
        packet_id,
    }
}

impl<P, G> Tools<P, G>
where
    P: StoreProvider<Store: barnhouse_domain::ports::AllStores> + Clone,
    G: GitInspector + Clone,
{
    /// The open session whose client is process `pid`. Lookup failures
    /// leave the call unattributed.
    pub fn session_for_process(&self, pid: u32) -> Option<barnhouse_domain::agent::AgentSession> {
        self.agent
            .session_for_process(&self.layout, pid)
            .inspect_err(|e| tracing::debug!(error = %e, "session lookup failed"))
            .ok()
            .flatten()
    }

    /// Add the call to the activity timeline. Failures are logged and never
    /// affect the call.
    pub fn record_call(
        &self,
        tool: &ToolDef,
        args: &Value,
        out: &Output,
        agent: &Actor,
        session: Option<barnhouse_shared::Uid>,
        duration_ms: u64,
    ) {
        let facts = call_facts(args, out);
        let mut entry = ActivityInput::new(
            barnhouse_domain::activity::ActivitySource::Mcp,
            barnhouse_domain::activity::ActivityKind::ToolCall,
            agent.id.clone(),
        );
        entry.session_id = session;
        entry.tool = Some(tool.name.to_owned());
        entry.summary = facts.summary;
        entry.target = facts.target;
        entry.result_count = if out.is_error {
            None
        } else {
            facts.result_count
        };
        entry.packet_id = facts.packet_id;
        entry.duration_ms = Some(duration_ms);
        entry.is_error = out.is_error;
        if let Err(e) = self.activity.record(&self.layout, vec![entry]) {
            tracing::warn!(tool = tool.name, error = %e, "could not record MCP activity");
        }
    }
}
