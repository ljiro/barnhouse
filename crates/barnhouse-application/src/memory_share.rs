//! Shareable memory (ADR 0017): approved memories as deterministic Markdown
//! files, and files back into **proposals**.
//!
//! - Export writes one `<lineage-id>.md` per approved memory to a directory:
//!   `<workspace>/.barnhouse-context/memories/` by default, or any directory
//!   the user names. Only this explicit command writes there. Files are
//!   rewritten only when their content changes; a file whose content is not
//!   a version this workspace knows (edited or exported elsewhere and not yet
//!   imported) is never overwritten.
//! - Import turns files into proposals. Nothing is ever approved by import;
//!   identical memories are recognised; a file that differs from the
//!   approved version becomes a new proposed version of it (the approved
//!   version stays until a human approves the change).

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use barnhouse_domain::memory::{
    Actor, ActorKind, MemoryCategory, MemoryDraft, MemoryQuery, MemoryRecord, MemoryScope,
    MemorySource, MemoryStatus, MemoryType, MemoryVerification, SourceKind,
};
use barnhouse_domain::ports::{MemoryStore, StoreProvider};
use barnhouse_domain::{RepositoryId, WorkspaceId};
use barnhouse_shared::{Timestamp, Uid};
use barnhouse_workspace::{WorkspaceError, WorkspaceLayout};
use serde::{Deserialize, Serialize};

use super::{LocalMemoryService, build_scope, short, store_error};
use crate::error::{AppError, AppResult};

/// Subdirectory of `.barnhouse-context/` used when no directory is given.
pub const MEMORY_FILES_DIR: &str = "memories";
/// Larger files are not memory files (content is capped at 8,000 characters).
pub const MAX_MEMORY_FILE_BYTES: u64 = 64 * 1024;

const FENCE: &str = "+++";
const HEADER: &str =
    "# Approved Barnhouse memory. Edit, then run `barnhouse memory import` to propose the change.";

