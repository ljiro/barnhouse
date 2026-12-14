use std::path::PathBuf;

use super::*;

fn repo() -> RepositoryId {
    RepositoryId::new("backend").unwrap()
}

fn evidence() -> EvidenceItem {
    EvidenceItem {
        backend: BackendId::new("fake").unwrap(),
        backend_version: "1.0.0".into(),
        native_ref: Some("fake:42".into()),
        repository_id: repo(),
        path: Some("src/user.ts".into()),
        lines: Some((3, 9)),
        source_state: SourceState::Commit { sha: "abc".into() },
        evidence: EvidenceClass::Observed,
        method: "syntactic".into(),
        confidence: Some(1.0),
        freshness: EvidenceFreshness::Fresh,
        summary: "class UserService".into(),
    }
}

/// Supports symbol search (TypeScript only) and nothing else.
struct SearchOnly {
    descriptor: BackendDescriptor,
}

impl SearchOnly {
    fn new() -> Self {
        let mut capabilities = BTreeMap::new();
        capabilities.insert(
            Capability::SymbolSearch,
            CapabilityInfo::languages([Language::TypeScript]),
        );
        Self {
            descriptor: BackendDescriptor {
                id: BackendId::new("fake").unwrap(),
                display_name: "Fake".into(),
                version: "1.0.0".into(),
                capabilities,
            },
        }
    }
}

impl SymbolSearch for SearchOnly {
    fn search_symbols(
        &self,
        query: &SymbolQuery,
        cancel: &CancelToken,
    ) -> BackendResult<Page<EvidenceItem>> {
        if cancel.is_cancelled() {
            return Err(BackendError::Cancelled);
        }
        let problems = query.scope.problems();
        if !problems.is_empty() {
            return Err(BackendError::InvalidRequest(problems.join("; ")));
        }
        Ok(Page {
            items: vec![evidence()],
            next_cursor: None,
            total: Some(1),
        })
    }
}

impl KnowledgeBackend for SearchOnly {
    fn descriptor(&self) -> &BackendDescriptor {
        &self.descriptor
    }
    fn health(&self) -> BackendHealth {
        BackendHealth::Available
    }
    fn binding(&self, repository: &RepositoryRef) -> BackendResult<Option<BackendBinding>> {
        Ok(Some(BackendBinding {
            backend: self.descriptor.id.clone(),
            repository_id: repository.id.clone(),
            external_ref: "fake-project".into(),
            verified_at: None,
        }))
    }
    fn freshness(&self, _: &RepositoryRef) -> BackendResult<BackendFreshness> {
        Ok(BackendFreshness {
            freshness: EvidenceFreshness::Unknown,
            source_state: SourceState::Unknown,
            detail: "fake".into(),
        })
    }
    fn symbol_search(&self) -> Option<&dyn SymbolSearch> {
        Some(self)
    }
}

/// Advertises a trace it does not implement, and implements lookup it does not advertise.
struct Inconsistent(SearchOnly);

impl SymbolLookup for Inconsistent {
    fn lookup_symbol(
        &self,
        _: &str,
        _: Option<&RepositoryId>,
        _: &CancelToken,
    ) -> BackendResult<Vec<EvidenceItem>> {
        Ok(Vec::new())
    }
}

impl KnowledgeBackend for Inconsistent {
    fn descriptor(&self) -> &BackendDescriptor {
        &self.0.descriptor
    }
    fn health(&self) -> BackendHealth {
        BackendHealth::Available
    }
    fn binding(&self, r: &RepositoryRef) -> BackendResult<Option<BackendBinding>> {
        self.0.binding(r)
    }
    fn freshness(&self, r: &RepositoryRef) -> BackendResult<BackendFreshness> {
        self.0.freshness(r)
    }
    fn symbol_search(&self) -> Option<&dyn SymbolSearch> {
        Some(&self.0)
    }
    fn symbol_lookup(&self) -> Option<&dyn SymbolLookup> {
        Some(self)
    }
}

fn scope(limit: u32) -> QueryScope {
    QueryScope {
        limit,
        ..QueryScope::default()
    }
}

