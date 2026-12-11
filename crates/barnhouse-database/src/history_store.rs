//! SQLite implementation of [`HistoryStore`]: commit history per repository
//! with a contentless FTS5 index of commit search terms (migration 0015).
//!
//! Scoring: a matching commit scores `-bm25(history_fts)` (subject and body
//! weighted equally) times `0.5^(age_days / half_life_days)`, where the age
//! is measured from the newest stored commit of the same repository, so
//! scores do not depend on the wall clock. Each repository keeps its best
//! `commits` commits (ties: newer first, then sha); every current-snapshot
//! file they touched becomes a hit with the commit's score. BM25 statistics
//! are pooled over every stored commit (as for content search), so one
//! repository's scores move when another's history is replaced; a history
//! replaced twice scores exactly like one written once.

use std::collections::{BTreeMap, BTreeSet};

use barnhouse_domain::RepositoryId;
use barnhouse_domain::history::{HistoryGate, HistoryHit, HistoryQuery, StoredCommit};
use barnhouse_domain::ports::{HistoryStore, StoreError};
use barnhouse_shared::Timestamp;
use rusqlite::types::Value;
use rusqlite::{OptionalExtension, params, params_from_iter};

use crate::store::{SqliteStore, backend, retry_schema_change};

const SECONDS_PER_DAY: f64 = 86_400.0;

/// Quote a term for an FTS5 MATCH expression (no operators leak through).
fn fts_term(term: &str) -> String {
    format!("\"{}\"", term.replace('"', "\"\""))
}

struct Candidate {
    id: i64,
    repository_id: String,
    sha: String,
    subject: String,
    committed_at: i64,
    newest: i64,
    relevance: f64,
}

impl HistoryStore for SqliteStore {
    fn replace_history(
        &self,
        repo: &RepositoryId,
        head_sha: &str,
        commits: &[StoredCommit],
        read_ms: u64,
    ) -> Result<(), StoreError> {
        let tx = self.write_tx()?;
        // Commit files cascade; full-text rows follow through the trigger.
        tx.execute(
            "DELETE FROM history_commits WHERE repository_id = ?1",
            [repo.as_str()],
        )
        .map_err(backend)?;
        {
            let mut commit = tx
                .prepare_cached(
                    "INSERT INTO history_commits (repository_id, sha, committed_at, subject)
                     VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT (repository_id, sha) DO NOTHING",
                )
                .map_err(backend)?;
            let mut fts = tx
                .prepare_cached(
                    "INSERT INTO history_fts (rowid, subject, body) VALUES (?1, ?2, ?3)",
                )
                .map_err(backend)?;
            let mut file = tx
                .prepare_cached(
                    "INSERT OR IGNORE INTO history_commit_files (commit_id, path) VALUES (?1, ?2)",
                )
                .map_err(backend)?;
            for c in commits {
                let inserted = commit
                    .execute(params![repo.as_str(), c.sha, c.committed_at, c.subject])
                    .map_err(backend)?;
                if inserted == 0 {
                    continue; // a duplicate sha: keep the first
                }
                let id = tx.last_insert_rowid();
                fts.execute(params![id, c.subject_terms, c.body_terms])
                    .map_err(backend)?;
                for path in &c.paths {
                    file.execute(params![id, path]).map_err(backend)?;
                }
            }
        }
        let count: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM history_commits WHERE repository_id = ?1",
                [repo.as_str()],
                |r| r.get(0),
            )
            .map_err(backend)?;
        tx.execute(
            "INSERT INTO history_state (repository_id, head_sha, commit_count, read_ms, read_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (repository_id) DO UPDATE SET head_sha = excluded.head_sha,
                 commit_count = excluded.commit_count, read_ms = excluded.read_ms,
                 read_at = excluded.read_at",
            params![
                repo.as_str(),
                head_sha,
                count,
                i64::try_from(read_ms).unwrap_or(i64::MAX),
                Timestamp::now().to_rfc3339()
            ],
        )
        .map_err(backend)?;
        tx.commit().map_err(backend)
    }

    fn history_head(&self, repo: &RepositoryId) -> Result<Option<String>, StoreError> {
        self.conn
            .query_row(
                "SELECT head_sha FROM history_state WHERE repository_id = ?1",
                [repo.as_str()],
                |r| r.get(0),
            )
            .optional()
            .map_err(backend)
    }

    fn history_read_ms(&self, repo: &RepositoryId) -> Result<Option<u64>, StoreError> {
        let ms: Option<i64> = self
            .conn
            .query_row(
                "SELECT read_ms FROM history_state WHERE repository_id = ?1",
                [repo.as_str()],
                |r| r.get(0),
            )
            .optional()
            .map_err(backend)?;
        Ok(ms.map(|m| u64::try_from(m).unwrap_or(0)))
    }

    fn search_history(&self, q: &HistoryQuery) -> Result<Vec<HistoryHit>, StoreError> {
        retry_schema_change(|| self.search_history_once(q))
    }

    fn change_frequency(
        &self,
        repo: &RepositoryId,
        paths: &[String],
        half_life_days: f64,
        max_commit_files: u32,
    ) -> Result<BTreeMap<String, f64>, StoreError> {
        retry_schema_change(|| {
            self.change_frequency_once(repo, paths, half_life_days, max_commit_files)
        })
    }
}

