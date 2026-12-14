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
    req.token_budget = Some(320);
    let small = compile(&f, req).unwrap();
    let outlined: Vec<&ContextItem> = small.items.iter().filter(|i| i.outline).collect();
    assert!(!outlined.is_empty(), "{:?}", keys(&small));
    assert!(outlined.iter().all(|i| i.snippet.is_none()));
    assert!(small.items.iter().any(|i| !i.outline), "full items remain");
    let md = render_markdown(&small);
    // Under their file's heading, or in "Also relevant" when it has none.
    assert!(md.contains("(signature only"), "{md}");
    assert!(small.estimated_tokens <= 320, "{md}");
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

/// The "Not included" heading names the tool; keys of what did not fit are
/// shown without their `symbol:`/`file:` prefix.
#[test]
fn not_included_heading_names_the_tool() {
    let f = fixture();
    let mut req = ContextRequest::new(TASK);
    req.token_budget = Some(320);
    let p = compile(&f, req).unwrap();
    assert!(p.excluded_total > 0);
    let md = render_markdown(&p);
    assert!(
        md.contains(&format!(
            "## Not included ({}) — barnhouse_context_explain lists them",
            p.excluded_total
        )),
        "{md}"
    );
    assert!(!md.contains("lists all of them"), "{md}");
    for line in md.lines().filter(|l| l.starts_with("- over budget:")) {
        assert!(
            !line.contains("symbol:") && !line.contains("file:"),
            "{line}"
        );
    }
}

/// One repository is named once and paths lose its prefix; several keep it.
/// A repository's staleness is said once, in the warning, not on every item.
#[test]
fn one_repository_is_named_once_and_freshness_once() {
    let f = fixture();
    let all = render_markdown(&compile(&f, ContextRequest::new(TASK)).unwrap());
    assert!(all.contains("### backend:src/"), "{all}");

    let mut req = ContextRequest::new(TASK);
    req.repositories = vec!["backend".parse_repo()];
    let md = render_markdown(&compile(&f, req.clone()).unwrap());
    assert!(md.contains("\nRepository: backend\n"), "{md}");
    assert!(md.contains("### src/users/"), "{md}");
    // Reasons keep their own prefixed paths; headings and rows do not.
    assert!(!md.contains("### backend:"), "{md}");

    // Without a refresh before the query, an edit makes the items stale.
    let path = f.layout.config_path();
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains("auto_refresh = true"), "{text}");
    fs::write(
        &path,
        text.replace("auto_refresh = true", "auto_refresh = false"),
    )
    .unwrap();
    fs::write(
        f.root.join("backend/src/users/service.ts"),
        "export class UserService { listUsers() { return []; } }\n",
    )
    .unwrap();
    let p = compile(&f, req).unwrap();
    let md = render_markdown(&p);
    let warned = p
        .warnings
        .iter()
        .any(|w| w.contains("`backend` (dirty)") || w.contains("`backend` (stale)"));
    assert!(warned, "{:?}\n{md}", p.warnings);
    let body = md.split("\n## Warnings").next().unwrap();
    assert!(!body.contains("(dirty") && !body.contains("(stale"), "{md}");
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

#[test]
fn package_memories_need_code_from_their_package() {
    let f = fixture();
    let path = f.layout.config_path();
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, format!("{text}\n[context]\nearly_stop = false\n")).unwrap();
    for (title, path) in [
        ("Pagination in users", "src/users"),
        ("Pagination in billing", "src/billing"),
    ] {
        remember(
            &f,
            MemoryType::PackageConvention,
            title,
            "Pagination uses page numbers here.",
            &[],
            MemoryScope::Package {
                repository_id: "backend".parse_repo(),
                path: path.into(),
            },
        );
    }
    let titles = |req: ContextRequest| -> Vec<String> {
        compile(&f, req)
            .unwrap()
            .items
            .iter()
            .filter_map(|i| i.memory.as_ref().map(|m| m.title.clone()))
            .collect()
    };
    assert_eq!(titles(ContextRequest::new(TASK)), ["Pagination in users"]);
    let mut req = ContextRequest::new(TASK);
    req.include_code = false;
    assert_eq!(titles(req).len(), 2);
}

