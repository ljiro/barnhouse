use std::fs;
use std::path::{Path, PathBuf};

use barnhouse_domain::RepositoryId;
use barnhouse_domain::memory::*;

use super::super::MemoryService;
use super::super::tests::{Fx, fixture, human, svc};
use super::*;
use crate::ErrorKind;

fn source(kind: SourceKind) -> MemorySource {
    MemorySource {
        kind: Some(kind),
        repository_id: Some(RepositoryId::new("backend").unwrap()),
        ..MemorySource::default()
    }
}

fn rich_draft() -> MemoryDraft {
    MemoryDraft {
        scope: MemoryScope::Repository {
            repository_id: RepositoryId::new("backend").unwrap(),
        },
        memory_type: MemoryType::TechnicalConstraint,
        category: MemoryCategory::Observed,
        title: "Users are looked up by id only".into(),
        content:
            "`UserService.find` takes an id.\n\n+++\nEmail lookups go through the auth service."
                .into(),
        confidence: Some(0.8),
        sources: vec![
            MemorySource {
                path: Some("src/users.ts".into()),
                lines: Some((1, 1)),
                ..source(SourceKind::File)
            },
            MemorySource {
                path: Some("src/users.ts".into()),
                symbol: Some("UserService".into()),
                ..source(SourceKind::Symbol)
            },
            MemorySource {
                kind: Some(SourceKind::Url),
                uri: Some("https://example.invalid/adr/7".into()),
                ..MemorySource::default()
            },
            MemorySource {
                kind: Some(SourceKind::Note),
                note: Some("agreed in review".into()),
                ..MemorySource::default()
            },
        ],
        supersedes: None,
    }
}

fn approve(f: &Fx, draft: MemoryDraft) -> MemoryRecord {
    let m = svc().propose(&f.layout, &human(), draft).unwrap().memory;
    svc()
        .decide(
            &f.layout,
            &human(),
            &m.id.to_string(),
            DecisionKind::Approve,
            None,
        )
        .unwrap()
}

fn export(f: &Fx, dir: &Path) -> ExportReport {
    svc()
        .export(
            &f.layout,
            &ExportOptions {
                directory: Some(dir.to_owned()),
                ..ExportOptions::default()
            },
        )
        .unwrap()
}

fn import(f: &Fx, dir: &Path) -> ImportReport {
    svc()
        .import(
            &f.layout,
            &ImportOptions {
                directory: Some(dir.to_owned()),
                dry_run: false,
            },
        )
        .unwrap()
}

fn outcomes(r: &ImportReport) -> Vec<ImportOutcome> {
    r.items.iter().map(|i| i.outcome).collect()
}

fn shared_dir(f: &Fx) -> PathBuf {
    f.root.parent().unwrap().join("shared")
}

#[test]
fn export_is_deterministic_and_round_trips() {
    let f = fixture();
    let m = approve(&f, rich_draft());
    let dir = shared_dir(&f);

    let first = export(&f, &dir);
    assert_eq!(first.created, vec![memory_file_name(&m.lineage_id)]);
    assert!(first.drift);
    let path = dir.join(memory_file_name(&m.lineage_id));
    let text = fs::read_to_string(&path).unwrap();
    assert!(
        text.starts_with("+++\n# Approved Barnhouse memory."),
        "{text}"
    );
    assert!(text.contains("type = \"technical_constraint\""), "{text}");
    assert!(
        text.contains("\n# Users are looked up by id only\n"),
        "{text}"
    );
    assert_eq!(text, render_memory_file(&m).unwrap());

    // A `+++` line in the content does not end the front matter.
    let parsed = parse_memory_file(&text).unwrap();
    assert_eq!(parsed.lineage, Some(m.lineage_id));
    assert!(same_knowledge(&parsed.draft, &m), "{:?}", parsed.draft);
    assert_eq!(
        parsed.draft.sources[0].content_hash,
        m.sources[0].content_hash
    );

    let again = export(&f, &dir);
    assert_eq!(again.unchanged, 1);
    assert!(!again.drift, "{again:?}");
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
}

#[test]
fn default_directory_and_check_mode() {
    let f = fixture();
    approve(&f, rich_draft());
    let check = svc()
        .export(
            &f.layout,
            &ExportOptions {
                check: true,
                ..ExportOptions::default()
            },
        )
        .unwrap();
    assert!(check.drift);
    assert_eq!(check.created.len(), 1);
    let dir = f.layout.context_dir().join(MEMORY_FILES_DIR);
    assert!(!dir.exists(), "check mode must not write");

    svc().export(&f.layout, &ExportOptions::default()).unwrap();
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    let check = svc()
        .export(
            &f.layout,
            &ExportOptions {
                check: true,
                ..ExportOptions::default()
            },
        )
        .unwrap();
    assert!(!check.drift);
}

