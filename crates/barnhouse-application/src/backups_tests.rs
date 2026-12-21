use std::fs;
use std::path::{Path, PathBuf};

use barnhouse_database::SqliteStoreProvider;

use super::*;
use crate::workspace::{InitializeWorkspace, LocalWorkspaceService, WorkspaceService};

struct Fx {
    _tmp: tempfile::TempDir,
    layout: WorkspaceLayout,
    /// `<database dir>/backups`
    db_backups: PathBuf,
}

fn fixture() -> Fx {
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
    let cfg = config::load(&layout.config_path()).unwrap();
    let db_backups = layout
        .database_path(&cfg)
        .parent()
        .unwrap()
        .join(BACKUP_DIR);
    fs::create_dir_all(&db_backups).unwrap();
    Fx {
        _tmp: tmp,
        layout,
        db_backups,
    }
}

fn file(path: &Path, bytes: usize) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![b'x'; bytes]).unwrap();
}

fn names(report: &PruneReport) -> Vec<String> {
    report
        .deleted
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

/// Four backups of every kind, oldest first, plus manual copies.
fn populate(f: &Fx) {
    for stamp in ["20261201T000000000Z", "20261202T000000000Z"] {
        file(
            &f.db_backups
                .join(format!("pre-migration-v13-to-v14-{stamp}.db")),
            100,
        );
    }
    for stamp in ["20261203T000000000Z", "20261204T000000000Z"] {
        file(
            &f.db_backups
                .join(format!("pre-migration-v14-to-v15-{stamp}.db")),
            100,
        );
    }
    for stamp in [
        "20261201T000000000Z",
        "20261202T000000000Z",
        "20261203T000000000Z",
    ] {
        file(&f.db_backups.join(format!("pre-restore-{stamp}.db")), 50);
    }
    let base = f.layout.state_dir().join("backups");
    for stamp in [
        "2026-12-01T00-00-00-000Z",
        "2026-12-02T00-00-00-000Z",
        "2026-12-03T00-00-00-000Z",
    ] {
        file(&base.join("setup").join(stamp).join("0-settings.json"), 10);
        file(&base.join("config").join(stamp).join("config.toml"), 20);
    }
}

#[test]
fn parses_only_our_database_backup_names() {
    use BackupKind::{PreMigration, PreRestore};
    assert_eq!(
        parse_db_backup("pre-migration-v13-to-v14-20261201T000000000Z.db"),
        Some((PreMigration, "20261201T000000000Z".into()))
    );
    assert_eq!(
        parse_db_backup("pre-restore-20261201T000000000Z.db"),
        Some((PreRestore, "20261201T000000000Z".into()))
    );
    for other in [
        "mine.db",
        "pre-restore-.db",
        "pre-restore-2026.db.bak",
        "pre-restore-9999.db",
        "pre-restore-x.db",
        "pre-restore-20261201T000000000.db",
        "pre-restore-20261201T00000000Z.db",
        "pre-restore-2026-12-01T00-00-00-000Z.db",
        "pre-migration-vX-to-v2-2026.db",
        "pre-migration-v1-to-v2-.db",
        "pre-restore-a b.db",
        "notes-pre-restore-2026.db",
    ] {
        assert_eq!(parse_db_backup(other), None, "{other}");
    }
}

#[test]
fn backup_dir_matches_the_database_crate() {
    assert_eq!(BACKUP_DIR, barnhouse_database::BACKUP_DIR);
}

#[test]
fn prune_keeps_the_newest_n_of_each_kind() {
    let f = fixture();
    populate(&f);
    let report = prune(&f.layout, 2, false).unwrap();
    assert_eq!(report.keep, 2);
    // Pre-migration: 4 files, the oldest two go (ordered by stamp, not name:
    // the v13 files are older, the v14 ones newer).
    let mut deleted = names(&report);
    deleted.sort();
    assert_eq!(
        deleted,
        vec![
            "2026-12-01T00-00-00-000Z",
            "2026-12-01T00-00-00-000Z",
            "pre-migration-v13-to-v14-20261201T000000000Z.db",
            "pre-migration-v13-to-v14-20261202T000000000Z.db",
            "pre-restore-20261201T000000000Z.db",
        ]
    );
    assert_eq!(report.kept, 8);
    assert_eq!(report.bytes_freed, 100 + 100 + 50 + 10 + 20);
    for p in &report.deleted {
        assert!(!p.exists(), "{}", p.display());
    }
    let left = inventory(
        &f.layout,
        &f.db_backups.parent().unwrap().join("barnhouse.db"),
    );
    assert_eq!(left.entries.len(), 8);
    assert!(
        f.db_backups
            .join("pre-migration-v14-to-v15-20261204T000000000Z.db")
            .exists()
    );
}

#[test]
fn prune_never_removes_the_newest_even_with_zero() {
    let f = fixture();
    populate(&f);
    let report = prune(&f.layout, 0, false).unwrap();
    assert_eq!(report.keep, 1);
    assert_eq!(report.kept, 4);
    assert!(
        f.db_backups
            .join("pre-restore-20261203T000000000Z.db")
            .exists()
    );
}

#[test]
fn dry_run_lists_and_deletes_nothing() {
    let f = fixture();
    populate(&f);
    let dry = prune(&f.layout, 2, true).unwrap();
    assert!(dry.dry_run);
    assert_eq!(dry.deleted.len(), 5);
    for p in &dry.deleted {
        assert!(p.exists(), "{}", p.display());
    }
    // The real run deletes exactly what the dry run listed.
    let real = prune(&f.layout, 2, false).unwrap();
    assert_eq!(real.deleted, dry.deleted);
    assert_eq!(real.bytes_freed, dry.bytes_freed);
}

#[test]
fn manual_backups_and_foreign_files_are_untouched() {
    let f = fixture();
    populate(&f);
    let manual_inside = f.db_backups.join("my-manual-backup.db");
    file(&manual_inside, 1);
    let manual_elsewhere = f.layout.root().join("manual.db");
    file(&manual_elsewhere, 1);
    let stray_dir = f.db_backups.join("pre-restore-20261101T000000000Z");
    file(&stray_dir.join("x"), 1);
    let stray_setup = f.layout.state_dir().join("backups/setup/notes.txt");
    file(&stray_setup, 1);
    prune(&f.layout, 1, false).unwrap();
    for p in [&manual_inside, &manual_elsewhere, &stray_setup] {
        assert!(p.exists(), "{}", p.display());
    }
    assert!(stray_dir.join("x").exists());
}

#[cfg(unix)]
#[test]
fn symlinks_are_skipped_not_followed() {
    let f = fixture();
    populate(&f);
    let target = f.layout.root().join("precious");
    file(&target.join("data"), 5);
    let base = f.layout.state_dir().join("backups/setup");
    // An older-looking "run" that is a link to a directory outside.
    std::os::unix::fs::symlink(&target, base.join("2026-11-01T00-00-00-000Z")).unwrap();
    let link_file = f.db_backups.join("pre-restore-20261101T000000000Z.db");
    std::os::unix::fs::symlink(target.join("data"), &link_file).unwrap();
    prune(&f.layout, 1, false).unwrap();
    assert!(target.join("data").exists());
    assert!(fs::symlink_metadata(&link_file).is_ok());
}

#[test]
fn without_backups_there_is_nothing_to_do() {
    let f = fixture();
    let report = prune(&f.layout, 2, false).unwrap();
    assert!(report.deleted.is_empty());
    assert_eq!(report.kept, 0);
}

#[test]
fn json_lists_the_deleted_files() {
    let f = fixture();
    populate(&f);
    let report = prune(&f.layout, 2, false).unwrap();
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["deleted"].as_array().unwrap().len(), 5);
    assert_eq!(json["dry_run"], false);
}