impl SqliteStore {
    fn search_history_once(&self, q: &HistoryQuery) -> Result<Vec<HistoryHit>, StoreError> {
        let terms: Vec<String> = q
            .terms
            .iter()
            .filter(|t| !t.trim().is_empty())
            .map(|t| fts_term(t))
            .collect();
        if terms.is_empty() || q.commits == 0 {
            return Ok(Vec::new());
        }
        let passed = q
            .gate
            .as_ref()
            .map(|g| self.specific_repositories(g, q.commits))
            .transpose()?;
        // The staleness gate: only histories read at the commit of the
        // repository's current snapshot, and never unregistered repositories.
        let mut params = vec![Value::Text(terms.join(" OR "))];
        // Each repository's newest commit time is computed once (one pass
        // over `history_commits`), not once per matching row.
        let mut sql = String::from(
            "WITH newest (repository_id, committed_at) AS MATERIALIZED (
                 SELECT repository_id, MAX(committed_at) FROM history_commits
                 GROUP BY repository_id
             )
             SELECT c.id, c.repository_id, c.sha, c.subject, c.committed_at,
                    n.committed_at, -bm25(history_fts)
             FROM history_fts
             JOIN history_commits c ON c.id = history_fts.rowid
             JOIN newest n ON n.repository_id = c.repository_id
             JOIN history_state h ON h.repository_id = c.repository_id
             JOIN repositories r ON r.id = c.repository_id AND r.status <> 'unregistered'
             JOIN index_snapshots s ON s.id = r.current_snapshot_id AND s.commit_sha = h.head_sha
             WHERE history_fts MATCH ?",
        );
        if !q.repositories.is_empty() {
            sql.push_str(&format!(
                " AND c.repository_id IN ({})",
                vec!["?"; q.repositories.len()].join(", ")
            ));
            params.extend(
                q.repositories
                    .iter()
                    .map(|r| Value::Text(r.as_str().to_owned())),
            );
        }
        let mut stmt = self.conn.prepare_cached(&sql).map_err(backend)?;
        let rows = stmt
            .query_map(params_from_iter(params), |r| {
                Ok(Candidate {
                    id: r.get(0)?,
                    repository_id: r.get(1)?,
                    sha: r.get(2)?,
                    subject: r.get(3)?,
                    committed_at: r.get(4)?,
                    newest: r.get(5)?,
                    relevance: r.get(6)?,
                })
            })
            .map_err(backend)?;
        let mut by_repo: BTreeMap<String, Vec<(f64, Candidate)>> = BTreeMap::new();
        for row in rows {
            let c = row.map_err(backend)?;
            let score = c.relevance * decay(c.newest - c.committed_at, q.half_life_days);
            by_repo
                .entry(c.repository_id.clone())
                .or_default()
                .push((score, c));
        }
        drop(stmt);
        if let Some(passed) = &passed {
            by_repo.retain(|repo, _| passed.contains(repo));
        }

        let mut paths = self
            .conn
            .prepare_cached(
                "SELECT cf.path FROM history_commit_files cf
                 JOIN repositories r ON r.id = ?2
                 JOIN index_snapshots s ON s.id = r.current_snapshot_id
                 JOIN files f ON f.repository_id = r.id AND f.path = cf.path
                 JOIN snapshot_files sf ON sf.file_id = f.id
                      AND sf.snapshot_id = s.membership_id
                 WHERE cf.commit_id = ?1
                 ORDER BY cf.path",
            )
            .map_err(backend)?;
        let mut hits = Vec::new();
        for (repo, mut commits) in by_repo {
            commits.sort_by(|(a, ca), (b, cb)| {
                b.total_cmp(a)
                    .then(cb.committed_at.cmp(&ca.committed_at))
                    .then_with(|| ca.sha.cmp(&cb.sha))
            });
            commits.truncate(q.commits as usize);
            let repository_id = RepositoryId::new(&repo)
                .map_err(|_| StoreError::Corrupt(format!("repository id `{repo}`")))?;
            for (rank, (score, c)) in commits.into_iter().enumerate() {
                let found = paths
                    .query_map(params![c.id, repo], |r| r.get::<_, String>(0))
                    .map_err(backend)?;
                for path in found {
                    hits.push(HistoryHit {
                        repository_id: repository_id.clone(),
                        path: path.map_err(backend)?,
                        commit_sha: c.sha.clone(),
                        subject: c.subject.clone(),
                        score,
                        commit_rank: u32::try_from(rank + 1).unwrap_or(u32::MAX),
                    });
                }
            }
        }
        hits.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.repository_id.as_str().cmp(b.repository_id.as_str()))
                .then_with(|| a.path.cmp(&b.path))
                .then_with(|| a.commit_rank.cmp(&b.commit_rank))
        });
        Ok(hits)
    }
}

