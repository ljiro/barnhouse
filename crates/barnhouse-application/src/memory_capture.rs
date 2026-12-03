//! Knowledge capture (ADR 0018): existing guidance and review comments
//! become memory **proposals** that a human approves.
//!
//! - Documents (read-only, local): `CLAUDE.md`, `AGENTS.md` and
//!   `CONTRIBUTING.md` sections (`##` headings) and ADRs (their decision),
//!   each citing the file and lines.
//! - Review comments (explicit command only): thread-opening, human,
//!   substantive pull-request review comments read through the user's `gh`,
//!   each citing the comment's URL and the commented lines. Reviewer
//!   identities are not stored.
//!
//! Re-running is idempotent: a section or comment already captured is
//! recognised (whatever its status, so rejected ones are not proposed
//! again); a changed section becomes a new version of its memory.

use std::collections::HashMap;
use std::fs;

use barnhouse_config::Config;
use barnhouse_domain::memory::{
    Actor, ActorKind, MemoryCategory, MemoryDraft, MemoryRecord, MemoryScope, MemorySource,
    MemoryStatus, MemoryType, SourceKind,
};
use barnhouse_domain::ports::{MemoryStore, ReviewComment, ReviewSource, StoreProvider};
use barnhouse_domain::{RepositoryId, WorkspaceId};
use barnhouse_shared::Uid;
use barnhouse_workspace::{PathScope, WorkspaceLayout};
use serde::Serialize;

use super::{LocalMemoryService, store_error};
use crate::error::{AppError, AppResult};

/// Guidance files read at a repository's root (or `.github/`, `docs/`).
pub const GUIDANCE_FILES: [&str; 5] = [
    "CLAUDE.md",
    "AGENTS.md",
    "CONTRIBUTING.md",
    ".github/CONTRIBUTING.md",
    "docs/CONTRIBUTING.md",
];
/// Directories searched (not recursively) for ADRs.
pub const ADR_DIRS: [&str; 7] = [
    "docs/adr",
    "docs/adrs",
    "docs/decisions",
    "docs/architecture/decisions",
    "doc/adr",
    "adr",
    "decisions",
];
const MAX_DOC_BYTES: u64 = 256 * 1024;
const MAX_ADRS_PER_REPOSITORY: usize = 500;
const MIN_SECTION_CHARS: usize = 20;
/// Review comments shorter than this are rarely knowledge ("LGTM", "typo").
pub const MIN_REVIEW_CHARS: usize = 60;
/// Comments fetched per request (GitHub's page size limit).
const REVIEW_FETCH: u32 = 100;

/// One `##` section of a Markdown document (or the text before the first).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocSection {
    pub heading: Option<String>,
    /// 1-based inclusive line range of the section's text (heading included).
    pub start: u32,
    pub end: u32,
    pub body: String,
}

/// The `# ` title and `## ` sections of a Markdown document. Headings inside
/// code fences are ignored.
pub fn split_sections(text: &str) -> (Option<String>, Vec<DocSection>) {
    let mut title = None;
    let mut sections: Vec<DocSection> = Vec::new();
    let mut current = DocSection {
        heading: None,
        start: 1,
        end: 0,
        body: String::new(),
    };
    let mut fence: Option<&str> = None;
    for (i, line) in text.lines().enumerate() {
        let n = i as u32 + 1;
        let trimmed = line.trim_start();
        let marker = ["```", "~~~"].into_iter().find(|m| trimmed.starts_with(m));
        match (fence, marker) {
            (None, Some(m)) => fence = Some(m),
            (Some(f), Some(m)) if f == m => fence = None,
            _ => {}
        }
        let in_fence = fence.is_some() || marker.is_some();
        if !in_fence && let Some(h) = line.strip_prefix("## ") {
            sections.push(std::mem::replace(
                &mut current,
                DocSection {
                    heading: Some(h.trim().trim_end_matches('#').trim().to_owned()),
                    start: n,
                    end: n,
                    body: String::new(),
                },
            ));
            continue;
        }
        if !in_fence
            && title.is_none()
            && current.heading.is_none()
            && let Some(t) = line.strip_prefix("# ")
        {
            title = Some(t.trim().to_owned());
            current.start = n + 1;
            continue;
        }
        if !current.body.is_empty() || !line.trim().is_empty() {
            current.body.push_str(line);
            current.body.push('\n');
        }
        if !line.trim().is_empty() {
            current.end = n;
        }
    }
    sections.push(current);
    for s in &mut sections {
        s.body = s.body.trim().to_owned();
        s.end = s.end.max(s.start);
    }
    sections.retain(|s| !s.body.is_empty());
    (title, sections)
}