#[test]
fn check_passes_small_and_warns_when_larger_than_the_database() {
    let f = fixture();
    let none = backups_check(&f.layout, Some(1_000));
    assert_eq!(none.status, CheckStatus::Pass);
    populate(&f);
    // 350 + 150 + 30 + 60 bytes in total.
    let small = backups_check(&f.layout, Some(1_000_000));
    assert_eq!(small.status, CheckStatus::Pass, "{}", small.detail);
    assert!(small.detail.contains("4 pre-migration"), "{}", small.detail);
    assert!(small.detail.contains("3 config"), "{}", small.detail);
    let big = backups_check(&f.layout, Some(500));
    assert_eq!(big.status, CheckStatus::Warn);
    assert!(big.detail.contains("--prune-backups"), "{}", big.detail);
}

#[test]
fn check_warns_above_one_gibibyte() {
    let entries = vec![BackupEntry {
        kind: BackupKind::PreMigration,
        path: PathBuf::from("x"),
        bytes: WARN_TOTAL_BYTES + 1,
        stamp: "s".into(),
    }];
    let found = Inventory {
        entries,
        ..Inventory::default()
    };
    let check = summarize(&found, Some(u64::MAX));
    assert_eq!(check.status, CheckStatus::Warn);
}

#[test]
fn run_directory_stamps_have_an_exact_shape() {
    assert!(run_stamp_ok("2026-12-01T00-00-00-000Z"));
    for bad in [
        "notes",
        "zzz",
        "2026-12-01T00:00:00.000Z",
        "2026-12-01T00-00-00-000",
        "2026-12-01T00-00-00-00Z",
        "x026-12-01T00-00-00-000Z",
        "",
    ] {
        assert!(!run_stamp_ok(bad), "{bad}");
    }
    assert!(db_stamp_ok("20261201T000000000Z"));
    assert!(!db_stamp_ok("9999"));
    assert!(!db_stamp_ok("2026120100000000Z"));
}