#[test]
fn import_creates_proposals_that_keep_their_identity() {
    let a = fixture();
    let m = approve(&a, rich_draft());
    let dir = shared_dir(&a);
    export(&a, &dir);

    let b = fixture();
    let r = import(&b, &dir);
    assert_eq!(outcomes(&r), vec![ImportOutcome::Proposed], "{r:?}");
    let id = r.items[0].memory_id.unwrap();
    let proposal = svc().get(&b.layout, &id.to_string()).unwrap().memory;
    assert_eq!(
        proposal.status,
        MemoryStatus::Proposed,
        "never auto-approved"
    );
    assert_eq!(proposal.lineage_id, m.lineage_id);
    assert_eq!(proposal.author.kind, ActorKind::Barnhouse);
    assert!(same_knowledge(
        &parse_memory_file(&render_memory_file(&m).unwrap())
            .unwrap()
            .draft,
        &proposal
    ));

    assert_eq!(
        outcomes(&import(&b, &dir)),
        vec![ImportOutcome::AlreadyProposed]
    );
    svc()
        .decide(
            &b.layout,
            &human(),
            &id.to_string(),
            DecisionKind::Approve,
            None,
        )
        .unwrap();
    assert_eq!(outcomes(&import(&b, &dir)), vec![ImportOutcome::Unchanged]);

    // B's export writes the same file name and the same knowledge.
    let b_dir = shared_dir(&b);
    let report = export(&b, &b_dir);
    assert_eq!(report.created, vec![memory_file_name(&m.lineage_id)]);
}

#[test]
fn edited_files_become_proposed_changes_and_are_not_overwritten() {
    let f = fixture();
    let m = approve(&f, rich_draft());
    let dir = shared_dir(&f);
    export(&f, &dir);
    let path = dir.join(memory_file_name(&m.lineage_id));
    let edited = fs::read_to_string(&path)
        .unwrap()
        .replace("takes an id.", "takes an id or a handle.");
    fs::write(&path, &edited).unwrap();

    // Export leaves a file it does not know alone.
    let r = export(&f, &dir);
    assert_eq!(r.not_imported, vec![memory_file_name(&m.lineage_id)]);
    assert!(r.drift);
    assert_eq!(fs::read_to_string(&path).unwrap(), edited);

    let r = import(&f, &dir);
    assert_eq!(outcomes(&r), vec![ImportOutcome::ProposedChange], "{r:?}");
    assert!(
        r.items[0]
            .detail
            .as_deref()
            .unwrap()
            .contains("approved version 1")
    );
    let detail = svc().get(&f.layout, &m.lineage_id.to_string()).unwrap();
    assert_eq!(
        detail.approved_version_id,
        Some(m.id),
        "approved version kept"
    );
    let proposal = detail.history.last().unwrap();
    assert_eq!(proposal.version, 2);
    assert_eq!(proposal.base_version_id, Some(m.id));

    // While the change awaits approval, export keeps the file.
    let r = export(&f, &dir);
    assert_eq!(r.pending_approval, vec![memory_file_name(&m.lineage_id)]);
    assert_eq!(fs::read_to_string(&path).unwrap(), edited);

    // Rejected: export restores the approved version.
    svc()
        .decide(
            &f.layout,
            &human(),
            &proposal.id.to_string(),
            DecisionKind::Reject,
            Some("no".into()),
        )
        .unwrap();
    let r = export(&f, &dir);
    assert_eq!(r.updated, vec![memory_file_name(&m.lineage_id)]);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        render_memory_file(&m).unwrap()
    );
    fs::write(&path, &edited).unwrap();
    let r = import(&f, &dir);
    assert_eq!(outcomes(&r), vec![ImportOutcome::Outdated]);
    assert!(r.items[0].detail.as_deref().unwrap().contains("rejected"));
}