/// An ADR's status says it no longer applies.
fn adr_inactive(text: &str) -> Option<&'static str> {
    let lines: Vec<String> = text
        .lines()
        .take(40)
        .map(|l| l.to_lowercase())
        .filter(|l| !l.trim().is_empty())
        .collect();
    for (i, l) in lines.iter().enumerate() {
        if !l.contains("status") {
            continue;
        }
        let value = if l.trim_start_matches(['#', ' ']).trim() == "status" {
            lines.get(i + 1).map(String::as_str).unwrap_or("")
        } else {
            l.as_str()
        };
        for word in ["superseded", "deprecated", "rejected"] {
            if value.contains(word) {
                return Some(word);
            }
        }
    }
    None
}

/// What capture found for one candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureOutcome {
    /// A new proposal.
    Proposed,
    /// The text changed since it was captured: a new proposed version.
    ProposedChange,
    /// Already approved as is.
    Unchanged,
    /// A proposal for it is already waiting.
    Pending,
    /// Rejected before; not proposed again.
    Rejected,
    /// Not captured (see `detail`).
    Skipped,
}

#[derive(Debug, Clone, Serialize)]
pub struct CaptureItem {
    pub repository_id: RepositoryId,
    /// `path` (documents) or the comment URL (reviews).
    pub origin: String,
    pub title: String,
    pub outcome: CaptureOutcome,
    pub memory_id: Option<Uid>,
    pub detail: Option<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct CaptureReport {
    pub dry_run: bool,
    /// Documents read, or review comments fetched.
    pub read: usize,
    pub items: Vec<CaptureItem>,
}

impl CaptureReport {
    pub fn count(&self, outcome: CaptureOutcome) -> usize {
        self.items.iter().filter(|i| i.outcome == outcome).count()
    }
}

#[derive(Debug, Clone, Default)]
pub struct DocCaptureOptions {
    /// Empty means every registered repository.
    pub repositories: Vec<RepositoryId>,
    pub dry_run: bool,
}

#[derive(Debug, Clone)]
pub struct ReviewCaptureOptions {
    pub repository: RepositoryId,
    /// Most proposals to create.
    pub limit: u32,
    pub dry_run: bool,
}

pub trait MemoryCaptureService {
    /// Propose memories from guidance documents and ADRs (read-only).
    fn capture_docs(
        &self,
        layout: &WorkspaceLayout,
        options: &DocCaptureOptions,
    ) -> AppResult<CaptureReport>;
    /// Propose memories from recent pull-request review comments.
    fn capture_reviews<R: ReviewSource>(
        &self,
        layout: &WorkspaceLayout,
        reviews: &R,
        options: &ReviewCaptureOptions,
    ) -> AppResult<CaptureReport>;
}

/// A candidate memory and how to recognise an earlier capture of it.
struct Candidate {
    repository_id: RepositoryId,
    origin: String,
    draft: MemoryDraft,
    /// Matches the same section or comment captured before.
    key: CaptureKey,
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum CaptureKey {
    /// Same title citing the same file.
    Section {
        repository: String,
        path: String,
        title: String,
    },
    /// Same comment URL.
    Url(String),
}

fn keys_of(m: &MemoryRecord) -> Vec<CaptureKey> {
    m.sources
        .iter()
        .filter_map(|s| match s.kind() {
            SourceKind::File => Some(CaptureKey::Section {
                repository: s.repository_id.as_ref()?.as_str().to_owned(),
                path: s.path.clone()?,
                title: m.title.clone(),
            }),
            SourceKind::Url => Some(CaptureKey::Url(s.uri.clone()?)),
            _ => None,
        })
        .collect()
}

fn read_doc(scope: &PathScope, rel: &str) -> Option<String> {
    let path = scope.resolve(rel).ok()?;
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.file_type().is_file() || meta.len() > MAX_DOC_BYTES {
        return None;
    }
    fs::read_to_string(path).ok()
}

fn file_name(rel: &str) -> &str {
    rel.rsplit('/').next().unwrap_or(rel)
}

fn file_source(repo: &RepositoryId, path: &str, start: u32, end: u32) -> MemorySource {
    MemorySource {
        kind: Some(SourceKind::File),
        repository_id: Some(repo.clone()),
        path: Some(path.to_owned()),
        lines: Some((start, end)),
        ..MemorySource::default()
    }
}

fn draft(
    repo: &RepositoryId,
    memory_type: MemoryType,
    title: String,
    content: String,
    sources: Vec<MemorySource>,
) -> MemoryDraft {
    MemoryDraft {
        scope: MemoryScope::Repository {
            repository_id: repo.clone(),
        },
        memory_type,
        category: MemoryCategory::Learned,
        title,
        content,
        confidence: None,
        sources,
        supersedes: None,
    }
}

/// Section candidates from one guidance file.
fn guidance_candidates(repo: &RepositoryId, rel: &str, text: &str) -> Vec<Result<Candidate, Skip>> {
    let (doc_title, sections) = split_sections(text);
    let name = file_name(rel);
    sections
        .into_iter()
        .map(|s| {
            let heading = s
                .heading
                .clone()
                .or_else(|| doc_title.clone())
                .unwrap_or_else(|| name.to_owned());
            let title = format!("{heading} ({name})");
            candidate(
                repo,
                rel,
                title,
                s.body,
                (s.start, s.end),
                MemoryType::RepositoryConvention,
            )
        })
        .collect()
}

/// The ADR's decision (or its whole text) as one candidate.
fn adr_candidate(repo: &RepositoryId, rel: &str, text: &str) -> Result<Candidate, Skip> {
    let (doc_title, sections) = split_sections(text);
    let title = doc_title.unwrap_or_else(|| {
        file_name(rel)
            .trim_end_matches(".md")
            .replace(['-', '_'], " ")
    });
    if let Some(status) = adr_inactive(text) {
        return Err(skip(repo, rel, &title, format!("the ADR is {status}")));
    }
    let decision = sections.iter().find(|s| {
        s.heading
            .as_deref()
            .is_some_and(|h| h.to_lowercase().starts_with("decision"))
    });
    let (content, lines) = match decision {
        Some(d) => (d.body.clone(), (d.start, d.end)),
        None => {
            let first = sections.first().map_or(1, |s| s.start);
            let last = sections.last().map_or(1, |s| s.end);
            let body = sections
                .iter()
                .map(|s| match &s.heading {
                    Some(h) => format!("## {h}\n\n{}", s.body),
                    None => s.body.clone(),
                })
                .collect::<Vec<_>>()
                .join("\n\n");
            (body, (first, last))
        }
    };
    candidate(
        repo,
        rel,
        title,
        content,
        lines,
        MemoryType::ArchitectureDecision,
    )
}

/// A candidate that is not proposed (boxed: it travels in `Err`).
type Skip = Box<CaptureItem>;

fn skip(repo: &RepositoryId, origin: &str, title: &str, why: String) -> Skip {
    Box::new(skipped(repo, origin, title, why))
}

fn skipped(repo: &RepositoryId, origin: &str, title: &str, why: String) -> CaptureItem {
    CaptureItem {
        repository_id: repo.clone(),
        origin: origin.to_owned(),
        title: title.to_owned(),
        outcome: CaptureOutcome::Skipped,
        memory_id: None,
        detail: Some(why),
        warnings: vec![],
    }
}

fn candidate(
    repo: &RepositoryId,
    rel: &str,
    title: String,
    content: String,
    (start, end): (u32, u32),
    memory_type: MemoryType,
) -> Result<Candidate, Skip> {
    let chars = content.chars().count();
    if chars < MIN_SECTION_CHARS {
        return Err(skip(repo, rel, &title, "too short".into()));
    }
    if chars > barnhouse_domain::memory::MAX_CONTENT_CHARS {
        return Err(skip(
            repo,
            rel,
            &title,
            format!(
                "longer than {} characters; propose a summary by hand",
                barnhouse_domain::memory::MAX_CONTENT_CHARS
            ),
        ));
    }
    let title: String = title
        .chars()
        .take(barnhouse_domain::memory::MAX_TITLE_CHARS)
        .collect();
    Ok(Candidate {
        repository_id: repo.clone(),
        origin: rel.to_owned(),
        key: CaptureKey::Section {
            repository: repo.as_str().to_owned(),
            path: rel.to_owned(),
            title: title.clone(),
        },
        draft: draft(
            repo,
            memory_type,
            title,
            content,
            vec![file_source(repo, rel, start, end)],
        ),
    })
}

/// Whether a review comment is worth proposing; `Err` says why not.
pub fn review_worth_capturing(c: &ReviewComment) -> Result<(), &'static str> {
    let body = c.body.trim();
    let lower = body.to_lowercase();
    if c.from_bot {
        Err("written by a bot")
    } else if c.is_reply {
        Err("a reply in a thread")
    } else if body.chars().count() < MIN_REVIEW_CHARS {
        Err("too short")
    } else if lower.starts_with("nit") {
        Err("a nit")
    } else if lower.contains("```suggestion") {
        Err("a code suggestion")
    } else {
        Ok(())
    }
}

/// First sentence of a comment, without Markdown markers, as a title.
pub fn review_title(body: &str) -> String {
    let first = body
        .lines()
        .map(|l| {
            l.trim()
                .trim_start_matches(['#', '>', '*', '-', '_', ' '])
                .trim()
        })
        .find(|l| !l.is_empty())
        .unwrap_or("Review comment");
    let sentence = first
        .char_indices()
        .find(|&(i, ch)| {
            matches!(ch, '.' | '?' | '!')
                && first[i + ch.len_utf8()..]
                    .chars()
                    .next()
                    .is_none_or(char::is_whitespace)
        })
        .map_or(first, |(i, ch)| &first[..i + ch.len_utf8()]);
    if sentence.chars().count() <= 100 {
        sentence.to_owned()
    } else {
        format!("{}…", sentence.chars().take(99).collect::<String>())
    }
}

impl<P: StoreProvider<Store: crate::stores::MemoryStores>> LocalMemoryService<P> {
    /// Memories (every status) by capture key, as lineage ids.
    fn captured(store: &P::Store, ws: &WorkspaceId) -> AppResult<HashMap<CaptureKey, Uid>> {
        let all = Self::all_memories(store, ws, MemoryStatus::ALL.to_vec())?;
        let mut out = HashMap::new();
        for m in all {
            for k in keys_of(&m) {
                out.insert(k, m.lineage_id);
            }
        }
        Ok(out)
    }