#[test]
fn memory_index_lists_non_binding_memories_in_one_line() {
    let f = fixture();
    remember(
        &f,
        MemoryType::KnownBug,
        "Pagination drops the last user",
        "listUsers pagination is off by one on the final page.",
        &[],
        MemoryScope::Workspace,
    );
    let full = compile(&f, ContextRequest::new(TASK)).unwrap();
    assert!(barnhouse_context::render_markdown(&full).contains("off by one"));
    let path = f.layout.config_path();
    let text = fs::read_to_string(&path).unwrap();
    fs::write(
        &path,
        format!("{text}\n[context]\nmemory_index = true\nearly_stop = false\n"),
    )
    .unwrap();
    let md = barnhouse_context::render_markdown(&compile(&f, ContextRequest::new(TASK)).unwrap());
    assert!(!md.contains("off by one"), "{md}");
    assert!(
        md.contains("- Pagination drops the last user (known_bug"),
        "{md}"
    );
}

#[test]
fn memory_index_breaks_score_ties_by_delivery_count() {
    use barnhouse_domain::agent::{AgentSession, ClientInfo, SessionStatus};
    use barnhouse_domain::ports::{AgentStore, OpenMode, StoreProvider};
    let f = fixture();
    let remember_bug = |title: &str| {
        remember(
            &f,
            MemoryType::KnownBug,
            title,
            "listUsers pagination is off by one on the final page.",
            &[],
            MemoryScope::Workspace,
        )
    };
    let (a, b) = (
        remember_bug("Pagination bug A"),
        remember_bug("Pagination bug B"),
    );
    // The key order is the default tie-break: `first` is listed first.
    let (first, second) = if a.lineage_id < b.lineage_id {
        (a, b)
    } else {
        (b, a)
    };
    let path = f.layout.config_path();
    let text = fs::read_to_string(&path).unwrap();
    fs::write(
        &path,
        format!("{text}\n[context]\nmemory_index = true\nearly_stop = false\n"),
    )
    .unwrap();
    let order = || -> Vec<String> {
        compile(&f, ContextRequest::new(TASK))
            .unwrap()
            .items
            .iter()
            .filter(|i| i.key.starts_with("memory:"))
            .map(|i| i.key.clone())
            .collect()
    };
    let by_key = vec![
        format!("memory:{}", first.lineage_id),
        format!("memory:{}", second.lineage_id),
    ];
    assert_eq!(order(), by_key, "no deliveries: key order");

    let cfg = barnhouse_config::load(&path).unwrap();
    let store = SqliteStoreProvider
        .open(&f.layout.database_path(&cfg), OpenMode::ExistingOnly)
        .unwrap();
    let now = Timestamp::now();
    let session = AgentSession {
        id: Uid::new(),
        workspace_id: WorkspaceId::new("ws").unwrap(),
        client: ClientInfo {
            kind: "test".into(),
            version: None,
        },
        external_id: "s".into(),
        task_id: None,
        status: SessionStatus::Active,
        start_source: None,
        end_reason: None,
        started_at: now,
        last_seen_at: now,
        ended_at: None,
    };
    store.save_session(&session, None).unwrap();
    store
        .record_delivered(
            &session.id,
            "",
            &[(format!("memory:{}", second.lineage_id), "f".into())],
            now,
        )
        .unwrap();
    let delivered_first = vec![by_key[1].clone(), by_key[0].clone()];
    assert_eq!(
        order(),
        delivered_first,
        "the delivered memory leads the tie"
    );
    assert_eq!(order(), delivered_first, "stable across compiles");
    // Off by default: the order is by key again.
    fs::write(&path, format!("{text}\n[context]\nearly_stop = false\n")).unwrap();
    assert_eq!(order(), by_key);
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

// ---- similar past commits (`context.similar_commits`) ----

fn set_similar_commits(f: &Fx, on: bool) {
    let path = f.layout.config_path();
    let text = fs::read_to_string(&path).unwrap();
    let text = match text.find("\n[context]\nsimilar_commits = ") {
        Some(at) => text[..at].to_owned(),
        None => text,
    };
    fs::write(
        &path,
        format!("{text}\n[context]\nsimilar_commits = {on}\nearly_stop = false\n"),
    )
    .unwrap();
}

/// Replace `repo`'s history with `commits` (subject, terms, paths), read at
/// the current snapshot's commit unless `head` is given.
fn seed_history(f: &Fx, repo: &str, head: Option<&str>, commits: &[(&str, &str, &[&str])]) {
    use barnhouse_domain::history::StoredCommit;
    use barnhouse_domain::ports::{HistoryStore, IndexStore};
    let cfg = config::load(&f.layout.config_path()).unwrap();
    let store = SqliteStoreProvider
        .open(&f.layout.database_path(&cfg), OpenMode::ExistingOnly)
        .unwrap();
    let id = repo.parse_repo();
    let current = store
        .current_snapshot(&id)
        .unwrap()
        .and_then(|s| s.commit_sha)
        .unwrap();
    let commits: Vec<StoredCommit> = commits
        .iter()
        .enumerate()
        .map(|(i, (subject, terms, paths))| StoredCommit {
            sha: format!("{:040x}", i + 1),
            committed_at: 1_700_000_000 - i64::try_from(i).unwrap() * 86_400,
            subject: (*subject).to_owned(),
            subject_terms: (*terms).to_owned(),
            body_terms: String::new(),
            paths: paths.iter().map(|p| (*p).to_owned()).collect(),
        })
        .collect();
    store
        .replace_history(&id, head.unwrap_or(&current), &commits, 1)
        .unwrap();
}

const PAGINATION_COMMIT: (&str, &str, &[&str]) = (
    "Paginate invoices like users",
    "paginate invoices users pagination",
    &["src/billing.ts", "src/users/service.ts"],
);

/// The packet as JSON without what differs between any two compiles (id
/// and time).
fn packet_json(p: &ContextPacket) -> serde_json::Value {
    let mut v = serde_json::to_value(p).unwrap();
    let o = v.as_object_mut().unwrap();
    o.remove("id");
    o.remove("created_at");
    v
}

fn history_reasons(i: &ContextItem) -> Vec<&String> {
    i.reasons
        .iter()
        .filter(|r| r.starts_with("changed with similar past commits: "))
        .collect()
}

#[test]
fn similar_commits_bring_in_files_with_a_reason() {
    let f = fixture();
    seed_history(&f, "backend", None, &[PAGINATION_COMMIT]);
    set_similar_commits(&f, true);
    let p = compile(&f, ContextRequest::new(TASK)).unwrap();
    let billing = p
        .items
        .iter()
        .find(|i| i.key == "file:backend:src/billing.ts")
        .unwrap_or_else(|| panic!("history-only file in packet: {:?}", keys(&p)));
    assert_eq!(
        billing.reasons,
        vec!["changed with similar past commits: \"Paginate invoices like users\""]
    );
    assert!(billing.matched_terms.is_empty(), "history adds no terms");
    assert_eq!(billing.score.dependency_proximity, HISTORY_PROXIMITY);
    let ev = billing.evidence.as_ref().unwrap();
    assert!(ev.problems().is_empty(), "{:?}", ev.problems());
    assert_eq!(ev.method, "history");
    assert_eq!(ev.native_ref.as_deref(), Some("backend:src/billing.ts"));
    // Symbols already found in a history file inherit the reason.
    let list = p
        .items
        .iter()
        .find(|i| i.key.ends_with("#UserService.listUsers"))
        .unwrap();
    assert_eq!(history_reasons(list).len(), 1, "{:?}", list.reasons);
    // One reason per file, from its best commit.
    seed_history(
        &f,
        "backend",
        None,
        &[
            PAGINATION_COMMIT,
            (
                "Billing page size",
                "billing pagination",
                &["src/billing.ts"],
            ),
        ],
    );
    let p = compile(&f, ContextRequest::new(TASK)).unwrap();
    let billing = p
        .items
        .iter()
        .find(|i| i.key == "file:backend:src/billing.ts")
        .unwrap();
    assert_eq!(history_reasons(billing).len(), 1, "{:?}", billing.reasons);
}

/// Files are compared by their best item: a file covered by its symbols is
/// represented by them (the packet keeps the strongest features of both).
#[test]
fn files_found_by_search_and_history_rank_above_either_alone() {
    let f = fixture();
    seed_history(&f, "backend", None, &[PAGINATION_COMMIT]);
    set_similar_commits(&f, true);
    let p = compile(&f, ContextRequest::new(TASK)).unwrap();
    // Best (first) item per file, with whether history found the file.
    let mut best: BTreeMap<String, (&ContextItem, bool)> = BTreeMap::new();
    for i in &p.items {
        let Some(ev) = &i.evidence else { continue };
        let file = format!("{}:{}", ev.repository_id, ev.path.as_deref().unwrap());
        let historic = !history_reasons(i).is_empty();
        let entry = best.entry(file).or_insert((i, historic));
        entry.1 |= historic;
    }
    let both = &best["backend:src/users/service.ts"];
    assert!(both.1, "{:?}", both.0.reasons);
    assert!(
        both.0
            .reasons
            .iter()
            .any(|r| r.starts_with("symbol search")),
        "{:?}",
        both.0.reasons
    );
    let singles: Vec<_> = best
        .iter()
        .filter(|(k, _)| *k != "backend:src/users/service.ts")
        .collect();
    assert!(singles.iter().any(|(_, (_, h))| *h), "a history-only file");
    assert!(singles.iter().any(|(_, (_, h))| !*h), "a search-only file");
    for (file, (item, _)) in singles {
        assert!(
            both.0.score.relevance > item.score.relevance && both.0.rank < item.rank,
            "service.ts ({}, #{}) vs {file} ({}, #{})",
            both.0.score.relevance,
            both.0.rank,
            item.score.relevance,
            item.rank
        );
    }
}

/// With the switch off, stored history changes nothing: the packet is the
/// same, byte for byte, as before any history existed — both its JSON and
/// its rendered Markdown above the footer (which carries the packet id).
#[test]
fn similar_commits_off_leaves_packets_unchanged() {
    let f = fixture();
    let before = |f: &Fx| {
        let mut req = ContextRequest::new(TASK);
        req.token_budget = Some(2_000);
        let p = svc()
            .compile_unstored(&f.layout, req, &CancelToken::new())
            .unwrap();
        let md = render_markdown(&p);
        let body = md[..md.rfind("\nPacket `").unwrap()].to_owned();
        (serde_json::to_string(&packet_json(&p)).unwrap(), body)
    };
    let without = before(&f);
    seed_history(&f, "backend", None, &[PAGINATION_COMMIT]);
    set_similar_commits(&f, false);
    let off = before(&f);
    assert_eq!(off.0, without.0, "packet JSON");
    assert_eq!(off.1, without.1, "rendered Markdown");
    // And on, it does change both (the comparisons are not vacuous).
    set_similar_commits(&f, true);
    let on = before(&f);
    assert_ne!(on.0, without.0, "packet JSON");
    assert_ne!(on.1, without.1, "rendered Markdown");
}

#[test]
fn history_read_at_another_commit_adds_nothing() {
    let f = fixture();
    let off = packet_json(&compile(&f, ContextRequest::new(TASK)).unwrap());
    seed_history(
        &f,
        "backend",
        Some("0123456789abcdef0123456789abcdef01234567"),
        &[PAGINATION_COMMIT],
    );
    set_similar_commits(&f, true);
    let p = compile(&f, ContextRequest::new(TASK)).unwrap();
    assert!(
        p.items.iter().all(|i| history_reasons(i).is_empty()),
        "{:?}",
        keys(&p)
    );
    assert_eq!(packet_json(&p), off);
}

#[test]
fn long_commit_subjects_are_cut_in_reasons() {
    let f = fixture();
    let subject = format!("Paginate invoices {}", "and more words ".repeat(10));
    seed_history(
        &f,
        "backend",
        None,
        &[(&subject, "paginate pagination", &["src/billing.ts"])],
    );
    set_similar_commits(&f, true);
    let p = compile(&f, ContextRequest::new(TASK)).unwrap();
    let billing = p
        .items
        .iter()
        .find(|i| i.key == "file:backend:src/billing.ts")
        .unwrap();
    let reason = history_reasons(billing)[0];
    let quoted = reason
        .strip_prefix("changed with similar past commits: \"")
        .and_then(|r| r.strip_suffix('"'))
        .unwrap();
    assert!(quoted.chars().count() <= HISTORY_SUBJECT_CHARS, "{quoted}");
    assert!(
        quoted.starts_with("Paginate invoices and more") && quoted.ends_with('…'),
        "{quoted}"
    );
}

#[test]
fn similar_commit_packets_are_stable_and_explained() {
    let f = fixture();
    seed_history(&f, "backend", None, &[PAGINATION_COMMIT]);
    set_similar_commits(&f, true);
    let a = compile(&f, ContextRequest::new(TASK)).unwrap();
    let b = compile(&f, ContextRequest::new(TASK)).unwrap();
    let body = |p: &ContextPacket| {
        let md = render_markdown(p);
        md[..md.rfind("\nPacket `").unwrap()].to_owned()
    };
    assert_eq!(body(&a), body(&b));
    assert!(body(&a).contains("src/billing.ts"), "{}", body(&a));

    let ex = svc().explain(&f.layout, &a.id.to_string()).unwrap();
    let billing = ex
        .packet
        .items
        .iter()
        .find(|i| i.key == "file:backend:src/billing.ts")
        .unwrap();
    assert_eq!(
        history_reasons(billing),
        vec!["changed with similar past commits: \"Paginate invoices like users\""]
    );
}

#[test]
fn history_reasons_quote_subjects_on_one_line() {
    assert_eq!(
        history_reason("  Say \"hi\"\n\r\nto C:\\temp\u{2028}now "),
        r#"changed with similar past commits: "Say \"hi\" to C:\\temp now""#
    );
}

#[test]
fn the_history_gate_leaves_generic_tasks_to_search() {
    let f = fixture();
    seed_history(
        &f,
        "backend",
        None,
        &[("Bump deps", "bump deps paginate", &["src/billing.ts"])],
    );
    let task = |t: &str| compile(&f, ContextRequest::new(t)).unwrap();
    let off = packet_json(&task("bump deps"));
    set_similar_commits(&f, true);
    assert_ne!(packet_json(&task("bump deps")), off);
    let path = f.layout.config_path();
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, format!("{text}similar_commits_gate = true\n")).unwrap();
    assert_eq!(packet_json(&task("bump deps")), off);
    // A specific word brings history back.
    assert!(
        task("bump deps paginate")
            .items
            .iter()
            .any(|i| !history_reasons(i).is_empty())
    );
}

