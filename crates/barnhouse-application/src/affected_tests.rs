use super::*;

fn files(paths: &[&str]) -> BTreeMap<String, (Language, FileStatus)> {
    paths
        .iter()
        .map(|p| {
            let language = match p.rsplit_once('.').map(|x| x.1) {
                Some("go") => Language::Go,
                Some("py") => Language::Python,
                Some("rs") => Language::Rust,
                _ => Language::TypeScript,
            };
            (p.to_string(), (language, FileStatus::Parsed))
        })
        .collect()
}

fn importers(edges: &[(&str, &str)]) -> BTreeMap<String, BTreeSet<String>> {
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (target, from) in edges {
        out.entry(target.to_string())
            .or_default()
            .insert(from.to_string());
    }
    out
}

fn change(path: &str, status: ChangeStatus) -> ChangedPath {
    ChangedPath {
        path: path.into(),
        status,
    }
}

fn run(
    changes: &[ChangedPath],
    paths: &[&str],
    edges: &[(&str, &str)],
    freshness: EvidenceFreshness,
) -> AffectedTests {
    let repo = RepositoryId::new("app".to_owned()).unwrap();
    select(
        &repo,
        None,
        changes,
        &files(paths),
        &importers(edges),
        freshness,
    )
}

#[test]
fn follows_importers_transitively_to_tests() {
    let r = run(
        &[change("src/a.ts", ChangeStatus::Modified)],
        &["src/a.ts", "src/b.ts", "src/b.test.ts", "src/c.test.ts"],
        &[("src/a.ts", "src/b.ts"), ("src/b.ts", "src/b.test.ts")],
        EvidenceFreshness::Fresh,
    );
    assert!(r.run_everything.is_empty());
    assert_eq!(r.tests, ["src/b.test.ts"]);
}

#[test]
fn what_the_graph_cannot_answer_runs_everything() {
    let paths = ["src/a.ts", "package.json", "conftest.py", "lib.rs"];
    for (path, status, why) in [
        ("src/gone.ts", ChangeStatus::Deleted, "deleted or renamed"),
        ("package.json", ChangeStatus::Modified, "manifest"),
        ("conftest.py", ChangeStatus::Modified, "manifest"),
        ("vite.config.ts", ChangeStatus::Added, "manifest"),
        (
            "tests/fixtures/data.md",
            ChangeStatus::Modified,
            "not indexed",
        ),
        ("lib.rs", ChangeStatus::Modified, "not fully parsed"),
    ] {
        let r = run(
            &[change(path, status)],
            &paths,
            &[],
            EvidenceFreshness::Fresh,
        );
        assert!(r.run_everything[0].contains(why), "{path}: {r:?}");
        assert!(r.tests.is_empty());
    }
    let r = run(
        &[change("src/a.ts", ChangeStatus::Modified)],
        &paths,
        &[],
        EvidenceFreshness::Unknown,
    );
    assert!(r.run_everything[0].contains("up to date"));
}

#[test]
fn too_many_tests_count_as_truncated() {
    let tests: Vec<String> = (0..=MAX_TESTS).map(|i| format!("tests/{i}.ts")).collect();
    let mut paths = vec!["src/a.ts"];
    paths.extend(tests.iter().map(String::as_str));
    let edges: Vec<(&str, &str)> = tests.iter().map(|t| ("src/a.ts", t.as_str())).collect();
    let r = run(
        &[change("src/a.ts", ChangeStatus::Modified)],
        &paths,
        &edges,
        EvidenceFreshness::Fresh,
    );
    assert!(r.run_everything[0].contains("truncated"));
}

#[test]
fn go_packages_and_python_packages_share_tests() {
    let r = run(
        &[change("pkg/a.go", ChangeStatus::Modified)],
        &["pkg/a.go", "pkg/b.go", "pkg/b_test.go", "other/c_test.go"],
        &[],
        EvidenceFreshness::Fresh,
    );
    assert_eq!(r.tests, ["pkg/b_test.go"]);
    let r = run(
        &[change("pkg/__init__.py", ChangeStatus::Modified)],
        &["pkg/__init__.py", "pkg/m.py", "test_m.py"],
        &[("pkg/m.py", "test_m.py")],
        EvidenceFreshness::Fresh,
    );
    assert_eq!(r.tests, ["test_m.py"]);
}

#[test]
fn documentation_files_do_not_force_everything() {
    let paths = ["src/a.ts", "src/a.test.ts"];
    let edges = [("src/a.ts", "src/a.test.ts")];
    // Only prose changed: nothing to run, and the note says why.
    let r = run(
        &[
            change("README.md", ChangeStatus::Modified),
            change("docs/old.rst", ChangeStatus::Deleted),
        ],
        &paths,
        &edges,
        EvidenceFreshness::Fresh,
    );
    assert!(r.run_everything.is_empty(), "{r:?}");
    assert!(r.tests.is_empty());
    assert!(r.notes[0].contains("2 documentation"), "{r:?}");
    // Prose next to code: the code decides.
    let r = run(
        &[
            change("README.md", ChangeStatus::Modified),
            change("src/a.ts", ChangeStatus::Modified),
        ],
        &paths,
        &edges,
        EvidenceFreshness::Fresh,
    );
    assert_eq!(r.tests, ["src/a.test.ts"]);
    // Prose in a test directory, or hidden configuration, still blocks.
    for path in [
        "tests/readme.md",
        ".github/pull_request.md",
        ".claude/x.md",
        "src/guide.md",
    ] {
        let r = run(
            &[change(path, ChangeStatus::Modified)],
            &paths,
            &edges,
            EvidenceFreshness::Fresh,
        );
        assert!(!r.run_everything.is_empty(), "{path}: {r:?}");
    }
    let r = run(
        &[change("src/guide.md", ChangeStatus::Modified)],
        &paths,
        &edges,
        EvidenceFreshness::Fresh,
    );
    assert!(r.run_everything[0].contains("next to test files"), "{r:?}");
}
