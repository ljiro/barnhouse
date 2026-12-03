use std::cell::RefCell;
use std::fs;
use std::path::Path;

use barnhouse_domain::memory::*;
use barnhouse_domain::ports::{ReviewComment, ReviewError, ReviewSource};

use super::super::MemoryService;
use super::super::tests::{Fx, fixture, human, svc};
use super::*;

fn outcomes(r: &CaptureReport) -> Vec<(String, CaptureOutcome)> {
    r.items
        .iter()
        .map(|i| (i.title.clone(), i.outcome))
        .collect()
}

fn docs(f: &Fx, dry_run: bool) -> CaptureReport {
    svc()
        .capture_docs(
            &f.layout,
            &DocCaptureOptions {
                repositories: vec![],
                dry_run,
            },
        )
        .unwrap()
}

fn all(f: &Fx) -> Vec<MemoryRecord> {
    svc()
        .search(
            &f.layout,
            MemoryQuery {
                statuses: MemoryStatus::ALL.to_vec(),
                limit: 200,
                ..MemoryQuery::default()
            },
            None,
        )
        .unwrap()
        .items
}

#[test]
fn sections_ignore_fenced_headings() {
    let text = "# Guide\n\nIntro line.\n\n## Testing\n\nRun `cargo test`.\n\n```md\n## not a heading\n```\n\n## Style ##\n\nfmt\n";
    let (title, s) = split_sections(text);
    assert_eq!(title.as_deref(), Some("Guide"));
    assert_eq!(s.len(), 3, "{s:?}");
    assert_eq!(s[0].heading, None);
    assert_eq!(
        (s[0].start, s[0].end, s[0].body.as_str()),
        (2, 3, "Intro line.")
    );
    assert_eq!(s[1].heading.as_deref(), Some("Testing"));
    assert_eq!((s[1].start, s[1].end), (5, 11));
    assert!(s[1].body.contains("## not a heading"));
    assert_eq!(s[2].heading.as_deref(), Some("Style"));
}

#[test]
fn adr_status_and_review_filters() {
    assert_eq!(
        adr_inactive("# A\n\n- Status: Superseded by 0007\n"),
        Some("superseded")
    );
    assert_eq!(
        adr_inactive("# A\n\n## Status\n\nDeprecated\n"),
        Some("deprecated")
    );
    assert_eq!(adr_inactive("# A\n\nStatus: accepted\n"), None);

    assert_eq!(
        review_title("**Please** use the pool here. Otherwise connections leak."),
        // Leading Markdown markers are dropped; inner ones are kept.
        "Please** use the pool here."
    );
    assert_eq!(review_title("> Why v2.1? Because"), "Why v2.1?");
    let c = |body: &str| ReviewComment {
        url: "https://x/1".into(),
        pull_request: Some(1),
        path: "src/a.ts".into(),
        start_line: None,
        line: Some(1),
        body: body.into(),
        from_bot: false,
        is_reply: false,
    };
    let long = "Connections must come from the shared pool; opening one per request exhausted the database last spring.";
    assert!(review_worth_capturing(&c(long)).is_ok());
    assert!(review_worth_capturing(&c("LGTM")).is_err());
    assert!(review_worth_capturing(&c(&format!("nit: {long}"))).is_err());
    assert!(review_worth_capturing(&c(&format!("{long}\n```suggestion\nx\n```"))).is_err());
    assert!(
        review_worth_capturing(&ReviewComment {
            from_bot: true,
            ..c(long)
        })
        .is_err()
    );
    assert!(
        review_worth_capturing(&ReviewComment {
            is_reply: true,
            ..c(long)
        })
        .is_err()
    );
}

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