#[test]
fn test_links_add_the_tested_source_only_when_enabled() {
    let f = fixture_with(&[(
        "web",
        &[
            (
                "src/slug.ts",
                "export function normalize(v: string) {\n  return v;\n}\n",
            ),
            (
                "src/__tests__/slug.test.ts",
                "// trailing hyphen collapse\nexport function checksTrailingHyphen() {}\n",
            ),
        ],
    )]);
    let linked = |p: &ContextPacket| {
        p.items
            .iter()
            .any(|i| i.reasons.iter().any(|r| r.starts_with("tested by ")))
    };
    let request = || ContextRequest::new("trailing hyphen collapse");
    assert!(!linked(&compile(&f, request()).unwrap()));
    let path = f.layout.config_path();
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, format!("{text}\n[context]\ntest_links = true\n")).unwrap();
    let packet = compile(&f, request()).unwrap();
    assert!(linked(&packet), "{:?}", keys(&packet));
    assert!(keys(&packet).contains(&"file:web:src/slug.ts"));
}

#[test]
fn test_links_follow_a_python_test_beside_its_source() {
    let f = fixture_with(&[(
        "web",
        &[
            ("pkg/slug.py", "def normalize(v):\n    return v\n"),
            (
                "pkg/test_slug.py",
                "# trailing hyphen collapse\ndef checks_trailing_hyphen():\n    pass\n",
            ),
        ],
    )]);
    let path = f.layout.config_path();
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, format!("{text}\n[context]\ntest_links = true\n")).unwrap();
    let packet = compile(&f, ContextRequest::new("trailing hyphen collapse")).unwrap();
    assert!(
        packet.items.iter().any(|i| i
            .reasons
            .iter()
            .any(|r| r == "tested by web:pkg/test_slug.py")),
        "{:?}",
        keys(&packet)
    );
}

