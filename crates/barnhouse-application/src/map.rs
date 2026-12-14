//! The workspace map: repositories and the links between them, inferred from
//! the native index. Package imports are matched to the repository whose
//! `package.json` declares the package; HTTP client calls are matched to
//! route registrations with the same method and normalized path.
//!
//! Links are `inferred`: a name match cannot tell whether the build resolves
//! the workspace copy or a published one, and a route match ignores hosts and
//! mount prefixes.

use std::collections::BTreeMap;
use std::path::Path;

use barnhouse_config as config;
use barnhouse_domain::map::{
    LinkEvidence, LinkKind, MAX_LINK_EVIDENCE, RepositoryLink, RepositoryNode, WorkspaceMap,
};
use barnhouse_domain::ports::{IndexStore, OpenMode, SearchStore, StoreProvider};
use barnhouse_domain::search::{ApiCallRow, EndpointRow, ImportRow};
use barnhouse_domain::{RepositoryId, SymbolKind};
use barnhouse_shared::Timestamp;
use barnhouse_workspace::{PathScope, WorkspaceLayout};

use barnhouse_knowledge::resolve::is_python;

use crate::error::{AppError, AppResult};
use crate::repository::resolve_entry_path;

/// Confidence of a package-name match.
pub const PACKAGE_LINK_CONFIDENCE: f64 = 0.8;
/// Confidence of a method + normalized-path match.
pub const HTTP_LINK_CONFIDENCE: f64 = 0.6;
/// `package.json` files read per repository, and their maximum size.
const MAX_MANIFESTS: usize = 200;
const MAX_MANIFEST_BYTES: u64 = 256 * 1024;

/// What the matcher needs from one repository.
#[derive(Debug, Clone, Default)]
pub struct RepositoryFacts {
    pub id: Option<RepositoryId>,
    /// Declared package name and the manifest declaring it.
    pub packages: Vec<(String, String)>,
    pub imports: Vec<ImportRow>,
    pub endpoints: Vec<EndpointRow>,
    pub calls: Vec<ApiCallRow>,
    /// Top-level Python packages the repository provides, with their
    /// `__init__.py`.
    pub python_packages: Vec<(String, String)>,
}

/// Directory names that are never treated as importable packages.
const GENERIC_PACKAGES: &[&str] = &["tests", "test", "docs", "doc", "scripts", "examples", "src"];

/// Top-level Python packages provided by a repository: `pkg/__init__.py` at
/// the root or under `src/`.
pub fn python_packages(paths: &[String]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = paths
        .iter()
        .filter_map(|p| {
            let rest = p.strip_prefix("src/").unwrap_or(p);
            let (pkg, file) = rest.split_once('/')?;
            (file == "__init__.py" && !GENERIC_PACKAGES.contains(&pkg))
                .then(|| (pkg.to_owned(), p.clone()))
        })
        .collect();
    out.sort();
    out.dedup_by(|a, b| a.0 == b.0);
    out
}

/// The package an import specifier refers to: `@scope/name` or `name`.
/// `None` for relative, absolute, URL and `node:` specifiers.
pub fn package_of(specifier: &str) -> Option<&str> {
    let s = specifier.trim();
    if s.is_empty()
        || s.starts_with('.')
        || s.starts_with('/')
        || s.starts_with('#')
        || s.contains(':')
    {
        return None;
    }
    let mut parts = s.splitn(3, '/');
    let first = parts.next()?;
    if first.starts_with('@') {
        let second = parts.next().filter(|p| !p.is_empty())?;
        Some(&s[..first.len() + 1 + second.len()])
    } else {
        Some(first)
    }
}

type Key = (RepositoryId, RepositoryId, LinkKind, String);

fn add(
    links: &mut BTreeMap<Key, RepositoryLink>,
    key: Key,
    confidence: f64,
    evidence: LinkEvidence,
) {
    let link = links.entry(key.clone()).or_insert_with(|| RepositoryLink {
        from: key.0.clone(),
        to: key.1.clone(),
        kind: key.2,
        label: key.3.clone(),
        count: 0,
        evidence_class: "inferred".into(),
        confidence,
        evidence: Vec::new(),
    });
    link.count += 1;
    if link.evidence.len() < MAX_LINK_EVIDENCE {
        link.evidence.push(evidence);
    }
}

