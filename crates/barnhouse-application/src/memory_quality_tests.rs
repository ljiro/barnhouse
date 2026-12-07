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