#[test]
fn centred_snippets_show_the_matched_lines_of_a_long_symbol() {
    let mut source = String::from("export class Mailer {\n");
    for i in 0..90 {
        source.push_str(&format!("  step{i}() {{ return {i}; }}\n"));
    }
    source.push_str("  deliver() { return \"bounce backoff\"; }\n}\n");
    let files: &[(&str, &str)] = &[("src/mailer.ts", &source)];
    let f = fixture_with(&[("mail", files)]);
    let request = || ContextRequest::new("Mailer bounce backoff");
    let shown = |p: &ContextPacket| {
        p.items
            .iter()
            .filter(|i| i.key.ends_with("Mailer"))
            .filter_map(|i| i.snippet.clone())
            .collect::<String>()
    };
    let off = compile(&f, request()).unwrap();
    assert!(!shown(&off).contains("bounce backoff"), "{}", shown(&off));

    let path = f.layout.config_path();
    let mut cfg = fs::read_to_string(&path).unwrap();
    cfg.push_str("\n[context]\ncentred_snippets = true\n");
    fs::write(&path, cfg).unwrap();
    let on = compile(&f, request()).unwrap();
    let text = shown(&on);
    assert!(text.starts_with("export class Mailer {"), "{text}");
    assert!(text.contains("bounce backoff"), "{text}");
    assert!(text.contains("not shown"), "{text}");
    assert_eq!(text, shown(&compile(&f, request()).unwrap()));
}

