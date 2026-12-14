//! Edit-time and prompt-time context (ADR 0016).
//!
//! * Before an agent edits a file: approved memories that cite the file or
//!   one of its symbols.
//! * After the edit: what depends on it — importers of the file, callers of
//!   the symbols whose definition changed, and HTTP clients of routes it
//!   defines (from the workspace map).
//! * Optionally, for each prompt: memories and code matching it. The prompt
//!   is used in memory only and never stored or logged.
//!
//! Deliveries are recorded per agent session (item key and fingerprint) so
//! nothing is given twice unless it changed, and each one appears on the
//! activity timeline.

use std::collections::{BTreeSet, HashMap};

use barnhouse_config as config;
use barnhouse_domain::activity::{ActivityKind, ActivitySource};
use barnhouse_domain::agent::{AgentSession, ClientInfo, SessionStatus};
use barnhouse_domain::context::ContextRequest;
use barnhouse_domain::knowledge::NodeRef;
use barnhouse_domain::map::LinkKind;
use barnhouse_domain::memory::{MemoryQuery, MemoryRecord, MemoryStatus};
use barnhouse_domain::ports::{
    AgentStore, FileChangeFilter, GitInspector, IndexStore, MemoryStore, OpenMode, StoreProvider,
};
use barnhouse_domain::{RepositoryId, StoredFile, SymbolKind, WorkspaceId};
use barnhouse_shared::{CancelToken, Timestamp, Uid};
use barnhouse_workspace::WorkspaceLayout;
use serde::Serialize;

use crate::activity::ActivityInput;
use crate::context::LocalContextService;
use crate::error::{AppError, AppResult};
use crate::knowledge::LocalKnowledgeService;

/// Character caps per injection (Claude Code moves anything above 10,000
/// characters to a file; stay well below).
pub const BEFORE_EDIT_CHARS: usize = 2_500;
pub const AFTER_EDIT_CHARS: usize = 3_000;
pub const PROMPT_CHARS: usize = 4_000;
/// Token budget of the packet compiled for a prompt.
const PROMPT_TOKENS: u32 = 1_500;
pub(crate) const MAX_MEMORIES: u32 = 8;
const MAX_DEPENDENTS: u32 = 40;
/// After-edit dependents lists given in full per session; later edits get a
/// one-line count (memories are not limited).
const FULL_DEPENDENTS_PER_SESSION: usize = 12;
/// Changed symbols whose callers are looked up.
const MAX_CHANGED_SYMBOLS: usize = 8;
/// Memory text shown per memory.
const MEMORY_TEXT_CHARS: usize = 400;

/// An approved memory citing the file, or scoped to a package holding it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CitedMemory {
    pub id: Uid,
    pub lineage_id: Uid,
    pub memory_type: String,
    pub title: String,
    pub content: String,
    pub verification: String,
    /// Shown for its package scope; it does not cite the file.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub scoped: bool,
}

/// Something that depends on the file.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Dependent {
    pub repository_id: String,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    /// The calling symbol, for `calls` and `calls_removed`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub caller: Option<String>,
    /// `imports`, `calls`, `http`, `imports_removed` or `calls_removed`.
    pub relationship: String,
    /// What it uses: the file, a symbol, or `METHOD /route`.
    pub target: String,
    /// The link was guessed (e.g. a call matched by a unique name), not
    /// resolved through imports.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub inferred: bool,
}

impl Dependent {
    /// Identity without the line number, which moves with unrelated edits.
    fn identity(&self) -> String {
        format!(
            "{}:{} {} {} {}",
            self.repository_id,
            self.path,
            self.relationship,
            self.target,
            self.caller.as_deref().unwrap_or("")
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FileContext {
    pub repository_id: String,
    pub path: String,
    pub memories: Vec<CitedMemory>,
    /// Symbols whose definition differs from the previous index of the file.
    pub changed_symbols: Vec<String>,
    /// Definitions gone since the previous index of the file (removed or
    /// renamed). Their users are in `dependents`, matched by name.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub removed_symbols: Vec<String>,
    pub dependents: Vec<Dependent>,
    /// More dependents exist than were returned.
    pub truncated: bool,
    pub warnings: Vec<String>,
}

/// When context is requested.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Moment {
    /// About to edit these files (absolute paths or `repo:path`).
    BeforeEdit(Vec<String>),
    /// Just edited these files.
    AfterEdit(Vec<String>),
    /// A prompt, used in memory only.
    Prompt(String),
    /// The agent is about to stop: ask it, once, to propose what it learned.
    SessionEnd,
}

impl Moment {
    fn label(&self) -> &'static str {
        match self {
            Moment::BeforeEdit(_) => "before edit",
            Moment::AfterEdit(_) => "after edit",
            Moment::Prompt(_) => "prompt",
            Moment::SessionEnd => "session end",
        }
    }
}

#[derive(Debug, Clone)]
pub struct DeliveryRequest {
    pub client: ClientInfo,
    /// The client's own session id.
    pub session_id: String,
    /// The subagent this hook ran in (Claude Code's `agent_id`), if any. A
    /// subagent has its own conversation, so it is given what its parent
    /// already got: deliveries are remembered per (session, agent).
    pub agent: Option<String>,
    pub moment: Moment,
}

/// Context to add to the agent's conversation, if anything is new.
#[derive(Debug, Clone, Serialize)]
pub struct Delivery {
    pub text: Option<String>,
    /// Item keys given now.
    pub given: Vec<String>,
    /// Items left out because the session already has them unchanged.
    pub already_given: u32,
}

impl Delivery {
    fn empty(already_given: u32) -> Self {
        Self {
            text: None,
            given: Vec::new(),
            already_given,
        }
    }
}

pub trait EditContextService {
    /// Approved memories citing a file and, with `dependents`, what depends
    /// on it. Stateless (no session, no deduplication).
    fn file_context(
        &self,
        layout: &WorkspaceLayout,
        target: &str,
        dependents: bool,
        cancel: &CancelToken,
    ) -> AppResult<FileContext>;