#[test]
fn consistent_backend_passes_contract_check() {
    let b = SearchOnly::new();
    assert!(descriptor_problems(&b).is_empty());
    assert!(has_accessor(&b, Capability::SymbolSearch));
    assert!(!has_accessor(&b, Capability::DependencyTrace));
}

#[test]
fn inconsistent_backend_is_reported() {
    let mut inner = SearchOnly::new();
    inner
        .descriptor
        .capabilities
        .insert(Capability::DependencyTrace, CapabilityInfo::all_languages());
    let problems = descriptor_problems(&Inconsistent(inner));
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(
        problems
            .iter()
            .any(|p| p.contains("advertises dependency_trace"))
    );
    assert!(
        problems
            .iter()
            .any(|p| p.contains("implements symbol_lookup"))
    );
}

#[test]
fn unsupported_capabilities_are_absent_not_stubbed() {
    let b = SearchOnly::new();
    for cap in Capability::ALL {
        if *cap != Capability::SymbolSearch {
            assert!(!has_accessor(&b, *cap), "{cap}");
            assert!(!b.descriptor().supports(*cap, None));
        }
    }
}

#[test]
fn every_capability_has_an_accessor_mapping() {
    // Guards against adding a Capability variant without wiring has_accessor.
    let names: Vec<&str> = Capability::ALL.iter().map(|c| c.as_str()).collect();
    assert_eq!(names.len(), 10);
    let b = SearchOnly::new();
    for cap in Capability::ALL {
        let _ = has_accessor(&b, *cap);
    }
}

#[test]
fn language_support_and_routing() {
    let fake = SearchOnly::new();
    let mut native_caps = BTreeMap::new();
    native_caps.insert(Capability::SymbolSearch, CapabilityInfo::all_languages());
    let native = BackendDescriptor {
        id: BackendId::new("native").unwrap(),
        display_name: "Native".into(),
        version: "0.1.0".into(),
        capabilities: native_caps,
    };
    let up = BackendHealth::Available;
    let down = BackendHealth::Unavailable("not installed".into());
    let degraded = BackendHealth::Degraded("stale".into());

    let candidates = [(fake.descriptor(), &up), (&native, &up)];
    assert_eq!(
        select_backend(
            &candidates,
            Capability::SymbolSearch,
            Some(Language::TypeScript)
        ),
        Some(0)
    );
    // Fake does not cover Python: fall back to native.
    assert_eq!(
        select_backend(
            &candidates,
            Capability::SymbolSearch,
            Some(Language::Python)
        ),
        Some(1)
    );
    assert_eq!(
        select_backend(&candidates, Capability::DependencyTrace, None),
        None
    );

    let candidates = [(fake.descriptor(), &down), (&native, &degraded)];
    assert_eq!(
        select_backend(
            &candidates,
            Capability::SymbolSearch,
            Some(Language::TypeScript)
        ),
        Some(1),
        "unavailable backends are skipped; degraded ones remain usable"
    );
}

#[test]
fn search_returns_provenance_rich_evidence() {
    let b = SearchOnly::new();
    let search = b.symbol_search().unwrap();
    let q = SymbolQuery {
        text: "UserService".into(),
        kinds: vec![SymbolKind::Class],
        scope: scope(10),
    };
    let page = search.search_symbols(&q, &CancelToken::new()).unwrap();
    let item = &page.items[0];
    assert!(item.problems().is_empty(), "{:?}", item.problems());
    assert_eq!(item.backend.as_str(), "fake");

    let cancelled = CancelToken::new();
    cancelled.cancel();
    assert!(matches!(
        search.search_symbols(&q, &cancelled),
        Err(BackendError::Cancelled)
    ));
    let bad = SymbolQuery {
        scope: scope(0),
        ..q
    };
    assert!(matches!(
        search.search_symbols(&bad, &CancelToken::new()),
        Err(BackendError::InvalidRequest(_))
    ));
}