/// Links between different repositories, sorted by from, to, kind, label.
pub fn link_repositories(repos: &[RepositoryFacts]) -> Vec<RepositoryLink> {
    let mut links = BTreeMap::new();
    for from in repos {
        let Some(from_id) = &from.id else { continue };
        for import in from.imports.iter().filter(|i| is_python(&i.path)) {
            if import.specifier.starts_with('.') {
                continue;
            }
            let top = import.specifier.split('.').next().unwrap_or_default();
            // A repository importing its own package is not a link.
            if from.python_packages.iter().any(|(n, _)| n == top) {
                continue;
            }
            for to in repos {
                let Some(to_id) = &to.id else { continue };
                if to_id == from_id {
                    continue;
                }
                if let Some((_, init)) = to.python_packages.iter().find(|(n, _)| n == top) {
                    add(
                        &mut links,
                        (
                            from_id.clone(),
                            to_id.clone(),
                            LinkKind::PackageImport,
                            top.to_owned(),
                        ),
                        PACKAGE_LINK_CONFIDENCE,
                        LinkEvidence {
                            path: import.path.clone(),
                            line: import.line,
                            detail: import.specifier.clone(),
                            target_path: Some(init.clone()),
                            target_line: None,
                        },
                    );
                }
            }
        }
        for import in from.imports.iter().filter(|i| !is_python(&i.path)) {
            let Some(package) = package_of(&import.specifier) else {
                continue;
            };
            for to in repos {
                let Some(to_id) = &to.id else { continue };
                if to_id == from_id {
                    continue;
                }
                if let Some((_, manifest)) = to.packages.iter().find(|(n, _)| n == package) {
                    add(
                        &mut links,
                        (
                            from_id.clone(),
                            to_id.clone(),
                            LinkKind::PackageImport,
                            package.to_owned(),
                        ),
                        PACKAGE_LINK_CONFIDENCE,
                        LinkEvidence {
                            path: import.path.clone(),
                            line: import.line,
                            detail: import.specifier.clone(),
                            target_path: Some(manifest.clone()),
                            target_line: None,
                        },
                    );
                }
            }
        }
        for call in &from.calls {
            for to in repos {
                let Some(to_id) = &to.id else { continue };
                if to_id == from_id {
                    continue;
                }
                if let Some(ep) = to.endpoints.iter().find(|e| {
                    // `ANY`: a handler registered for every method (Go `HandleFunc`).
                    (e.http_method.eq_ignore_ascii_case(&call.http_method)
                        || e.http_method == "ANY")
                        && e.pattern == call.pattern
                }) {
                    add(
                        &mut links,
                        (
                            from_id.clone(),
                            to_id.clone(),
                            LinkKind::HttpCall,
                            format!("{} {}", call.http_method.to_ascii_uppercase(), call.pattern),
                        ),
                        HTTP_LINK_CONFIDENCE,
                        LinkEvidence {
                            path: call.path.clone(),
                            line: call.line,
                            detail: call.client.clone(),
                            target_path: Some(ep.path.clone()),
                            target_line: Some(ep.line),
                        },
                    );
                }
            }
        }
    }
    links.into_values().collect()
}

/// The HTTP-call links of [`workspace_map`] into `repo` that can cite a
/// route defined in `path`, without reading imports or file lists. Empty when
/// there is no other repository or the file defines no route. Callers still
/// select the evidence for `path`: the cap on evidence counts every route.
pub(crate) fn http_links_into<P: StoreProvider<Store: crate::stores::KnowledgeStores>>(
    stores: &P,
    layout: &WorkspaceLayout,
    repo: &RepositoryId,
    path: &str,
) -> AppResult<Vec<RepositoryLink>> {
    let cfg = config::load(&layout.config_path())?;
    let ids: Vec<RepositoryId> = cfg
        .repositories
        .iter()
        .filter_map(|e| RepositoryId::new(&e.id).ok())
        .collect();
    if !ids.contains(repo) || ids.len() < 2 {
        return Ok(Vec::new());
    }
    let store = stores
        .open(&layout.database_path(&cfg), OpenMode::ReadOnly)
        .map_err(|e| {
            AppError::store_context("cannot open workspace database (run `barnhouse doctor`)", e)
        })?;
    let err = |e| AppError::store_context("map failed", e);
    let Some(snapshot) = store.current_snapshot(repo).map_err(err)? else {
        return Ok(Vec::new());
    };
    let defines_route = store
        .snapshot_file(&snapshot.id, path)
        .map_err(err)?
        .is_some_and(|f| {
            f.extraction
                .symbols
                .iter()
                .any(|s| s.kind == SymbolKind::ApiEndpoint)
        });
    if !defines_route {
        return Ok(Vec::new());
    }
    let mut facts = Vec::new();
    for id in &ids {
        if store.current_snapshot(id).map_err(err)?.is_none() {
            continue;
        }
        let mut f = RepositoryFacts {
            id: Some(id.clone()),
            ..RepositoryFacts::default()
        };
        if id == repo {
            f.endpoints = store.current_endpoints(id).map_err(err)?;
        } else {
            f.calls = store.current_api_calls(id).map_err(err)?;
        }
        facts.push(f);
    }
    Ok(link_repositories(&facts))
}

