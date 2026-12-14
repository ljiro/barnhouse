//! Knowledge service: search, lookup, trace and impact routed to the
//! configured knowledge backends (see [`crate::backends`]).

use std::cmp::Reverse;
use std::collections::BTreeSet;

use barnhouse_config::{self as config};
use barnhouse_domain::knowledge::{
    BackendDescriptor, BackendError, BackendHealth, Capability, Direction, EvidenceClass,
    EvidenceFreshness, EvidenceItem, FileQuery, ImpactRequest, KnowledgeBackend, MAX_PAGE_SIZE,
    NodeRef, QueryScope, SymbolQuery, TraceRequest, TraceStep,
};
use barnhouse_domain::ports::{GitInspector, IndexStore, OpenMode, SearchStore, StoreProvider};
use barnhouse_domain::{Language, RepositoryId, SymbolKind};
use barnhouse_shared::CancelToken;
use barnhouse_workspace::WorkspaceLayout;
use serde::Serialize;

use crate::backends::{Attempt, Backends, attempt, first_answer};
use crate::error::{AppError, AppResult};
use crate::paths::is_test_path;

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
    /// Repositories this backend has indexed (in priority order of backends).
    pub repositories: Vec<BoundRepository>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BoundRepository {
    pub repository: String,
    /// How the backend names it (e.g. a codebase-memory project).
    pub external_ref: String,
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
    /// Tests affected by the working tree's difference from `since` (or
    /// HEAD), per repository (empty: all).
    fn affected_tests(
        &self,
        layout: &WorkspaceLayout,
        repositories: &[String],
        since: Option<&str>,
        cancel: &CancelToken,
    ) -> AppResult<crate::affected::AffectedReport>;
    fn backends(&self, layout: &WorkspaceLayout) -> AppResult<Vec<BackendStatus>>;
    /// Repositories and the inferred links between them (native index).
    fn map(&self, layout: &WorkspaceLayout) -> AppResult<barnhouse_domain::map::WorkspaceMap>;
}

#[derive(Debug, Clone)]
pub struct LocalKnowledgeService<P, G> {
    stores: P,
    git: G,
}

impl<P: StoreProvider<Store: crate::stores::KnowledgeStores>, G: GitInspector>
    LocalKnowledgeService<P, G>
{
    pub fn new(stores: P, git: G) -> Self {
        Self { stores, git }
    }
}