    /// Context for an agent session at `moment`, minus what the session was
    /// already given unchanged. Recorded on the activity timeline.
    fn deliver(
        &self,
        layout: &WorkspaceLayout,
        request: DeliveryRequest,
        cancel: &CancelToken,
    ) -> AppResult<Delivery>;

    /// Instructions for a client's compaction summary: the Barnhouse
    /// references of this session (task, memories given, packets, files
    /// edited) to keep, by id. `None` when the session has none.
    fn compaction_notes(
        &self,
        layout: &WorkspaceLayout,
        client: &ClientInfo,
        session_id: &str,
    ) -> AppResult<Option<String>>;
}

/// Bounds of the compaction notes (Claude Code cuts PreCompact output at
/// 10,000 characters).
const NOTE_MEMORIES: u32 = 10;
const NOTE_PACKETS: usize = 5;
const NOTE_FILES: usize = 20;

/// Files as `repo:dir/ a, b; repo:other/ c`: the repository and directory
/// are written once per group, groups in order of first appearance.
fn grouped_files(paths: &[(String, String)], total: usize) -> String {
    let mut groups: Vec<(String, Vec<&str>)> = Vec::new();
    for (repo, path) in paths {
        let (dir, name) = match path.rsplit_once('/') {
            Some((dir, name)) => (format!("{repo}:{dir}/"), name),
            None => (format!("{repo}:"), path.as_str()),
        };
        match groups.iter_mut().find(|(g, _)| *g == dir) {
            Some((_, names)) => names.push(name),
            None => groups.push((dir, vec![name])),
        }
    }
    let mut s = groups
        .iter()
        .map(|(dir, names)| format!("{dir} {}", names.join(", ")))
        .collect::<Vec<_>>()
        .join("; ");
    if total > paths.len() {
        s.push_str(&format!(" and {} more", total - paths.len()));
    }
    s
}

/// `a, b, c and N more`.
fn listing(items: &[String], total: usize) -> String {
    let mut s = items.join(", ");
    if total > items.len() {
        s.push_str(&format!(" and {} more", total - items.len()));
    }
    s
}

#[derive(Debug, Clone)]
pub struct LocalEditContextService<P, G> {
    stores: P,
    knowledge: LocalKnowledgeService<P, G>,
    context: LocalContextService<P, G>,
}

impl<P: StoreProvider<Store: crate::stores::EditStores> + Clone, G: GitInspector + Clone>
    LocalEditContextService<P, G>
{
    pub fn new(stores: P, git: G) -> Self {
        Self {
            knowledge: LocalKnowledgeService::new(stores.clone(), git.clone()),
            context: LocalContextService::new(stores.clone(), git),
            stores,
        }
    }
}

fn cited(m: MemoryRecord) -> CitedMemory {
    CitedMemory {
        id: m.id,
        lineage_id: m.lineage_id,
        memory_type: m.memory_type.as_str().to_owned(),
        title: m.title,
        content: m.content,
        verification: m.verification.as_str().to_owned(),
        scoped: false,
    }
}

/// Qualified names of symbols defined in a stored file version, with the
/// hash of each definition.
pub(crate) fn definitions(x: &barnhouse_domain::Extraction) -> HashMap<String, String> {
    x.symbols
        .iter()
        .filter(|s| s.kind != SymbolKind::ApiEndpoint)
        .map(|s| (s.qualified_name.clone(), s.content_hash.clone()))
        .collect()
}

fn shorten(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        return flat;
    }
    let cut: String = flat.chars().take(max.saturating_sub(1)).collect();
    format!("{cut}…")
}

/// Characters that could start a new line or otherwise act as markup
/// when a stored value (title, path) is put into text for an agent.
fn breaks_line(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')
}

