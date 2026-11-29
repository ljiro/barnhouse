//! Knowledge service: search, lookup, trace and impact routed to knowledge
//! backends by declared capability. Today only the native backend is
//! configured; external backends plug in through the same router.

use std::collections::BTreeSet;

use barnhouse_config::{self as config};
use barnhouse_domain::knowledge::{
    BackendDescriptor, BackendError, BackendHealth, Capability, Direction, EvidenceFreshness,
    EvidenceItem, FileQuery, ImpactRequest, KnowledgeBackend, NodeRef, QueryScope, RepositoryRef,
    SymbolQuery, TraceRequest, TraceStep, select_backend,
};
use barnhouse_domain::ports::{GitInspector, OpenMode, StoreProvider};
use barnhouse_domain::{Language, RepositoryId, SymbolKind};
use barnhouse_indexer::PARSER_VERSION;
use barnhouse_knowledge::NativeBackend;
use barnhouse_shared::CancelToken;
use barnhouse_workspace::WorkspaceLayout;
use serde::Serialize;

use crate::error::{AppError, AppResult};
use crate::repository::resolve_entry_path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SearchTarget {
    #[default]
    Symbols,
    Files,
}

#[derive(Debug, Clone, Default)]
pub struct SearchRequest {
    pub text: String,
    pub target: SearchTarget,
    pub repositories: Vec<String>,
    pub kinds: Vec<String>,
    pub languages: Vec<String>,
    pub path_prefix: Option<String>,
    pub limit: u32,
    pub cursor: Option<String>,
}