pub(crate) fn repo_id(raw: &str) -> AppResult<RepositoryId> {
    RepositoryId::new(raw)
        .map_err(|e| AppError::InvalidInput(format!("invalid repository id `{raw}`: {e}")))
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
        Some((_, path))
            if path.starts_with('/')
                || path.contains(['\\', '\0'])
                || path.split('/').any(|s| s == "..") =>
        {
            Err(AppError::InvalidInput(format!(
                "`{raw}`: the path must be repository-relative, without `..`"
            )))
        }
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

fn parse_list<T>(
    values: &[String],
    parse: fn(&str) -> Option<T>,
    what: &str,
    valid: &[&str],
) -> AppResult<Vec<T>> {
    values
        .iter()
        .map(|v| {
            parse(v).ok_or_else(|| {
                AppError::InvalidInput(format!("unknown {what} `{v}`; valid: {}", valid.join(", ")))
            })
        })
        .collect()
}

/// How long a knowledge query may spend bringing the index up to date first.
pub const QUERY_SYNC_BUDGET: std::time::Duration = std::time::Duration::from_secs(2);
/// An affected-test answer is only usable on a current index, so it waits
/// longer than other queries.
const AFFECTED_SYNC_BUDGET: std::time::Duration = std::time::Duration::from_secs(30);

impl<P: StoreProvider<Store: crate::stores::KnowledgeStores> + Clone, G: GitInspector + Clone>
    LocalKnowledgeService<P, G>
{
    /// Run `f` over the configured backends. With `sync` (repository ids;
    /// empty means all) and `indexing.auto_refresh`, changed files are
    /// re-indexed first and verified repositories count as fresh.
    fn with_backends<T>(
        &self,
        layout: &WorkspaceLayout,
        sync: Option<&[String]>,
        f: impl FnOnce(Backends<'_, P::Store, G>) -> AppResult<T>,
    ) -> AppResult<T> {
        self.with_backends_warned(layout, sync, None, f)
            .map(|(value, _)| value)
    }

    /// [`Self::with_backends`], also saying which of `warn` (repository ids;
    /// empty means all registered; `None`: nobody) have never been indexed.
    /// One current-snapshot lookup per repository.
    fn with_backends_warned<T>(
        &self,
        layout: &WorkspaceLayout,
        sync: Option<&[String]>,
        warn: Option<&[String]>,
        f: impl FnOnce(Backends<'_, P::Store, G>) -> AppResult<T>,
    ) -> AppResult<(T, Vec<String>)> {
        let cfg = config::load(&layout.config_path())?;
        // The sync, its refresh and the freshness labels look at the working
        // tree one after the other: they may share one `git status`.
        let git = self.git.sharing_status();
        let verified = match sync {
            Some(repos) if cfg.indexing.auto_refresh => {
                sync_before_query(&self.stores, &git, layout, repos)
            }
            _ => Vec::new(),
        };
        let store = self
            .stores
            .open(&layout.database_path(&cfg), OpenMode::ReadOnly)
            .map_err(|e| {
                AppError::store("cannot open workspace database (run `barnhouse doctor`)", e)
            })?;
        let unindexed = match warn {
            None => Vec::new(),
            Some(ids) => {
                let ids: Vec<&str> = if ids.is_empty() {
                    cfg.repositories.iter().map(|r| r.id.as_str()).collect()
                } else {
                    ids.iter().map(String::as_str).collect()
                };
                ids.into_iter()
                    .filter_map(|id| RepositoryId::new(id).ok())
                    .filter(|id| matches!(store.current_snapshot(id), Ok(None)))
                    .filter(|id| cfg.repositories.iter().any(|r| r.id == id.as_str()))
                    .map(|id| {
                        format!(
                            "repository `{id}` has never been indexed; the user can run `barnhouse index`"
                        )
                    })
                    .collect()
            }
        };
        let backends = Backends::assemble(&store, &git, &cfg, layout, None)?.verified(verified);
        Ok((f(backends)?, unindexed))
    }
}

/// Bring the index of `repositories` (empty: all) up to date before a query.
/// Never fails the query: problems leave the index as it was, and the
/// evidence is then labelled by its usual freshness.
pub(crate) fn sync_before_query<
    P: StoreProvider<Store: crate::stores::KnowledgeStores> + Clone,
    G: GitInspector + Clone,
>(
    stores: &P,
    git: &G,
    layout: &WorkspaceLayout,
    repositories: &[String],
) -> Vec<RepositoryId> {
    sync_within(
        stores,
        git,
        layout,
        repositories,
        QUERY_SYNC_BUDGET,
        &CancelToken::new(),
    )
}

/// [`sync_before_query`] with its own budget; returns the verified ones.
fn sync_within<
    P: StoreProvider<Store: crate::stores::KnowledgeStores> + Clone,
    G: GitInspector + Clone,
>(
    stores: &P,
    git: &G,
    layout: &WorkspaceLayout,
    repositories: &[String],
    budget: std::time::Duration,
    cancel: &CancelToken,
) -> Vec<RepositoryId> {
    use crate::index::{IndexService, LocalIndexService};
    match LocalIndexService::new(stores.clone(), git.clone()).sync(
        layout,
        repositories,
        budget,
        cancel,
    ) {
        Ok(results) => results
            .into_iter()
            .filter(|r| r.verified)
            .filter_map(|r| RepositoryId::new(r.repository_id).ok())
            .collect(),
        Err(e) => {
            tracing::warn!(error = %e, "index sync before query failed");
            Vec::new()
        }
    }
}

/// Warnings for repositories whose evidence is not fresh.
pub(crate) fn freshness_warnings<'i>(
    backend: &dyn KnowledgeBackend,
    items: impl Iterator<Item = &'i EvidenceItem>,
) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for item in items {
        if item.freshness != EvidenceFreshness::Fresh && seen.insert(item.repository_id.clone()) {
            out.push(format!(
                "`{}`: evidence is {}: usable; the user runs `barnhouse index`",
                item.repository_id, item.freshness
            ));
        }
    }
    if let BackendHealth::Degraded(reason) = backend.health() {
        out.push(reason);
    }
    out
}

/// Candidates listed for an ambiguous name.
const MAX_CANDIDATES: usize = 10;
/// Candidates examined (exports, callers) to rank them.
const MAX_RANKED: usize = 50;

/// The error for a name defined in several places: the likeliest meant
/// first (exported, not a test, most incoming steps, then path), as exact
/// ids to retry with.
fn ambiguous(
    backend: &dyn KnowledgeBackend,
    name: &str,
    places: BTreeSet<(RepositoryId, String)>,
    cancel: &CancelToken,
) -> AppError {
    let count = places.len();
    let mut places: Vec<_> = places.into_iter().collect();
    places.sort_by_key(|(r, p)| (is_test_path(p), r.clone(), p.clone()));
    let mut ranked: Vec<_> = places
        .into_iter()
        .take(MAX_RANKED)
        .map(|(repository_id, path)| {
            let node = NodeRef::Symbol {
                repository_id: repository_id.clone(),
                qualified_name: name.to_owned(),
                path: Some(path.clone()),
            };
            let key = (
                !is_exported(backend, &node, name, &path, cancel),
                is_test_path(&path),
                Reverse(incoming(backend, node, cancel)),
            );
            (key, repository_id, path)
        })
        .collect();
    ranked.sort();
    let list: Vec<String> = ranked
        .iter()
        .take(MAX_CANDIDATES)
        .map(|(_, r, p)| format!("{r}:{p}#{name}"))
        .collect();
    let more = match count - list.len() {
        0 => String::new(),
        n => format!(" (and {n} more; add a repository or path)"),
    };
    AppError::InvalidInput(format!(
        "symbol `{name}` is ambiguous; use one of: {}{more}",
        list.join(", ")
    ))
}

/// A best guess from each language's convention: Go capitals, no leading
/// underscore in Python, otherwise a definition line starting with `export`.
fn is_exported(
    backend: &dyn KnowledgeBackend,
    node: &NodeRef,
    name: &str,
    path: &str,
    cancel: &CancelToken,
) -> bool {
    let last = name.rsplit('.').next().unwrap_or(name);
    if path.ends_with(".go") {
        return last.starts_with(char::is_uppercase);
    }
    if path.ends_with(".py") || path.ends_with(".pyi") {
        return !last.starts_with('_');
    }
    backend
        .snippets()
        .and_then(|s| s.snippet(node, 1, cancel).ok().flatten())
        .is_some_and(|(_, text)| text.trim_start().starts_with("export "))
}

/// Direct incoming steps (call sites or importers), capped at one page.
fn incoming(backend: &dyn KnowledgeBackend, start: NodeRef, cancel: &CancelToken) -> usize {
    backend
        .dependency_trace()
        .and_then(|t| {
            t.trace(
                &TraceRequest {
                    start,
                    direction: Direction::Incoming,
                    depth: 1,
                    relationships: Vec::new(),
                    limit: MAX_PAGE_SIZE,
                },
                cancel,
            )
            .ok()
        })
        .map_or(0, |p| p.items.len())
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
                AppError::InvalidInput("symbol targets need a backend with symbol lookup".into())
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
                _ => Err(ambiguous(backend, &name, places, cancel)),
            }
        }
        (None, NodeTarget::InFile { .. }) => {
            unreachable!("parse_target always sets repo for files")
        }
    }
}