#[test]
fn evidence_contract_violations() {
    let mut e = evidence();
    e.confidence = Some(1.5);
    e.lines = Some((9, 3));
    e.summary = "x".repeat(MAX_SUMMARY_CHARS + 1);
    e.method = " ".into();
    assert_eq!(e.problems().len(), 4, "{:?}", e.problems());

    let mut e = evidence();
    e.path = None;
    assert_eq!(e.problems(), vec!["line range without a path".to_string()]);

    let mut e = evidence();
    e.confidence = None; // absent confidence is valid: never invent one
    assert!(e.problems().is_empty());
}

#[test]
fn request_bounds() {
    assert!(scope(MAX_PAGE_SIZE).problems().is_empty());
    assert!(!scope(MAX_PAGE_SIZE + 1).problems().is_empty());
    let mut s = scope(5);
    s.path_prefix = Some("../etc".into());
    assert!(!s.problems().is_empty());
    s.path_prefix = Some("/abs".into());
    assert!(!s.problems().is_empty());
    s.path_prefix = Some("src/api".into());
    assert!(s.problems().is_empty());

    let start = NodeRef::File {
        repository_id: repo(),
        path: "src/a.ts".into(),
    };
    let t = TraceRequest {
        start,
        direction: Direction::Incoming,
        depth: MAX_TRACE_DEPTH + 1,
        relationships: vec![],
        limit: 10,
    };
    assert_eq!(t.problems().len(), 1);
}

#[test]
fn wire_format_is_stable() {
    let json = serde_json::to_value(evidence()).unwrap();
    assert_eq!(json["evidence"], "observed");
    assert_eq!(json["freshness"], "fresh");
    assert_eq!(json["source_state"]["kind"], "commit");
    assert_eq!(
        serde_json::to_value(Capability::DependencyTrace).unwrap(),
        "dependency_trace"
    );
    assert_eq!(
        serde_json::to_value(BackendHealth::Degraded("stale".into())).unwrap(),
        serde_json::json!({"state": "degraded", "reason": "stale"})
    );
    let only = LanguageSupport::Only([Language::TypeScript].into_iter().collect());
    assert_eq!(
        serde_json::to_value(&only).unwrap(),
        serde_json::json!({"kind": "only", "languages": ["typescript"]})
    );
    let d = SearchOnly::new().descriptor;
    let back: BackendDescriptor =
        serde_json::from_value(serde_json::to_value(&d).unwrap()).unwrap();
    assert_eq!(back, d);
    let r = RepositoryRef {
        id: repo(),
        root: PathBuf::from("/w/backend"),
    };
    assert_eq!(serde_json::to_value(&r).unwrap()["id"], "backend");
}

#[test]
fn symbol_refs_round_trip() {
    let r = symbol_ref(&repo(), "src/users/service.ts", "UserService.list");
    assert_eq!(r, "backend:src/users/service.ts#UserService.list");
    assert_eq!(
        parse_symbol_ref(&r),
        Some(("backend", "src/users/service.ts", "UserService.list"))
    );
    assert_eq!(file_ref(&repo(), "a.ts"), "backend:a.ts");
    assert_eq!(parse_symbol_ref("backend:a.ts"), None);
    assert_eq!(parse_symbol_ref("backend:#X"), None);
}

#[test]
fn node_labels_are_short_references() {
    let repository_id = RepositoryId::new("api").unwrap();
    let file = NodeRef::File {
        repository_id: repository_id.clone(),
        path: "src/a.ts".into(),
    };
    assert_eq!(file.label(), "api:src/a.ts");
    let symbol = |path: Option<&str>| NodeRef::Symbol {
        repository_id: repository_id.clone(),
        qualified_name: "A.run".into(),
        path: path.map(str::to_owned),
    };
    assert_eq!(symbol(Some("src/a.ts")).label(), "api:src/a.ts#A.run");
    assert_eq!(symbol(None).label(), "api#A.run");
    let external = NodeRef::External {
        backend: BackendId::new("cbm").unwrap(),
        native_ref: "node-7".into(),
    };
    assert_eq!(external.label(), "node-7");
}