#[test]
fn a_stray_directory_does_not_displace_a_real_backup() {
    let f = fixture();
    let base = f.layout.state_dir().join("backups/setup");
    for stamp in [
        "2026-12-01T00-00-00-000Z",
        "2026-12-02T00-00-00-000Z",
        "2026-12-03T00-00-00-000Z",
    ] {
        file(&base.join(stamp).join("0-x"), 10);
    }
    file(&base.join("notes").join("keep-me"), 10);
    file(&base.join("zzz").join("keep-me"), 10);
    let report = prune(&f.layout, 1, false).unwrap();
    assert_eq!(
        names(&report),
        vec!["2026-12-01T00-00-00-000Z", "2026-12-02T00-00-00-000Z"]
    );
    assert!(base.join("notes/keep-me").exists());
    assert!(base.join("zzz/keep-me").exists());
    assert!(base.join("2026-12-03T00-00-00-000Z").exists());
    assert_eq!(report.kept, 1);
}

#[test]
fn misshapen_database_backup_names_are_never_listed() {
    let f = fixture();
    for name in ["pre-restore-9999.db", "pre-restore-x.db"] {
        file(&f.db_backups.join(name), 7);
    }
    for stamp in ["20261201T000000000Z", "20261202T000000000Z"] {
        file(&f.db_backups.join(format!("pre-restore-{stamp}.db")), 5);
    }
    let found = inventory(
        &f.layout,
        &f.db_backups.parent().unwrap().join("barnhouse.db"),
    );
    assert_eq!(found.entries.len(), 2);
    assert_eq!(found.entries.iter().map(|e| e.bytes).sum::<u64>(), 10);
    let report = prune(&f.layout, 1, false).unwrap();
    assert_eq!(names(&report), vec!["pre-restore-20261201T000000000Z.db"]);
    assert!(f.db_backups.join("pre-restore-9999.db").exists());
    assert!(f.db_backups.join("pre-restore-x.db").exists());
    assert!(
        f.db_backups
            .join("pre-restore-20261202T000000000Z.db")
            .exists()
    );
}

#[cfg(unix)]
#[test]
fn a_symlinked_backup_directory_is_refused() {
    let f = fixture();
    let outside = f.layout.root().join("elsewhere");
    for stamp in ["2026-12-01T00-00-00-000Z", "2026-12-02T00-00-00-000Z"] {
        file(&outside.join(stamp).join("data"), 5);
    }
    let base = f.layout.state_dir().join("backups");
    fs::create_dir_all(&base).unwrap();
    std::os::unix::fs::symlink(&outside, base.join("setup")).unwrap();
    // Doctor: ignored, named, never counted.
    let check = backups_check(&f.layout, Some(1_000_000));
    assert_eq!(check.status, CheckStatus::Warn);
    assert!(
        check.detail.contains("not a real directory"),
        "{}",
        check.detail
    );
    assert!(
        check.detail.contains("no automatic backups"),
        "{}",
        check.detail
    );
    // Prune: an error, nothing deleted.
    let err = prune(&f.layout, 1, false).unwrap_err();
    assert!(err.to_string().contains("not a real directory"), "{err}");
    assert!(outside.join("2026-12-01T00-00-00-000Z/data").exists());
    assert!(outside.join("2026-12-02T00-00-00-000Z/data").exists());
    // The same for the database's own backups directory.
    fs::remove_file(base.join("setup")).unwrap();
    fs::remove_dir_all(&f.db_backups).unwrap();
    std::os::unix::fs::symlink(&outside, &f.db_backups).unwrap();
    assert!(prune(&f.layout, 1, false).is_err());
}