    fn capture_one(
        store: &P::Store,
        cfg: &Config,
        ws: &WorkspaceId,
        captured: &mut HashMap<CaptureKey, Uid>,
        c: Candidate,
        author: &Actor,
        dry_run: bool,
    ) -> AppResult<CaptureItem> {
        let Candidate {
            repository_id,
            origin,
            mut draft,
            key,
        } = c;
        let mut item = CaptureItem {
            repository_id,
            origin,
            title: draft.title.clone(),
            outcome: CaptureOutcome::Skipped,
            memory_id: None,
            detail: None,
            warnings: vec![],
        };
        let versions = match captured.get(&key) {
            Some(l) => store
                .lineage(l)
                .map_err(|e| store_error("lookup failed", e))?,
            None => vec![],
        };
        if let Some(same) = versions
            .iter()
            .rev()
            .find(|v| v.content == draft.content.trim() && v.title == draft.title.trim())
        {
            item.memory_id = Some(same.id);
            item.outcome = match same.status {
                MemoryStatus::Approved => CaptureOutcome::Unchanged,
                MemoryStatus::Proposed => CaptureOutcome::Pending,
                MemoryStatus::Rejected => CaptureOutcome::Rejected,
                MemoryStatus::Superseded => {
                    item.detail = Some(format!(
                        "matches version {}, which a later version replaced",
                        same.version
                    ));
                    CaptureOutcome::Unchanged
                }
            };
            return Ok(item);
        }
        if let Some(open) = versions.iter().find(|v| v.status == MemoryStatus::Proposed) {
            item.memory_id = Some(open.id);
            item.outcome = CaptureOutcome::Pending;
            item.detail = Some("a proposal for an earlier text is waiting; decide it first".into());
            return Ok(item);
        }
        // Observed when the cited file is indexed (verifiable), else learned.
        if draft.sources.iter().any(|s| {
            s.kind() == SourceKind::File && Self::current_hash(store, s).ok().flatten().is_some()
        }) && draft.memory_type != MemoryType::ImplementationLearning
        {
            draft.category = MemoryCategory::Observed;
        }
        let (verification, warnings) = match Self::prepare(cfg, store, &mut draft) {
            Ok(v) => v,
            Err(AppError::InvalidInput(m) | AppError::NotFound(m)) => {
                item.detail = Some(m);
                return Ok(item);
            }
            Err(e) => return Err(e),
        };
        item.warnings = warnings;
        let record = Self::proposal_record(draft, verification, &versions, None, author);
        if !dry_run {
            Self::insert(store, ws, &record, author)?;
        }
        item.outcome = if versions.is_empty() {
            CaptureOutcome::Proposed
        } else {
            CaptureOutcome::ProposedChange
        };
        item.memory_id = Some(record.id);
        captured.insert(key, record.lineage_id);
        Ok(item)
    }
}

fn capture_author(what: &str) -> Actor {
    Actor {
        kind: ActorKind::Barnhouse,
        id: format!("capture:{what}"),
        session: None,
    }
}

impl<P: StoreProvider<Store: crate::stores::MemoryStores>> MemoryCaptureService
    for LocalMemoryService<P>
{
    fn capture_docs(
        &self,
        layout: &WorkspaceLayout,
        options: &DocCaptureOptions,
    ) -> AppResult<CaptureReport> {
        let (cfg, ws, store) = self.open(layout, !options.dry_run)?;
        for r in &options.repositories {
            Self::check_repository(&cfg, r)?;
        }
        let author = capture_author("docs");
        let mut captured = Self::captured(&store, &ws)?;
        let mut report = CaptureReport {
            dry_run: options.dry_run,
            ..CaptureReport::default()
        };
        for entry in &cfg.repositories {
            let Ok(repo) = RepositoryId::new(entry.id.clone()) else {
                continue;
            };
            if !options.repositories.is_empty() && !options.repositories.contains(&repo) {
                continue;
            }
            let root = crate::repository::resolve_entry_path(layout, entry);
            let Ok(scope) = PathScope::new(&root) else {
                continue;
            };
            let mut candidates = Vec::new();
            for rel in GUIDANCE_FILES {
                if let Some(text) = read_doc(&scope, rel) {
                    report.read += 1;
                    candidates.extend(guidance_candidates(&repo, rel, &text));
                }
            }
            for dir in ADR_DIRS {
                let Ok(path) = scope.resolve(dir) else {
                    continue;
                };
                let Ok(entries) = fs::read_dir(&path) else {
                    continue;
                };
                let mut names: Vec<String> = entries
                    .filter_map(Result::ok)
                    .filter_map(|e| e.file_name().to_str().map(str::to_owned))
                    .filter(|n| {
                        let l = n.to_lowercase();
                        l.ends_with(".md")
                            && !l.starts_with('.')
                            && !matches!(l.as_str(), "readme.md" | "index.md")
                            && !l.contains("template")
                            && !l.starts_with("0000")
                    })
                    .collect();
                names.sort();
                names.truncate(MAX_ADRS_PER_REPOSITORY);
                for name in names {
                    let rel = format!("{dir}/{name}");
                    if let Some(text) = read_doc(&scope, &rel) {
                        report.read += 1;
                        candidates.push(adr_candidate(&repo, &rel, &text));
                    }
                }
            }
            for c in candidates {
                let item = match c {
                    Ok(c) => Self::capture_one(
                        &store,
                        &cfg,
                        &ws,
                        &mut captured,
                        c,
                        &author,
                        options.dry_run,
                    )?,
                    Err(skip) => *skip,
                };
                report.items.push(item);
            }
        }
        Ok(report)
    }

    fn capture_reviews<R: ReviewSource>(
        &self,
        layout: &WorkspaceLayout,
        reviews: &R,
        options: &ReviewCaptureOptions,
    ) -> AppResult<CaptureReport> {
        let (cfg, ws, store) = self.open(layout, !options.dry_run)?;
        Self::check_repository(&cfg, &options.repository)?;
        let entry = cfg
            .repositories
            .iter()
            .find(|r| r.id == options.repository.as_str())
            .ok_or_else(|| AppError::NotFound(format!("repository `{}`", options.repository)))?;
        let root = crate::repository::resolve_entry_path(layout, entry);
        let comments = reviews
            .review_comments(&root, REVIEW_FETCH)
            .map_err(|e| AppError::Backend(e.to_string()))?;
        let author = capture_author("reviews");
        let mut captured = Self::captured(&store, &ws)?;
        let repo = &options.repository;
        let mut report = CaptureReport {
            dry_run: options.dry_run,
            read: comments.len(),
            ..CaptureReport::default()
        };
        let mut proposed = 0u32;
        for c in comments {
            let title = review_title(&c.body);
            if let Err(why) = review_worth_capturing(&c) {
                report.items.push(skipped(repo, &c.url, &title, why.into()));
                continue;
            }
            let key = CaptureKey::Url(c.url.clone());
            if !captured.contains_key(&key) && proposed >= options.limit {
                continue;
            }
            let content = c.body.trim().to_owned();
            if content.chars().count() > barnhouse_domain::memory::MAX_CONTENT_CHARS {
                report
                    .items
                    .push(skipped(repo, &c.url, &title, "too long".into()));
                continue;
            }
            let mut sources = vec![MemorySource {
                kind: Some(SourceKind::Url),
                uri: Some(c.url.clone()),
                ..MemorySource::default()
            }];
            if let Some(line) = c.line {
                sources.push(file_source(
                    repo,
                    &c.path,
                    c.start_line.unwrap_or(line).min(line),
                    line,
                ));
            }
            let mut d = draft(
                repo,
                MemoryType::ImplementationLearning,
                title,
                content,
                sources,
            );
            if !d.problems().is_empty() && d.sources.len() > 1 {
                // An unusable file anchor should not lose the comment.
                d.sources.truncate(1);
            }
            let item = Self::capture_one(
                &store,
                &cfg,
                &ws,
                &mut captured,
                Candidate {
                    repository_id: repo.clone(),
                    origin: c.url.clone(),
                    draft: d,
                    key,
                },
                &author,
                options.dry_run,
            )?;
            if matches!(
                item.outcome,
                CaptureOutcome::Proposed | CaptureOutcome::ProposedChange
            ) {
                proposed += 1;
            }
            report.items.push(item);
        }
        Ok(report)
    }
}

#[cfg(test)]
#[path = "memory_capture_tests.rs"]
mod tests;
