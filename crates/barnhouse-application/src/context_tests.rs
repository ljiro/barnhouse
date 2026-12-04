use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use barnhouse_context::render_markdown;
use barnhouse_database::SqliteStoreProvider;
use barnhouse_domain::context::{ContextRequest, FeedbackRating, ItemKind};
use barnhouse_domain::memory::*;
use barnhouse_repositories::GitCli;
use barnhouse_shared::CancelToken;
use barnhouse_workspace::WorkspaceLayout;

use super::*;
use crate::ErrorKind;
use crate::index::{IndexRequest, IndexService, LocalIndexService};
use crate::memory::{LocalMemoryService, MemoryService, parse_source};
use crate::repository::{LocalRepositoryService, RegisterRepository, RepositoryService};
use crate::workspace::{InitializeWorkspace, LocalWorkspaceService, WorkspaceService};

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=T", "-c", "user.email=t@example.invalid"])
        .args([
            "-c",
            "init.defaultBranch=main",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .status()
        .unwrap()
        .success();
    assert!(ok, "git {args:?}");
}

struct Fx {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    layout: WorkspaceLayout,
}

const REPOS: &[(&str, &[(&str, &str)])] = &[
    (
        "backend",
        &[
            (
                "src/users/repository.ts",
                "export class UserRepository {\n  findPage(offset: number, limit: number) { return []; }\n}\n",
            ),
            (
                "src/users/service.ts",
                "import { UserRepository } from './repository';\nexport class UserService {\n  constructor(private repo: UserRepository) {}\n  listUsers() {\n    return this.repo.findPage(0, 1000);\n  }\n}\n",
            ),
            (
                "src/server.ts",
                "import { UserService } from './users/service';\napp.get('/api/users', (req, res) => res.json({}));\n",
            ),
            (
                "src/billing.ts",
                "export function chargeInvoice(id: string) { return id; }\n",
            ),
        ],
    ),
    (
        "frontend",
        &[(
            "src/api/users.ts",
            "export async function fetchUsers(page: number) { return fetch(`/api/users?page=${page}`); }\n",
        )],
    ),
    (
        "auth-service",
        &[(
            "src/tokens.ts",
            "export function issueToken(user: string) { return user; }\n",
        )],
    ),
];

fn fixture() -> Fx {
    fixture_with(REPOS)
}

fn fixture_with(repos: &[(&str, &[(&str, &str)])]) -> Fx {
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap().join("ws");
    fs::create_dir_all(&root).unwrap();
    LocalWorkspaceService::new(SqliteStoreProvider)
        .initialize(InitializeWorkspace {
            root: root.clone(),
            id: Some("ws".into()),
            name: None,
        })
        .unwrap();
    let layout = WorkspaceLayout::open_existing(&root).unwrap();
    for (name, files) in repos {
        let dir = root.join(name);
        for (path, content) in *files {
            let p = dir.join(path);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, content).unwrap();
        }
        git(&dir, &["init", "-q"]);
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-q", "-m", "init"]);
        LocalRepositoryService::new(SqliteStoreProvider, GitCli::new())
            .register(
                &layout,
                RegisterRepository {
                    path: dir,
                    ..Default::default()
                },
            )
            .unwrap();
    }
    LocalIndexService::new(SqliteStoreProvider, GitCli::new())
        .index(
            &layout,
            &IndexRequest::default(),
            &CancelToken::new(),
            &|_, _| {},
        )
        .unwrap();
    Fx {
        _tmp: tmp,
        root,
        layout,
    }
}

fn remember(
    f: &Fx,
    memory_type: MemoryType,
    title: &str,
    content: &str,
    sources: &[&str],
    scope: MemoryScope,
) -> MemoryRecord {
    let svc = LocalMemoryService::new(SqliteStoreProvider);
    let human = Actor::human("lead");
    let m = svc
        .propose(
            &f.layout,
            &human,
            MemoryDraft {
                scope,
                memory_type,
                category: if sources.is_empty() {
                    MemoryCategory::Learned
                } else {
                    MemoryCategory::Observed
                },
                title: title.into(),
                content: content.into(),
                confidence: None,
                sources: sources.iter().map(|s| parse_source(s).unwrap()).collect(),
                supersedes: None,
            },
        )
        .unwrap()
        .memory;
    svc.decide(
        &f.layout,
        &human,
        &m.id.to_string(),
        DecisionKind::Approve,
        None,
    )
    .unwrap()
}