#[test]
fn a_shortened_form_never_cuts_a_centred_window() {
    // The first 15 lines hold as many task words as any 12-line window, the
    // 57-line window holds more than the first 60.
    let mut source = String::from("export class Mailer {\n");
    for i in 1..140 {
        source.push_str(&match i {
            5 => "  // zebra\n".to_owned(),
            90 => "  // bounce\n".to_owned(),
            120 => "  // backoff\n".to_owned(),
            _ => format!("  step{i}() {{ return {i}; }}\n"),
        });
    }
    source.push_str("}\n");
    let files: &[(&str, &str)] = &[("src/mailer.ts", &source)];
    let f = fixture_with(&[("mail", files)]);
    let path = f.layout.config_path();
    let mut cfg = fs::read_to_string(&path).unwrap();
    cfg.push_str("\n[context]\ncentred_snippets = true\n");
    fs::write(&path, cfg).unwrap();
    let mut request = ContextRequest::new("Mailer zebra bounce backoff");
    request.token_budget = Some(400);
    let packet = compile(&f, request).unwrap();
    let text = packet
        .items
        .iter()
        .find(|i| i.key.ends_with("Mailer"))
        .and_then(|i| i.snippet.clone())
        .unwrap_or_else(|| panic!("{:?}", keys(&packet)));
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 16, "{text}");
    assert_eq!(lines[5], "  // zebra", "{text}");
    assert_eq!(lines[15], "… lines 16–141 not shown", "{text}");
}

