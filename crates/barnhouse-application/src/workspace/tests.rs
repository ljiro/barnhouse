use std::fs;

use barnhouse_database::SqliteStoreProvider;

use super::*;
use crate::ErrorKind;

fn service() -> LocalWorkspaceService<SqliteStoreProvider> {
    LocalWorkspaceService::new(SqliteStoreProvider)
}

fn init_at(root: &Path, id: Option<&str>) -> AppResult<InitializedWorkspace> {
    service().initialize(InitializeWorkspace {
        root: root.to_owned(),
        id: id.map(str::to_owned),
        name: None,
    })
}

#[test]
fn initialize_creates_layout_config_and_record() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("My Workspace");
    fs::create_dir(&root).unwrap();

    let out = init_at(&root, None).unwrap();
    assert_eq!(out.workspace.id.as_str(), "my-workspace");
    assert_eq!(out.workspace.name.as_str(), "My Workspace");
    assert!(!out.resumed);
    assert!(out.config_path.is_file());
    assert!(out.database_path.is_file());

    let layout = WorkspaceLayout::open_existing(&root).unwrap();
    let overview = service().overview(&layout).unwrap();
    assert_eq!(overview.workspace, out.workspace);
    assert_eq!(overview.event_count, 1);
    assert_eq!(overview.configured_repositories, 0);
    assert_eq!(
        overview.schema.current_version,
        overview.schema.latest_version
    );
    assert!(overview.warnings.is_empty());

    let report = service().validate(&layout);
    assert!(report.ok, "{report:#?}");
    assert!(
        report.checks.iter().all(|c| c.status == CheckStatus::Pass),
        "{report:#?}"
    );
}

#[test]
fn initialize_refuses_existing_workspace_without_modifying_it() {
    let tmp = tempfile::tempdir().unwrap();
    init_at(tmp.path(), Some("alpha")).unwrap();
    let layout = WorkspaceLayout::open_existing(tmp.path()).unwrap();
    let before = fs::read_to_string(layout.config_path()).unwrap();

    let err = init_at(tmp.path(), Some("beta")).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::AlreadyExists);
    assert_eq!(fs::read_to_string(layout.config_path()).unwrap(), before);
}

#[test]
fn initialize_rejects_invalid_id() {
    let tmp = tempfile::tempdir().unwrap();
    let err = init_at(tmp.path(), Some("Bad Id")).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::InvalidInput);
    assert!(
        !tmp.path().join(".barnhouse").exists(),
        "nothing should be created"
    );
}

#[test]
fn initialize_resumes_after_interrupted_run() {
    let tmp = tempfile::tempdir().unwrap();
    let first = init_at(tmp.path(), Some("alpha")).unwrap();
    // Simulate a crash between the DB commit and writing config.toml.
    fs::remove_file(&first.config_path).unwrap();

    let second = init_at(tmp.path(), Some("alpha")).unwrap();
    assert!(second.resumed);
    assert_eq!(second.workspace, first.workspace);
    let layout = WorkspaceLayout::open_existing(tmp.path()).unwrap();
    assert_eq!(service().overview(&layout).unwrap().event_count, 1);
}

#[test]
fn initialize_refuses_db_belonging_to_another_workspace() {
    let tmp = tempfile::tempdir().unwrap();
    let first = init_at(tmp.path(), Some("alpha")).unwrap();
    fs::remove_file(&first.config_path).unwrap();
    let err = init_at(tmp.path(), Some("beta")).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::AlreadyExists);
    assert!(err.to_string().contains("--id alpha"), "{err}");
}

#[test]
fn nested_workspace_produces_warning() {
    let tmp = tempfile::tempdir().unwrap();
    init_at(tmp.path(), Some("outer")).unwrap();
    let inner = tmp.path().join("inner");
    fs::create_dir(&inner).unwrap();
    let out = init_at(&inner, Some("inner")).unwrap();
    assert_eq!(out.warnings.len(), 1);
}

#[test]
fn validate_reports_invalid_config() {
    let tmp = tempfile::tempdir().unwrap();
    let out = init_at(tmp.path(), Some("alpha")).unwrap();
    fs::write(
        &out.config_path,
        "version = 1\n[workspace]\nid = \"alpha\"\nname = \"A\"\n[indexing]\nmax_parallel_parsers = 0\n",
    )
    .unwrap();
    let layout = WorkspaceLayout::open_existing(tmp.path()).unwrap();
    let report = service().validate(&layout);
    assert!(!report.ok);
    assert_eq!(report.checks[0].id, "config.valid");
    assert!(report.checks[0].detail.contains("max_parallel_parsers"));

    let err = service().overview(&layout).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::InvalidConfig);
    assert_eq!(err.diagnostics()[0].key, "indexing.max_parallel_parsers");
}

#[test]
fn validate_reports_missing_database_without_creating_it() {
    let tmp = tempfile::tempdir().unwrap();
    let out = init_at(tmp.path(), Some("alpha")).unwrap();
    fs::remove_file(&out.database_path).unwrap();
    let _ = fs::remove_file(out.database_path.with_extension("db-wal"));
    let _ = fs::remove_file(out.database_path.with_extension("db-shm"));

    let layout = WorkspaceLayout::open_existing(tmp.path()).unwrap();
    let report = service().validate(&layout);
    assert!(!report.ok);
    assert!(
        report
            .checks
            .iter()
            .any(|c| c.id == "database.open" && c.status == CheckStatus::Fail)
    );
    assert!(
        !out.database_path.exists(),
        "doctor must not create the database"
    );
}

#[test]
fn validate_warns_when_workspace_moved() {
    let tmp = tempfile::tempdir().unwrap();
    let a = tmp.path().join("a");
    fs::create_dir(&a).unwrap();
    init_at(&a, Some("alpha")).unwrap();
    let b = tmp.path().join("b");
    fs::rename(&a, &b).unwrap();

    let layout = WorkspaceLayout::open_existing(&b).unwrap();
    let report = service().validate(&layout);
    assert!(report.ok);
    let record = report
        .checks
        .iter()
        .find(|c| c.id == "workspace.record")
        .unwrap();
    assert_eq!(record.status, CheckStatus::Warn);
    assert_eq!(service().overview(&layout).unwrap().warnings.len(), 1);
}