fn svc() -> LocalContextService<SqliteStoreProvider, GitCli> {
    LocalContextService::new(SqliteStoreProvider, GitCli::new())
}

fn compile(f: &Fx, req: ContextRequest) -> AppResult<ContextPacket> {
    svc().compile(&f.layout, req, &CancelToken::new())
}

fn keys(p: &ContextPacket) -> Vec<&str> {
    p.items.iter().map(|i| i.key.as_str()).collect()
}

const TASK: &str = "Add pagination to listUsers in UserService";

#[test]
fn compiles_a_bounded_source_backed_packet() {
    let f = fixture();
    remember(
        &f,
        MemoryType::TechnicalConstraint,
        "User lists must be paginated",
        "Any endpoint returning users must paginate with a maximum page size of 100.",
        &["backend:src/users/repository.ts#UserRepository.findPage"],
        MemoryScope::Workspace,
    );
    remember(
        &f,
        MemoryType::KnownBug,
        "Billing retries",
        "Invoice charging retries forever.",
        &[],
        MemoryScope::Workspace,
    );

    let p = compile(&f, ContextRequest::new(TASK)).unwrap();
    let k = keys(&p);
    assert!(
        k.iter().any(|k| k.contains("#UserService.listUsers")),
        "{k:?}"
    );
    assert!(k.iter().any(|k| k.starts_with("memory:")), "{k:?}");
    assert!(
        !k.iter().any(|k| k.contains("billing")),
        "unrelated code is not included: {k:?}"
    );
    assert!(p.estimated_tokens <= p.token_budget);
    assert_eq!(p.token_budget, 8_000);
    assert_eq!(p.backends, vec!["native"]);
    assert!(
        p.terms.contains(&"pagination".to_owned()) && p.terms.contains(&"listusers".to_owned())
    );

    // The pagination constraint is mandatory and appears first.
    let first = &p.items[0];
    assert_eq!(first.kind, ItemKind::Memory);
    assert!(first.mandatory);
    // Symbols carry live snippets and provenance; reasons explain selection.
    let list = p
        .items
        .iter()
        .find(|i| i.key.ends_with("#UserService.listUsers"))
        .unwrap();
    assert!(
        list.snippet
            .as_deref()
            .unwrap()
            .contains("findPage(0, 1000)")
    );
    let ev = list.evidence.as_ref().unwrap();
    assert_eq!(ev.repository_id.as_str(), "backend");
    assert!(ev.problems().is_empty());
    assert!(list.reasons.iter().any(|r| r.starts_with("symbol search:")));
    // Dependency expansion reaches the repository through imports.
    assert!(
        p.items.iter().any(|i| i
            .reasons
            .iter()
            .any(|r| r.starts_with("imported by") || r.starts_with("imports"))),
        "{:#?}",
        p.items
            .iter()
            .map(|i| (&i.key, &i.reasons))
            .collect::<Vec<_>>()
    );
    for item in &p.items {
        assert!(item.score.total > 0.0 && item.estimated_tokens > 8);
    }

    // Persisted without source text; explanation reproduces scores and reasons.
    let ex = svc().explain(&f.layout, &p.id.to_string()).unwrap();
    assert!(ex.packet.items.iter().all(|i| i.snippet.is_none()));
    assert_eq!(ex.packet.items.len(), p.items.len());
    assert_eq!(ex.packet.items[0].score, p.items[0].score);

    let md = render_markdown(&p);
    assert!(
        md.contains("## Engineering memory")
            && md.contains("## Code")
            && md.contains("findPage(0, 1000)"),
        "{md}"
    );
}