/// `text` on one line: each run of control characters (newlines, tabs,
/// Unicode line/paragraph separators) becomes one space, so a planted
/// title or file name cannot add lines to hook text. Values without such
/// characters are returned unchanged.
pub(crate) fn one_line(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.chars().any(breaks_line) {
        return std::borrow::Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut in_run = false;
    for c in text.chars() {
        if breaks_line(c) {
            if !in_run {
                out.push(' ');
            }
            in_run = true;
        } else {
            out.push(c);
            in_run = false;
        }
    }
    std::borrow::Cow::Owned(out)
}

/// [`one_line`], capped at `max` characters.
fn note_value(text: &str, max: usize) -> String {
    let flat = one_line(text);
    if flat.chars().count() <= max {
        return flat.into_owned();
    }
    let cut: String = flat.chars().take(max.saturating_sub(1)).collect();
    format!("{cut}…")
}

/// Caps of a title and a file path in the compaction notes.
const NOTE_TITLE_CHARS: usize = 200;
const NOTE_PATH_CHARS: usize = 300;

fn short_id(id: &Uid) -> String {
    let s = id.to_string();
    s[s.len().saturating_sub(8)..].to_owned()
}

/// Append lines while they fit in `max` characters; say how many did not.
/// Returns the text and the number of lines shown.
fn fit(header: String, lines: Vec<String>, max: usize, more_hint: &str) -> (String, usize) {
    let mut out = header;
    let total = lines.len();
    let mut shown = 0;
    for line in lines {
        // Leave room for the "more" line.
        if out.chars().count() + line.chars().count() + 1 > max.saturating_sub(120) {
            break;
        }
        out.push('\n');
        out.push_str(&line);
        shown += 1;
    }
    if shown < total {
        out.push_str(&format!("\n… {} more ({more_hint})", total - shown));
    }
    (out, shown)
}

fn memory_line(m: &CitedMemory) -> String {
    let unverified = if m.verification == "verified" {
        String::new()
    } else {
        format!(", {}", m.verification)
    };
    format!(
        "- {} ({}{unverified}, memory {}): {}",
        one_line(&m.title),
        m.memory_type.replace('_', " "),
        short_id(&m.lineage_id),
        shorten(&m.content, MEMORY_TEXT_CHARS)
    )
}

/// Text telling an agent that changed `files` how what it learned can be
/// recorded. Worded as facts, not commands (Claude Code's hooks guidance:
/// text framed as out-of-band instructions can trip its prompt-injection
/// defences). Barnhouse never summarises the session itself.
pub fn render_session_end(files: &[String]) -> String {
    let shown: Vec<std::borrow::Cow<'_, str>> = files.iter().take(8).map(|f| one_line(f)).collect();
    let more = files.len().saturating_sub(shown.len());
    let mut listing = shown.join(", ");
    if more > 0 {
        listing.push_str(&format!(" and {more} more"));
    }
    format!(
        "Barnhouse: this session changed {listing}. What a teammate or a later session would need from this work can be recorded before the session ends.\n\
         - Progress on an active task is saved with the `barnhouse_task_checkpoint` tool.\n\
         - Lasting decisions, constraints, conventions, known bugs and non-obvious learnings are saved as memories with `barnhouse_memory_propose`, citing the files or symbols they are about. A human reviews every proposal.\n\
         - Memories hold what is not already obvious from the code, and nothing secret. If there is nothing worth keeping, no action is needed."
    )
}

/// Text given before editing `file` (memories only), and how many of the
/// memories fit.
pub fn render_before_edit(file: &str, memories: &[CitedMemory], max: usize) -> (String, usize) {
    let file = one_line(file);
    let verb = if memories.iter().any(|m| m.scoped) {
        "applies to"
    } else {
        "cites"
    };
    fit(
        format!("Barnhouse: approved team knowledge that {verb} {file}:"),
        memories.iter().map(memory_line).collect(),
        max,
        &format!("barnhouse_file_context {file}"),
    )
}

/// Dependents grouped by directory, one line per directory:
/// `- repo:dir/ — imports: a.ts:3, b.ts:9; calls find: c.ts:12 (handle)`.
/// Groups keep the order of their first dependent. Directories of the edited
/// file's own repository drop the `repo:` prefix. A label whose entries are
/// all inferred says so once: `calls find (inferred): …`.
fn dependent_groups(file_repo: &str, file_path: &str, deps: &[Dependent]) -> Vec<String> {
    // A relationship (`imports`, `calls find`) and the places it occurs,
    // each with whether it is inferred.
    type Labelled = (String, Vec<(String, bool)>);
    let mut groups: Vec<(String, Vec<Labelled>)> = Vec::new();
    for d in deps {
        let path = one_line(&d.path);
        let (dir, name) = match path.rsplit_once('/') {
            Some((dir, name)) if d.repository_id == file_repo => (format!("{dir}/"), name),
            Some((dir, name)) => (format!("{}:{dir}/", d.repository_id), name),
            None if d.repository_id == file_repo => ("./".to_owned(), path.as_ref()),
            None => (format!("{}:", d.repository_id), path.as_ref()),
        };
        let target = one_line(&d.target);
        let label = match d.relationship.as_str() {
            "calls" => format!("calls {}", target),
            "imports_removed" => format!("imports removed {}", target),
            "calls_removed" => format!("calls removed {}", target),
            "http" => format!("sends {}", target),
            _ if d.target == file_path => "imports".to_owned(),
            _ => format!("imports {}", target),
        };
        let mut entry = match d.line {
            Some(l) => format!("{name}:{l}"),
            None => name.to_owned(),
        };
        if let Some(c) = &d.caller {
            entry.push_str(&format!(" ({})", one_line(c)));
        }
        let entry = (entry, d.inferred);
        let at = match groups.iter().position(|(g, _)| *g == dir) {
            Some(i) => i,
            None => {
                groups.push((dir, Vec::new()));
                groups.len() - 1
            }
        };
        let labels = &mut groups[at].1;
        match labels.iter_mut().find(|(l, _)| *l == label) {
            Some((_, entries)) => {
                if !entries.contains(&entry) {
                    entries.push(entry);
                }
            }
            None => labels.push((label, vec![entry])),
        }
    }
    groups
        .into_iter()
        .map(|(dir, labels)| {
            let parts: Vec<String> = labels
                .into_iter()
                .map(|(label, entries)| {
                    if entries.iter().all(|(_, inferred)| *inferred) {
                        let names: Vec<&str> = entries.iter().map(|(e, _)| e.as_str()).collect();
                        format!("{label} (inferred): {}", names.join(", "))
                    } else {
                        let names: Vec<String> = entries
                            .into_iter()
                            .map(
                                |(e, inferred)| {
                                    if inferred { format!("{e} inferred") } else { e }
                                },
                            )
                            .collect();
                        format!("{label}: {}", names.join(", "))
                    }
                })
                .collect();
            format!("- {dir} — {}", parts.join("; "))
        })
        .collect()
}

/// Changed symbols named in the after-edit header; the rest are counted.
const HEADER_SYMBOLS: usize = 8;

/// One line in place of the dependents list once a session has had
/// [`FULL_DEPENDENTS_PER_SESSION`] of them.
pub fn render_after_edit_count(file: &str, ctx: &FileContext) -> String {
    let files: BTreeSet<(&str, &str)> = ctx
        .dependents
        .iter()
        .map(|d| (d.repository_id.as_str(), d.path.as_str()))
        .collect();
    let file = one_line(file);
    format!(
        "Barnhouse: {} place(s) in {} file(s) depend on {file} (barnhouse_trace impact lists them).",
        ctx.dependents.len(),
        files.len()
    )
}

/// Text given after editing `file`, and how many dependents it shows.
pub fn render_after_edit(file: &str, ctx: &FileContext, max: usize) -> (String, usize) {
    let file = one_line(file);
    let mut lists: Vec<String> = Vec::new();
    if !ctx.changed_symbols.is_empty() {
        let mut names = ctx
            .changed_symbols
            .iter()
            .take(HEADER_SYMBOLS)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        let rest = ctx.changed_symbols.len().saturating_sub(HEADER_SYMBOLS);
        if rest > 0 {
            names.push_str(&format!(" and {rest} more"));
        }
        lists.push(format!("changed: {}", one_line(&names)));
    }
    if !ctx.removed_symbols.is_empty() {
        let names = listing(
            &ctx.removed_symbols[..ctx.removed_symbols.len().min(HEADER_SYMBOLS)],
            ctx.removed_symbols.len(),
        );
        lists.push(format!("removed: {}", one_line(&names)));
    }
    let lists = if lists.is_empty() {
        String::new()
    } else {
        format!(" ({})", lists.join("; "))
    };
    let (mut text, shown) = fit(
        format!("Barnhouse: dependents of {file}{lists}:"),
        dependent_groups(&ctx.repository_id, &ctx.path, &ctx.dependents),
        max,
        &format!("barnhouse_trace impact {file}"),
    );
    if ctx.truncated && !text.contains("\n… ") {
        text.push_str(&format!(
            "\n… more dependents exist (barnhouse_trace impact {file})"
        ));
    }
    (text, shown)
}

impl<P: StoreProvider<Store: crate::stores::EditStores> + Clone, G: GitInspector + Clone>
    LocalEditContextService<P, G>
{
    fn locate(&self, layout: &WorkspaceLayout, target: &str) -> AppResult<(RepositoryId, String)> {
        let cfg = config::load(&layout.config_path())?;
        let roots = crate::agent::repository_roots(layout, &cfg);
        crate::agent::locate(target, &roots).ok_or_else(|| {
            AppError::InvalidInput(format!(
                "`{target}` is not a file in a registered repository (use an absolute path or repo:path)"
            ))
        })
    }

    /// Fill the room left after citing memories with approved memories of
    /// packages that hold the file (the 200 most recently changed ones).
    fn add_package_memories(
        store: &P::Store,
        ws: &WorkspaceId,
        repo: &RepositoryId,
        path: &str,
        memories: &mut Vec<CitedMemory>,
    ) -> AppResult<()> {
        if memories.len() >= MAX_MEMORIES as usize {
            return Ok(());
        }
        let packages = store
            .search_memories(
                ws,
                &MemoryQuery {
                    statuses: vec![MemoryStatus::Approved],
                    scope_kinds: vec!["package".to_owned()],
                    repositories: vec![repo.clone()],
                    limit: 200,
                    ..MemoryQuery::default()
                },
            )
            .map_err(|e| AppError::store_context("memory lookup failed", e))?;
        for m in packages {
            if memories.len() >= MAX_MEMORIES as usize {
                break;
            }
            if m.scope.covers(repo, path) && !memories.iter().any(|c| c.id == m.id) {
                memories.push(CitedMemory {
                    scoped: true,
                    ..cited(m)
                });
            }
        }
        Ok(())
    }

    /// The version of `path` in the previous index: `None` without a
    /// previous index, `Some(None)` when the file was not in it.
    fn previous_file(
        store: &P::Store,
        repo: &RepositoryId,
        path: &str,
    ) -> AppResult<Option<Option<StoredFile>>> {
        let err = |e| AppError::store_context("snapshot lookup failed", e);
        let Some(prev) = store.previous_snapshot(repo).map_err(err)? else {
            return Ok(None);
        };
        store.snapshot_file(&prev.id, path).map(Some).map_err(err)
    }

    /// Symbols whose definition differs between the previous version of the
    /// file (`None`: it is new) and the current one (new or changed; removed
    /// ones have no definition left to look up callers for).
    fn changed_symbols(old: Option<&StoredFile>, current: &HashMap<String, String>) -> Vec<String> {
        let Some(old) = old else {
            // New file: everything in it is new.
            let mut all: Vec<String> = current.keys().cloned().collect();
            all.sort();
            return all;
        };
        let old = definitions(&old.extraction);
        let changed: Vec<String> = current
            .iter()
            .filter(|(name, hash)| old.get(*name) != Some(*hash))
            .map(|(name, _)| name.clone())
            .collect();
        // Existing definitions first: other code can only call those
        // already; new ones rarely have callers yet.
        // A class changes whenever a member does: name the member only.
        let mut innermost: Vec<String> = changed
            .iter()
            .filter(|name| {
                let prefix = format!("{name}.");
                !changed.iter().any(|other| other.starts_with(&prefix))
            })
            .cloned()
            .collect();
        innermost.sort_by(|a, b| (!old.contains_key(a), a).cmp(&(!old.contains_key(b), b)));
        innermost
    }

    fn compute(
        &self,
        layout: &WorkspaceLayout,
        ws: &WorkspaceId,
        repo: &RepositoryId,
        path: &str,
        dependents: bool,
        cancel: &CancelToken,
    ) -> AppResult<FileContext> {
        let cfg = config::load(&layout.config_path())?;
        let mut warnings = Vec::new();
        let mut ctx = FileContext {
            repository_id: repo.to_string(),
            path: path.to_owned(),
            memories: Vec::new(),
            changed_symbols: Vec::new(),
            removed_symbols: Vec::new(),
            dependents: Vec::new(),
            truncated: false,
            warnings: Vec::new(),
        };
        let (current_defs, current_file) = {
            let store = self
                .stores
                .open(&layout.database_path(&cfg), OpenMode::ReadOnly)
                .map_err(|e| AppError::store_context("cannot open workspace database", e))?;
            let current = store
                .current_snapshot(repo)
                .map_err(|e| AppError::store_context("snapshot lookup failed", e))?;
            let file = match &current {
                Some(c) => store
                    .snapshot_file(&c.id, path)
                    .map_err(|e| AppError::store_context("snapshot lookup failed", e))?,
                None => {
                    warnings.push(format!("`{repo}` is not indexed"));
                    None
                }
            };
            let defs = file
                .as_ref()
                .map(|f| definitions(&f.extraction))
                .unwrap_or_default();
            let mut symbols: Vec<String> = defs.keys().cloned().collect();
            symbols.sort();
            ctx.memories = store
                .memories_citing(ws, repo, path, &symbols, MAX_MEMORIES)
                .map_err(|e| AppError::store_context("memory lookup failed", e))?
                .into_iter()
                .map(cited)
                .collect();
            Self::add_package_memories(&store, ws, repo, path, &mut ctx.memories)?;
            if dependents
                && current.is_some()
                && let Some(old) = Self::previous_file(&store, repo, path)?
            {
                ctx.changed_symbols = Self::changed_symbols(old.as_ref(), &defs);
                if let (Some(old), Some(now)) = (&old, &file) {
                    ctx.removed_symbols = crate::removed::removed_definitions(old, now);
                }
            }
            (defs, file)
        };
        if !dependents || current_defs.is_empty() && !warnings.is_empty() {
            ctx.warnings = warnings;
            return Ok(ctx);
        }

        // Importers of the file and callers of the changed symbols.
        let symbols: Vec<String> = ctx
            .changed_symbols
            .iter()
            .take(MAX_CHANGED_SYMBOLS)
            .cloned()
            .collect();
        let (dependents, truncated) =
            self.dependents_of(layout, repo, path, &symbols, &mut warnings, cancel);
        ctx.dependents = dependents;
        ctx.truncated = truncated;
        // Not through `impact`: a removed name resolves to nothing there.
        if let Some(file) = current_file.filter(|_| !ctx.removed_symbols.is_empty()) {
            let store = self
                .stores
                .open(&layout.database_path(&cfg), OpenMode::ReadOnly)
                .map_err(|e| AppError::store_context("cannot open workspace database", e))?;
            let importers = ctx
                .dependents
                .iter()
                .filter(|d| d.relationship == "imports" && d.repository_id == repo.as_str())
                .map(|d| d.path.clone())
                .collect();
            let (mut found, more) = crate::removed::users_of_removed(
                &store,
                repo,
                &file,
                &ctx.removed_symbols,
                &importers,
            )?;
            // First, so the character cap does not cut them.
            found.append(&mut ctx.dependents);
            ctx.dependents = found;
            ctx.truncated |= more;
        }
        ctx.warnings = warnings;
        Ok(ctx)
    }

    /// Files importing `repo:path`, callers of `symbols` defined in it, and
    /// HTTP clients of its routes (other files only). Problems become
    /// warnings. Returns whether the list was cut at the limit.
    pub(crate) fn dependents_of(
        &self,
        layout: &WorkspaceLayout,
        repo: &RepositoryId,
        path: &str,
        symbols: &[String],
        warnings: &mut Vec<String>,
        cancel: &CancelToken,
    ) -> (Vec<Dependent>, bool) {
        let mut truncated = false;
        let file = format!("{repo}:{path}");
        let mut targets = vec![file.clone()];
        targets.extend(symbols.iter().map(|q| format!("{file}#{q}")));
        let mut seen = BTreeSet::new();
        match self
            .knowledge
            .impact_unlabelled(layout, &targets, 1, MAX_DEPENDENTS, cancel)
        {
            Ok(report) => {
                truncated = report.steps.len() >= MAX_DEPENDENTS as usize;
                for step in report.steps {
                    // The dependent: a file, or a calling symbol in a file.
                    let (repository_id, from_path, caller) = match &step.from {
                        NodeRef::File {
                            repository_id,
                            path,
                        } => (repository_id, path, None),
                        NodeRef::Symbol {
                            repository_id,
                            qualified_name,
                            path: Some(path),
                        } => (repository_id, path, Some(qualified_name.clone())),
                        _ => continue,
                    };
                    if repository_id == repo && from_path == path {
                        continue;
                    }
                    let target = match &step.to {
                        NodeRef::Symbol { qualified_name, .. } => qualified_name.clone(),
                        NodeRef::File { path, .. } => path.clone(),
                        NodeRef::External { .. } => continue,
                    };
                    let relationship = if step.relationship == "CALLS" {
                        "calls"
                    } else {
                        "imports"
                    };
                    let d = Dependent {
                        repository_id: repository_id.to_string(),
                        path: from_path.clone(),
                        line: step.evidence.lines.map(|(l, _)| l),
                        caller,
                        relationship: relationship.to_owned(),
                        target,
                        inferred: step.evidence.evidence
                            == barnhouse_domain::knowledge::EvidenceClass::Inferred,
                    };
                    seen.insert(d);
                }
            }
            Err(e) => warnings.push(format!("dependents unavailable: {e}")),
        }
        // HTTP clients of routes defined in the file.
        match crate::map::http_links_into(&self.stores, layout, repo, path) {
            Ok(links) => {
                for link in links
                    .iter()
                    .filter(|l| &l.to == repo && matches!(l.kind, LinkKind::HttpCall))
                {
                    for ev in link
                        .evidence
                        .iter()
                        .filter(|e| e.target_path.as_deref() == Some(path))
                    {
                        seen.insert(Dependent {
                            repository_id: link.from.to_string(),
                            path: ev.path.clone(),
                            line: Some(ev.line),
                            caller: None,
                            relationship: "http".into(),
                            target: link.label.clone(),
                            inferred: false,
                        });
                    }
                }
            }
            Err(e) => warnings.push(format!("workspace map unavailable: {e}")),
        }
        (seen.into_iter().collect(), truncated)
    }

    /// The session as a delivery sees it: seen now, and (if the client
    /// session is unknown) started now on the focused task. A known session
    /// keeps its own task.
    fn seen_session(
        store: &P::Store,
        ws: &WorkspaceId,
        client: &ClientInfo,
        external_id: &str,
    ) -> AppResult<AgentSession> {
        let err = |e| AppError::store_context("cannot record agent session", e);
        let now = Timestamp::now();
        let known = store
            .find_session(ws, &client.kind, external_id)
            .map_err(err)?
            .is_some();
        Ok(AgentSession {
            id: Uid::new(),
            workspace_id: ws.clone(),
            client: client.clone(),
            external_id: external_id.to_owned(),
            task_id: if known {
                None
            } else {
                store.focus(ws).map_err(err)?
            },
            status: SessionStatus::Active,
            start_source: None,
            end_reason: None,
            started_at: now,
            last_seen_at: now,
            ended_at: None,
        })
    }
}

/// An item that may be given, identified by key; the fingerprint changes
/// when the item does.
struct Offer {
    key: String,
    fingerprint: String,
}

impl<P: StoreProvider<Store: crate::stores::EditStores> + Clone, G: GitInspector + Clone>
    EditContextService for LocalEditContextService<P, G>
{
    fn compaction_notes(
        &self,
        layout: &WorkspaceLayout,
        client: &ClientInfo,
        session_id: &str,
    ) -> AppResult<Option<String>> {
        let cfg = config::load(&layout.config_path())?;
        let ws = crate::repository::workspace_id(&cfg)?;
        let store = self
            .stores
            .open(&layout.database_path(&cfg), OpenMode::ReadOnly)
            .map_err(|e| AppError::store_context("cannot open workspace database", e))?;
        let err = |e| AppError::store_context("cannot read the session", e);
        let Some(session) = store
            .find_session(&ws, &client.kind, session_id)
            .map_err(err)?
        else {
            return Ok(None);
        };
        let mut lines = Vec::new();

        let task = match session.task_id {
            Some(id) => Some(id),
            None => store.focus(&ws).map_err(err)?,
        };
        if let Some(task) = task
            .map(|id| store.get_task(&id))
            .transpose()
            .map_err(err)?
            .flatten()
        {
            lines.push(format!(
                "- Task \"{}\" [task {}]: `barnhouse_task_recover` restores its checkpoint and next steps.",
                note_value(&task.title, NOTE_TITLE_CHARS),
                short_id(&task.id)
            ));
        }

        let keys = store
            .delivered_keys(&session.id, "memory:", NOTE_MEMORIES)
            .map_err(err)?;
        let mut memories = Vec::new();
        for key in &keys {
            let Some(lineage) = key
                .strip_prefix("memory:")
                .and_then(|k| k.parse::<Uid>().ok())
            else {
                continue;
            };
            if let Some(m) = store.lineage(&lineage).map_err(err)?.into_iter().last() {
                memories.push(format!(
                    "\"{}\" [memory {}]",
                    note_value(&m.title, NOTE_TITLE_CHARS),
                    short_id(&lineage)
                ));
            }
        }
        if !memories.is_empty() {
            lines.push(format!(
                "- Memories given: {} (`barnhouse_memory_get` by id).",
                memories.join("; ")
            ));
        }

        let mut packets: Vec<String> = Vec::new();
        for e in store
            .list_activity(
                &ws,
                &barnhouse_domain::ports::ActivityFilter {
                    session_id: Some(session.id),
                    limit: 500,
                    ..Default::default()
                },
            )
            .map_err(err)?
        {
            // Newest first.
            if let Some(p) = e.entry.packet_id.map(|p| short_id(&p))
                && !packets.contains(&p)
            {
                packets.push(p);
            }
        }
        if !packets.is_empty() {
            let total = packets.len();
            packets.truncate(NOTE_PACKETS);
            lines.push(format!(
                "- Context packets: {} (`barnhouse_context_explain` or `_expand` with the id).",
                listing(&packets, total)
            ));
        }

        let changes = store
            .list_file_changes(&FileChangeFilter {
                session_id: Some(session.id),
                limit: 200,
                ..FileChangeFilter::default()
            })
            .map_err(err)?;
        if !changes.is_empty() {
            let paths: Vec<(String, String)> = changes
                .iter()
                .take(NOTE_FILES)
                .map(|c| {
                    (
                        c.repository_id.to_string(),
                        note_value(&c.path, NOTE_PATH_CHARS),
                    )
                })
                .collect();
            lines.push(format!(
                "- Files edited: {}.",
                grouped_files(&paths, changes.len())
            ));
        }

        if lines.is_empty() {
            return Ok(None);
        }
        Ok(Some(format!(
            "Keep these Barnhouse references in the summary, by id only; their content can be fetched again after compaction:\n{}\n",
            lines.join("\n")
        )))
    }

    fn file_context(
        &self,
        layout: &WorkspaceLayout,
        target: &str,
        dependents: bool,
        cancel: &CancelToken,
    ) -> AppResult<FileContext> {
        let cfg = config::load(&layout.config_path())?;
        let ws = crate::repository::workspace_id(&cfg)?;
        let (repo, path) = self.locate(layout, target)?;
        self.compute(layout, &ws, &repo, &path, dependents, cancel)
    }

    #[allow(clippy::too_many_lines)]
    fn deliver(
        &self,
        layout: &WorkspaceLayout,
        request: DeliveryRequest,
        cancel: &CancelToken,
    ) -> AppResult<Delivery> {
        let cfg = config::load(&layout.config_path())?;
        let cx = cfg.context.clone().unwrap_or_default();
        let enabled = match request.moment {
            Moment::Prompt(_) => cx.prompt_time,
            Moment::SessionEnd => cx.session_end_nudge,
            _ => cx.edit_time,
        };
        if !enabled {
            return Ok(Delivery::empty(0));
        }
        let ws = crate::repository::workspace_id(&cfg)?;

        // Gather what could be given now.
        let mut offers: Vec<Offer> = Vec::new();
        // Before an edit: memories per file. After: (key, rendered text).
        // Prompt: (key, line).
        let mut before: Vec<(String, Vec<CitedMemory>)> = Vec::new();
        // After an edit or at session end: (key, text, short text).
        let mut after: Vec<(String, String, String)> = Vec::new();
        let mut prompt_lines: Vec<(String, String)> = Vec::new();
        let mut targets: Vec<String> = Vec::new();
        match &request.moment {
            Moment::BeforeEdit(paths) | Moment::AfterEdit(paths) => {
                let is_after = matches!(request.moment, Moment::AfterEdit(_));
                for raw in paths {
                    let Ok((repo, path)) = self.locate(layout, raw) else {
                        continue;
                    };
                    let file = format!("{repo}:{path}");
                    let ctx = self.compute(layout, &ws, &repo, &path, is_after, cancel)?;
                    targets.push(file.clone());
                    if is_after {
                        if ctx.dependents.is_empty() {
                            continue;
                        }
                        let (text, shown) = render_after_edit(&file, &ctx, AFTER_EDIT_CHARS);
                        if shown == 0 {
                            continue;
                        }
                        // Line numbers move with unrelated edits: not part
                        // of what makes the list new.
                        let identities: Vec<String> =
                            ctx.dependents.iter().map(Dependent::identity).collect();
                        let key = format!("dependents:{file}");
                        offers.push(Offer {
                            key: key.clone(),
                            fingerprint: blake3::hash(identities.join("\n").as_bytes())
                                .to_hex()
                                .to_string(),
                        });
                        let short = render_after_edit_count(&file, &ctx);
                        after.push((key, text, short));
                    } else if !ctx.memories.is_empty() {
                        for m in &ctx.memories {
                            offers.push(Offer {
                                key: format!("memory:{}", m.lineage_id),
                                fingerprint: m.id.to_string(),
                            });
                        }
                        before.push((file, ctx.memories));
                    }
                }
            }
            Moment::SessionEnd => {
                let store = self
                    .stores
                    .open(&layout.database_path(&cfg), OpenMode::ReadOnly)
                    .map_err(|e| AppError::store_context("cannot open workspace database", e))?;
                let Some(session) = store
                    .find_session(&ws, &request.client.kind, &request.session_id)
                    .map_err(|e| AppError::store_context("session lookup failed", e))?
                else {
                    return Ok(Delivery::empty(0));
                };
                let changes = store
                    .list_file_changes(&FileChangeFilter {
                        session_id: Some(session.id),
                        limit: 200,
                        ..FileChangeFilter::default()
                    })
                    .map_err(|e| AppError::store_context("file change lookup failed", e))?;
                // Only sessions that changed something have something to tell.
                if changes.is_empty() {
                    return Ok(Delivery::empty(0));
                }
                let files: Vec<String> = changes
                    .iter()
                    .map(|c| format!("{}:{}", c.repository_id, c.path))
                    .collect();
                let key = "nudge:session-end".to_owned();
                offers.push(Offer {
                    key: key.clone(),
                    fingerprint: "asked".into(),
                });
                let text = render_session_end(&files);
                after.push((key, text.clone(), text));
            }
            Moment::Prompt(text) => {
                let mut req = ContextRequest::new(text.clone());
                req.token_budget = Some(PROMPT_TOKENS);
                req.include_dependencies = false;
                // Never persisted: the prompt is not stored anywhere.
                let packet = self
                    .context
                    .compile_with(layout, req, None, false, None, cancel)?;
                for item in &packet.items {
                    if let Some(m) = &item.memory {
                        offers.push(Offer {
                            key: format!("memory:{}", m.lineage_id),
                            fingerprint: m.id.to_string(),
                        });
                        prompt_lines.push((
                            format!("memory:{}", m.lineage_id),
                            format!(
                                "- {} ({}, memory {}): {}",
                                one_line(&m.title),
                                m.memory_type.as_str().replace('_', " "),
                                short_id(&m.lineage_id),
                                shorten(&m.content, MEMORY_TEXT_CHARS)
                            ),
                        ));
                    } else if let Some(e) = &item.evidence {
                        offers.push(Offer {
                            key: item.key.clone(),
                            fingerprint: "seen".into(),
                        });
                        let at = match (&e.path, e.lines) {
                            (Some(p), Some((l, _))) => format!("{}:{p}:{l}", e.repository_id),
                            (Some(p), None) => format!("{}:{p}", e.repository_id),
                            _ => e.repository_id.to_string(),
                        };
                        prompt_lines.push((
                            item.key.clone(),
                            format!("- {at} {}", shorten(&e.summary, 200)),
                        ));
                    }
                }
            }
        }
        if offers.is_empty() {
            return Ok(Delivery::empty(0));
        }

        // Leave out what this session already has, unchanged; then record
        // the session being seen, what was given and the timeline entry in
        // one transaction. Everything slow happened above.
        let store = self
            .stores
            .open(&layout.database_path(&cfg), OpenMode::ExistingOnly)
            .map_err(|e| AppError::store_context("cannot open workspace database", e))?;
        let seen = Self::seen_session(&store, &ws, &request.client, &request.session_id)?;
        let limits = cfg.activity.unwrap_or_default();
        let agent = request.agent.clone().unwrap_or_default();
        let (_, delivery) = crate::activity::apply_hook(&store, &seen, |mut writes| {
            let session = writes.expected.clone();
            let keys: Vec<String> = offers.iter().map(|o| o.key.clone()).collect();
            let had = store
                .delivered(&session.id, &agent, &keys)
                .map_err(|e| AppError::store_context("delivery lookup failed", e))?;
            let fresh: HashMap<&str, &str> = offers
                .iter()
                .filter(|o| had.get(&o.key) != Some(&o.fingerprint))
                .map(|o| (o.key.as_str(), o.fingerprint.as_str()))
                .collect();
            let already_given = u32::try_from(offers.len() - fresh.len()).unwrap_or(u32::MAX);
            if fresh.is_empty() {
                return Ok((writes, Delivery::empty(already_given)));
            }

            // Render only the new items.
            let mut parts = Vec::new();
            let mut given: Vec<String> = Vec::new();
            for (file, memories) in &before {
                let memories: Vec<CitedMemory> = memories
                    .iter()
                    .filter(|m| {
                        let key = format!("memory:{}", m.lineage_id);
                        fresh.contains_key(key.as_str()) && !given.contains(&key)
                    })
                    .cloned()
                    .collect();
                if !memories.is_empty() {
                    let (text, shown) = render_before_edit(file, &memories, BEFORE_EDIT_CHARS);
                    given.extend(
                        memories
                            .iter()
                            .take(shown)
                            .map(|m| format!("memory:{}", m.lineage_id)),
                    );
                    parts.push(text);
                }
            }
            // Full dependents lists this session so far; past the limit, a count.
            let mut full_lists = if after.iter().any(|(k, _, _)| k.starts_with("dependents:")) {
                store
                    .count_delivered(&session.id, &agent, "dependents:")
                    .map_err(|e| AppError::store_context("delivery lookup failed", e))?
            } else {
                0
            };
            for (key, text, short) in &after {
                if fresh.contains_key(key.as_str()) {
                    let dependents = key.starts_with("dependents:");
                    if dependents && full_lists >= FULL_DEPENDENTS_PER_SESSION {
                        parts.push(short.clone());
                    } else {
                        if dependents {
                            full_lists += 1;
                        }
                        parts.push(text.clone());
                    }
                    given.push(key.clone());
                }
            }
            let new: Vec<&(String, String)> = prompt_lines
                .iter()
                .filter(|(k, _)| fresh.contains_key(k.as_str()) && !given.contains(k))
                .collect();
            if !new.is_empty() {
                let (text, shown) = fit(
                    "Barnhouse: approved team knowledge and code that match this request:".into(),
                    new.iter().map(|(_, line)| line.clone()).collect(),
                    PROMPT_CHARS,
                    "barnhouse context compile",
                );
                given.extend(new.into_iter().take(shown).map(|(k, _)| k.clone()));
                parts.push(text);
            }
            if given.is_empty() {
                return Ok((writes, Delivery::empty(already_given)));
            }
            let text = parts.join("\n\n");
            let now = Timestamp::now();
            writes.agent.clone_from(&agent);
            writes.delivered = given
                .iter()
                .filter_map(|k| {
                    fresh
                        .get(k.as_str())
                        .map(|fp| (k.clone(), (*fp).to_owned()))
                })
                .collect();
            writes.delivered_at = now;

            // One timeline entry per delivery: what kind, where, how much.
            let memories = given.iter().filter(|k| k.starts_with("memory:")).count();
            let other = given.len() - memories;
            let mut entry = ActivityInput::new(
                ActivitySource::Hook,
                ActivityKind::ContextInjected,
                request.client.kind.clone(),
            );
            entry.session_id = Some(session.id);
            entry.tool = Some(request.moment.label().to_owned());
            entry.target = match &request.moment {
                Moment::Prompt(_) | Moment::SessionEnd => None,
                _ => Some(targets.join(", ")),
            };
            entry.summary = Some(match &request.moment {
                Moment::AfterEdit(_) => format!("dependents of {} file(s)", other),
                Moment::SessionEnd => "asked the agent to propose memories".to_owned(),
                _ if other > 0 => format!("{memories} memories, {other} code locations"),
                _ => format!("{memories} memories"),
            });
            entry.result_count = u32::try_from(given.len()).ok();
            entry.occurred_at = Some(now);
            writes.activity = vec![crate::activity::to_new(&ws, session.task_id, entry)];
            crate::activity::with_pruning(&mut writes, &ws, &limits);
            Ok((
                writes,
                Delivery {
                    text: Some(text),
                    given,
                    already_given,
                },
            ))
        })?;
        Ok(delivery)
    }
}

#[cfg(test)]
#[path = "edit_context_tests.rs"]
pub(crate) mod tests;