/// A page of evidence plus routing information.
#[derive(Debug, Clone, Serialize)]
pub struct EvidencePage {
    /// Backend that answered.
    pub backend: String,
    pub items: Vec<EvidenceItem>,
    pub next_cursor: Option<String>,
    pub total: Option<u64>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TraceReport {
    pub backend: String,
    pub steps: Vec<TraceStep>,
    /// Exact number of steps when the result was not truncated.
    pub total: Option<u64>,
    /// Caveats declared by the backend for this capability.
    pub notes: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BackendStatus {
    pub descriptor: BackendDescriptor,
    pub health: BackendHealth,
}

/// Knowledge use cases shared by all adapters.
pub trait KnowledgeService {
    fn search(
        &self,
        layout: &WorkspaceLayout,
        request: &SearchRequest,
        cancel: &CancelToken,
    ) -> AppResult<EvidencePage>;
    fn lookup(
        &self,
        layout: &WorkspaceLayout,
        qualified_name: &str,
        repository: Option<&str>,
    ) -> AppResult<EvidencePage>;
    /// `target` uses the [`parse_target`] syntax.
    fn trace(
        &self,
        layout: &WorkspaceLayout,
        target: &str,
        direction: Direction,
        depth: u8,
        limit: u32,
        cancel: &CancelToken,
    ) -> AppResult<TraceReport>;
    fn impact(
        &self,
        layout: &WorkspaceLayout,
        targets: &[String],
        depth: u8,
        limit: u32,
        cancel: &CancelToken,
    ) -> AppResult<TraceReport>;
    fn backends(&self, layout: &WorkspaceLayout) -> AppResult<Vec<BackendStatus>>;
}

#[derive(Debug, Clone)]
pub struct LocalKnowledgeService<P, G> {
    stores: P,
    git: G,
}

impl<P: StoreProvider, G: GitInspector> LocalKnowledgeService<P, G> {
    pub fn new(stores: P, git: G) -> Self {
        Self { stores, git }
    }
}

pub(crate) fn repo_id(raw: &str) -> AppResult<RepositoryId> {
    RepositoryId::new(raw)
        .map_err(|e| AppError::InvalidInput(format!("invalid repository id `{raw}`: {e}")))
}

/// The native backend over an open store, for the configured repositories.
pub(crate) fn native_backend<'a, S, G>(
    store: &'a S,
    git: &'a G,
    cfg: &barnhouse_config::Config,
    layout: &WorkspaceLayout,
) -> AppResult<NativeBackend<'a, S, G>>
where
    S: barnhouse_domain::ports::IndexStore + barnhouse_domain::ports::SearchStore,
    G: GitInspector,
{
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
    Ok(NativeBackend::new(store, git, repositories, PARSER_VERSION))
}

/// Parse a node target:
/// - `repo:path/to/file.ts` — a file
/// - `repo:path/to/file.ts#Qualified.Name` — a symbol in that file
/// - `repo#Qualified.Name` — a symbol in a repository
/// - `Qualified.Name` — a symbol in any repository (must be unambiguous)
pub fn parse_target(raw: &str) -> AppResult<(Option<RepositoryId>, NodeTarget)> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err(AppError::InvalidInput("target must not be empty".into()));
    }
    let (head, symbol) = match raw.split_once('#') {
        Some((h, s)) if !s.is_empty() => (h, Some(s.to_owned())),
        Some(_) => {
            return Err(AppError::InvalidInput(format!(
                "`{raw}`: empty symbol after `#`"
            )));
        }
        None => (raw, None),
    };
    match head.split_once(':') {
        Some((repo, path)) if !path.is_empty() => Ok((
            Some(repo_id(repo)?),
            NodeTarget::InFile {
                path: path.to_owned(),
                symbol,
            },
        )),
        Some(_) => Err(AppError::InvalidInput(format!(
            "`{raw}`: empty path after `:`"
        ))),
        None => match symbol {
            Some(s) if !head.is_empty() => Ok((Some(repo_id(head)?), NodeTarget::Symbol(s))),
            Some(s) => Ok((None, NodeTarget::Symbol(s))),
            None => Ok((None, NodeTarget::Symbol(head.to_owned()))),
        },
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeTarget {
    InFile {
        path: String,
        symbol: Option<String>,
    },
    Symbol(String),
}

pub(crate) fn backend_error(e: BackendError) -> AppError {
    match e {
        BackendError::InvalidRequest(m) => AppError::InvalidInput(m),
        BackendError::Unsupported(c) => {
            AppError::InvalidInput(format!("no configured backend supports {c}"))
        }
        BackendError::NotIndexed(r) => AppError::NotFound(format!(
            "repository `{r}` is not indexed; run `barnhouse index`"
        )),
        other => AppError::Backend(other.to_string()),
    }
}

fn parse_list<T>(values: &[String], parse: fn(&str) -> Option<T>, what: &str) -> AppResult<Vec<T>> {
    values
        .iter()
        .map(|v| parse(v).ok_or_else(|| AppError::InvalidInput(format!("unknown {what} `{v}`"))))
        .collect()
}

impl<P: StoreProvider, G: GitInspector> LocalKnowledgeService<P, G> {
    fn with_backends<T>(
        &self,
        layout: &WorkspaceLayout,
        f: impl FnOnce(&[&dyn KnowledgeBackend]) -> AppResult<T>,
    ) -> AppResult<T> {
        let cfg = config::load(&layout.config_path())?;
        let store = self
            .stores
            .open(&layout.database_path(&cfg), OpenMode::ReadOnly)
            .map_err(|e| {
                AppError::store("cannot open workspace database (run `barnhouse doctor`)", e)
            })?;
        let native = native_backend(&store, &self.git, &cfg, layout)?;
        f(&[&native])
    }

    /// Choose the backend for a capability (first usable in priority order).
    pub(crate) fn route<'b>(
        backends: &[&'b dyn KnowledgeBackend],
        capability: Capability,
        language: Option<Language>,
    ) -> AppResult<&'b dyn KnowledgeBackend> {
        let healths: Vec<BackendHealth> = backends.iter().map(|b| b.health()).collect();
        let candidates: Vec<_> = backends
            .iter()
            .zip(&healths)
            .map(|(b, h)| (b.descriptor(), h))
            .collect();
        select_backend(&candidates, capability, language)
            .map(|i| backends[i])
            .ok_or_else(|| {
                let reasons: Vec<String> = backends
                    .iter()
                    .zip(&healths)
                    .map(|(b, h)| format!("{}: {h:?}", b.descriptor().id))
                    .collect();
                AppError::Backend(format!(
                    "no usable backend supports {capability} ({})",
                    reasons.join("; ")
                ))
            })
    }

    /// Warnings for repositories whose evidence is not fresh.
    pub(crate) fn freshness_warnings<'i>(
        backend: &dyn KnowledgeBackend,
        items: impl Iterator<Item = &'i EvidenceItem>,
    ) -> Vec<String> {
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for item in items {
            if item.freshness != EvidenceFreshness::Fresh && seen.insert(item.repository_id.clone())
            {
                out.push(format!(
                    "`{}`: evidence is {} — re-run `barnhouse index` for current results",
                    item.repository_id, item.freshness
                ));
            }
        }
        if let BackendHealth::Degraded(reason) = backend.health() {
            out.push(reason);
        }
        out
    }

    pub(crate) fn resolve_node(
        backend: &dyn KnowledgeBackend,
        raw: &str,
        cancel: &CancelToken,
    ) -> AppResult<NodeRef> {
        let (repo, target) = parse_target(raw)?;
        match (repo, target) {
            (Some(repository_id), NodeTarget::InFile { path, symbol: None }) => Ok(NodeRef::File {
                repository_id,
                path,
            }),
            (
                Some(repository_id),
                NodeTarget::InFile {
                    path,
                    symbol: Some(s),
                },
            ) => Ok(NodeRef::Symbol {
                repository_id,
                qualified_name: s,
                path: Some(path),
            }),
            (repo, NodeTarget::Symbol(name)) => {
                let lookup = backend.symbol_lookup().ok_or_else(|| {
                    AppError::InvalidInput(
                        "symbol targets need a backend with symbol lookup".into(),
                    )
                })?;
                let hits = lookup
                    .lookup_symbol(&name, repo.as_ref(), cancel)
                    .map_err(backend_error)?;
                let places: BTreeSet<(RepositoryId, String)> = hits
                    .iter()
                    .filter_map(|h| h.path.clone().map(|p| (h.repository_id.clone(), p)))
                    .collect();
                match places.len() {
                    0 => Err(AppError::NotFound(format!("symbol `{name}` not found"))),
                    1 => {
                        let Some((repository_id, path)) = places.into_iter().next() else {
                            unreachable!("one element")
                        };
                        Ok(NodeRef::Symbol {
                            repository_id,
                            qualified_name: name,
                            path: Some(path),
                        })
                    }
                    _ => {
                        let list: Vec<String> = places
                            .iter()
                            .map(|(r, p)| format!("{r}:{p}#{name}"))
                            .collect();
                        Err(AppError::InvalidInput(format!(
                            "symbol `{name}` is ambiguous; use one of: {}",
                            list.join(", ")
                        )))
                    }
                }
            }
            (None, NodeTarget::InFile { .. }) => {
                unreachable!("parse_target always sets repo for files")
            }
        }
    }
}

