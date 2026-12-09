//! Reads that load their schema while `db maintain` compacts (ADR 0049).
//!
//! Connecting a full-text table prepares a statement while the outer one is
//! being prepared; a `VACUUM` or `PRAGMA optimize` committing in between made
//! the read fail with `SQLITE_SCHEMA` (`vtable constructor failed: <table>`).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use barnhouse_domain::WorkspaceId;
use barnhouse_domain::history::HistoryQuery;
use barnhouse_domain::memory::MemoryQuery;
use barnhouse_domain::ports::{HistoryStore, MemoryStore, OpenMode, SearchStore, StoreError};
use barnhouse_domain::search::{ContentQuery, StoreSearch};

use crate::store::SqliteStore;

/// Every read path that touches a full-text table, once.
fn search_everything(store: &SqliteStore) -> Result<(), StoreError> {
    let terms = vec!["module".to_owned()];
    store.search_content(&ContentQuery {
        terms: terms.clone(),
        limit: 5,
        ..ContentQuery::default()
    })?;
    store.search_symbols(&StoreSearch {
        terms: terms.clone(),
        limit: 5,
        ..StoreSearch::default()
    })?;
    store.search_files(&StoreSearch {
        terms: terms.clone(),
        limit: 5,
        ..StoreSearch::default()
    })?;
    store.search_history(&HistoryQuery {
        terms,
        commits: 3,
        ..HistoryQuery::default()
    })?;
    store.search_memories(
        &WorkspaceId::new("w").unwrap(),
        &MemoryQuery {
            text: Some("module".to_owned()),
            limit: 5,
            ..MemoryQuery::default()
        },
    )?;
    Ok(())
}

#[test]
fn searches_survive_vacuum_and_optimize_in_a_loop() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("b.db");
    drop(SqliteStore::open(&db, OpenMode::CreateIfMissing).unwrap());
    let stop = Arc::new(AtomicBool::new(false));
    // Each reader opens a connection per round, as a hook or CLI call does,
    // so every round loads the schema and connects the full-text tables.
    let readers: Vec<_> = [
        OpenMode::ReadOnly,
        OpenMode::ExistingOnly,
        OpenMode::ReadOnly,
        OpenMode::ExistingOnly,
    ]
    .into_iter()
    .map(|mode| {
        let (db, stop) = (db.clone(), stop.clone());
        thread::spawn(move || {
            let (mut rounds, mut errors) = (0u32, Vec::new());
            while !stop.load(Ordering::Relaxed) {
                let result =
                    SqliteStore::open(&db, mode).and_then(|store| search_everything(&store));
                rounds += 1;
                if let Err(e) = result {
                    errors.push(e.to_string());
                }
            }
            (rounds, errors)
        })
    })
    .collect();

    let end = Instant::now() + Duration::from_secs(10);
    let mut compactions = 0;
    while Instant::now() < end {
        let store = SqliteStore::open(&db, OpenMode::ExistingOnly).unwrap();
        store
            .conn
            .execute_batch(
                "PRAGMA wal_checkpoint(TRUNCATE); VACUUM; PRAGMA optimize; \
                 PRAGMA wal_checkpoint(TRUNCATE);",
            )
            .unwrap();
        compactions += 1;
    }
    stop.store(true, Ordering::Relaxed);
    for reader in readers {
        let (rounds, errors) = reader.join().unwrap();
        assert!(
            errors.is_empty(),
            "{} of {rounds} rounds failed during {compactions} compactions: {:?}",
            errors.len(),
            errors.first()
        );
    }
}