/// TOML front matter. Field order is the file order (deterministic output).
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FrontMatter {
    /// Lineage id: stable across versions and workspaces.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    version: Option<u32>,
    #[serde(rename = "type")]
    memory_type: String,
    category: String,
    scope: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    repository: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    package_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    task: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    confidence: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    supersedes: Option<String>,
    /// Informational; import never uses these to approve anything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    approved_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    approved_at: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    sources: Vec<FileSource>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileSource {
    kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    repository: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    symbol: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lines: Option<[u32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    uri: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    /// BLAKE3 of the cited file when the memory was approved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    content_hash: Option<String>,
}

/// File name of a memory: its lineage id.
pub fn memory_file_name(lineage: &Uid) -> String {
    format!("{lineage}.md")
}

/// Whether a memory can be shared. Session-scoped memories stay local.
pub fn is_shareable(m: &MemoryRecord) -> bool {
    !matches!(m.scope, MemoryScope::Session { .. })
}

/// Render a memory as Markdown with TOML front matter. Deterministic: the
/// same version always renders to the same bytes.
pub fn render_memory_file(m: &MemoryRecord) -> AppResult<String> {
    let (repository, package_path, task) = match &m.scope {
        MemoryScope::Workspace => (None, None, None),
        MemoryScope::Repository { repository_id } => (Some(repository_id), None, None),
        MemoryScope::Package {
            repository_id,
            path,
        } => (Some(repository_id), Some(path.clone()), None),
        MemoryScope::Task { task } => (None, None, Some(task.clone())),
        MemoryScope::Session { .. } => {
            return Err(AppError::InvalidInput(
                "session-scoped memories are not shared".into(),
            ));
        }
    };
    let front = FrontMatter {
        id: Some(m.lineage_id.to_string()),
        version: Some(m.version),
        memory_type: m.memory_type.as_str().to_owned(),
        category: m.category.as_str().to_owned(),
        scope: m.scope.kind_str().to_owned(),
        repository: repository.map(|r| r.as_str().to_owned()),
        package_path,
        task,
        confidence: m.confidence,
        supersedes: m.supersedes_lineage_id.map(|l| l.to_string()),
        author: Some(m.author.to_string()),
        approved_by: m.decision.as_ref().map(|d| d.by.to_string()),
        approved_at: m.decision.as_ref().map(|d| d.at.to_rfc3339()),
        sources: m.sources.iter().map(file_source).collect(),
    };
    let toml = toml::to_string(&front)
        .map_err(|e| AppError::Internal(format!("cannot render memory front matter: {e}")))?;
    Ok(format!(
        "{FENCE}\n{HEADER}\n{}{}{FENCE}\n\n# {}\n\n{}\n",
        toml,
        if toml.ends_with('\n') { "" } else { "\n" },
        m.title.trim(),
        m.content.trim()
    ))
}

fn file_source(s: &MemorySource) -> FileSource {
    FileSource {
        kind: s.kind().as_str().to_owned(),
        repository: s.repository_id.as_ref().map(|r| r.as_str().to_owned()),
        path: s.path.clone(),
        symbol: s.symbol.clone(),
        lines: s.lines.map(|(a, b)| [a, b]),
        commit: s.commit_sha.clone(),
        uri: s.uri.clone(),
        note: s.note.clone(),
        content_hash: s.content_hash.clone(),
    }
}

/// A memory file read back: its lineage (if it names one) and a draft.
#[derive(Debug, Clone)]
pub struct ParsedMemoryFile {
    pub lineage: Option<Uid>,
    pub draft: MemoryDraft,
}

/// Whether `text` looks like a memory file (starts with front matter).
pub fn is_memory_file(text: &str) -> bool {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    text.starts_with("+++\n") || text.starts_with("+++\r\n")
}

/// Parse a memory file. Errors are human-readable and name the problem.
pub fn parse_memory_file(text: &str) -> Result<ParsedMemoryFile, String> {
    let text = text
        .strip_prefix('\u{feff}')
        .unwrap_or(text)
        .replace("\r\n", "\n");
    let rest = text
        .strip_prefix("+++\n")
        .ok_or("the file must start with `+++` front matter")?;
    let (front, body) = match rest.find("\n+++\n") {
        Some(i) => (&rest[..=i], &rest[i + 5..]),
        None => match rest.strip_suffix("\n+++") {
            Some(f) => (f, ""),
            None => return Err("the front matter is not closed with `+++`".into()),
        },
    };
    let fm: FrontMatter = toml::from_str(front).map_err(|e| {
        // Line within the file (the opening fence is line 1).
        let line = e
            .span()
            .map(|s| format!(" (line {})", front[..s.start].matches('\n').count() + 2))
            .unwrap_or_default();
        format!("invalid front matter{line}: {}", e.message().trim())
    })?;
    let body = body.trim_start_matches('\n');
    let (first, content) = body.split_once('\n').unwrap_or((body, ""));
    let title = first
        .strip_prefix("# ")
        .ok_or("the first line after the front matter must be `# <title>`")?;

    let lineage = fm
        .id
        .as_deref()
        .map(|i| i.parse::<Uid>().map_err(|_| format!("invalid id `{i}`")))
        .transpose()?;
    let memory_type = MemoryType::parse(&fm.memory_type)
        .ok_or_else(|| format!("unknown type `{}`", fm.memory_type))?;
    let category = MemoryCategory::parse(&fm.category)
        .ok_or_else(|| format!("unknown category `{}`", fm.category))?;
    if fm.scope == "session" {
        return Err("session-scoped memories are not shared".into());
    }
    let scope = build_scope(
        Some(&fm.scope),
        fm.repository.as_deref(),
        fm.package_path.as_deref(),
        fm.task.as_deref(),
        None,
    )
    .map_err(|e| e.to_string().replace("--repo", "`repository`"))?;
    let supersedes = fm
        .supersedes
        .as_deref()
        .map(|i| {
            i.parse::<Uid>()
                .map_err(|_| format!("invalid supersedes `{i}`"))
        })
        .transpose()?;
    let sources = fm
        .sources
        .into_iter()
        .enumerate()
        .map(|(i, s)| memory_source(i, s))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(ParsedMemoryFile {
        lineage,
        draft: MemoryDraft {
            scope,
            memory_type,
            category,
            title: title.trim().to_owned(),
            content: content.trim().to_owned(),
            confidence: fm.confidence,
            sources,
            supersedes,
        },
    })
}

fn memory_source(i: usize, s: FileSource) -> Result<MemorySource, String> {
    let kind = SourceKind::parse(&s.kind)
        .ok_or_else(|| format!("sources[{i}]: unknown kind `{}`", s.kind))?;
    let repository_id = s
        .repository
        .as_deref()
        .map(|r| {
            RepositoryId::new(r).map_err(|e| format!("sources[{i}]: invalid repository `{r}`: {e}"))
        })
        .transpose()?;
    Ok(MemorySource {
        kind: Some(kind),
        repository_id,
        path: s.path,
        symbol: s.symbol,
        lines: s.lines.map(|[a, b]| (a, b)),
        content_hash: s.content_hash,
        commit_sha: s.commit,
        uri: s.uri,
        note: s.note,
    })
}

/// Same knowledge: everything a file carries except provenance and the
/// recorded file hashes.
fn same_knowledge(d: &MemoryDraft, r: &MemoryRecord) -> bool {
    let norm = |s: &MemorySource| MemorySource {
        kind: Some(s.kind()),
        content_hash: None,
        ..s.clone()
    };
    d.memory_type == r.memory_type
        && d.category == r.category
        && d.scope == r.scope
        && d.title.trim() == r.title
        && d.content.trim() == r.content
        && d.confidence == r.confidence
        && d.sources.len() == r.sources.len()
        && d.sources
            .iter()
            .zip(&r.sources)
            .all(|(a, b)| norm(a) == norm(b))
}

#[derive(Debug, Clone, Default)]
pub struct ExportOptions {
    /// Target directory; default `<workspace>/.barnhouse-context/memories`.
    pub directory: Option<PathBuf>,
    /// Report differences without writing.
    pub check: bool,
    /// Remove files of memories that are known here but no longer approved.
    pub prune: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ExportReport {
    pub directory: PathBuf,
    pub check: bool,
    /// Approved, shareable memories.
    pub memories: usize,
    pub created: Vec<String>,
    pub updated: Vec<String>,
    pub unchanged: usize,
    /// Files removed (or, with `check`, to remove) by `prune`.
    pub removed: Vec<String>,
    /// Files whose content is not a version this workspace knows; never
    /// overwritten or removed. Import them first.
    pub not_imported: Vec<String>,
    /// Files holding an open proposal here; kept until it is approved
    /// (then exported) or rejected (then replaced).
    pub pending_approval: Vec<String>,
    /// Files of memories known here that are no longer approved (kept
    /// unless `prune`).
    pub no_longer_approved: Vec<String>,
    /// Approved session-scoped memories (not shared).
    pub skipped_session: usize,
    /// The directory differs from the approved memories (including files
    /// left alone because they hold unimported or pending changes).
    pub drift: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ImportOptions {
    /// Source directory; default `<workspace>/.barnhouse-context/memories`.
    pub directory: Option<PathBuf>,
    /// Report what would happen without storing proposals.
    pub dry_run: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportOutcome {
    /// A new memory, stored as a proposal.
    Proposed,
    /// Differs from this workspace's version: a new proposed version.
    ProposedChange,
    /// Identical to the approved version.
    Unchanged,
    /// Identical to an open proposal.
    AlreadyProposed,
    /// Identical to an earlier (superseded or rejected) version.
    Outdated,
    /// Identical to a different memory here.
    Duplicate,
    /// Not imported (see `detail`).
    Invalid,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportItem {
    pub file: String,
    pub outcome: ImportOutcome,
    /// Proposal created, or the existing memory it matched.
    pub memory_id: Option<Uid>,
    pub detail: Option<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ImportReport {
    pub directory: PathBuf,
    pub dry_run: bool,
    pub items: Vec<ImportItem>,
    /// Markdown files without front matter (e.g. a README).
    pub ignored: Vec<String>,
}

impl ImportReport {
    pub fn count(&self, outcome: ImportOutcome) -> usize {
        self.items.iter().filter(|i| i.outcome == outcome).count()
    }
}

/// Export approved memories to files and import files as proposals.
pub trait MemoryShareService {
    fn export(&self, layout: &WorkspaceLayout, options: &ExportOptions) -> AppResult<ExportReport>;
    /// Files become proposals; nothing is approved.
    fn import(&self, layout: &WorkspaceLayout, options: &ImportOptions) -> AppResult<ImportReport>;
}

fn io_error(path: &Path, source: std::io::Error) -> AppError {
    AppError::Workspace(WorkspaceError::Io {
        path: path.to_owned(),
        source,
    })
}

/// The export/import directory. Never inside `.barnhouse/` (operational
/// state). Returns `None` when it does not exist and `create` is false.
fn resolve_dir(
    layout: &WorkspaceLayout,
    directory: Option<&Path>,
    create: bool,
) -> AppResult<(PathBuf, Option<PathBuf>)> {
    let dir = directory
        .map(Path::to_path_buf)
        .unwrap_or_else(|| layout.context_dir().join(MEMORY_FILES_DIR));
    if create {
        fs::create_dir_all(&dir).map_err(|e| io_error(&dir, e))?;
    }
    let canonical = match fs::canonicalize(&dir) {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((dir, None)),
        Err(e) => return Err(io_error(&dir, e)),
    };
    if !canonical.is_dir() {
        return Err(AppError::InvalidInput(format!(
            "{} is not a directory",
            dir.display()
        )));
    }
    let state = fs::canonicalize(layout.state_dir()).unwrap_or_else(|_| layout.state_dir());
    if canonical.starts_with(&state) {
        return Err(AppError::InvalidInput(format!(
            "{} is inside Barnhouse's operational state; choose another directory",
            dir.display()
        )));
    }
    Ok((dir, Some(canonical)))
}

/// Markdown files in `dir` (regular files only; symlinks are skipped),
/// sorted by name.
fn markdown_files(dir: &Path) -> AppResult<Vec<(String, PathBuf)>> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| io_error(dir, e))? {
        let entry = entry.map_err(|e| io_error(dir, e))?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let meta = entry.metadata().map_err(|e| io_error(&entry.path(), e))?;
        if name.starts_with('.') || !name.ends_with(".md") || !meta.file_type().is_file() {
            continue;
        }
        out.push((name, entry.path()));
    }
    out.sort();
    Ok(out)
}

fn read_bounded(path: &Path) -> AppResult<Option<String>> {
    let meta = fs::symlink_metadata(path).map_err(|e| io_error(path, e))?;
    if !meta.file_type().is_file() || meta.len() > MAX_MEMORY_FILE_BYTES {
        return Ok(None);
    }
    fs::read_to_string(path)
        .map(Some)
        .or_else(|e| match e.kind() {
            std::io::ErrorKind::InvalidData => Ok(None),
            _ => Err(io_error(path, e)),
        })
}

/// Replace `dir/name` atomically. Refuses to write through a symlink.
fn write_file(dir: &Path, name: &str, text: &str) -> AppResult<()> {
    let path = dir.join(name);
    if fs::symlink_metadata(&path).is_ok_and(|m| !m.file_type().is_file()) {
        return Err(AppError::InvalidInput(format!(
            "{} is not a regular file; refusing to replace it",
            path.display()
        )));
    }
    let tmp = dir.join(format!(".{name}.tmp-{}", std::process::id()));
    let write = || -> std::io::Result<()> {
        let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        fs::rename(&tmp, &path)
    };
    write().map_err(|e| {
        let _ = fs::remove_file(&tmp);
        io_error(&path, e)
    })
}

/// Outcome of importing one file: outcome, memory, detail, warnings.
type Judged = (ImportOutcome, Option<Uid>, Option<String>, Vec<String>);

/// An existing file compared with this workspace.
enum FileState {
    /// Not a version known here (edited or exported elsewhere): import it.
    Unknown,
    /// An open proposal here: kept until a human decides.
    Proposed,
    /// An approved, superseded or rejected version: safe to replace.
    Settled,
}

impl<P: StoreProvider> LocalMemoryService<P> {
    /// Every memory with one of `statuses`, oldest first.
    fn all_memories(
        store: &P::Store,
        ws: &WorkspaceId,
        statuses: Vec<MemoryStatus>,
    ) -> AppResult<Vec<MemoryRecord>> {
        let mut out = Vec::new();
        loop {
            let page = store
                .search_memories(
                    ws,
                    &MemoryQuery {
                        statuses: statuses.clone(),
                        limit: 200,
                        offset: out.len() as u32,
                        ..MemoryQuery::default()
                    },
                )
                .map_err(|e| store_error("memory listing failed", e))?;
            if page.is_empty() {
                break;
            }
            out.extend(page);
        }
        Ok(out)
    }

    /// What an existing file holds relative to this workspace's versions of
    /// its lineage.
    fn file_state(store: &P::Store, lineage: &Uid, text: &str) -> AppResult<FileState> {
        let Ok(parsed) = parse_memory_file(text) else {
            return Ok(FileState::Unknown);
        };
        let versions = store
            .lineage(lineage)
            .map_err(|e| store_error("lookup failed", e))?;
        Ok(
            match versions.iter().find(|v| same_knowledge(&parsed.draft, v)) {
                None => FileState::Unknown,
                Some(v) if v.status == MemoryStatus::Proposed => FileState::Proposed,
                Some(_) => FileState::Settled,
            },
        )
    }

    fn import_one(
        &self,
        store: &P::Store,
        cfg: &barnhouse_config::Config,
        ws: &WorkspaceId,
        known: &mut Vec<MemoryRecord>,
        parsed: ParsedMemoryFile,
        dry_run: bool,
    ) -> AppResult<Judged> {
        let ParsedMemoryFile { lineage, mut draft } = parsed;
        let problems = draft.problems();
        if !problems.is_empty() {
            return Ok((
                ImportOutcome::Invalid,
                None,
                Some(problems.join("; ")),
                vec![],
            ));
        }
        let versions = match &lineage {
            Some(l) => store
                .lineage(l)
                .map_err(|e| store_error("lookup failed", e))?,
            None => vec![],
        };
        let approved = versions.iter().find(|v| v.status == MemoryStatus::Approved);
        if let Some(same) = versions.iter().find(|v| same_knowledge(&draft, v)) {
            let (outcome, detail) = match same.status {
                MemoryStatus::Approved => (ImportOutcome::Unchanged, None),
                MemoryStatus::Proposed => (ImportOutcome::AlreadyProposed, None),
                status => (
                    ImportOutcome::Outdated,
                    Some(format!(
                        "matches version {} here, which is {status}",
                        same.version
                    )),
                ),
            };
            return Ok((outcome, Some(same.id), detail, vec![]));
        }
        if versions.is_empty()
            && let Some(other) = known.iter().find(|v| same_knowledge(&draft, v))
        {
            // `known` also holds proposals made earlier in this import.
            if Some(other.lineage_id) == lineage {
                return Ok((ImportOutcome::AlreadyProposed, Some(other.id), None, vec![]));
            }
            return Ok((
                ImportOutcome::Duplicate,
                Some(other.id),
                Some(format!("same as memory {}", short(&other.lineage_id))),
                vec![],
            ));
        }

        // Recorded hashes describe the cited file when the memory was
        // approved elsewhere; the proposal cites this workspace's index.
        let mut warnings = Vec::new();
        for source in &mut draft.sources {
            if let Some(recorded) = source.content_hash.take()
                && let Some(current) = Self::current_hash(store, source)?
                && current != recorded
            {
                warnings.push(format!(
                    "{}:{} changed since this memory was exported",
                    source
                        .repository_id
                        .as_ref()
                        .map(RepositoryId::as_str)
                        .unwrap_or_default(),
                    source.path.as_deref().unwrap_or_default()
                ));
            }
        }
        if let Some(other) = draft.supersedes
            && store
                .lineage(&other)
                .map_err(|e| store_error("lookup failed", e))?
                .is_empty()
        {
            warnings.push(format!(
                "supersedes memory {other}, which is not in this workspace; ignored"
            ));
            draft.supersedes = None;
        }
        let (verification, more) = match Self::prepare(cfg, store, &mut draft) {
            Ok(v) => v,
            Err(AppError::InvalidInput(m) | AppError::NotFound(m)) => {
                return Ok((ImportOutcome::Invalid, None, Some(m), warnings));
            }
            Err(e) => return Err(e),
        };
        warnings.extend(more);

        let now = Timestamp::now();
        let id = Uid::new();
        let (lineage_id, version, base, outcome, detail) = match approved {
            Some(a) => (
                a.lineage_id,
                versions.iter().map(|v| v.version).max().unwrap_or(0) + 1,
                Some(a.id),
                ImportOutcome::ProposedChange,
                Some(format!(
                    "differs from approved version {}; approve the proposal to replace it",
                    a.version
                )),
            ),
            None if !versions.is_empty() => (
                versions[0].lineage_id,
                versions.iter().map(|v| v.version).max().unwrap_or(0) + 1,
                None,
                ImportOutcome::ProposedChange,
                None,
            ),
            // A new memory keeps the file's id so later exports and imports
            // across workspaces refer to the same lineage.
            None => (
                lineage.unwrap_or(id),
                1,
                None,
                ImportOutcome::Proposed,
                None,
            ),
        };
        let author = Actor {
            kind: ActorKind::Barnhouse,
            id: "import".into(),
            session: None,
        };
        let record = MemoryRecord {
            id,
            lineage_id,
            version,
            scope: draft.scope,
            memory_type: draft.memory_type,
            category: draft.category,
            title: draft.title.trim().to_owned(),
            content: draft.content.trim().to_owned(),
            confidence: draft.confidence,
            status: MemoryStatus::Proposed,
            verification,
            verified_at: (verification == MemoryVerification::Verified).then_some(now),
            base_version_id: base,
            supersedes_lineage_id: draft.supersedes,
            superseded_by_id: None,
            author: author.clone(),
            decision: None,
            sources: draft.sources,
            created_at: now,
            updated_at: now,
        };
        if !dry_run {
            Self::insert(store, ws, &record, &author)?;
        }
        known.push(record);
        Ok((outcome, Some(id), detail, warnings))
    }
}

impl<P: StoreProvider> MemoryShareService for LocalMemoryService<P> {
    fn export(&self, layout: &WorkspaceLayout, options: &ExportOptions) -> AppResult<ExportReport> {
        let (_, ws, store) = self.open(layout, false)?;
        let (dir, canonical) = resolve_dir(layout, options.directory.as_deref(), !options.check)?;
        let mut report = ExportReport {
            directory: dir.clone(),
            check: options.check,
            ..ExportReport::default()
        };
        let mut wanted = BTreeSet::new();
        for m in Self::all_memories(&store, &ws, vec![MemoryStatus::Approved])? {
            if !is_shareable(&m) {
                report.skipped_session += 1;
                continue;
            }
            report.memories += 1;
            let name = memory_file_name(&m.lineage_id);
            wanted.insert(name.clone());
            let text = render_memory_file(&m)?;
            let path = dir.join(&name);
            let existing = match &canonical {
                Some(_) if fs::symlink_metadata(&path).is_ok() => match read_bounded(&path)? {
                    Some(t) => Some(t),
                    None => {
                        report.not_imported.push(name);
                        continue;
                    }
                },
                _ => None,
            };
            match existing {
                Some(t) if t == text => report.unchanged += 1,
                Some(t) => {
                    match Self::file_state(&store, &m.lineage_id, &t)? {
                        FileState::Unknown => {
                            report.not_imported.push(name);
                            continue;
                        }
                        FileState::Proposed => {
                            report.pending_approval.push(name);
                            continue;
                        }
                        FileState::Settled => {}
                    }
                    if !options.check {
                        write_file(&dir, &name, &text)?;
                    }
                    report.updated.push(name);
                }
                None => {
                    if !options.check {
                        write_file(&dir, &name, &text)?;
                    }
                    report.created.push(name);
                }
            }
        }
        if canonical.is_some() {
            for (name, path) in markdown_files(&dir)? {
                if wanted.contains(&name) {
                    continue;
                }
                let Some(lineage) = name.strip_suffix(".md").and_then(|s| s.parse::<Uid>().ok())
                else {
                    continue;
                };
                let Some(text) = read_bounded(&path)? else {
                    continue;
                };
                if !is_memory_file(&text) {
                    continue;
                }
                match Self::file_state(&store, &lineage, &text)? {
                    FileState::Unknown => report.not_imported.push(name),
                    FileState::Proposed => report.pending_approval.push(name),
                    FileState::Settled if options.prune => {
                        if !options.check {
                            fs::remove_file(&path).map_err(|e| io_error(&path, e))?;
                        }
                        report.removed.push(name);
                    }
                    FileState::Settled => report.no_longer_approved.push(name),
                }
            }
        }
        report.not_imported.sort();
        report.pending_approval.sort();
        report.drift = !report.created.is_empty()
            || !report.updated.is_empty()
            || !report.removed.is_empty()
            || !report.not_imported.is_empty()
            || !report.pending_approval.is_empty();
        Ok(report)
    }

    fn import(&self, layout: &WorkspaceLayout, options: &ImportOptions) -> AppResult<ImportReport> {
        let (dir, canonical) = resolve_dir(layout, options.directory.as_deref(), false)?;
        let Some(_) = canonical else {
            return Err(AppError::NotFound(format!(
                "{} does not exist",
                dir.display()
            )));
        };
        let (cfg, ws, store) = self.open(layout, !options.dry_run)?;
        let mut known = Self::all_memories(
            &store,
            &ws,
            vec![MemoryStatus::Approved, MemoryStatus::Proposed],
        )?;
        let mut report = ImportReport {
            directory: dir.clone(),
            dry_run: options.dry_run,
            ..ImportReport::default()
        };
        for (name, path) in markdown_files(&dir)? {
            let item = |outcome, memory_id, detail: Option<String>, warnings| ImportItem {
                file: name.clone(),
                outcome,
                memory_id,
                detail,
                warnings,
            };
            let Some(text) = read_bounded(&path)? else {
                report.items.push(item(
                    ImportOutcome::Invalid,
                    None,
                    Some(format!(
                        "larger than {} KiB or not UTF-8",
                        MAX_MEMORY_FILE_BYTES / 1024
                    )),
                    vec![],
                ));
                continue;
            };
            if !is_memory_file(&text) {
                report.ignored.push(name);
                continue;
            }
            let parsed = match parse_memory_file(&text) {
                Ok(p) => p,
                Err(m) => {
                    report
                        .items
                        .push(item(ImportOutcome::Invalid, None, Some(m), vec![]));
                    continue;
                }
            };
            let (outcome, id, detail, warnings) =
                self.import_one(&store, &cfg, &ws, &mut known, parsed, options.dry_run)?;
            report.items.push(item(outcome, id, detail, warnings));
        }
        if !options.dry_run {
            tracing::info!(
                proposed = report.count(ImportOutcome::Proposed)
                    + report.count(ImportOutcome::ProposedChange),
                "memory files imported"
            );
        }
        Ok(report)
    }
}

#[cfg(test)]
#[path = "memory_share_tests.rs"]
mod tests;