#[test]
fn early_stop_is_on_by_default_and_only_trims_the_tail() {
    let mut files: Vec<(String, String)> = Vec::new();
    for i in 0..12 {
        let body = if i < 3 {
            format!("export function ledger{i}() {{ return \"ledger audit trail\"; }}\n")
        } else {
            format!("export function other{i}() {{ return \"ledger\"; }}\n")
        };
        files.push((format!("src/f{i}.ts"), body));
    }
    let refs: Vec<(&str, &str)> = files
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    let f = fixture_with(&[("app", &refs)]);
    let request = || ContextRequest::new("ledger audit trail");
    let keys = |p: &ContextPacket| p.items.iter().map(|i| i.key.clone()).collect::<Vec<_>>();
    let on = compile(&f, request()).unwrap();

    let path = f.layout.config_path();
    let original = fs::read_to_string(&path).unwrap();
    let mut cfg = original.clone();
    cfg.push_str("\n[context]\nearly_stop = false\n");
    fs::write(&path, cfg).unwrap();
    let off = compile(&f, request()).unwrap();
    // An explicit `false` still turns it off, and compiling never rewrites it.
    assert!(
        !off.excluded
            .iter()
            .any(|e| e.reason.starts_with("early stop")),
        "{:?}",
        off.excluded
    );
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .ends_with("early_stop = false\n")
    );
    // Deterministic, a prefix of the full packet, at least the minimum kept.
    assert_eq!(keys(&on), keys(&compile(&f, request()).unwrap()));
    assert!(keys(&off).starts_with(&keys(&on)));
    assert!(on.items.len() >= off.items.len().min(barnhouse_context::EARLY_STOP_MIN_ITEMS));
    assert!(on.estimated_tokens <= off.estimated_tokens);
    for e in on
        .excluded
        .iter()
        .filter(|e| e.reason.starts_with("early stop"))
    {
        assert!(!keys(&on).contains(&e.key));
    }
}

// ---- change-frequency prior (`context.ranking.change_frequency`) ----

fn set_change_frequency(f: &Fx, weight: f64) {
    let path = f.layout.config_path();
    let text = fs::read_to_string(&path).unwrap();
    let text = match text.find("\n[context") {
        Some(at) => text[..at].to_owned(),
        None => text,
    };
    fs::write(
        &path,
        format!("{text}\n[context]\nsimilar_commits = false\n[context.ranking]\nchange_frequency = {weight}\n"),
    )
    .unwrap();
}

const SERVICE_COMMITS: [(&str, &str, &[&str]); 3] = [
    ("Touch service", "service", &["src/users/service.ts"]),
    ("Touch service again", "service", &["src/users/service.ts"]),
    (
        "Touch service once more",
        "service",
        &["src/users/service.ts"],
    ),
];