/// Package names declared by `package.json` files of the current snapshot,
/// read from the working tree through `PathScope`.
fn declared_packages(root: &Path, manifests: &[String]) -> Vec<(String, String)> {
    let Ok(scope) = PathScope::new(root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for rel in manifests.iter().take(MAX_MANIFESTS) {
        let Ok(abs) = scope.resolve(rel) else {
            continue;
        };
        if std::fs::metadata(&abs).map_or(true, |m| m.len() > MAX_MANIFEST_BYTES) {
            continue;
        }
        let Ok(bytes) = std::fs::read(&abs) else {
            continue;
        };
        let Ok(json) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            continue;
        };
        if let Some(name) = json.get("name").and_then(|n| n.as_str())
            && !name.trim().is_empty()
            && !out.iter().any(|(n, _): &(String, String)| n == name)
        {
            out.push((name.to_owned(), rel.clone()));
        }
    }
    out
}

/// Build the map for a workspace (read-only).
pub fn workspace_map<P: StoreProvider<Store: crate::stores::KnowledgeStores>>(
    stores: &P,
    layout: &WorkspaceLayout,
) -> AppResult<WorkspaceMap> {
    let cfg = config::load(&layout.config_path())?;
    let store = stores
        .open(&layout.database_path(&cfg), OpenMode::ReadOnly)
        .map_err(|e| {
            AppError::store_context("cannot open workspace database (run `barnhouse doctor`)", e)
        })?;
    let err = |e| AppError::store_context("map failed", e);
    let mut facts = Vec::new();
    let mut nodes = Vec::new();
    let mut notes = Vec::new();
    for entry in &cfg.repositories {
        let Ok(id) = RepositoryId::new(&entry.id) else {
            continue;
        };
        let snapshot = store.current_snapshot(&id).map_err(err)?;
        let Some(snap) = snapshot else {
            notes.push(format!(
                "`{id}` is not indexed; run `barnhouse index` to map it"
            ));
            nodes.push(RepositoryNode {
                id,
                indexed: false,
                commit_sha: None,
                files: 0,
                symbols: 0,
                packages: Vec::new(),
                endpoints: 0,
                http_calls: 0,
            });
            continue;
        };
        let files: Vec<String> = store
            .current_files(&id)
            .map_err(err)?
            .into_iter()
            .map(|f| f.path)
            .collect();
        let python = python_packages(&files);
        let manifests: Vec<String> = files
            .into_iter()
            .filter(|p| p == "package.json" || p.ends_with("/package.json"))
            .filter(|p| !p.split('/').any(|s| s == "node_modules"))
            .collect();
        let packages = declared_packages(&resolve_entry_path(layout, entry), &manifests);
        let f = RepositoryFacts {
            id: Some(id.clone()),
            python_packages: python,
            packages,
            imports: store.current_imports(&id).map_err(err)?,
            endpoints: store.current_endpoints(&id).map_err(err)?,
            calls: store.current_api_calls(&id).map_err(err)?,
        };
        nodes.push(RepositoryNode {
            id,
            indexed: true,
            commit_sha: snap.commit_sha,
            files: snap.file_count,
            symbols: snap.symbol_count,
            packages: f.packages.iter().map(|(n, _)| n.clone()).collect(),
            endpoints: u32::try_from(f.endpoints.len()).unwrap_or(u32::MAX),
            http_calls: u32::try_from(f.calls.len()).unwrap_or(u32::MAX),
        });
        facts.push(f);
    }
    notes.push(
        "links are inferred from the native (TypeScript/JavaScript, Python) index: package names \
         from package.json, Python packages by `pkg/__init__.py`, HTTP calls by method and \
         normalized path (hosts and mount prefixes are not resolved)"
            .into(),
    );
    Ok(WorkspaceMap {
        links: link_repositories(&facts),
        repositories: nodes,
        notes,
        generated_at: Timestamp::now(),
    })
}

#[cfg(test)]
mod tests {
    use barnhouse_domain::ImportKind;

    use super::*;

    fn repo(id: &str) -> RepositoryFacts {
        RepositoryFacts {
            id: Some(RepositoryId::new(id).unwrap()),
            ..RepositoryFacts::default()
        }
    }

    fn import(path: &str, specifier: &str) -> ImportRow {
        ImportRow {
            path: path.into(),
            specifier: specifier.into(),
            kind: ImportKind::Static,
            type_only: false,
            line: 1,
            bindings: vec![],
        }
    }