#[test]
fn compilation_is_deterministic() {
    let f = fixture();
    let a = compile(&f, ContextRequest::new(TASK)).unwrap();
    let b = compile(&f, ContextRequest::new(TASK)).unwrap();
    assert_ne!(a.id, b.id);
    assert_eq!(keys(&a), keys(&b));
    let scores = |p: &ContextPacket| p.items.iter().map(|i| i.score.total).collect::<Vec<_>>();
    assert_eq!(scores(&a), scores(&b));
    // Only the footer (packet id, token count) differs, so everything above
    // it can be served from a prompt cache.
    let body = |p: &ContextPacket| {
        let md = render_markdown(p);
        md[..md.rfind("\nPacket `").unwrap()].to_owned()
    };
    assert_eq!(body(&a), body(&b));
    assert!(!body(&a).contains(&a.id.to_string()[28..]));
}

/// Code cut for space is kept as signature lines, ranked with the rest; with
/// room to spare nothing is outlined.
#[test]
fn items_that_do_not_fit_are_kept_as_signatures() {
    let f = fixture();
    let mut req = ContextRequest::new(TASK);
    req.token_budget = Some(300);
    let small = compile(&f, req).unwrap();
    let outlined: Vec<&ContextItem> = small.items.iter().filter(|i| i.outline).collect();
    assert!(!outlined.is_empty(), "{:?}", keys(&small));
    assert!(outlined.iter().all(|i| i.snippet.is_none()));
    assert!(small.items.iter().any(|i| !i.outline), "full items remain");
    let md = render_markdown(&small);
    assert!(md.contains("## Also relevant (signature only"), "{md}");
    assert!(small.estimated_tokens <= 300, "{md}");
    let totals: Vec<f64> = small.items.iter().map(|i| i.score.total).collect();
    assert!(
        small.items.iter().any(|i| i.mandatory) || totals.windows(2).all(|w| w[0] >= w[1]),
        "ranked by score: {totals:?}"
    );

    let mut req = ContextRequest::new(TASK);
    req.token_budget = Some(8_000);
    let large = compile(&f, req).unwrap();
    assert!(large.items.iter().all(|i| !i.outline), "{:?}", keys(&large));
}

/// The estimate covers the Markdown the agent reads, not just item text, and
/// the packet stays within its budget.
#[test]
fn rendered_packets_fit_their_budget() {
    let f = fixture();
    for budget in [MIN_TOKEN_BUDGET, 300, 500, 1_000, 2_000] {
        let mut req = ContextRequest::new(TASK);
        req.token_budget = Some(budget);
        let p = compile(&f, req).unwrap();
        let rendered = barnhouse_context::estimate_text(&render_markdown(&p));
        assert_eq!(p.estimated_tokens, rendered, "budget {budget}");
        assert!(
            rendered <= budget,
            "budget {budget}: rendered ~{rendered} tokens\n{}",
            render_markdown(&p)
        );
        assert!(!p.items.is_empty(), "budget {budget}: nothing fits");
    }
}

#[test]
fn budget_is_enforced_with_exclusions_and_mandatory_items() {
    let f = fixture();
    remember(
        &f,
        MemoryType::ArchitectureDecision,
        "Pagination uses offset and limit",
        &"All list endpoints use offset/limit pagination. ".repeat(40),
        &[],
        MemoryScope::Workspace,
    );
    let mut req = ContextRequest::new(TASK);
    req.token_budget = Some(MIN_TOKEN_BUDGET);
    let p = compile(&f, req).unwrap();
    assert_eq!(p.items.len(), 1, "{:?}", keys(&p));
    assert!(p.items[0].mandatory);
    assert!(p.estimated_tokens > p.token_budget);
    assert!(p.warnings.iter().any(|w| w.contains("mandatory items")));
    assert!(p.excluded_total > 0);
    assert!(p.excluded.iter().all(|e| e.reason == "budget"
        || e.reason.starts_with("duplicate")
        || e.reason.starts_with("below")));
}