impl<P: StoreProvider<Store: crate::stores::KnowledgeStores> + Clone, G: GitInspector + Clone>
    LocalKnowledgeService<P, G>
{
    /// [`KnowledgeService::impact`] for callers that read only the steps and
    /// never their freshness: no Git process is run to label them.
    pub(crate) fn impact_unlabelled(
        &self,
        layout: &WorkspaceLayout,
        targets: &[String],
        depth: u8,
        limit: u32,
        cancel: &CancelToken,
    ) -> AppResult<TraceReport> {
        self.impact_with(layout, targets, depth, limit, false, cancel)
    }

    fn impact_with(
        &self,
        layout: &WorkspaceLayout,
        targets: &[String],
        depth: u8,
        limit: u32,
        label: bool,
        cancel: &CancelToken,
    ) -> AppResult<TraceReport> {
        if targets.is_empty() {
            return Err(AppError::InvalidInput(
                "at least one target is required".into(),
            ));
        }
        self.with_backends(layout, Some(&[]), |backends| {
            let backends = if label {
                backends
            } else {
                backends.unlabelled()
            };
            let list = backends.list();
            let (backend, page) = first_answer(&list, Capability::ImpactAnalysis, None, |b| {
                let mut nodes = Vec::new();
                for t in targets {
                    match resolve_node(b, t, cancel) {
                        Ok(n) => nodes.push(n),
                        Err(e @ AppError::NotFound(_)) => return Ok(Attempt::Pass(e)),
                        Err(e) => return Err(e),
                    }
                }
                attempt(
                    b.impact_analysis()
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
                        }),
                )
            })?;
            Ok(report(
                backend,
                Capability::ImpactAnalysis,
                Direction::Incoming,
                page,
            ))
        })
    }
}

