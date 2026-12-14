//! Retrieval evaluation: compare context packets with a grep-style
//! baseline on a labeled dataset. Results describe this dataset and
//! machine only; they are not general performance claims.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::time::Instant;

use barnhouse_config as config;
use barnhouse_context::metrics::{
    dedupe, duplicate_rate, precision_at, recall_at, reciprocal_rank,
};
use barnhouse_context::{estimate_tokens, extract_terms};
use barnhouse_domain::context::{ContextRequest, ItemKind};
use barnhouse_domain::ports::{GitInspector, OpenMode, SearchStore, StoreProvider};
use barnhouse_domain::{FileStatus, RepositoryId};
use barnhouse_shared::CancelToken;
use barnhouse_workspace::{PathScope, WorkspaceLayout};
use serde::{Deserialize, Serialize};

use crate::context::LocalContextService;
use crate::error::{AppError, AppResult};
use crate::knowledge::repo_id;
use crate::repository::resolve_entry_path;

/// Dataset format (JSON), version 1.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EvalDataset {
    pub version: u32,
    pub cases: Vec<EvalCase>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EvalCase {
    pub id: String,
    pub task: String,
    /// Restrict both systems to these repositories (default: all).
    #[serde(default)]
    pub repositories: Vec<String>,
    /// Relevant files as `repo:path`.
    pub relevant: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SystemResult {
    /// Top-10 files in rank order (`repo:path`).
    pub ranked: Vec<String>,
    pub precision_at_5: f64,
    pub recall_at_10: f64,
    pub reciprocal_rank: f64,
    pub duplicate_rate: f64,
    /// Barnhouse: estimated packet tokens. Baseline: estimated tokens to read its top-5 files.
    pub estimated_tokens: u32,
    pub latency_ms: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct CaseResult {
    pub id: String,
    pub relevant: Vec<String>,
    pub barnhouse: SystemResult,
    pub baseline: SystemResult,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Summary {
    pub precision_at_5: f64,
    pub recall_at_10: f64,
    pub mrr: f64,
    pub duplicate_rate: f64,
    pub mean_estimated_tokens: f64,
    pub mean_latency_ms: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct EvalReport {
    pub cases: Vec<CaseResult>,
    pub barnhouse: Summary,
    pub baseline: Summary,
    pub token_budget: u32,
    /// Backend priority order used for the Barnhouse packets.
    pub backend_order: Vec<String>,
    /// Backends that actually contributed evidence, across all cases.
    pub backends_used: Vec<String>,
    pub method: String,
}

const METHOD: &str = "Barnhouse: files of packet items (symbols and files, including those shown as \
     signatures only) in rank order; memories are not scored. Baseline: grep-style ranking of indexed text \
     files by distinct task terms matched, then total occurrences (case-insensitive), ties by path. \
     Duplicate rate counts items with identical locations. Token costs are estimates: the rendered packet \
     for Barnhouse, ceil(chars/3.5) + 8 per file over the baseline's top five files read whole.";

const MAX_BASELINE_FILE_BYTES: u64 = 1_000_000;

fn summarize(results: &[&SystemResult]) -> Summary {
    let n = results.len().max(1) as f64;
    let mean = |f: fn(&SystemResult) -> f64| results.iter().map(|r| f(r)).sum::<f64>() / n;
    Summary {
        precision_at_5: mean(|r| r.precision_at_5),
        recall_at_10: mean(|r| r.recall_at_10),
        mrr: mean(|r| r.reciprocal_rank),
        duplicate_rate: mean(|r| r.duplicate_rate),
        mean_estimated_tokens: mean(|r| f64::from(r.estimated_tokens)),
        mean_latency_ms: mean(|r| r.latency_ms),
    }
}

fn score(
    ranked_all: &[String],
    relevant: &HashSet<String>,
    tokens: u32,
    latency_ms: f64,
    duplicates: f64,
) -> SystemResult {
    let ranked = dedupe(ranked_all);
    SystemResult {
        precision_at_5: precision_at(&ranked, relevant, 5),
        recall_at_10: recall_at(&ranked, relevant, 10),
        reciprocal_rank: reciprocal_rank(&ranked, relevant),
        duplicate_rate: duplicates,
        estimated_tokens: tokens,
        latency_ms,
        ranked: ranked.into_iter().take(10).collect(),
    }
}

/// Load and validate a dataset file.
pub fn load_dataset(path: &Path) -> AppResult<EvalDataset> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| AppError::InvalidInput(format!("{}: {e}", path.display())))?;
    let ds: EvalDataset = serde_json::from_str(&text)
        .map_err(|e| AppError::InvalidInput(format!("{}: invalid dataset: {e}", path.display())))?;
    if ds.version != 1 {
        return Err(AppError::InvalidInput(format!(
            "unsupported dataset version {}",
            ds.version
        )));
    }
    if ds.cases.is_empty() || ds.cases.len() > 500 {
        return Err(AppError::InvalidInput("a dataset needs 1–500 cases".into()));
    }
    let mut ids = HashSet::new();
    for c in &ds.cases {
        if !ids.insert(c.id.as_str()) {
            return Err(AppError::InvalidInput(format!(
                "duplicate case id `{}`",
                c.id
            )));
        }
        if c.relevant.is_empty() {
            return Err(AppError::InvalidInput(format!(
                "case `{}` lists no relevant files",
                c.id
            )));
        }
    }
    Ok(ds)
}

/// Run an evaluation. Packets are compiled but not stored.
pub fn run_eval<
    P: StoreProvider<Store: crate::stores::ContextStores> + Clone,
    G: GitInspector + Clone,
>(
    stores: &P,
    git: &G,
    layout: &WorkspaceLayout,
    dataset: &EvalDataset,
    budget: Option<u32>,
    backend_order: Option<&[String]>,
    cancel: &CancelToken,
) -> AppResult<EvalReport> {
    let cfg = config::load(&layout.config_path())?;
    let order = match backend_order {
        Some(o) => {
            let mut o = o.to_vec();
            if !o.iter().any(|b| b == "native") {
                o.push("native".into());
            }
            o
        }
        None => cfg.backend_order(),
    };
    let mut used = std::collections::BTreeSet::new();
    let registered: BTreeMap<&str, &barnhouse_config::RepositoryEntry> = cfg
        .repositories
        .iter()
        .map(|r| (r.id.as_str(), r))
        .collect();
    for c in &dataset.cases {
        for r in c
            .relevant
            .iter()
            .map(|r| r.split_once(':').map(|(repo, _)| repo).unwrap_or(r))
            .chain(c.repositories.iter().map(String::as_str))
        {
            if !registered.contains_key(r) {
                return Err(AppError::InvalidInput(format!(
                    "case `{}`: {}",
                    c.id,
                    barnhouse_shared::hints::unknown_repository(
                        r,
                        "is not registered",
                        registered.keys().copied()
                    )
                )));
            }
        }
    }
    let context = LocalContextService::new(stores.clone(), git.clone());
    let store = stores
        .open(&layout.database_path(&cfg), OpenMode::ReadOnly)
        .map_err(|e| AppError::store_context("cannot open workspace database", e))?;
    let token_budget =
        budget.unwrap_or(cfg.context.clone().unwrap_or_default().default_token_budget);

    let mut cases = Vec::new();
    for c in &dataset.cases {
        if cancel.is_cancelled() {
            return Err(AppError::Backend("cancelled".into()));
        }
        let relevant: HashSet<String> = c.relevant.iter().cloned().collect();
        let repos: Vec<RepositoryId> = c
            .repositories
            .iter()
            .map(|r| repo_id(r))
            .collect::<AppResult<_>>()?;

        // Barnhouse.
        let mut req = ContextRequest::new(c.task.clone());
        req.repositories = repos.clone();
        req.token_budget = Some(token_budget);
        let start = Instant::now();
        let packet = context.compile_transient(layout, req, Some(&order), cancel)?;
        used.extend(packet.backends.iter().cloned());
        let latency = start.elapsed().as_secs_f64() * 1000.0;
        let code: Vec<_> = packet
            .items
            .iter()
            .filter(|i| i.kind != ItemKind::Memory)
            .collect();
        let files: Vec<String> = code
            .iter()
            .filter_map(|i| {
                i.evidence
                    .as_ref()
                    .and_then(|e| e.path.as_ref().map(|p| format!("{}:{p}", e.repository_id)))
            })
            .collect();
        let locations: Vec<String> = code
            .iter()
            .filter_map(|i| {
                i.evidence.as_ref().map(|e| {
                    format!(
                        "{}:{}:{:?}",
                        e.repository_id,
                        e.path.as_deref().unwrap_or_default(),
                        e.lines
                    )
                })
            })
            .collect();
        let barnhouse = score(
            &files,
            &relevant,
            packet.estimated_tokens,
            latency,
            duplicate_rate(&locations),
        );

        // Baseline: grep-style scan of current indexed files.
        let start = Instant::now();
        let terms = extract_terms(&c.task).words;
        let scope_repos: Vec<&str> = if c.repositories.is_empty() {
            registered.keys().copied().collect()
        } else {
            c.repositories.iter().map(String::as_str).collect()
        };
        let mut scored: Vec<(usize, usize, String, u32)> = Vec::new();
        for repo in scope_repos {
            let id = repo_id(repo)?;
            let root = resolve_entry_path(layout, registered[repo]);
            let Ok(scope) = PathScope::new(&root) else {
                continue;
            };
            for f in store
                .current_files(&id)
                .map_err(|e| AppError::store_context("cannot read index", e))?
            {
                if matches!(
                    f.status,
                    FileStatus::SkippedBinary | FileStatus::SkippedLarge | FileStatus::Failed
                ) {
                    continue;
                }
                let Ok(abs) = scope.resolve(&f.path) else {
                    continue;
                };
                if std::fs::metadata(&abs).map_or(true, |m| m.len() > MAX_BASELINE_FILE_BYTES) {
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&abs) else {
                    continue;
                };
                let lower = text.to_lowercase();
                let counts: Vec<usize> = terms
                    .iter()
                    .map(|t| lower.matches(t.as_str()).count())
                    .collect();
                let distinct = counts.iter().filter(|n| **n > 0).count();
                if distinct > 0 {
                    scored.push((
                        distinct,
                        counts.iter().sum(),
                        format!("{repo}:{}", f.path),
                        estimate_tokens(&text),
                    ));
                }
            }
        }
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)).then(a.2.cmp(&b.2)));
        let ranked: Vec<String> = scored.iter().map(|s| s.2.clone()).collect();
        let read_cost: u32 = scored.iter().take(5).map(|s| s.3).sum();
        let latency = start.elapsed().as_secs_f64() * 1000.0;
        let baseline = score(&ranked, &relevant, read_cost, latency, 0.0);

        cases.push(CaseResult {
            id: c.id.clone(),
            relevant: c.relevant.clone(),
            barnhouse,
            baseline,
        });
    }
    Ok(EvalReport {
        barnhouse: summarize(&cases.iter().map(|c| &c.barnhouse).collect::<Vec<_>>()),
        baseline: summarize(&cases.iter().map(|c| &c.baseline).collect::<Vec<_>>()),
        cases,
        token_budget,
        backend_order: order,
        backends_used: used.into_iter().collect(),
        method: METHOD.to_owned(),
    })
}