impl SqliteStore {
    fn change_frequency_once(
        &self,
        repo: &RepositoryId,
        paths: &[String],
        half_life_days: f64,
        max_commit_files: u32,
    ) -> Result<BTreeMap<String, f64>, StoreError> {
        let mut out = BTreeMap::new();
        if paths.is_empty() || half_life_days <= 0.0 {
            return Ok(out);
        }
        // The same staleness gate as `search_history`: history read at the
        // commit of the current snapshot, for a registered repository.
        let newest: Option<i64> = self
            .conn
            .prepare_cached(
                "SELECT (SELECT MAX(committed_at) FROM history_commits
                          WHERE repository_id = r.id)
                 FROM history_state h
                 JOIN repositories r ON r.id = h.repository_id AND r.status <> 'unregistered'
                 JOIN index_snapshots s ON s.id = r.current_snapshot_id AND s.commit_sha = h.head_sha
                 WHERE h.repository_id = ?1",
            )
            .map_err(backend)?
            .query_row([repo.as_str()], |r| r.get(0))
            .optional()
            .map_err(backend)?
            .flatten();
        let Some(newest) = newest else {
            return Ok(out);
        };
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT c.committed_at FROM history_commit_files cf
                 JOIN history_commits c ON c.id = cf.commit_id
                 WHERE c.repository_id = ?1 AND cf.path = ?2
                   AND (SELECT COUNT(*) FROM history_commit_files x
                        WHERE x.commit_id = c.id) <= ?3",
            )
            .map_err(backend)?;
        for path in paths {
            let times = stmt
                .query_map(params![repo.as_str(), path, max_commit_files], |r| {
                    r.get::<_, i64>(0)
                })
                .map_err(backend)?;
            let mut sum = 0.0;
            for t in times {
                sum += decay(newest - t.map_err(backend)?, Some(half_life_days));
            }
            if sum > 0.0 {
                out.insert(path.clone(), sum);
            }
        }
        Ok(out)
    }

    /// Repositories passing the gate: one of its terms matches some of their
    /// commits, and either no more than are kept or a small enough share.
    fn specific_repositories(
        &self,
        gate: &HistoryGate,
        commits: u32,
    ) -> Result<BTreeSet<String>, StoreError> {
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT c.repository_id, COUNT(*),
                        (SELECT COUNT(*) FROM history_commits a
                         WHERE a.repository_id = c.repository_id)
                 FROM history_fts
                 JOIN history_commits c ON c.id = history_fts.rowid
                 WHERE history_fts MATCH ?1
                 GROUP BY c.repository_id",
            )
            .map_err(backend)?;
        let mut passed = BTreeSet::new();
        for term in gate.terms.iter().filter(|t| !t.trim().is_empty()) {
            let rows = stmt
                .query_map([fts_term(term)], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                    ))
                })
                .map_err(backend)?;
            for row in rows {
                let (repository, matching, stored) = row.map_err(backend)?;
                if is_specific(matching, stored, commits, gate.max_share) {
                    passed.insert(repository);
                }
            }
        }
        Ok(passed)
    }
}

#[allow(clippy::cast_precision_loss)]
fn is_specific(matching: i64, stored: i64, commits: u32, max_share: f64) -> bool {
    matching <= i64::from(commits) || matching as f64 <= max_share * stored as f64
}

/// `0.5^(age_days / half_life_days)`; 1 without a (positive) half-life.
pub(crate) fn decay(age_seconds: i64, half_life_days: Option<f64>) -> f64 {
    match half_life_days {
        Some(h) if h > 0.0 => {
            #[allow(clippy::cast_precision_loss)]
            let age_days = age_seconds.max(0) as f64 / SECONDS_PER_DAY;
            0.5_f64.powf(age_days / h)
        }
        _ => 1.0,
    }
}

#[cfg(test)]
#[path = "history_store_tests.rs"]
mod tests;