impl<P: StoreProvider, G: GitInspector> KnowledgeService for LocalKnowledgeService<P, G> {
    fn search(
        &self,
        layout: &WorkspaceLayout,
        request: &SearchRequest,
        cancel: &CancelToken,
    ) -> AppResult<EvidencePage> {
        let repositories = request
            .repositories
            .iter()
            .map(|r| repo_id(r))
            .collect::<AppResult<Vec<_>>>()?;
        let languages = parse_list(&request.languages, Language::parse, "language")?;
        let kinds = parse_list(&request.kinds, SymbolKind::parse, "symbol kind")?;
        let scope = QueryScope {
            repositories,
            languages: languages.clone(),
            path_prefix: request.path_prefix.clone(),
            limit: request.limit,
            cursor: request.cursor.clone(),
        };
        self.with_backends(layout, |backends| {
            let (capability, language) = match request.target {
                SearchTarget::Symbols => (Capability::SymbolSearch, languages.first().copied()),
                SearchTarget::Files => (Capability::FileSearch, languages.first().copied()),
            };
            let backend = Self::route(backends, capability, language)?;
            let page = match request.target {
                SearchTarget::Symbols => backend
                    .symbol_search()
                    .ok_or(BackendError::Unsupported(capability))
                    .and_then(|s| {
                        s.search_symbols(
                            &SymbolQuery {
                                text: request.text.clone(),
                                kinds,
                                scope,
                            },
                            cancel,
                        )
                    }),
                SearchTarget::Files => backend
                    .file_search()
                    .ok_or(BackendError::Unsupported(capability))
                    .and_then(|s| {
                        s.search_files(
                            &FileQuery {
                                text: request.text.clone(),
                                scope,
                            },
                            cancel,
                        )
                    }),
            }
            .map_err(backend_error)?;
            Ok(EvidencePage {
                backend: backend.descriptor().id.to_string(),
                warnings: Self::freshness_warnings(backend, page.items.iter()),
                items: page.items,
                next_cursor: page.next_cursor,
                total: page.total,
            })
        })
    }