#[test]
fn include_flags_and_seeds() {
    let f = fixture();
    remember(
        &f,
        MemoryType::RepositoryConvention,
        "Users module layout",
        "Users code lives under src/users.",
        &[],
        MemoryScope::Workspace,
    );
    let mut req = ContextRequest::new(TASK);
    req.include_memories = false;
    assert!(
        compile(&f, req)
            .unwrap()
            .items
            .iter()
            .all(|i| i.kind != ItemKind::Memory)
    );
    let mut req = ContextRequest::new(TASK);
    req.include_code = false;
    let p = compile(&f, req).unwrap();
    assert!(!p.items.is_empty() && p.items.iter().all(|i| i.kind == ItemKind::Memory));

    let mut req = ContextRequest::new("tokens");
    req.seeds = vec!["auth-service:src/tokens.ts#issueToken".into()];
    let p = compile(&f, req).unwrap();
    let seed = p
        .items
        .iter()
        .find(|i| i.key.ends_with("#issueToken"))
        .unwrap();
    assert!(seed.mandatory && seed.reasons.iter().any(|r| r.starts_with("seed:")));

    let mut req = ContextRequest::new("x");
    req.seeds = vec!["backend#Nope".into()];
    assert_eq!(compile(&f, req).unwrap_err().kind(), ErrorKind::NotFound);
}

#[test]
fn memory_scoping_and_staleness() {
    let f = fixture();
    remember(
        &f,
        MemoryType::TaskOutcome,
        "Halfway through pagination",
        "Repository side done; service pending.",
        &[],
        MemoryScope::Task {
            task: "TASK-7".into(),
        },
    );
    remember(
        &f,
        MemoryType::ImplementationLearning,
        "Frontend pages",
        "fetchUsers sends a page query.",
        &[],
        MemoryScope::Repository {
            repository_id: "frontend".parse_repo(),
        },
    );
    let c = remember(
        &f,
        MemoryType::TechnicalConstraint,
        "listUsers returns everything",
        "listUsers loads 1000 users at once.",
        &["backend:src/users/service.ts"],
        MemoryScope::Workspace,
    );

    let mut req = ContextRequest::new(TASK);
    req.task_ref = Some("TASK-7".into());
    req.repositories = vec!["backend".parse_repo()];
    let p = compile(&f, req).unwrap();
    let titles: Vec<&str> = p
        .items
        .iter()
        .filter_map(|i| i.memory.as_ref().map(|m| m.title.as_str()))
        .collect();
    assert!(
        titles.contains(&"Halfway through pagination"),
        "task memory included: {titles:?}"
    );
    assert!(
        !titles.contains(&"Frontend pages"),
        "other repositories' memories are out of scope: {titles:?}"
    );

    // The cited file changes: the constraint becomes stale, is warned about, and stops being mandatory.
    fs::write(
        f.root.join("backend/src/users/service.ts"),
        "export class UserService { listUsers() { return []; } }\n",
    )
    .unwrap();
    LocalIndexService::new(SqliteStoreProvider, GitCli::new())
        .index(
            &f.layout,
            &IndexRequest::default(),
            &CancelToken::new(),
            &|_, _| {},
        )
        .unwrap();
    LocalMemoryService::new(SqliteStoreProvider)
        .verify(&f.layout)
        .unwrap();
    let p = compile(&f, ContextRequest::new(TASK)).unwrap();
    assert!(
        p.warnings.iter().any(|w| w.contains("is stale")),
        "{:?}",
        p.warnings
    );
    let stale = p.items.iter().find(|i| {
        i.memory
            .as_ref()
            .is_some_and(|m| m.lineage_id == c.lineage_id)
    });
    assert!(stale.is_none_or(|i| !i.mandatory));
}

trait ParseRepo {
    fn parse_repo(&self) -> RepositoryId;
}
impl ParseRepo for str {
    fn parse_repo(&self) -> RepositoryId {
        RepositoryId::new(self).unwrap()
    }
}

