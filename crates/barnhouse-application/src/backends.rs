//! The configured knowledge backends and request routing.
//!
//! Backends are tried in `knowledge.backends` order (native is always the
//! last resort). A request goes to the first usable backend that supports
//! the capability; per-repository requests (symbol search) go to the first
//! backend that has the repository indexed. A backend that answers
//! `Unsupported` or `NotIndexed` for a particular request passes it on to
//! the next one, so e.g. file-level import traces reach the native backend
//! even when codebase-memory-mcp comes first.

use std::time::Duration;

use barnhouse_config::{Config, KNOWN_BACKENDS};
use barnhouse_domain::Language;
use barnhouse_domain::knowledge::{
    BackendError, BackendHealth, BackendResult, Capability, EvidenceItem, KnowledgeBackend, Page,
    RepositoryRef, SymbolQuery,
};
use barnhouse_domain::ports::{GitInspector, IndexStore, SearchStore};
use barnhouse_domain::repository::RepositoryId;
use barnhouse_indexer::PARSER_VERSION;
use barnhouse_knowledge::cbm::transport::CliTransport;
use barnhouse_knowledge::{CBM_BACKEND_ID, CbmBackend, NATIVE_BACKEND_ID, NativeBackend};
use barnhouse_shared::CancelToken;
use barnhouse_workspace::WorkspaceLayout;

use crate::error::{AppError, AppResult};
use crate::knowledge::{backend_error, repo_id};
use crate::repository::resolve_entry_path;
use crate::workspace::{Check, CheckStatus};

/// Every configured backend, in priority order.
pub(crate) struct Backends<'a, S, G> {
    native: NativeBackend<'a, S, G>,
    cbm: Option<CbmBackend<CliTransport>>,
    order: Vec<String>,
    repositories: Vec<RepositoryRef>,
}

/// Doctor check for the optional codebase-memory-mcp backend; `None` when
/// it is not enabled. An unusable backend is a warning: native still works.
pub(crate) fn codebase_memory_check(cfg: &Config, layout: &WorkspaceLayout) -> Option<Check> {
    if !cfg.backend_order().iter().any(|b| b == CBM_BACKEND_ID) {
        return None;
    }
    let settings = cfg
        .knowledge
        .as_ref()
        .map(|k| k.codebase_memory.clone())
        .unwrap_or_default();
    let repositories: Vec<RepositoryRef> = cfg
        .repositories
        .iter()
        .filter_map(|e| {
            Some(RepositoryRef {
                id: repo_id(&e.id).ok()?,
                root: resolve_entry_path(layout, e),
            })
        })
        .collect();
    let backend = CbmBackend::new(
        CliTransport::new(
            &settings.command,
            Duration::from_secs(u64::from(settings.timeout_seconds)),
        ),
        repositories.clone(),
    );
    let (status, detail) = match backend.health() {
        BackendHealth::Unavailable(reason) => (CheckStatus::Warn, reason),
        BackendHealth::Degraded(reason) => (CheckStatus::Warn, reason),
        BackendHealth::Available => {
            let bound: Vec<String> = repositories
                .iter()
                .filter(|r| backend.binding(r).ok().flatten().is_some())
                .map(|r| r.id.to_string())
                .collect();
            (
                CheckStatus::Pass,
                format!(
                    "codebase-memory-mcp {} indexes {}",
                    backend.descriptor().version,
                    bound.join(", ")
                ),
            )
        }
    };
    Some(Check {
        id: "backend.codebase_memory".into(),
        status,
        detail,
    })
}

/// Parse a `--backends a,b` override.
pub fn parse_backend_order(raw: &str) -> AppResult<Vec<String>> {
    let order: Vec<String> = raw
        .split(',')
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect();
    if order.is_empty() {
        return Err(AppError::InvalidInput("no backends given".into()));
    }
    for (i, b) in order.iter().enumerate() {
        if !KNOWN_BACKENDS.contains(&b.as_str()) {
            return Err(AppError::InvalidInput(format!(
                "unknown backend `{b}` (expected: {})",
                KNOWN_BACKENDS.join(", ")
            )));
        }
        if order[..i].contains(b) {
            return Err(AppError::InvalidInput(format!("duplicate backend `{b}`")));
        }
    }
    Ok(order)
}