#[test]
fn change_frequency_off_leaves_packets_unchanged() {
    let f = fixture();
    let run = |f: &Fx| {
        let mut req = ContextRequest::new(TASK);
        req.token_budget = Some(2_000);
        let p = compile(f, req).unwrap();
        serde_json::to_string(&packet_json(&p)).unwrap()
    };
    let without = run(&f);
    seed_history(&f, "backend", None, &SERVICE_COMMITS);
    set_change_frequency(&f, 0.0);
    assert_eq!(run(&f), without, "weight 0 with history stored");
    assert!(!without.contains("change_frequency"), "{without}");
}

#[test]
fn change_frequency_scores_files_that_changed_often() {
    let f = fixture();
    seed_history(&f, "backend", None, &SERVICE_COMMITS);
    set_change_frequency(&f, 0.2);
    let p = compile(&f, ContextRequest::new(TASK)).unwrap();
    let service = p
        .items
        .iter()
        .find(|i| {
            i.evidence.as_ref().and_then(|e| e.path.as_deref()) == Some("src/users/service.ts")
        })
        .unwrap_or_else(|| panic!("service in packet: {:?}", keys(&p)));
    assert!(
        (service.score.change_frequency - 1.0).abs() < 1e-9,
        "{:?}",
        service.score
    );
    assert!(
        service
            .reasons
            .iter()
            .any(|r| r == "changed often in recent history"),
        "{:?}",
        service.reasons
    );
    // Files without commits get nothing.
    assert!(
        p.items
            .iter()
            .filter(|i| i.evidence.as_ref().and_then(|e| e.path.as_deref())
                != Some("src/users/service.ts"))
            .all(|i| i.score.change_frequency == 0.0)
    );
}

// ---- agent-access prior (`context.ranking.agent_access`) ----

fn set_agent_access(f: &Fx, weight: f64) {
    let path = f.layout.config_path();
    let text = fs::read_to_string(&path).unwrap();
    let text = match text.find("\n[context") {
        Some(at) => text[..at].to_owned(),
        None => text,
    };
    fs::write(
        &path,
        format!("{text}\n[context]\nsimilar_commits = false\n[context.ranking]\nagent_access = {weight}\n"),
    )
    .unwrap();
}

/// One session that read `repo:path` yesterday, recorded in the activity
/// timeline.
fn seed_read(f: &Fx, external: &str, target: &str) {
    use barnhouse_domain::activity::{ActivityKind, ActivitySource, NewActivity};
    use barnhouse_domain::agent::{AgentSession, ClientInfo, SessionStatus};
    use barnhouse_domain::ports::AgentStore;
    let cfg = config::load(&f.layout.config_path()).unwrap();
    let store = SqliteStoreProvider
        .open(&f.layout.database_path(&cfg), OpenMode::ExistingOnly)
        .unwrap();
    let ws = WorkspaceId::new(cfg.workspace.id.clone()).unwrap();
    let at = Timestamp::now().minus_days(1);
    let session = AgentSession {
        id: Uid::new(),
        workspace_id: ws.clone(),
        client: ClientInfo {
            kind: "claude-code".into(),
            version: None,
        },
        external_id: external.into(),
        task_id: None,
        status: SessionStatus::Active,
        start_source: None,
        end_reason: None,
        started_at: at,
        last_seen_at: at,
        ended_at: None,
    };
    store.save_session(&session, None).unwrap();
    store
        .insert_activity(&[NewActivity {
            workspace_id: ws,
            occurred_at: at,
            source: ActivitySource::Hook,
            kind: ActivityKind::FileRead,
            actor: "claude-code".into(),
            session_id: Some(session.id),
            task_id: None,
            tool: Some("Read".into()),
            target: Some(target.into()),
            summary: None,
            result_count: None,
            packet_id: None,
            duration_ms: None,
            is_error: false,
        }])
        .unwrap();
}

#[test]
fn agent_access_off_leaves_packets_unchanged() {
    let f = fixture();
    let run = |f: &Fx| {
        let mut req = ContextRequest::new(TASK);
        req.token_budget = Some(2_000);
        let p = compile(f, req).unwrap();
        serde_json::to_string(&packet_json(&p)).unwrap()
    };
    let without = run(&f);
    seed_read(&f, "earlier", "backend:src/users/service.ts");
    set_agent_access(&f, 0.0);
    assert_eq!(run(&f), without, "weight 0 with activity stored");
    assert!(!without.contains("agent_access"), "{without}");
}