    fn lookup(
        &self,
        layout: &WorkspaceLayout,
        qualified_name: &str,
        repository: Option<&str>,
    ) -> AppResult<EvidencePage> {
        let repository = repository.map(repo_id).transpose()?;
        self.with_backends(layout, |backends| {
            let backend = Self::route(backends, Capability::SymbolLookup, None)?;
            let items = backend
                .symbol_lookup()
                .ok_or(BackendError::Unsupported(Capability::SymbolLookup))
                .and_then(|l| {
                    l.lookup_symbol(qualified_name, repository.as_ref(), &CancelToken::new())
                })
                .map_err(backend_error)?;
            Ok(EvidencePage {
                backend: backend.descriptor().id.to_string(),
                warnings: Self::freshness_warnings(backend, items.iter()),
                total: Some(items.len() as u64),
                next_cursor: None,
                items,
            })
        })
    }

    fn trace(
        &self,
        layout: &WorkspaceLayout,
        target: &str,
        direction: Direction,
        depth: u8,
        limit: u32,
        cancel: &CancelToken,
    ) -> AppResult<TraceReport> {
        self.with_backends(layout, |backends| {
            let backend = Self::route(backends, Capability::DependencyTrace, None)?;
            let start = Self::resolve_node(backend, target, cancel)?;
            let page = backend
                .dependency_trace()
                .ok_or(BackendError::Unsupported(Capability::DependencyTrace))
                .and_then(|t| {
                    t.trace(
                        &TraceRequest {
                            start,
                            direction,
                            depth,
                            relationships: Vec::new(),
                            limit,
                        },
                        cancel,
                    )
                })
                .map_err(backend_error)?;
            Ok(TraceReport {
                backend: backend.descriptor().id.to_string(),
                notes: backend
                    .descriptor()
                    .capability(Capability::DependencyTrace)
                    .map(|c| c.notes.clone())
                    .unwrap_or_default(),
                warnings: Self::freshness_warnings(backend, page.items.iter().map(|s| &s.evidence)),
                total: page.total,
                steps: page.items,
            })
        })
    }

    fn impact(
        &self,
        layout: &WorkspaceLayout,
        targets: &[String],
        depth: u8,
        limit: u32,
        cancel: &CancelToken,
    ) -> AppResult<TraceReport> {
        if targets.is_empty() {
            return Err(AppError::InvalidInput(
                "at least one target is required".into(),
            ));
        }
        self.with_backends(layout, |backends| {
            let backend = Self::route(backends, Capability::ImpactAnalysis, None)?;
            let nodes = targets
                .iter()
                .map(|t| Self::resolve_node(backend, t, cancel))
                .collect::<AppResult<Vec<_>>>()?;
            let page = backend
                .impact_analysis()
                .ok_or(BackendError::Unsupported(Capability::ImpactAnalysis))
                .and_then(|i| {
                    i.impact(
                        &ImpactRequest {
                            targets: nodes,
                            depth,
                            limit,
                        },
                        cancel,
                    )
                })
                .map_err(backend_error)?;
            Ok(TraceReport {
                backend: backend.descriptor().id.to_string(),
                notes: backend
                    .descriptor()
                    .capability(Capability::ImpactAnalysis)
                    .map(|c| c.notes.clone())
                    .unwrap_or_default(),
                warnings: Self::freshness_warnings(backend, page.items.iter().map(|s| &s.evidence)),
                total: page.total,
                steps: page.items,
            })
        })
    }

    fn backends(&self, layout: &WorkspaceLayout) -> AppResult<Vec<BackendStatus>> {
        self.with_backends(layout, |backends| {
            Ok(backends
                .iter()
                .map(|b| BackendStatus {
                    descriptor: b.descriptor().clone(),
                    health: b.health(),
                })
                .collect())
        })
    }
}

#[cfg(test)]
#[path = "knowledge_tests.rs"]
mod tests;