#[test]
fn duplicates_secrets_and_malformed_files() {
    let f = fixture();
    let m = approve(&f, rich_draft());
    let dir = shared_dir(&f);
    fs::create_dir_all(&dir).unwrap();

    // Same knowledge under a new name and without an id: a duplicate.
    let text = render_memory_file(&m).unwrap();
    let id_line = format!("id = \"{}\"\n", m.lineage_id);
    fs::write(dir.join("a-copy.md"), text.replace(&id_line, "")).unwrap();

    let secret = format!(
        "Staging uses DB_{}=correct-horse-battery-staple",
        "PASSWORD"
    );
    fs::write(
        dir.join("b-secret.md"),
        text.replace(&id_line, "")
            .replace("Email lookups go through the auth service.", &secret),
    )
    .unwrap();
    fs::write(
        dir.join("c-unknown-field.md"),
        text.replace("category = ", "colour = \"blue\"\ncategory = "),
    )
    .unwrap();
    fs::write(dir.join("d-no-title.md"), "+++\ntype = \"known_bug\"\ncategory = \"learned\"\nscope = \"workspace\"\n+++\n\nno heading\n").unwrap();
    fs::write(
        dir.join("e-session.md"),
        "+++\ntype = \"known_bug\"\ncategory = \"learned\"\nscope = \"session\"\n+++\n\n# T\n\nx\n",
    )
    .unwrap();
    fs::write(dir.join("README.md"), "# Shared memories\n").unwrap();

    let r = import(&f, &dir);
    assert_eq!(
        outcomes(&r),
        vec![
            ImportOutcome::Duplicate,
            ImportOutcome::Invalid,
            ImportOutcome::Invalid,
            ImportOutcome::Invalid,
            ImportOutcome::Invalid,
        ],
        "{r:#?}"
    );
    assert_eq!(r.ignored, vec!["README.md".to_owned()]);
    let detail = |i: usize| r.items[i].detail.clone().unwrap_or_default();
    assert!(detail(1).contains("credentials"), "{}", detail(1));
    assert!(detail(2).contains("colour"), "{}", detail(2));
    assert!(detail(3).contains("# <title>"), "{}", detail(3));
    assert!(detail(4).contains("session"), "{}", detail(4));
    let all = svc()
        .search(
            &f.layout,
            MemoryQuery {
                statuses: MemoryStatus::ALL.to_vec(),
                limit: 50,
                ..MemoryQuery::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(all.items.len(), 1, "nothing was stored");
}

#[test]
fn dry_run_stores_nothing() {
    let a = fixture();
    approve(&a, rich_draft());
    let dir = shared_dir(&a);
    export(&a, &dir);
    let b = fixture();
    let r = svc()
        .import(
            &b.layout,
            &ImportOptions {
                directory: Some(dir.clone()),
                dry_run: true,
            },
        )
        .unwrap();
    assert_eq!(outcomes(&r), vec![ImportOutcome::Proposed]);
    assert_eq!(outcomes(&import(&b, &dir)), vec![ImportOutcome::Proposed]);
}

#[test]
fn prune_removes_only_known_files() {
    let f = fixture();
    let old = approve(&f, rich_draft());
    let dir = shared_dir(&f);
    export(&f, &dir);
    // Somebody else's memory, not imported here.
    let mut other = rich_draft();
    other.title = "Another team's rule".into();
    let foreign = render_memory_file(&MemoryRecord {
        lineage_id: barnhouse_shared::Uid::new(),
        title: other.title.clone(),
        ..old.clone()
    })
    .unwrap();
    let foreign_name = format!("{}.md", barnhouse_shared::Uid::new());
    fs::write(dir.join(&foreign_name), foreign).unwrap();

    let mut newer = rich_draft();
    newer.title = "Users are looked up by id or handle".into();
    newer.supersedes = Some(old.lineage_id);
    let new = approve(&f, newer);

    let r = export(&f, &dir);
    assert_eq!(r.created, vec![memory_file_name(&new.lineage_id)]);
    assert_eq!(
        r.no_longer_approved,
        vec![memory_file_name(&old.lineage_id)]
    );
    assert_eq!(r.not_imported, vec![foreign_name.clone()]);

    let r = svc()
        .export(
            &f.layout,
            &ExportOptions {
                directory: Some(dir.clone()),
                prune: true,
                ..ExportOptions::default()
            },
        )
        .unwrap();
    assert_eq!(r.removed, vec![memory_file_name(&old.lineage_id)]);
    assert!(!dir.join(memory_file_name(&old.lineage_id)).exists());
    assert!(
        dir.join(&foreign_name).exists(),
        "unknown files are never removed"
    );
}

#[test]
fn refuses_operational_state_and_symlinks() {
    let f = fixture();
    let _m = approve(&f, rich_draft());
    let err = svc()
        .export(
            &f.layout,
            &ExportOptions {
                directory: Some(f.layout.state_dir().join("export")),
                ..ExportOptions::default()
            },
        )
        .unwrap_err();
    assert_eq!(err.kind(), ErrorKind::InvalidInput, "{err}");

    #[cfg(unix)]
    {
        let dir = shared_dir(&f);
        fs::create_dir_all(&dir).unwrap();
        let target = f.root.join("backend/src/users.ts");
        let before = fs::read_to_string(&target).unwrap();
        std::os::unix::fs::symlink(&target, dir.join(memory_file_name(&_m.lineage_id))).unwrap();
        let r = export(&f, &dir);
        assert_eq!(r.not_imported.len(), 1, "{r:?}");
        assert_eq!(fs::read_to_string(&target).unwrap(), before);
    }

    let missing = svc()
        .import(
            &f.layout,
            &ImportOptions {
                directory: Some(f.root.join("nope")),
                dry_run: false,
            },
        )
        .unwrap_err();
    assert_eq!(missing.kind(), ErrorKind::NotFound);
}

#[test]
fn glob_package_scopes_survive_export_and_import() {
    let f = fixture();
    let mut draft = rich_draft();
    draft.scope = MemoryScope::Package {
        repository_id: barnhouse_domain::RepositoryId::new("backend").unwrap(),
        path: "src/**/*.ts".into(),
    };
    let m = approve(&f, draft);
    let dir = shared_dir(&f);
    export(&f, &dir);
    let (parsed, warnings) = read_memory_dir(&dir).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(parsed[0].1.draft.scope, m.scope);
    assert_eq!(outcomes(&import(&f, &dir)), [ImportOutcome::Unchanged]);
}

/// The body of `write_file` before 42Q6 (temporary file and rename), kept to
/// compare against the shared helper.
fn write_file_old(dir: &Path, name: &str, text: &str) -> AppResult<()> {
    use std::io::Write as _;
    let path = dir.join(name);
    if fs::symlink_metadata(&path).is_ok_and(|m| !m.file_type().is_file()) {
        return Err(AppError::InvalidInput(format!(
            "{} is not a regular file; refusing to replace it",
            path.display()
        )));
    }
    let tmp = dir.join(format!(".{name}.tmp-old-{}", std::process::id()));
    let write = || -> std::io::Result<()> {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        fs::rename(&tmp, &path)
    };
    write().map_err(|e| {
        let _ = fs::remove_file(&tmp);
        io_error(&path, e)
    })
}

#[test]
fn write_file_matches_its_old_body() {
    let old_dir = tempfile::tempdir().unwrap();
    let new_dir = tempfile::tempdir().unwrap();
    let texts = ["", "plain", "ünï\u{1F600}\n+++\n", &"x".repeat(100_000)];
    for text in &texts {
        for d in [&old_dir, &new_dir] {
            fs::write(d.path().join("a.md"), "before").unwrap();
        }
        write_file_old(old_dir.path(), "a.md", text).unwrap();
        write_file(new_dir.path(), "a.md", text).unwrap();
        write_file_old(old_dir.path(), "fresh.md", text).unwrap();
        write_file(new_dir.path(), "fresh.md", text).unwrap();
        for n in ["a.md", "fresh.md"] {
            assert_eq!(
                fs::read(old_dir.path().join(n)).unwrap(),
                fs::read(new_dir.path().join(n)).unwrap()
            );
        }
    }
    // Refusals and errors are the same.
    for d in [&old_dir, &new_dir] {
        fs::create_dir(d.path().join("sub.md")).unwrap();
    }
    let e_old = write_file_old(old_dir.path(), "sub.md", "x").unwrap_err();
    let e_new = write_file(new_dir.path(), "sub.md", "x").unwrap_err();
    assert!(matches!(e_old, AppError::InvalidInput(_)));
    assert!(matches!(e_new, AppError::InvalidInput(_)));
    let missing = new_dir.path().join("nope");
    let e_new = write_file(&missing, "a.md", "x").unwrap_err();
    assert!(matches!(
        e_new,
        AppError::Workspace(WorkspaceError::Io { ref path, .. }) if *path == missing.join("a.md")
    ));
}

#[cfg(unix)]
#[test]
fn write_file_keeps_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md");
    fs::write(&path, "before").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    write_file(dir.path(), "a.md", "after").unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "after");
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
}