impl<'a, S: IndexStore + SearchStore, G: GitInspector> Backends<'a, S, G> {
    /// Build the backends for `cfg` (or for `order`, overriding
    /// `knowledge.backends`). Native is appended when absent.
    pub(crate) fn assemble(
        store: &'a S,
        git: &'a G,
        cfg: &Config,
        layout: &WorkspaceLayout,
        order: Option<&[String]>,
    ) -> AppResult<Self> {
        let repositories = cfg
            .repositories
            .iter()
            .map(|e| {
                Ok(RepositoryRef {
                    id: repo_id(&e.id)?,
                    root: resolve_entry_path(layout, e),
                })
            })
            .collect::<AppResult<Vec<_>>>()?;
        let mut order: Vec<String> = match order {
            Some(o) => o.to_vec(),
            None => cfg.backend_order(),
        };
        if !order.iter().any(|b| b == NATIVE_BACKEND_ID) {
            order.push(NATIVE_BACKEND_ID.to_owned());
        }
        let cbm = order.iter().any(|b| b == CBM_BACKEND_ID).then(|| {
            let settings = cfg
                .knowledge
                .as_ref()
                .map(|k| k.codebase_memory.clone())
                .unwrap_or_default();
            CbmBackend::new(
                CliTransport::new(
                    &settings.command,
                    Duration::from_secs(u64::from(settings.timeout_seconds)),
                ),
                repositories.clone(),
            )
        });
        Ok(Self {
            native: NativeBackend::new(store, git, repositories.clone(), PARSER_VERSION),
            cbm,
            order,
            repositories,
        })
    }

    /// See [`NativeBackend::without_freshness`].
    pub(crate) fn unlabelled(mut self) -> Self {
        self.native = self.native.without_freshness();
        self
    }

    /// The native import graph, for questions only it answers.
    pub(crate) fn native(&self) -> &NativeBackend<'a, S, G> {
        &self.native
    }

    /// See [`NativeBackend::with_verified`].
    pub(crate) fn verified(mut self, repositories: Vec<RepositoryId>) -> Self {
        self.native = self.native.with_verified(repositories);
        self
    }

    /// Backends in priority order.
    pub(crate) fn list(&self) -> Vec<&dyn KnowledgeBackend> {
        self.order
            .iter()
            .filter_map(|id| match id.as_str() {
                NATIVE_BACKEND_ID => Some(&self.native as &dyn KnowledgeBackend),
                CBM_BACKEND_ID => self.cbm.as_ref().map(|c| c as &dyn KnowledgeBackend),
                _ => None,
            })
            .collect()
    }

    pub(crate) fn repositories(&self) -> &[RepositoryRef] {
        &self.repositories
    }

    /// Symbol search routed per repository: each repository goes to the
    /// first usable backend that has it indexed. Repositories no backend has
    /// indexed are skipped unless requested explicitly (then the last
    /// candidate reports them).
    pub(crate) fn search_symbols(
        &self,
        query: &SymbolQuery,
        language: Option<Language>,
        cancel: &CancelToken,
    ) -> AppResult<Routed<Page<EvidenceItem>>> {
        let list = self.list();
        let cands = candidates(&list, Capability::SymbolSearch, language);
        let Some(&last) = cands.last() else {
            return Err(no_backend(&list, Capability::SymbolSearch));
        };
        if cands.len() == 1 {
            let page = search_one(last, query, cancel).map_err(backend_error)?;
            let mut routed = Routed::new(last, page);
            routed.warnings = crate::knowledge::freshness_warnings(last, routed.value.items.iter());
            return Ok(routed);
        }
        let requested = &query.scope.repositories;
        let mut groups: Vec<Vec<RepositoryId>> = vec![Vec::new(); cands.len()];
        let pool: Vec<RepositoryId> = if requested.is_empty() {
            self.repositories.iter().map(|r| r.id.clone()).collect()
        } else {
            requested.clone()
        };
        for id in pool {
            let owner = self.repositories.iter().find(|r| r.id == id).and_then(|r| {
                cands
                    .iter()
                    .position(|b| b.binding(r).ok().flatten().is_some())
            });
            match owner {
                Some(i) => groups[i].push(id),
                None if !requested.is_empty() => groups[cands.len() - 1].push(id),
                None => {}
            }
        }
        let used: Vec<usize> = (0..cands.len())
            .filter(|&i| !groups[i].is_empty())
            .collect();
        if used.is_empty() {
            return Ok(Routed::new(last, Page::empty()));
        }
        if query.scope.cursor.is_some() && used.len() > 1 {
            return Err(AppError::InvalidInput(
                "paging across several backends is not supported; restrict the search to one repository"
                    .into(),
            ));
        }
        let mut routed = Routed {
            backends: Vec::new(),
            value: Page::empty(),
            warnings: Vec::new(),
        };
        let mut lists = Vec::new();
        for i in used.iter().copied() {
            let mut q = query.clone();
            q.scope.repositories = groups[i].clone();
            let (backend, page) = match search_one(cands[i], &q, cancel) {
                Ok(p) => (cands[i], p),
                Err(e) if passes(&e) && i + 1 < cands.len() => {
                    (last, search_one(last, &q, cancel).map_err(backend_error)?)
                }
                Err(e) => return Err(backend_error(e)),
            };
            routed.add_backend(backend);
            routed.warnings.extend(crate::knowledge::freshness_warnings(
                backend,
                page.items.iter(),
            ));
            if used.len() == 1 {
                routed.value = page;
                return Ok(routed.dedup_warnings());
            }
            lists.push(page.items);
        }
        let longest = lists.iter().map(Vec::len).max().unwrap_or(0);
        let mut items = Vec::new();
        for i in 0..longest {
            for l in &lists {
                if let Some(item) = l.get(i) {
                    items.push(item.clone());
                }
            }
        }
        items.truncate(query.scope.limit as usize);
        routed.value = Page {
            items,
            next_cursor: None,
            total: None,
        };
        Ok(routed.dedup_warnings())
    }
}