#[test]
fn documents_become_proposals_once() {
    let f = fixture();
    let repo = f.root.join("backend");
    write(
        &repo,
        "CLAUDE.md",
        "# Agent notes\n\n## Testing\n\nRun the integration suite with a real database, never mocks.\n\n## Tiny\n\nok\n",
    );
    write(
        &repo,
        "docs/adr/0001-pool.md",
        "# ADR 1: One connection pool\n\nStatus: accepted\n\n## Context\n\nWe leaked connections.\n\n## Decision\n\nAll queries go through `pool` in src/db.ts.\n",
    );
    write(
        &repo,
        "docs/adr/0002-old.md",
        "# ADR 2: Old idea\n\n- Status: superseded by ADR 1\n\n## Decision\n\nOpen a connection per request.\n",
    );
    write(
        &repo,
        "docs/adr/template.md",
        "# Title\n\n## Decision\n\n...\n",
    );
    #[cfg(unix)]
    {
        write(
            f.root.parent().unwrap(),
            "outside.md",
            "# Secret plans\n\n## Decision\n\nOutside the repository.\n",
        );
        std::os::unix::fs::symlink(
            f.root.parent().unwrap().join("outside.md"),
            repo.join("docs/adr/0003-link.md"),
        )
        .unwrap();
    }

    let dry = docs(&f, true);
    assert!(all(&f).is_empty(), "dry run stores nothing");
    let r = docs(&f, false);
    assert_eq!(outcomes(&dry), outcomes(&r));
    assert_eq!(
        outcomes(&r),
        vec![
            ("Testing (CLAUDE.md)".to_owned(), CaptureOutcome::Proposed),
            ("Tiny (CLAUDE.md)".to_owned(), CaptureOutcome::Skipped),
            (
                "ADR 1: One connection pool".to_owned(),
                CaptureOutcome::Proposed
            ),
            ("ADR 2: Old idea".to_owned(), CaptureOutcome::Skipped),
        ],
        "{r:#?}"
    );
    assert_eq!(r.read, 3, "the symlink and the template are not read");
    let adr = all(&f)
        .into_iter()
        .find(|m| m.title.starts_with("ADR 1"))
        .unwrap();
    assert_eq!(adr.status, MemoryStatus::Proposed);
    assert_eq!(adr.memory_type, MemoryType::ArchitectureDecision);
    assert_eq!(adr.author.id, "capture:docs");
    assert_eq!(adr.content, "All queries go through `pool` in src/db.ts.");
    assert_eq!(
        adr.sources[0].path.as_deref(),
        Some("docs/adr/0001-pool.md")
    );
    assert_eq!(adr.sources[0].lines, Some((9, 11)));

    // Again: nothing new.
    let again = docs(&f, false);
    assert_eq!(again.count(CaptureOutcome::Pending), 2, "{again:#?}");
    assert_eq!(all(&f).len(), 2);

    // Approve the ADR, reject the CLAUDE.md section, then edit both.
    svc()
        .decide(
            &f.layout,
            &human(),
            &adr.id.to_string(),
            DecisionKind::Approve,
            None,
        )
        .unwrap();
    let testing = all(&f)
        .into_iter()
        .find(|m| m.title.starts_with("Testing"))
        .unwrap();
    svc()
        .decide(
            &f.layout,
            &human(),
            &testing.id.to_string(),
            DecisionKind::Reject,
            Some("obvious".into()),
        )
        .unwrap();
    let r = docs(&f, false);
    assert_eq!(r.count(CaptureOutcome::Unchanged), 1);
    assert_eq!(r.count(CaptureOutcome::Rejected), 1);

    write(
        &repo,
        "docs/adr/0001-pool.md",
        "# ADR 1: One connection pool\n\n## Decision\n\nAll queries go through `pool`; transactions use `pool.tx`.\n",
    );
    let r = docs(&f, false);
    let change = r
        .items
        .iter()
        .find(|i| i.outcome == CaptureOutcome::ProposedChange)
        .unwrap();
    let detail = svc()
        .get(&f.layout, &change.memory_id.unwrap().to_string())
        .unwrap();
    assert_eq!(detail.memory.version, 2);
    assert_eq!(detail.memory.base_version_id, Some(adr.id));
    assert_eq!(
        detail.approved_version_id,
        Some(adr.id),
        "approval unchanged"
    );
}

#[test]
fn credential_sections_are_skipped() {
    let f = fixture();
    let secret = format!(
        "Staging uses DB_{}=correct-horse-battery-staple",
        "PASSWORD"
    );
    write(
        &f.root.join("backend"),
        "CONTRIBUTING.md",
        &format!("# Contributing\n\n## Staging\n\n{secret} for local runs.\n"),
    );
    let r = docs(&f, false);
    assert_eq!(r.items.len(), 1);
    assert_eq!(r.items[0].outcome, CaptureOutcome::Skipped);
    assert!(
        r.items[0]
            .detail
            .as_deref()
            .unwrap()
            .contains("credentials")
    );
    assert!(all(&f).is_empty());
}