    #[test]
    fn package_names_from_specifiers() {
        assert_eq!(package_of("@acme/shared"), Some("@acme/shared"));
        assert_eq!(package_of("@acme/shared/dist/x"), Some("@acme/shared"));
        assert_eq!(package_of("lodash/fp"), Some("lodash"));
        for none in [
            "./a",
            "../b",
            "/abs",
            "node:fs",
            "https://x",
            "#internal",
            "@scope",
            "",
        ] {
            assert_eq!(package_of(none), None, "{none}");
        }
    }

    #[test]
    fn links_packages_and_http_calls_across_repositories() {
        let mut shared = repo("shared");
        shared.packages = vec![("@acme/shared".into(), "package.json".into())];
        let mut api = repo("api");
        api.packages = vec![("@acme/api".into(), "package.json".into())];
        api.imports = vec![
            import("src/users.ts", "@acme/shared/types"),
            import("src/x.ts", "express"),
        ];
        api.endpoints = vec![EndpointRow {
            path: "src/routes.ts".into(),
            line: 12,
            http_method: "GET".into(),
            pattern: "/api/users/{}".into(),
        }];
        // The API calling itself is not a cross-repository link.
        api.calls = vec![ApiCallRow {
            path: "src/self.ts".into(),
            line: 3,
            http_method: "GET".into(),
            pattern: "/api/users/{}".into(),
            client: "fetch".into(),
        }];
        let mut web = repo("web");
        web.imports = vec![
            import("src/a.ts", "@acme/shared"),
            import("src/b.ts", "@acme/shared"),
            import("src/c.ts", "./local"),
        ];
        web.calls = vec![
            ApiCallRow {
                path: "src/client.ts".into(),
                line: 7,
                http_method: "get".into(),
                pattern: "/api/users/{}".into(),
                client: "axios.get".into(),
            },
            ApiCallRow {
                path: "src/client.ts".into(),
                line: 9,
                http_method: "POST".into(),
                pattern: "/api/users/{}".into(),
                client: "fetch".into(),
            },
        ];
        let links = link_repositories(&[shared, api, web]);
        let summary: Vec<(String, String, &str, String, u32)> = links
            .iter()
            .map(|l| {
                (
                    l.from.to_string(),
                    l.to.to_string(),
                    l.kind.as_str(),
                    l.label.clone(),
                    l.count,
                )
            })
            .collect();
        assert_eq!(
            summary,
            vec![
                (
                    "api".into(),
                    "shared".into(),
                    "package_import",
                    "@acme/shared".into(),
                    1
                ),
                (
                    "web".into(),
                    "api".into(),
                    "http_call",
                    "GET /api/users/{}".into(),
                    1
                ),
                (
                    "web".into(),
                    "shared".into(),
                    "package_import",
                    "@acme/shared".into(),
                    2
                ),
            ]
        );
        let http = &links[1];
        assert_eq!(http.evidence_class, "inferred");
        assert_eq!(
            http.evidence[0].target_path.as_deref(),
            Some("src/routes.ts")
        );
        assert_eq!(http.evidence[0].target_line, Some(12));
        assert_eq!(
            links[0].evidence[0].target_path.as_deref(),
            Some("package.json")
        );
    }

    #[test]
    fn links_python_packages_across_repositories() {
        let mut shared = repo("shared");
        shared.python_packages = python_packages(&[
            "src/acme_shared/__init__.py".into(),
            "src/acme_shared/models.py".into(),
            "tests/__init__.py".into(),
        ]);
        assert_eq!(
            shared.python_packages,
            vec![("acme_shared".into(), "src/acme_shared/__init__.py".into())]
        );
        let mut api = repo("api");
        api.python_packages = python_packages(&["app/__init__.py".into()]);
        api.imports = vec![
            import("app/main.py", "acme_shared.models"),
            import("app/main.py", "app.routes"),
            import("app/main.py", ".local"),
            import("app/main.py", "requests"),
        ];
        let links = link_repositories(&[shared, api]);
        assert_eq!(links.len(), 1, "{links:?}");
        assert_eq!(
            (
                links[0].from.as_str(),
                links[0].to.as_str(),
                links[0].label.as_str()
            ),
            ("api", "shared", "acme_shared")
        );
        assert_eq!(
            links[0].evidence[0].target_path.as_deref(),
            Some("src/acme_shared/__init__.py")
        );
    }

    #[test]
    fn evidence_is_bounded() {
        let mut shared = repo("shared");
        shared.packages = vec![("s".into(), "package.json".into())];
        let mut web = repo("web");
        web.imports = (0..50).map(|i| import(&format!("f{i}.ts"), "s")).collect();
        let links = link_repositories(&[shared, web]);
        assert_eq!(links[0].count, 50);
        assert_eq!(links[0].evidence.len(), MAX_LINK_EVIDENCE);
    }
}