#[test]
fn expand_and_feedback() {
    let f = fixture();
    let mut req = ContextRequest::new(TASK);
    req.token_budget = Some(300);
    let small = compile(&f, req).unwrap();
    let id = small.id.to_string();
    let short = &id[id.len() - 8..];
    let expanded = svc()
        .expand(&f.layout, short, None, &CancelToken::new())
        .unwrap();
    assert_eq!(expanded.packet.parent_id, Some(small.id));
    assert_eq!(expanded.packet.token_budget, 600);
    let before: BTreeSet<&str> = keys(&small).into_iter().collect();
    let after: BTreeSet<&str> = keys(&expanded.packet).into_iter().collect();
    assert!(before.is_subset(&after) || expanded.packet.items.len() >= small.items.len());
    assert_eq!(expanded.added.len(), after.difference(&before).count());

    let item = small.items[0].key.clone();
    let human = Actor::human("lead");
    svc()
        .feedback(
            &f.layout,
            short,
            &item,
            FeedbackRating::Useful,
            Some("on point".into()),
            &human,
        )
        .unwrap();
    svc()
        .feedback(
            &f.layout,
            short,
            "file:frontend:src/api/users.ts",
            FeedbackRating::Missing,
            None,
            &human,
        )
        .unwrap();
    let err = svc()
        .feedback(
            &f.layout,
            short,
            "file:nope",
            FeedbackRating::Irrelevant,
            None,
            &human,
        )
        .unwrap_err();
    assert_eq!(err.kind(), ErrorKind::InvalidInput);
    let ex = svc().explain(&f.layout, short).unwrap();
    assert_eq!(ex.feedback.len(), 2);
}