fn search_one(
    backend: &dyn KnowledgeBackend,
    query: &SymbolQuery,
    cancel: &CancelToken,
) -> BackendResult<Page<EvidenceItem>> {
    backend
        .symbol_search()
        .ok_or(BackendError::Unsupported(Capability::SymbolSearch))?
        .search_symbols(query, cancel)
}

/// A result plus the backends that produced it.
pub(crate) struct Routed<T> {
    pub backends: Vec<String>,
    pub value: T,
    pub warnings: Vec<String>,
}

impl<T> Routed<T> {
    fn new(backend: &dyn KnowledgeBackend, value: T) -> Self {
        Self {
            backends: vec![backend.descriptor().id.to_string()],
            value,
            warnings: Vec::new(),
        }
    }

    fn add_backend(&mut self, backend: &dyn KnowledgeBackend) {
        let id = backend.descriptor().id.to_string();
        if !self.backends.contains(&id) {
            self.backends.push(id);
        }
    }

    fn dedup_warnings(mut self) -> Self {
        let mut seen = std::collections::BTreeSet::new();
        self.warnings.retain(|w| seen.insert(w.clone()));
        self
    }
}

/// Whether a backend error means "ask the next backend".
pub(crate) fn passes(e: &BackendError) -> bool {
    matches!(
        e,
        BackendError::Unsupported(_) | BackendError::NotIndexed(_)
    )
}

/// Usable backends supporting `capability` (for `language`), in order.
pub(crate) fn candidates<'b>(
    backends: &[&'b dyn KnowledgeBackend],
    capability: Capability,
    language: Option<Language>,
) -> Vec<&'b dyn KnowledgeBackend> {
    backends
        .iter()
        .copied()
        .filter(|b| b.health().is_usable() && b.descriptor().supports(capability, language))
        .collect()
}

pub(crate) fn no_backend(backends: &[&dyn KnowledgeBackend], capability: Capability) -> AppError {
    let reasons: Vec<String> = backends
        .iter()
        .map(|b| format!("{}: {:?}", b.descriptor().id, b.health()))
        .collect();
    AppError::Backend(format!(
        "no usable backend supports {capability} ({})",
        reasons.join("; ")
    ))
}

/// The outcome of asking one backend.
pub(crate) enum Attempt<T> {
    Done(T),
    /// This backend cannot answer this request; try the next one.
    Pass(AppError),
}

/// Map a backend result: errors that mean "not mine" pass to the next
/// backend; anything else is final.
pub(crate) fn attempt<T>(r: BackendResult<T>) -> AppResult<Attempt<T>> {
    match r {
        Ok(v) => Ok(Attempt::Done(v)),
        Err(e) if passes(&e) => Ok(Attempt::Pass(backend_error(e))),
        Err(e) => Err(backend_error(e)),
    }
}

/// Ask candidates in order until one answers.
pub(crate) fn first_answer<'b, T>(
    backends: &[&'b dyn KnowledgeBackend],
    capability: Capability,
    language: Option<Language>,
    ask: impl FnMut(&'b dyn KnowledgeBackend) -> AppResult<Attempt<T>>,
) -> AppResult<(&'b dyn KnowledgeBackend, T)> {
    match any_answer(backends, capability, language, ask)? {
        Ok(found) => Ok(found),
        Err(pass) => Err(pass.unwrap_or_else(|| no_backend(backends, capability))),
    }
}

/// A backend and its answer, or the last reason every backend passed.
pub(crate) type Answer<'b, T> = Result<(&'b dyn KnowledgeBackend, T), Option<AppError>>;

/// Like [`first_answer`], but "every backend passed" is `Ok(Err(last
/// reason))` so callers can treat it as "nothing to add".
pub(crate) fn any_answer<'b, T>(
    backends: &[&'b dyn KnowledgeBackend],
    capability: Capability,
    language: Option<Language>,
    mut ask: impl FnMut(&'b dyn KnowledgeBackend) -> AppResult<Attempt<T>>,
) -> AppResult<Answer<'b, T>> {
    let mut last_pass = None;
    for b in candidates(backends, capability, language) {
        match ask(b)? {
            Attempt::Done(v) => return Ok(Ok((b, v))),
            Attempt::Pass(e) => last_pass = Some(e),
        }
    }
    Ok(Err(last_pass))
}