impl<P: StoreProvider<Store: crate::stores::KnowledgeStores> + Clone, G: GitInspector + Clone>
    KnowledgeService for LocalKnowledgeService<P, G>
{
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
        let languages = parse_list(
            &request.languages,
            Language::parse,
            "language",
            &Language::ALL
                .iter()
                .map(Language::as_str)
                .collect::<Vec<_>>(),
        )?;
        let kinds = parse_list(
            &request.kinds,
            SymbolKind::parse,
            "symbol kind",
            &SymbolKind::ALL
                .iter()
                .map(SymbolKind::as_str)
                .collect::<Vec<_>>(),
        )?;
        let scope = QueryScope {
            repositories,
            languages: languages.clone(),
            path_prefix: request.path_prefix.clone(),
            limit: request.limit,
            cursor: request.cursor.clone(),
        };
        let language = languages.first().copied();
        let (mut page, unindexed) = self.with_backends_warned(
            layout,
            Some(&request.repositories),
            Some(&request.repositories),
            |backends| match request.target {
                SearchTarget::Symbols => {
                    let routed = backends.search_symbols(
                        &SymbolQuery {
                            text: request.text.clone(),
                            kinds,
                            scope,
                        },
                        language,
                        cancel,
                    )?;
                    Ok(EvidencePage {
                        backend: routed.backends.join(","),
                        items: routed.value.items,
                        next_cursor: routed.value.next_cursor,
                        total: routed.value.total,
                        warnings: routed.warnings,
                    })
                }
                SearchTarget::Files => {
                    let list = backends.list();
                    let (backend, page) =
                        first_answer(&list, Capability::FileSearch, language, |b| {
                            attempt(
                                b.file_search()
                                    .ok_or(BackendError::Unsupported(Capability::FileSearch))
                                    .and_then(|s| {
                                        s.search_files(
                                            &FileQuery {
                                                text: request.text.clone(),
                                                scope: scope.clone(),
                                            },
                                            cancel,
                                        )
                                    }),
                            )
                        })?;
                    Ok(EvidencePage {
                        backend: backend.descriptor().id.to_string(),
                        warnings: freshness_warnings(backend, page.items.iter()),
                        items: page.items,
                        next_cursor: page.next_cursor,
                        total: page.total,
                    })
                }
            },
        )?;
        page.warnings.extend(unindexed);
        Ok(page)
    }

    fn lookup(
        &self,
        layout: &WorkspaceLayout,
        qualified_name: &str,
        repository: Option<&str>,
    ) -> AppResult<EvidencePage> {
        let repository = repository.map(repo_id).transpose()?;
        let scope: Vec<String> = repository.iter().map(|r| r.to_string()).collect();
        self.with_backends(layout, Some(&scope), |backends| {
            let list = backends.list();
            let (backend, items) = first_answer(&list, Capability::SymbolLookup, None, |b| {
                let r = b
                    .symbol_lookup()
                    .ok_or(BackendError::Unsupported(Capability::SymbolLookup))
                    .and_then(|l| {
                        l.lookup_symbol(qualified_name, repository.as_ref(), &CancelToken::new())
                    });
                match r {
                    // Nothing found here: another backend may know it.
                    Ok(items) if items.is_empty() => Ok(Attempt::Pass(AppError::NotFound(
                        format!("symbol `{qualified_name}` not found"),
                    ))),
                    other => attempt(other),
                }
            })
            .or_else(|e| match e {
                AppError::NotFound(_) => Ok((list[list.len() - 1], Vec::new())),
                other => Err(other),
            })?;
            Ok(EvidencePage {
                backend: backend.descriptor().id.to_string(),
                warnings: freshness_warnings(backend, items.iter()),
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
        // Only a repository the target names (`repo:…`, `repo#…`) is checked.
        let named: Vec<String> = target
            .split([':', '#'])
            .next()
            .filter(|r| r.len() < target.len() && RepositoryId::new(*r).is_ok())
            .map(str::to_owned)
            .into_iter()
            .collect();
        let (mut traced, unindexed) = self.with_backends_warned(
            layout,
            Some(&[]),
            (!named.is_empty()).then_some(named.as_slice()),
            |backends| {
                let list = backends.list();
                let (backend, page) =
                    first_answer(&list, Capability::DependencyTrace, None, |b| {
                        let start = match resolve_node(b, target, cancel) {
                            Ok(n) => n,
                            Err(e @ AppError::NotFound(_)) => return Ok(Attempt::Pass(e)),
                            Err(e) => return Err(e),
                        };
                        attempt(
                            b.dependency_trace()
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
                                }),
                        )
                    })?;
                Ok(report(
                    backend,
                    Capability::DependencyTrace,
                    direction,
                    page,
                ))
            },
        )?;
        traced.warnings.extend(unindexed);
        Ok(traced)
    }

    fn impact(
        &self,
        layout: &WorkspaceLayout,
        targets: &[String],
        depth: u8,
        limit: u32,
        cancel: &CancelToken,
    ) -> AppResult<TraceReport> {
        self.impact_with(layout, targets, depth, limit, true, cancel)
    }

    fn map(&self, layout: &WorkspaceLayout) -> AppResult<barnhouse_domain::map::WorkspaceMap> {
        crate::map::workspace_map(&self.stores, layout)
    }

    fn affected_tests(
        &self,
        layout: &WorkspaceLayout,
        repositories: &[String],
        since: Option<&str>,
        cancel: &CancelToken,
    ) -> AppResult<crate::affected::AffectedReport> {
        let cfg = config::load(&layout.config_path())?;
        let roots = crate::agent::repository_roots(layout, &cfg);
        if let Some(unknown) = repositories
            .iter()
            .find(|r| !roots.iter().any(|(id, _)| id.as_str() == r.as_str()))
        {
            return Err(AppError::InvalidInput(
                barnhouse_shared::hints::unknown_repository(
                    unknown,
                    "is not registered",
                    roots.iter().map(|(id, _)| id.as_str()),
                ),
            ));
        }
        let verified = if cfg.indexing.auto_refresh {
            sync_within(
                &self.stores,
                &self.git,
                layout,
                repositories,
                AFFECTED_SYNC_BUDGET,
                cancel,
            )
        } else {
            Vec::new()
        };
        // Package users in other repositories are outside the import graph.
        let links = self.map(layout)?.links;
        self.with_backends(layout, None, |backends| {
            let store = self
                .stores
                .open(&layout.database_path(&cfg), OpenMode::ReadOnly)
                .map_err(|e| AppError::store("cannot open workspace database", e))?;
            let mut out = Vec::new();
            for (id, root) in &roots {
                if !repositories.is_empty() && !repositories.iter().any(|r| r == id.as_str()) {
                    continue;
                }
                let mut changes = self.git.changed_since(root, since).map_err(|e| {
                    AppError::InvalidInput(format!("`{id}`: cannot compare revisions: {e}"))
                })?;
                changes.files.retain(|f| !f.path.starts_with(".barnhouse/"));
                let files = store
                    .current_files(id)
                    .map_err(|e| AppError::store("cannot read the index", e))?
                    .into_iter()
                    .map(|f| (f.path, (f.language, f.status)))
                    .collect();
                let importers = backends.native().importers(id).map_err(backend_error)?;
                let freshness = if verified.contains(id) {
                    EvidenceFreshness::Fresh
                } else {
                    EvidenceFreshness::Unknown
                };
                let mut answer = crate::affected::select(
                    id,
                    changes.compared_to,
                    &changes.files,
                    &files,
                    &importers,
                    freshness,
                );
                let users: BTreeSet<&str> = links
                    .iter()
                    .filter(|l| &l.to == id && &l.from != id)
                    .map(|l| l.from.as_str())
                    .collect();
                if !users.is_empty() && !changes.files.is_empty() {
                    answer.notes.push(format!(
                        "tests of repositories using this one ({}) are not considered",
                        users.into_iter().collect::<Vec<_>>().join(", ")
                    ));
                }
                out.push(answer);
            }
            Ok(crate::affected::AffectedReport { repositories: out })
        })
    }

    fn backends(&self, layout: &WorkspaceLayout) -> AppResult<Vec<BackendStatus>> {
        self.with_backends(layout, None, |backends| {
            Ok(backends
                .list()
                .iter()
                .map(|b| {
                    let health = b.health();
                    let bound = if health.is_usable() {
                        backends
                            .repositories()
                            .iter()
                            .filter_map(|r| b.binding(r).ok().flatten())
                            .map(|binding| BoundRepository {
                                repository: binding.repository_id.to_string(),
                                external_ref: binding.external_ref,
                            })
                            .collect()
                    } else {
                        Vec::new()
                    };
                    BackendStatus {
                        descriptor: b.descriptor().clone(),
                        health,
                        repositories: bound,
                    }
                })
                .collect())
        })
    }
}

fn report(
    backend: &dyn KnowledgeBackend,
    capability: Capability,
    direction: Direction,
    mut page: barnhouse_domain::knowledge::Page<TraceStep>,
) -> TraceReport {
    mark_paths(&mut page.items, direction);
    TraceReport {
        backend: backend.descriptor().id.to_string(),
        notes: backend
            .descriptor()
            .capability(capability)
            .map(|c| c.notes.clone())
            .unwrap_or_default(),
        warnings: freshness_warnings(backend, page.items.iter().map(|s| &s.evidence)),
        total: page.total,
        steps: page.items,
    }
}

/// How much a class vouches for a hop; the smallest on a path is its class.
fn strength(class: EvidenceClass) -> u8 {
    match class {
        EvidenceClass::Observed => 3,
        EvidenceClass::Contract => 2,
        EvidenceClass::Derived => 1,
        EvidenceClass::Inferred => 0,
    }
}

/// Set each step's `path_evidence`: the weaker of its own class and that of
/// the path leading to it (the strongest one, when several arrive at the
/// same depth). A step whose path cannot be followed counts as inferred.
fn mark_paths(steps: &mut [TraceStep], direction: Direction) {
    let mut order: Vec<usize> = (0..steps.len()).collect();
    order.sort_by_key(|&i| steps[i].depth);
    // (node, depth it was reached at, class of the path to it)
    let mut reached: Vec<(NodeRef, u8, EvidenceClass)> = Vec::new();
    for i in order {
        let step = &steps[i];
        let (from, to) = (&step.from, &step.to);
        let (near, far): (Vec<&NodeRef>, Vec<&NodeRef>) = match direction {
            Direction::Outgoing => (vec![from], vec![to]),
            Direction::Incoming => (vec![to], vec![from]),
            Direction::Both => (vec![from, to], vec![from, to]),
        };
        let own = step.evidence.evidence;
        let class = if step.depth <= 1 {
            own
        } else {
            reached
                .iter()
                .filter(|(n, d, _)| *d == step.depth - 1 && near.contains(&n))
                .map(|r| r.2)
                .max_by_key(|c| strength(*c))
                .map_or(EvidenceClass::Inferred, |path| {
                    if strength(path) < strength(own) {
                        path
                    } else {
                        own
                    }
                })
        };
        for node in far {
            match reached.iter_mut().find(|r| r.0 == *node) {
                Some(r) if r.1 == step.depth && strength(class) > strength(r.2) => r.2 = class,
                Some(_) => {}
                None => reached.push((node.clone(), step.depth, class)),
            }
        }
        steps[i].path_evidence = Some(class);
    }
}

#[cfg(test)]
#[path = "knowledge_tests.rs"]
mod tests;