struct FakeReviews(RefCell<Vec<ReviewComment>>);

impl ReviewSource for FakeReviews {
    fn review_comments(&self, root: &Path, limit: u32) -> Result<Vec<ReviewComment>, ReviewError> {
        assert!(root.ends_with("backend"));
        assert_eq!(limit, 100);
        Ok(self.0.borrow().clone())
    }
}

fn comment(n: u32, body: &str) -> ReviewComment {
    ReviewComment {
        url: format!("https://github.com/o/backend/pull/3#discussion_r{n}"),
        pull_request: Some(3),
        path: "src/db.ts".into(),
        start_line: None,
        line: Some(1),
        body: body.into(),
        from_bot: false,
        is_reply: false,
    }
}

#[test]
fn review_comments_become_bounded_proposals() {
    let f = fixture();
    let good = "Always take connections from the shared pool. Opening one per request exhausted the database during the March incident.";
    let secret = format!(
        "Use this to test it locally: DB_{}=correct-horse-battery-staple, then rerun the suite.",
        "PASSWORD"
    );
    let reviews = FakeReviews(RefCell::new(vec![
        comment(1, good),
        ReviewComment {
            from_bot: true,
            ..comment(2, good)
        },
        comment(3, "LGTM"),
        ReviewComment {
            path: "../escape.ts".into(),
            ..comment(
                4,
                "Retries belong in the client wrapper, not in each call site; otherwise backoff policies drift apart.",
            )
        },
        comment(5, &secret),
    ]));
    let capture = |limit| {
        svc()
            .capture_reviews(
                &f.layout,
                &reviews,
                &ReviewCaptureOptions {
                    repository: RepositoryId::new("backend").unwrap(),
                    limit,
                    dry_run: false,
                },
            )
            .unwrap()
    };
    let r = capture(1);
    assert_eq!(r.read, 5);
    let kinds: Vec<CaptureOutcome> = r.items.iter().map(|i| i.outcome).collect();
    assert_eq!(
        kinds,
        // Bot and too short; past the limit, comments are not looked at.
        vec![
            CaptureOutcome::Proposed,
            CaptureOutcome::Skipped,
            CaptureOutcome::Skipped,
        ],
        "{r:#?}"
    );
    let m = svc()
        .get(&f.layout, &r.items[0].memory_id.unwrap().to_string())
        .unwrap()
        .memory;
    assert_eq!(m.title, "Always take connections from the shared pool.");
    assert_eq!(m.memory_type, MemoryType::ImplementationLearning);
    assert_eq!(m.author.id, "capture:reviews");
    assert_eq!(
        m.sources[0].uri.as_deref(),
        Some(comment(1, "").url.as_str())
    );
    assert_eq!(m.sources[1].path.as_deref(), Some("src/db.ts"));

    // Next run: the first is pending, the next one is proposed with its
    // unusable file anchor dropped; the credential one is skipped.
    let r = capture(2);
    let by_url: Vec<(String, CaptureOutcome)> = r
        .items
        .iter()
        .map(|i| (i.origin.rsplit('r').next().unwrap().to_owned(), i.outcome))
        .collect();
    assert!(
        by_url.contains(&("1".into(), CaptureOutcome::Pending)),
        "{by_url:?}"
    );
    assert!(
        by_url.contains(&("4".into(), CaptureOutcome::Proposed)),
        "{by_url:?}"
    );
    let five = r.items.iter().find(|i| i.origin.ends_with("r5")).unwrap();
    assert_eq!(five.outcome, CaptureOutcome::Skipped);
    assert!(five.detail.as_deref().unwrap().contains("credentials"));
    let stored = all(&f);
    assert_eq!(stored.len(), 2);
    let four = stored
        .iter()
        .find(|m| m.title.starts_with("Retries"))
        .unwrap();
    assert_eq!(four.sources.len(), 1, "only the URL is cited");
}