#[test]
fn agent_access_scores_files_other_sessions_opened_but_not_the_callers_own() {
    let f = fixture();
    seed_read(&f, "earlier", "backend:src/users/service.ts");
    set_agent_access(&f, 0.2);
    let service = |p: &ContextPacket| {
        p.items
            .iter()
            .find(|i| {
                i.evidence.as_ref().and_then(|e| e.path.as_deref()) == Some("src/users/service.ts")
            })
            .map(|i| (i.score.agent_access, i.reasons.clone()))
            .unwrap_or_else(|| panic!("service in packet: {:?}", keys(p)))
    };
    let p = compile(&f, ContextRequest::new(TASK)).unwrap();
    let (score, reasons) = service(&p);
    assert!((score - 1.0).abs() < 1e-9, "{score}");
    assert!(
        reasons.iter().any(|r| r.starts_with("opened by agents")),
        "{reasons:?}"
    );
    // The session that opened it is the caller: nothing to boost.
    let mut own = ContextRequest::new(TASK);
    own.session_ref = Some("earlier".into());
    let (score, _) = service(&compile(&f, own).unwrap());
    assert_eq!(score, 0.0);
}

fn new_task(f: &Fx, title: &str) -> barnhouse_domain::agent::Task {
    use crate::agent::{AgentService, LocalAgentService, NewTask};
    LocalAgentService::new(SqliteStoreProvider, GitCli::new())
        .create_task(
            &f.layout,
            &Actor::human("lead"),
            NewTask {
                title: title.into(),
                ..NewTask::default()
            },
        )
        .unwrap()
}

fn compile_task_titles(f: &Fx, task_ref: &str) -> AppResult<Vec<String>> {
    let mut req = ContextRequest::new(TASK);
    req.task_ref = Some(task_ref.into());
    req.repositories = vec!["backend".parse_repo()];
    let p = compile(f, req)?;
    assert!(p.request.task_ref.is_some());
    Ok(p.items
        .iter()
        .filter_map(|i| i.memory.as_ref().map(|m| m.title.clone()))
        .collect())
}

#[test]
fn a_short_task_ref_resolves_to_the_full_task_id() {
    let f = fixture();
    let task = new_task(&f, "Paginate users");
    let full = task.id.to_string();
    remember(
        &f,
        MemoryType::TaskOutcome,
        "Halfway through pagination",
        "Repository side done; service pending.",
        &[],
        MemoryScope::Task { task: full.clone() },
    );

    // The regression: a short suffix must still find task-scoped memories.
    for r in [full.clone(), full[full.len() - 8..].to_owned()] {
        let titles = compile_task_titles(&f, &r).unwrap();
        assert!(
            titles.iter().any(|t| t == "Halfway through pagination"),
            "`{r}`: {titles:?}"
        );
    }
    let mut req = ContextRequest::new(TASK);
    req.task_ref = Some(full[full.len() - 8..].to_owned());
    let p = compile(&f, req).unwrap();
    assert_eq!(p.request.task_ref.as_deref(), Some(full.as_str()));

    // No task matches: the reference is used as given.
    let mut req = ContextRequest::new(TASK);
    req.task_ref = Some("TASK-7".into());
    let p = compile(&f, req).unwrap();
    assert_eq!(p.request.task_ref.as_deref(), Some("TASK-7"));
}

#[test]
fn an_ambiguous_task_ref_lists_the_candidates() {
    use barnhouse_domain::ports::{AgentStore, OpenMode, StoreProvider};
    let f = fixture();
    let a = new_task(&f, "First\nline");
    let a_id = a.id.to_string();
    // A second task whose id ends with the same 8 characters.
    let mut b = a.clone();
    b.id = format!("00000000-0000-4000-8000-0000{}", &a_id[a_id.len() - 8..])
        .parse()
        .unwrap();
    b.title = "Second".into();
    let cfg = barnhouse_config::load(&f.layout.config_path()).unwrap();
    let store = SqliteStoreProvider
        .open(&f.layout.database_path(&cfg), OpenMode::ExistingOnly)
        .unwrap();
    let event = Event::new(
        a.workspace_id.clone(),
        EventType::TaskCreated,
        serde_json::json!({}),
    );
    store.insert_task(&b, &event).unwrap();
    drop(store);

    let err = compile_task_titles(&f, &a_id[a_id.len() - 8..]).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::InvalidInput);
    let msg = err.to_string();
    assert!(msg.contains("ambiguous") && msg.contains(&a_id) && msg.contains("Second"));
    assert!(msg.contains("First line") && !msg.contains('\n'), "{msg}");
    // Full ids stay unambiguous.
    compile_task_titles(&f, &a_id).unwrap();
}