#[test]
fn an_unknown_database_size_skips_the_comparison() {
    let f = fixture();
    populate(&f);
    let check = backups_check(&f.layout, None);
    assert_eq!(check.status, CheckStatus::Pass, "{}", check.detail);
    assert!(
        check.detail.contains("database size unknown"),
        "{}",
        check.detail
    );
}

#[test]
fn an_unreadable_configuration_is_a_warning_not_silence() {
    let f = fixture();
    fs::write(f.layout.config_path(), "not = [valid").unwrap();
    let check = backups_check(&f.layout, Some(1));
    assert_eq!(check.status, CheckStatus::Warn);
    assert!(
        check.detail.starts_with("cannot read backups"),
        "{}",
        check.detail
    );
}

#[cfg(unix)]
#[test]
fn a_failed_deletion_is_reported_and_the_rest_goes_on() {
    use std::os::unix::fs::PermissionsExt;
    let f = fixture();
    populate(&f);
    // Lock the parent of the setup runs: the two surplus setup runs cannot go.
    let setup = f.layout.state_dir().join("backups/setup");
    fs::set_permissions(&setup, fs::Permissions::from_mode(0o555)).unwrap();
    let probe = setup.join("probe");
    let locked = fs::create_dir(&probe).is_err(); // false when running as root
    let report = prune(&f.layout, 1, false);
    fs::set_permissions(&setup, fs::Permissions::from_mode(0o755)).unwrap();
    let report = report.unwrap();
    if !locked {
        return; // root ignores permissions; nothing to prove here
    }
    assert_eq!(report.failed.len(), 2, "{report:?}");
    // Other kinds were still pruned, and failures cost no bytes_freed.
    assert!(
        !f.db_backups
            .join("pre-restore-20261201T000000000Z.db")
            .exists()
    );
    assert!(
        report.deleted.iter().all(|p| !p.starts_with(&setup)),
        "{report:?}"
    );
    // 3 pre-migration (100) + 2 pre-restore (50) + 2 config (20); the two
    // setup runs (10 each) failed and are not counted.
    assert_eq!(report.bytes_freed, 300 + 100 + 40, "{report:?}");
}

#[cfg(unix)]
#[test]
fn an_unreadable_directory_is_reported_and_blocks_pruning() {
    use std::os::unix::fs::PermissionsExt;
    let f = fixture();
    populate(&f);
    let setup = f.layout.state_dir().join("backups/setup");
    fs::set_permissions(&setup, fs::Permissions::from_mode(0o000)).unwrap();
    let readable = fs::read_dir(&setup).is_ok(); // true as root
    let check = backups_check(&f.layout, Some(u64::MAX));
    let err = prune(&f.layout, 1, false);
    fs::set_permissions(&setup, fs::Permissions::from_mode(0o755)).unwrap();
    if readable {
        return;
    }
    assert_eq!(check.status, CheckStatus::Warn);
    assert!(check.detail.contains("cannot read"), "{}", check.detail);
    assert!(check.detail.contains("backups/setup"), "{}", check.detail);
    let err = err.unwrap_err().to_string();
    assert!(err.contains("backups/setup"), "{err}");
    // Nothing was deleted, in any kind.
    assert!(
        f.db_backups
            .join("pre-restore-20261201T000000000Z.db")
            .exists()
    );
    assert!(
        f.db_backups
            .join("pre-migration-v13-to-v14-20261201T000000000Z.db")
            .exists()
    );
}
