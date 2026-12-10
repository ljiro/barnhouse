use barnhouse_domain::RepositoryId;
use serde::Deserialize;

use super::*;

#[derive(Deserialize)]
struct Side {
    title: String,
    content: String,
    files: Vec<String>,
}

#[derive(Deserialize)]
struct Pair {
    split: String,
    label: String,
    a: Side,
    b: Side,
}

fn features(s: &Side) -> Features {
    let sources: Vec<MemorySource> = s
        .files
        .iter()
        .map(|p| MemorySource {
            kind: Some(SourceKind::File),
            repository_id: Some(RepositoryId::new("app").unwrap()),
            path: Some(p.clone()),
            ..MemorySource::default()
        })
        .collect();
    Features::new(&s.title, &s.content, &MemoryScope::Workspace, &sources)
}

/// Prints precision and recall (`--nocapture`) and holds them to a floor.
#[test]
fn labelled_pairs() {
    let pairs: Vec<Pair> =
        serde_json::from_str(include_str!("../../../fixtures/memory-quality/pairs.json")).unwrap();
    for split in ["tune", "held_out"] {
        type Row<'a> = (&'a str, Option<Relation>);
        let set: Vec<Row> = pairs
            .iter()
            .filter(|p| p.split == split)
            .map(|p| {
                let found = compare(&features(&p.a), &features(&p.b)).map(|(r, _)| r);
                (p.label.as_str(), found)
            })
            .collect();
        let ratio = |hit: usize, of: usize| format!("{hit}/{of}");
        let count = |f: &dyn Fn(&Row) -> bool| set.iter().filter(|x| f(x)).count();
        let hinted = count(&|(_, f)| f.is_some());
        let correct = count(&|(l, f)| f.is_some() && *l != "unrelated");
        let related = count(&|(l, _)| *l != "unrelated");
        println!(
            "{split}: any hint precision {} recall {}",
            ratio(correct, hinted),
            ratio(correct, related)
        );
        for (label, relation) in [
            ("duplicate", Relation::PossiblyDuplicate),
            ("conflict", Relation::PossiblyConflicting),
        ] {
            println!(
                "{split}: {label} precision {} recall {}",
                ratio(
                    count(&|(l, f)| *l == label && *f == Some(relation)),
                    count(&|(_, f)| *f == Some(relation))
                ),
                ratio(
                    count(&|(l, f)| *l == label && *f == Some(relation)),
                    count(&|(l, _)| *l == label)
                )
            );
        }
        assert!(correct * 10 >= hinted * 8, "{split}: precision fell");
        assert!(correct * 3 >= related, "{split}: recall fell");
    }
}

#[test]
fn different_repositories_never_relate() {
    let scope = |r: &str| MemoryScope::Repository {
        repository_id: RepositoryId::new(r).unwrap(),
    };
    let a = Features::new("Money in cents", "Store cents.", &scope("a"), &[]);
    let b = Features::new("Money in cents", "Store cents.", &scope("b"), &[]);
    assert_eq!(compare(&a, &b), None);
}

#[test]
fn lint_is_advice() {
    let notes = lint(
        MemoryType::ApiContract,
        "Temporary",
        "currently broken",
        &MemoryScope::Workspace,
        &[],
    );
    assert_eq!(notes.len(), 3, "{notes:?}");
    assert!(notes.iter().all(|n| n.starts_with("lint: ")));
}

fn approved(title: &str, created: &str) -> MemoryRecord {
    use barnhouse_domain::memory::{Actor, MemoryCategory, MemoryStatus};
    let id = Uid::new();
    let at = Timestamp::parse(created).unwrap();
    MemoryRecord {
        id,
        lineage_id: id,
        version: 1,
        scope: MemoryScope::Workspace,
        memory_type: MemoryType::RepositoryConvention,
        category: MemoryCategory::Learned,
        title: title.into(),
        content: "Only auth-service issues user tokens.".into(),
        confidence: None,
        status: MemoryStatus::Approved,
        verification: MemoryVerification::Unverified,
        verified_at: None,
        base_version_id: None,
        supersedes_lineage_id: None,
        superseded_by_id: None,
        author: Actor::human("lead"),
        decision: None,
        sources: vec![],
        created_at: at,
        updated_at: at,
    }
}

fn used(m: &MemoryRecord, delivered: u64, useful: u64, irrelevant: u64) -> MemoryUsage {
    MemoryUsage {
        lineage_id: m.lineage_id,
        delivered,
        sessions: delivered,
        useful,
        irrelevant,
        last_delivered_at: None,
    }
}

#[test]
fn never_delivered_needs_an_old_enough_approved_memory() {
    let now = Timestamp::parse("2026-12-20T00:00:00Z").unwrap();
    let old = approved("old", "2026-12-05T00:00:00Z");
    let edge = approved("edge", "2026-12-06T00:00:00Z"); // exactly 14 days
    let young = approved("young", "2026-12-07T00:00:00Z");
    let delivered = approved("delivered", "2026-11-01T00:00:00Z");
    let mut proposed = approved("proposed", "2026-11-01T00:00:00Z");
    proposed.status = barnhouse_domain::memory::MemoryStatus::Proposed;
    let records = [old, edge, young, delivered.clone(), proposed];
    let usage = [used(&delivered, 1, 0, 0)];
    let found = usage_findings(&records, &usage, 14, now);
    let titles: Vec<&str> = found.iter().map(|f| f.title.as_str()).collect();
    assert_eq!(titles, ["old"], "{found:?}");
    assert!(found[0].finding.contains("never delivered"));
    assert_eq!(found, usage_findings(&records, &usage, 14, now), "stable");
}

#[test]
fn nothing_is_never_delivered_where_nothing_is_tracked() {
    let now = Timestamp::parse("2026-12-20T00:00:00Z").unwrap();
    let old = approved("old", "2026-11-01T00:00:00Z");
    assert!(usage_findings(std::slice::from_ref(&old), &[], 14, now).is_empty());
    assert!(usage_findings(std::slice::from_ref(&old), &[used(&old, 0, 0, 0)], 14, now).is_empty());
}

#[test]
fn irrelevant_needs_three_ratings_and_more_irrelevant_than_useful() {
    let now = Timestamp::parse("2026-12-20T00:00:00Z").unwrap();
    let m = approved("m", "2026-12-19T00:00:00Z");
    let case = |useful, irrelevant| {
        usage_findings(
            std::slice::from_ref(&m),
            &[used(&m, 1, useful, irrelevant)],
            14,
            now,
        )
        .len()
    };
    assert_eq!(case(0, 2), 0, "two ratings are too few");
    assert_eq!(case(0, 3), 1);
    assert_eq!(case(1, 2), 1, "three ratings, more irrelevant");
    assert_eq!(case(2, 1), 0, "needs more irrelevant than useful");
    assert_eq!(case(2, 2), 0, "a tie is not worse");
    assert_eq!(case(3, 3), 0);
}

#[test]
fn usage_findings_leave_the_report_clean() {
    let mut report = audit_records(&[]);
    report.usage.push(UsageFinding {
        id: Uid::new(),
        title: "t".into(),
        finding: "usage: x".into(),
    });
    assert!(report.is_clean(), "advisory only: --strict ignores usage");
}
