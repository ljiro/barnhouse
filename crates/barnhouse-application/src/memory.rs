//! Engineering memory service: propose, update, decide, search, inspect and
//! verify memories. Shared by the CLI and (later) MCP and hooks.

use std::collections::HashMap;

use barnhouse_config::{self as config, Config};
use barnhouse_domain::memory::{
    Actor, ActorKind, DecisionKind, MemoryCategory, MemoryDecisionRecord, MemoryDraft, MemoryQuery,
    MemoryRecord, MemoryScope, MemorySource, MemoryStatus, MemoryVerification, SourceKind,
};
use barnhouse_domain::ports::{
    ContextStore, IndexStore, MemoryStore, OpenMode, SearchStore, StoreError, StoreProvider,
};
use barnhouse_domain::{Event, EventType, RepositoryId, WorkspaceId};
use barnhouse_shared::{Timestamp, Uid};
use barnhouse_workspace::WorkspaceLayout;
use serde::Serialize;

use crate::error::{AppError, AppResult};

/// Changes for a new version. `None` keeps the current value.
#[derive(Debug, Clone, Default)]
pub struct MemoryChanges {
    pub title: Option<String>,
    pub content: Option<String>,
    pub category: Option<MemoryCategory>,
    /// `Some(None)` clears the confidence.
    pub confidence: Option<Option<f64>>,
    /// Replaces all sources when present.
    pub sources: Option<Vec<MemorySource>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MemoryOutcome {
    pub memory: MemoryRecord,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MemoryDetail {
    pub memory: MemoryRecord,
    /// Every version of this memory, oldest first.
    pub history: Vec<MemoryRecord>,
    /// The approved version of the lineage, if any.
    pub approved_version_id: Option<Uid>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MemoryList {
    pub items: Vec<MemoryRecord>,
    pub next_cursor: Option<String>,
    /// Set when the result is not what the query literally asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Shown when a several-word search found nothing matching every word.
pub const MATCH_ANY_NOTE: &str = "no memory matched every word; showing memories matching any";

#[derive(Debug, Clone, Serialize)]
pub struct StaleMemory {
    pub id: Uid,
    pub title: String,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct VerificationReport {
    pub checked: u64,
    pub verified: u64,
    pub unverifiable: u64,
    pub stale: Vec<StaleMemory>,
}

pub trait MemoryService {
    fn propose(
        &self,
        layout: &WorkspaceLayout,
        author: &Actor,
        draft: MemoryDraft,
    ) -> AppResult<MemoryOutcome>;
    /// Propose a new version of an existing memory, based on its approved
    /// (or latest) version. The approved version is never modified.
    fn update(
        &self,
        layout: &WorkspaceLayout,
        author: &Actor,
        reference: &str,
        changes: MemoryChanges,
    ) -> AppResult<MemoryOutcome>;
    /// Approve or reject a proposed version. Humans only.
    fn decide(
        &self,
        layout: &WorkspaceLayout,
        actor: &Actor,
        reference: &str,
        decision: DecisionKind,
        reason: Option<String>,
    ) -> AppResult<MemoryRecord>;
    fn get(&self, layout: &WorkspaceLayout, reference: &str) -> AppResult<MemoryDetail>;
    fn search(
        &self,
        layout: &WorkspaceLayout,
        query: MemoryQuery,
        cursor: Option<&str>,
    ) -> AppResult<MemoryList>;
    /// Re-check cited files and symbols against the current index.
    fn verify(&self, layout: &WorkspaceLayout) -> AppResult<VerificationReport>;
    /// Lint and compare approved and proposed memories. Changes nothing.
    fn audit(&self, layout: &WorkspaceLayout) -> AppResult<AuditReport>;
}

#[derive(Debug, Clone)]
pub struct LocalMemoryService<P> {
    stores: P,
}

impl<P: StoreProvider<Store: crate::stores::MemoryStores>> LocalMemoryService<P> {
    pub fn new(stores: P) -> Self {
        Self { stores }
    }
}

fn workspace_id(cfg: &Config) -> AppResult<WorkspaceId> {
    WorkspaceId::new(cfg.workspace.id.clone()).map_err(|e| AppError::Internal(e.to_string()))
}

fn store_error(context: &str, e: StoreError) -> AppError {
    match e {
        StoreError::Conflict(m) => AppError::AlreadyExists(format!("{context}: {m}")),
        StoreError::NotFound { path } => AppError::NotFound(format!("{context}: {path} not found")),
        other => AppError::store(context, other),
    }
}

fn short(id: &Uid) -> String {
    let s = id.to_string();
    s[s.len() - 8..].to_owned()
}

/// Outcome of checking one source against the current index.
enum SourceCheck {
    Matches,
    Changed(String),
    NotVerifiable,
}

impl<P: StoreProvider<Store: crate::stores::MemoryStores>> LocalMemoryService<P> {
    fn open(
        &self,
        layout: &WorkspaceLayout,
        write: bool,
    ) -> AppResult<(Config, WorkspaceId, P::Store)> {
        let cfg = config::load(&layout.config_path())?;
        let ws = workspace_id(&cfg)?;
        let mode = if write {
            OpenMode::ExistingOnly
        } else {
            OpenMode::ReadOnly
        };
        let store = self
            .stores
            .open(&layout.database_path(&cfg), mode)
            .map_err(|e| {
                AppError::store("cannot open workspace database (run `barnhouse doctor`)", e)
            })?;
        Ok((cfg, ws, store))
    }

    /// Resolve a full id, short id (last characters) or lineage id to a version.
    fn resolve(store: &P::Store, reference: &str) -> AppResult<MemoryRecord> {
        let ids = store
            .find_memory_ids(reference)
            .map_err(|e| store_error("memory lookup failed", e))?;
        let mut versions: Vec<MemoryRecord> = Vec::new();
        for id in ids {
            if let Some(v) = store
                .get_memory(&id)
                .map_err(|e| store_error("memory lookup failed", e))?
            {
                versions.push(v);
            } else {
                // A lineage id: prefer its approved version, else the latest.
                let lineage = store
                    .lineage(&id)
                    .map_err(|e| store_error("memory lookup failed", e))?;
                if let Some(v) = lineage
                    .iter()
                    .find(|r| r.status == MemoryStatus::Approved)
                    .or(lineage.last())
                {
                    versions.push(v.clone());
                }
            }
        }
        versions.sort_by_key(|v| v.id);
        versions.dedup_by_key(|v| v.id);
        match versions.len() {
            0 => Err(AppError::NotFound(format!(
                "no memory matches `{reference}` (use a full id or at least its last 6 characters)"
            ))),
            1 => Ok(versions.remove(0)),
            _ => Err(AppError::InvalidInput(format!(
                "`{reference}` is ambiguous: {}",
                versions
                    .iter()
                    .map(|v| v.id.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ))),
        }
    }

    fn check_repository(cfg: &Config, id: &RepositoryId) -> AppResult<()> {
        if cfg.repositories.iter().any(|r| r.id == id.as_str()) {
            Ok(())
        } else {
            Err(AppError::InvalidInput(
                barnhouse_shared::hints::unknown_repository(
                    id.as_str(),
                    "is not registered",
                    cfg.repositories.iter().map(|r| r.id.as_str()),
                ),
            ))
        }
    }

    /// Current-index hash for a file or symbol source, if it can be found.
    fn current_hash(store: &P::Store, source: &MemorySource) -> AppResult<Option<String>> {
        let (Some(repo), Some(path)) = (&source.repository_id, &source.path) else {
            return Ok(None);
        };
        let Some(snapshot) = store
            .current_snapshot(repo)
            .map_err(|e| store_error("cannot read the index", e))?
        else {
            return Ok(None);
        };
        let Some(file) = store
            .snapshot_file(&snapshot.id, path)
            .map_err(|e| store_error("cannot read the index", e))?
        else {
            return Ok(None);
        };
        if source.kind() == SourceKind::Symbol {
            let name = source.symbol.as_deref().unwrap_or_default();
            let found = store
                .lookup_symbol(name, Some(repo))
                .map_err(|e| store_error("cannot read the index", e))?
                .iter()
                .any(|h| &h.path == path);
            if !found {
                return Ok(None);
            }
        }
        Ok(Some(file.content_hash))
    }

    fn check_source(store: &P::Store, source: &MemorySource) -> AppResult<SourceCheck> {
        match source.kind() {
            SourceKind::File | SourceKind::Symbol => {
                let Some(recorded) = &source.content_hash else {
                    return Ok(SourceCheck::NotVerifiable);
                };
                let label = match source.kind() {
                    SourceKind::Symbol => format!(
                        "{}:{}#{}",
                        source
                            .repository_id
                            .as_ref()
                            .map(RepositoryId::as_str)
                            .unwrap_or_default(),
                        source.path.as_deref().unwrap_or_default(),
                        source.symbol.as_deref().unwrap_or_default()
                    ),
                    _ => format!(
                        "{}:{}",
                        source
                            .repository_id
                            .as_ref()
                            .map(RepositoryId::as_str)
                            .unwrap_or_default(),
                        source.path.as_deref().unwrap_or_default()
                    ),
                };
                Ok(match Self::current_hash(store, source)? {
                    Some(h) if &h == recorded => SourceCheck::Matches,
                    Some(_) => SourceCheck::Changed(format!("{label} changed since it was cited")),
                    None => {
                        SourceCheck::Changed(format!("{label} is no longer in the current index"))
                    }
                })
            }
            // Commits are immutable once they exist.
            SourceKind::Commit => Ok(SourceCheck::Matches),
            _ => Ok(SourceCheck::NotVerifiable),
        }
    }

    /// Validate a draft against the workspace and fill in source hashes.
    /// Returns warnings for sources that cannot be verified.
    fn prepare(
        cfg: &Config,
        store: &P::Store,
        draft: &mut MemoryDraft,
    ) -> AppResult<(MemoryVerification, Vec<String>)> {
        let problems = draft.problems();
        if !problems.is_empty() {
            return Err(AppError::InvalidInput(format!(
                "invalid memory: {}",
                problems.join("; ")
            )));
        }
        if let Some(repo) = draft.scope.repository_id() {
            Self::check_repository(cfg, repo)?;
        }
        let mut warnings = Vec::new();
        let mut verifiable = 0usize;
        for source in &mut draft.sources {
            if let Some(repo) = &source.repository_id {
                Self::check_repository(cfg, repo)?;
            }
            match source.kind() {
                SourceKind::File | SourceKind::Symbol => match Self::current_hash(store, source)? {
                    Some(hash) => {
                        if source.content_hash.as_ref().is_some_and(|h| h != &hash) {
                            return Err(AppError::InvalidInput(format!(
                                "cited {} does not match the current index",
                                source.path.as_deref().unwrap_or_default()
                            )));
                        }
                        source.content_hash = Some(hash);
                        verifiable += 1;
                    }
                    None => {
                        let what = format!(
                            "{}:{}{}",
                            source
                                .repository_id
                                .as_ref()
                                .map(RepositoryId::as_str)
                                .unwrap_or_default(),
                            source.path.as_deref().unwrap_or_default(),
                            source
                                .symbol
                                .as_deref()
                                .map(|s| format!("#{s}"))
                                .unwrap_or_default()
                        );
                        if draft.category == MemoryCategory::Observed {
                            return Err(AppError::InvalidInput(format!(
                                "observed memories must cite indexed sources; {what} is not in the current index (run `barnhouse index`)"
                            )));
                        }
                        warnings.push(format!(
                            "{what} is not in the current index and cannot be verified"
                        ));
                    }
                },
                SourceKind::Commit => verifiable += 1,
                SourceKind::Memory => {
                    let id: Uid =
                        source
                            .uri
                            .as_deref()
                            .unwrap_or_default()
                            .parse()
                            .map_err(|_| {
                                AppError::InvalidInput("memory sources need a memory id".into())
                            })?;
                    let exists = store
                        .get_memory(&id)
                        .map_err(|e| store_error("lookup failed", e))?
                        .is_some()
                        || !store
                            .lineage(&id)
                            .map_err(|e| store_error("lookup failed", e))?
                            .is_empty();
                    if !exists {
                        return Err(AppError::NotFound(format!(
                            "cited memory {id} does not exist"
                        )));
                    }
                }
                SourceKind::Url | SourceKind::Note => {}
            }
        }
        if let Some(other) = draft.supersedes
            && store
                .lineage(&other)
                .map_err(|e| store_error("lookup failed", e))?
                .is_empty()
        {
            return Err(AppError::NotFound(format!(
                "memory {other} to supersede does not exist"
            )));
        }
        let verification = if verifiable > 0 {
            MemoryVerification::Verified
        } else {
            MemoryVerification::Unverified
        };
        Ok((verification, warnings))
    }

    fn event(ws: &WorkspaceId, kind: EventType, r: &MemoryRecord, actor: &Actor) -> Event {
        // Identifiers only: no titles, content or transcripts in the audit log.
        Event::new(
            ws.clone(),
            kind,
            serde_json::json!({
                "memory_id": r.id,
                "lineage_id": r.lineage_id,
                "version": r.version,
                "memory_type": r.memory_type,
                "category": r.category,
                "actor": actor.to_string(),
            }),
        )
    }

    /// A proposal for a prepared draft: the next version of `versions`'
    /// lineage (based on its approved version, if any), or version 1 of a
    /// new lineage (`new_lineage`, else a fresh id).
    fn proposal_record(
        draft: MemoryDraft,
        verification: MemoryVerification,
        versions: &[MemoryRecord],
        new_lineage: Option<Uid>,
        author: &Actor,
    ) -> MemoryRecord {
        let now = Timestamp::now();
        let id = Uid::new();
        let approved = versions.iter().find(|v| v.status == MemoryStatus::Approved);
        let (lineage_id, version) = match versions.first() {
            Some(first) => (
                first.lineage_id,
                versions.iter().map(|v| v.version).max().unwrap_or(0) + 1,
            ),
            None => (new_lineage.unwrap_or(id), 1),
        };
        MemoryRecord {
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
            base_version_id: approved.map(|a| a.id),
            supersedes_lineage_id: draft.supersedes,
            superseded_by_id: None,
            author: author.clone(),
            decision: None,
            sources: draft.sources,
            created_at: now,
            updated_at: now,
        }
    }

    /// Advice for a prepared draft: lint warnings, then existing approved or
    /// proposed memories it resembles. Never blocks the proposal.
    fn advice(
        store: &P::Store,
        ws: &WorkspaceId,
        draft: &MemoryDraft,
        own_lineage: Option<Uid>,
    ) -> AppResult<Vec<String>> {
        let mut out = lint(
            draft.memory_type,
            &draft.title,
            &draft.content,
            &draft.scope,
            &draft.sources,
        );
        let others = Self::all_memories(
            store,
            ws,
            vec![MemoryStatus::Approved, MemoryStatus::Proposed],
        )?;
        let skip: Vec<Uid> = own_lineage.into_iter().chain(draft.supersedes).collect();
        out.extend(
            similar(&Features::of_draft(draft), &others, &skip)
                .iter()
                .map(hint_line),
        );
        Ok(out)
    }

    fn insert(
        store: &P::Store,
        ws: &WorkspaceId,
        record: &MemoryRecord,
        author: &Actor,
    ) -> AppResult<()> {
        store
            .insert_memory(
                record,
                &Self::event(ws, EventType::MemoryProposed, record, author),
            )
            .map_err(|e| store_error("cannot store memory", e))
    }
}

impl<P: StoreProvider<Store: crate::stores::MemoryStores>> MemoryService for LocalMemoryService<P> {
    fn propose(
        &self,
        layout: &WorkspaceLayout,
        author: &Actor,
        mut draft: MemoryDraft,
    ) -> AppResult<MemoryOutcome> {
        let (cfg, ws, store) = self.open(layout, true)?;
        let (verification, mut warnings) = Self::prepare(&cfg, &store, &mut draft)?;
        warnings.extend(Self::advice(&store, &ws, &draft, None)?);
        let id = Uid::new();
        let now = Timestamp::now();
        let record = MemoryRecord {
            id,
            lineage_id: id,
            version: 1,
            scope: draft.scope,
            memory_type: draft.memory_type,
            category: draft.category,
            title: draft.title.trim().to_owned(),
            content: draft.content.trim().to_owned(),
            confidence: draft.confidence,
            status: MemoryStatus::Proposed,
            verification,
            verified_at: (verification == MemoryVerification::Verified).then_some(now),
            base_version_id: None,
            supersedes_lineage_id: draft.supersedes,
            superseded_by_id: None,
            author: author.clone(),
            decision: None,
            sources: draft.sources,
            created_at: now,
            updated_at: now,
        };
        Self::insert(&store, &ws, &record, author)?;
        tracing::info!(memory = %short(&record.id), "memory proposed");
        Ok(MemoryOutcome {
            memory: record,
            warnings,
        })
    }

    fn update(
        &self,
        layout: &WorkspaceLayout,
        author: &Actor,
        reference: &str,
        changes: MemoryChanges,
    ) -> AppResult<MemoryOutcome> {
        let (cfg, ws, store) = self.open(layout, true)?;
        let target = Self::resolve(&store, reference)?;
        let lineage = store
            .lineage(&target.lineage_id)
            .map_err(|e| store_error("lookup failed", e))?;
        let base = lineage
            .iter()
            .find(|r| r.status == MemoryStatus::Approved)
            .or(lineage.last())
            .cloned()
            .unwrap_or(target);
        let next_version = lineage.iter().map(|r| r.version).max().unwrap_or(0) + 1;
        let mut draft = MemoryDraft {
            scope: base.scope.clone(),
            memory_type: base.memory_type,
            category: changes.category.unwrap_or(base.category),
            title: changes.title.unwrap_or_else(|| base.title.clone()),
            content: changes.content.unwrap_or_else(|| base.content.clone()),
            confidence: changes.confidence.unwrap_or(base.confidence),
            sources: changes.sources.unwrap_or_else(|| {
                // Re-cite the same locations; hashes are refreshed below.
                base.sources
                    .iter()
                    .cloned()
                    .map(|mut s| {
                        if matches!(s.kind(), SourceKind::File | SourceKind::Symbol) {
                            s.content_hash = None;
                        }
                        s
                    })
                    .collect()
            }),
            supersedes: None,
        };
        if draft.title.trim() == base.title
            && draft.content.trim() == base.content
            && draft.category == base.category
            && draft.confidence == base.confidence
        {
            let same_sources = draft.sources.len() == base.sources.len()
                && draft.sources.iter().zip(&base.sources).all(|(a, b)| {
                    a.kind == b.kind
                        && a.path == b.path
                        && a.symbol == b.symbol
                        && a.uri == b.uri
                        && a.note == b.note
                });
            if same_sources {
                return Err(AppError::InvalidInput("no changes to propose".into()));
            }
        }
        let (verification, mut warnings) = Self::prepare(&cfg, &store, &mut draft)?;
        warnings.extend(Self::advice(&store, &ws, &draft, Some(base.lineage_id))?);
        let now = Timestamp::now();
        let record = MemoryRecord {
            id: Uid::new(),
            lineage_id: base.lineage_id,
            version: next_version,
            scope: draft.scope,
            memory_type: draft.memory_type,
            category: draft.category,
            title: draft.title.trim().to_owned(),
            content: draft.content.trim().to_owned(),
            confidence: draft.confidence,
            status: MemoryStatus::Proposed,
            verification,
            verified_at: (verification == MemoryVerification::Verified).then_some(now),
            base_version_id: (base.status == MemoryStatus::Approved).then_some(base.id),
            supersedes_lineage_id: None,
            superseded_by_id: None,
            author: author.clone(),
            decision: None,
            sources: draft.sources,
            created_at: now,
            updated_at: now,
        };
        Self::insert(&store, &ws, &record, author)?;
        Ok(MemoryOutcome {
            memory: record,
            warnings,
        })
    }

    fn decide(
        &self,
        layout: &WorkspaceLayout,
        actor: &Actor,
        reference: &str,
        decision: DecisionKind,
        reason: Option<String>,
    ) -> AppResult<MemoryRecord> {
        if actor.kind != ActorKind::Human {
            return Err(AppError::InvalidInput(
                "only humans can approve or reject memories; agents may only propose".into(),
            ));
        }
        if let Some(r) = &reason
            && (r.chars().count() > 1_000 || !barnhouse_shared::secrets::find_secrets(r).is_empty())
        {
            return Err(AppError::InvalidInput(
                "reason must be at most 1000 characters and contain no credentials".into(),
            ));
        }
        let (_, ws, store) = self.open(layout, true)?;
        let mut target = Self::resolve(&store, reference)?;
        let via_lineage = !target
            .id
            .to_string()
            .ends_with(&reference.trim().to_ascii_lowercase());
        if target.status != MemoryStatus::Proposed {
            // A lineage reference resolves to the approved version; decide the
            // lineage's single open proposal instead, if there is exactly one.
            let lineage = store
                .lineage(&target.lineage_id)
                .map_err(|e| store_error("lookup failed", e))?;
            let proposals: Vec<&MemoryRecord> = lineage
                .iter()
                .filter(|r| r.status == MemoryStatus::Proposed)
                .collect();
            match proposals.as_slice() {
                [only] if via_lineage => target = (*only).clone(),
                _ => {
                    return Err(AppError::AlreadyExists(format!(
                        "version {} ({}) is {}, not proposed",
                        target.version,
                        short(&target.id),
                        target.status
                    )));
                }
            }
        }
        let kind = match decision {
            DecisionKind::Approve => EventType::MemoryApproved,
            DecisionKind::Reject => EventType::MemoryRejected,
        };
        let record = MemoryDecisionRecord {
            by: actor.clone(),
            at: Timestamp::now(),
            reason,
        };
        store
            .decide_memory(
                &target.id,
                decision,
                &record,
                &Self::event(&ws, kind, &target, actor),
            )
            .map_err(|e| store_error("cannot record decision", e))
    }

    fn get(&self, layout: &WorkspaceLayout, reference: &str) -> AppResult<MemoryDetail> {
        let (_, _, store) = self.open(layout, false)?;
        let memory = Self::resolve(&store, reference)?;
        let history = store
            .lineage(&memory.lineage_id)
            .map_err(|e| store_error("lookup failed", e))?;
        Ok(MemoryDetail {
            approved_version_id: history
                .iter()
                .find(|r| r.status == MemoryStatus::Approved)
                .map(|r| r.id),
            history,
            memory,
        })
    }

    fn search(
        &self,
        layout: &WorkspaceLayout,
        mut query: MemoryQuery,
        cursor: Option<&str>,
    ) -> AppResult<MemoryList> {
        if query.limit == 0 || query.limit > 200 {
            return Err(AppError::InvalidInput(
                "limit must be between 1 and 200".into(),
            ));
        }
        query.offset = match cursor {
            None => 0,
            Some(c) => c
                .parse()
                .map_err(|_| AppError::InvalidInput(format!("invalid cursor `{c}`")))?,
        };
        if query.statuses.is_empty() {
            query.statuses = vec![MemoryStatus::Approved];
        }
        let (cfg, ws, store) = self.open(layout, false)?;
        for r in &query.repositories {
            Self::check_repository(&cfg, r)?;
        }
        let limit = query.limit;
        query.limit += 1;
        let mut items = store
            .search_memories(&ws, &query)
            .map_err(|e| store_error("memory search failed", e))?;
        let mut note = None;
        let words = query.text.as_deref().map_or(0, |t| {
            t.split_whitespace()
                .filter(|w| w.chars().any(|c| c.is_alphanumeric() || c == '_'))
                .count()
        });
        if items.is_empty() && query.offset == 0 && words >= 2 && !query.match_any {
            query.match_any = true;
            items = store
                .search_memories(&ws, &query)
                .map_err(|e| store_error("memory search failed", e))?;
            if !items.is_empty() {
                note = Some(MATCH_ANY_NOTE.to_owned());
            }
        }
        let more = items.len() > limit as usize;
        items.truncate(limit as usize);
        Ok(MemoryList {
            next_cursor: more.then(|| (query.offset + limit).to_string()),
            items,
            note,
        })
    }

    fn verify(&self, layout: &WorkspaceLayout) -> AppResult<VerificationReport> {
        let (_, ws, store) = self.open(layout, true)?;
        let mut report = VerificationReport::default();
        let mut offset = 0;
        let mut updates: HashMap<Uid, MemoryVerification> = HashMap::new();
        loop {
            let page = store
                .search_memories(
                    &ws,
                    &MemoryQuery {
                        statuses: vec![MemoryStatus::Approved, MemoryStatus::Proposed],
                        limit: 200,
                        offset,
                        ..MemoryQuery::default()
                    },
                )
                .map_err(|e| store_error("memory listing failed", e))?;
            if page.is_empty() {
                break;
            }
            offset += page.len() as u32;
            for memory in &page {
                report.checked += 1;
                let mut reasons = Vec::new();
                let mut any_verifiable = false;
                for source in &memory.sources {
                    match Self::check_source(&store, source)? {
                        SourceCheck::Matches => any_verifiable = true,
                        SourceCheck::Changed(reason) => {
                            any_verifiable = true;
                            reasons.push(reason);
                        }
                        SourceCheck::NotVerifiable => {}
                    }
                }
                let state = if !reasons.is_empty() {
                    report.stale.push(StaleMemory {
                        id: memory.id,
                        title: memory.title.clone(),
                        reasons,
                    });
                    MemoryVerification::Stale
                } else if any_verifiable {
                    report.verified += 1;
                    MemoryVerification::Verified
                } else {
                    report.unverifiable += 1;
                    MemoryVerification::Unverified
                };
                updates.insert(memory.id, state);
            }
        }
        let now = Timestamp::now();
        for (id, state) in updates {
            store
                .set_memory_verification(&id, state, now)
                .map_err(|e| store_error("cannot record verification", e))?;
        }
        Ok(report)
    }

    fn audit(&self, layout: &WorkspaceLayout) -> AppResult<AuditReport> {
        let (cfg, ws, store) = self.open(layout, false)?;
        let records = Self::all_memories(
            &store,
            &ws,
            vec![MemoryStatus::Approved, MemoryStatus::Proposed],
        )?;
        let mut report = audit_records(&records);
        // Counts cover as many days as activity is kept (14 by default).
        let days = cfg.activity.unwrap_or_default().retention_days;
        let now = Timestamp::now();
        let usage = store
            .memory_usage(&ws, now.minus_days(i64::from(days)))
            .map_err(|e| store_error("cannot read memory usage", e))?;
        report.usage = usage_findings(&records, &usage, days, now);
        report.usage_days = days;
        Ok(report)
    }
}

/// Parse a source reference used by adapters:
/// `repo:path`, `repo:path:12`, `repo:path:12-30`, `repo:path#Symbol`,
/// `repo@<commit>`, `https://…`, `memory:<id>`.
pub fn parse_source(raw: &str) -> AppResult<MemorySource> {
    let raw = raw.trim();
    let invalid = || AppError::InvalidInput(format!("invalid source `{raw}`"));
    let repo = |s: &str| {
        RepositoryId::new(s)
            .map_err(|e| AppError::InvalidInput(format!("invalid repository `{s}`: {e}")))
    };
    if raw.starts_with("https://") || raw.starts_with("http://") {
        return Ok(MemorySource {
            kind: Some(SourceKind::Url),
            uri: Some(raw.to_owned()),
            ..MemorySource::default()
        });
    }
    if let Some(id) = raw.strip_prefix("memory:") {
        return Ok(MemorySource {
            kind: Some(SourceKind::Memory),
            uri: Some(id.to_owned()),
            ..MemorySource::default()
        });
    }
    if let Some((r, sha)) = raw.split_once('@')
        && !r.contains(':')
    {
        return Ok(MemorySource {
            kind: Some(SourceKind::Commit),
            repository_id: Some(repo(r)?),
            commit_sha: Some(sha.to_owned()),
            ..MemorySource::default()
        });
    }
    let (r, rest) = raw.split_once(':').ok_or_else(invalid)?;
    let repository_id = Some(repo(r)?);
    if let Some((path, symbol)) = rest.split_once('#') {
        return Ok(MemorySource {
            kind: Some(SourceKind::Symbol),
            repository_id,
            path: Some(path.to_owned()),
            symbol: Some(symbol.to_owned()),
            ..MemorySource::default()
        });
    }
    let (path, lines) = match rest.rsplit_once(':') {
        Some((p, range))
            if range.chars().all(|c| c.is_ascii_digit() || c == '-') && !range.is_empty() =>
        {
            let (a, b) = range.split_once('-').unwrap_or((range, range));
            let a: u32 = a.parse().map_err(|_| invalid())?;
            let b: u32 = b.parse().map_err(|_| invalid())?;
            (p, Some((a, b)))
        }
        _ => (rest, None),
    };
    if path.is_empty() {
        return Err(invalid());
    }
    Ok(MemorySource {
        kind: Some(SourceKind::File),
        repository_id,
        path: Some(path.to_owned()),
        lines,
        ..MemorySource::default()
    })
}

/// Build a scope from adapter arguments.
pub fn build_scope(
    scope: Option<&str>,
    repository: Option<&str>,
    package_path: Option<&str>,
    task: Option<&str>,
    session: Option<&str>,
) -> AppResult<MemoryScope> {
    let repo = |r: Option<&str>| -> AppResult<RepositoryId> {
        let r = r.ok_or_else(|| AppError::InvalidInput("this scope needs --repo".into()))?;
        RepositoryId::new(r)
            .map_err(|e| AppError::InvalidInput(format!("invalid repository `{r}`: {e}")))
    };
    let kind = scope.unwrap_or(match (repository, package_path, task, session) {
        (_, Some(_), _, _) => "package",
        (Some(_), _, _, _) => "repository",
        (_, _, Some(_), _) => "task",
        (_, _, _, Some(_)) => "session",
        _ => "workspace",
    });
    Ok(match kind {
        "workspace" => MemoryScope::Workspace,
        "repository" => MemoryScope::Repository {
            repository_id: repo(repository)?,
        },
        "package" => MemoryScope::Package {
            repository_id: repo(repository)?,
            path: package_path
                .ok_or_else(|| AppError::InvalidInput("package scope needs --package-path".into()))?
                .to_owned(),
        },
        "task" => MemoryScope::Task {
            task: task
                .ok_or_else(|| AppError::InvalidInput("task scope needs --task".into()))?
                .to_owned(),
        },
        "session" => MemoryScope::Session {
            session: session
                .ok_or_else(|| AppError::InvalidInput("session scope needs --session".into()))?
                .to_owned(),
        },
        other => return Err(AppError::InvalidInput(format!("unknown scope `{other}`"))),
    })
}

#[path = "memory_share.rs"]
mod share;
pub use share::*;

#[path = "memory_capture.rs"]
mod capture;
pub use capture::*;

#[path = "memory_quality.rs"]
mod quality;
pub use quality::*;

#[cfg(test)]
#[path = "memory_tests.rs"]
mod tests;