#[test]
fn invalid_requests() {
    let f = fixture();
    let mut req = ContextRequest::new(TASK);
    req.token_budget = Some(50);
    assert_eq!(
        compile(&f, req).unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
    let mut req = ContextRequest::new(TASK);
    req.token_budget = Some(1_000_000);
    assert_eq!(
        compile(&f, req).unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
    let mut req = ContextRequest::new(TASK);
    req.repositories = vec!["ghost".parse_repo()];
    assert_eq!(
        compile(&f, req).unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
    assert_eq!(
        compile(&f, ContextRequest::new(" ")).unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
    assert_eq!(
        svc().explain(&f.layout, "abcdef12").unwrap_err().kind(),
        ErrorKind::NotFound
    );
    let p = compile(&f, ContextRequest::new("the and of")).unwrap();
    assert!(p.warnings.iter().any(|w| w.contains("no searchable terms")));
}

#[test]
fn evaluation_compares_against_the_grep_baseline() {
    use crate::eval::{EvalCase, EvalDataset, run_eval};
    let f = fixture();
    let ds = EvalDataset {
        version: 1,
        cases: vec![
            EvalCase {
                id: "paginate-users".into(),
                task: TASK.into(),
                repositories: vec![],
                relevant: vec![
                    "backend:src/users/service.ts".into(),
                    "backend:src/users/repository.ts".into(),
                ],
            },
            EvalCase {
                id: "tokens".into(),
                task: "Where are tokens issued?".into(),
                repositories: vec!["auth-service".into()],
                relevant: vec!["auth-service:src/tokens.ts".into()],
            },
        ],
    };
    let events = || {
        LocalWorkspaceService::new(SqliteStoreProvider)
            .overview(&f.layout)
            .unwrap()
            .event_count
    };
    let before = events();
    let report = run_eval(
        &SqliteStoreProvider,
        &GitCli::new(),
        &f.layout,
        &ds,
        None,
        None,
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(
        events(),
        before,
        "evaluation compiles packets without storing them"
    );
    assert_eq!(report.cases.len(), 2);
    for c in &report.cases {
        for r in [&c.barnhouse, &c.baseline] {
            for m in [
                r.precision_at_5,
                r.recall_at_10,
                r.reciprocal_rank,
                r.duplicate_rate,
            ] {
                assert!((0.0..=1.0).contains(&m), "{m}");
            }
            assert!(r.ranked.len() <= 10);
        }
    }
    let users = &report.cases[0].barnhouse;
    assert!(
        users
            .ranked
            .iter()
            .any(|r| r == "backend:src/users/service.ts"),
        "{:?}",
        users.ranked
    );
    assert_eq!(
        report.cases[1].barnhouse.reciprocal_rank, 1.0,
        "{:?}",
        report.cases[1].barnhouse.ranked
    );
    assert!(report.method.contains("grep-style"));
    assert_eq!(report.backend_order, vec!["native"]);
    assert_eq!(report.backends_used, vec!["native"]);

    let bad = EvalDataset {
        version: 1,
        cases: vec![EvalCase {
            id: "x".into(),
            task: "y".into(),
            repositories: vec![],
            relevant: vec!["ghost:a.ts".into()],
        }],
    };
    let err = run_eval(
        &SqliteStoreProvider,
        &GitCli::new(),
        &f.layout,
        &bad,
        None,
        None,
        &CancelToken::new(),
    )
    .unwrap_err();
    assert_eq!(err.kind(), ErrorKind::InvalidInput);
}

#[test]
fn dataset_validation() {
    use crate::eval::load_dataset;
    let tmp = tempfile::tempdir().unwrap();
    let write = |name: &str, body: &str| {
        let p = tmp.path().join(name);
        fs::write(&p, body).unwrap();
        p
    };
    let ok = write(
        "ok.json",
        r#"{"version":1,"cases":[{"id":"a","task":"t","relevant":["r:a.ts"]}]}"#,
    );
    assert_eq!(load_dataset(&ok).unwrap().cases.len(), 1);
    for (name, body) in [
        (
            "v2.json",
            r#"{"version":2,"cases":[{"id":"a","task":"t","relevant":["r:a"]}]}"#,
        ),
        (
            "dup.json",
            r#"{"version":1,"cases":[{"id":"a","task":"t","relevant":["r:a"]},{"id":"a","task":"t","relevant":["r:a"]}]}"#,
        ),
        ("empty.json", r#"{"version":1,"cases":[]}"#),
        (
            "norel.json",
            r#"{"version":1,"cases":[{"id":"a","task":"t","relevant":[]}]}"#,
        ),
        (
            "unknown.json",
            r#"{"version":1,"cases":[{"id":"a","task":"t","relevant":["r:a"],"extra":1}]}"#,
        ),
    ] {
        assert_eq!(
            load_dataset(&write(name, body)).unwrap_err().kind(),
            ErrorKind::InvalidInput,
            "{name}"
        );
    }
}

#[test]
fn content_terms_affinity_and_tests_shape_ranking() {
    const CONTENT: &[(&str, &[(&str, &str)])] = &[
        (
            "parser",
            &[
                (
                    "src/core/cache.ts",
                    "// Unwind the memoizer stack when a cyclic parse throws.\nexport function run(node: unknown) { return node; }\n",
                ),
                (
                    "src/core/cache.test.ts",
                    "// memoizer stack cyclic parse tests\nexport const t = 1;\n",
                ),
                (
                    "src/util/strings.ts",
                    "export function trim(s: string) { return s; }\n",
                ),
            ],
        ),
        (
            "web",
            &[("src/stack.ts", "export function stack() { return 1; }\n")],
        ),
    ];
    let f = fixture_with(CONTENT);
    let p = compile(
        &f,
        ContextRequest::new("unwind the memoizer when a cyclic parse throws"),
    )
    .unwrap();
    let k = keys(&p);
    // Words that appear only in a comment still find the file, first.
    let first_file = k.iter().find(|k| k.starts_with("file:")).copied();
    assert_eq!(first_file, Some("file:parser:src/core/cache.ts"), "{k:?}");
    let cache = p
        .items
        .iter()
        .find(|i| i.key == "file:parser:src/core/cache.ts")
        .unwrap();
    assert!(
        cache
            .reasons
            .iter()
            .any(|r| r == "content matches the task"),
        "{:?}",
        cache.reasons
    );
    assert!(
        cache.matched_terms.contains(&"memoizer".to_owned()),
        "{:?}",
        cache.matched_terms
    );
    // The test file is found too, but ranked lower and explained.
    let pos = |key: &str| k.iter().position(|x| *x == key);
    let test_pos = pos("file:parser:src/core/cache.test.ts").expect("test file in packet");
    assert!(test_pos > pos("file:parser:src/core/cache.ts").unwrap());
    let t = p
        .items
        .iter()
        .find(|i| i.key == "file:parser:src/core/cache.test.ts")
        .unwrap();
    assert!(
        t.reasons.iter().any(|r| r.starts_with("test file")),
        "{:?}",
        t.reasons
    );
    // A task about tests does not down-weight them.
    let p = compile(&f, ContextRequest::new("memoizer cyclic parse tests")).unwrap();
    assert!(
        p.items
            .iter()
            .all(|i| i.reasons.iter().all(|r| !r.starts_with("test file")))
    );
    // The other repository matches fewer terms and says so.
    let p = compile(&f, ContextRequest::new("unwind the memoizer stack")).unwrap();
    let web = p
        .items
        .iter()
        .find(|i| i.key.contains(":web:"))
        .expect("web item in packet");
    assert!(
        web.reasons
            .iter()
            .any(|r| r.starts_with("repository matches fewer task terms")),
        "{:?}",
        web.reasons
    );
}

/// An index updated step by step (a committed edit, an untracked file, then
/// a checkout of the older commit, so earlier file versions become current
/// again) gives the same packets as a fresh index of the same files: same
/// items, scores and sizes, with content search contributing (migration
/// 0014). This fixture is too small for stale full-text statistics to flip
/// a ranking; exact scores are compared in
/// `search_store::tests::incremental_and_fresh_indexes_search_identically`.
#[test]
fn incremental_and_fresh_indexes_compile_the_same_packets() {
    let f = fixture();
    let backend = f.root.join("backend");
    let index = |layout: &WorkspaceLayout| {
        LocalIndexService::new(SqliteStoreProvider, GitCli::new())
            .index(
                layout,
                &IndexRequest::default(),
                &CancelToken::new(),
                &|_, _| {},
            )
            .unwrap();
    };
    fs::write(
        backend.join("src/users/service.ts"),
        "import { UserRepository } from './repository';\nexport class UserService {\n  constructor(private repo: UserRepository) {}\n  listUsers() {\n    return this.repo.findPage(0, 1000);\n  }\n  countUsers() { return 0; }\n}\n",
    )
    .unwrap();
    git(&backend, &["commit", "-q", "-am", "count users"]);
    index(&f.layout);
    fs::write(
        backend.join("src/users/pagination.ts"),
        "export function pageOfUsers(page: number) { return page * 20; }\n",
    )
    .unwrap();
    index(&f.layout);
    git(&backend, &["checkout", "-q", "HEAD~1"]);
    index(&f.layout);

    // A fresh workspace over the same working trees.
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap().join("fresh");
    fs::create_dir_all(&root).unwrap();
    LocalWorkspaceService::new(SqliteStoreProvider)
        .initialize(InitializeWorkspace {
            root: root.clone(),
            id: Some("fresh".into()),
            name: None,
        })
        .unwrap();
    let fresh = WorkspaceLayout::open_existing(&root).unwrap();
    for (name, _) in REPOS {
        LocalRepositoryService::new(SqliteStoreProvider, GitCli::new())
            .register(
                &fresh,
                RegisterRepository {
                    path: f.root.join(name),
                    ..Default::default()
                },
            )
            .unwrap();
    }
    index(&fresh);

    let summary = |layout: &WorkspaceLayout, task: &str, budget: u32| {
        let mut req = ContextRequest::new(task);
        req.token_budget = Some(budget);
        let p = svc()
            .compile_unstored(layout, req, &CancelToken::new())
            .unwrap();
        let items: Vec<(String, String, bool)> = p
            .items
            .iter()
            .map(|i| (i.key.clone(), format!("{:.12}", i.score.total), i.outline))
            .collect();
        (items, p.estimated_tokens)
    };
    // Content search reaches the files that became current again.
    for layout in [&f.layout, &fresh] {
        let mut req = ContextRequest::new("paginate users page");
        req.token_budget = Some(8_000);
        let p = svc()
            .compile_unstored(layout, req, &CancelToken::new())
            .unwrap();
        assert!(
            p.items
                .iter()
                .any(|i| i.reasons.iter().any(|r| r == "content matches the task")),
            "{:?}",
            p.items
                .iter()
                .map(|i| (&i.key, &i.reasons))
                .collect::<Vec<_>>()
        );
    }
    for task in [TASK, "paginate users page", "charge invoice billing"] {
        for budget in [300, 2_000, 8_000] {
            assert_eq!(
                summary(&f.layout, task, budget),
                summary(&fresh, task, budget),
                "{task} at {budget}"
            );
        }
    }
}
