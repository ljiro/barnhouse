//! SQLite adapter for Barnhouse storage ports.
//!
//! SQLite-specific types never leave this crate: callers see only the
//! `barnhouse_domain::ports` traits and [`StoreError`].
//!
//! Connection policy (revisit only with benchmark evidence):
//! - `foreign_keys = ON`
//! - `journal_mode = WAL` (read/write connections)
//! - `synchronous = FULL` (durability first)
//! - `busy_timeout = 5000 ms`
//! - `trusted_schema = OFF`

mod access_prior;
mod agent_store;
mod backup;
mod context_store;
mod diag;
mod history_store;
mod index_store;
mod maintenance;
#[cfg(test)]
mod maintenance_race_tests;
mod memory_store;
mod migrations;
mod retention;
mod search_store;
mod store;

pub use backup::{BACKUP_DIR, automatic_backup_path};
pub use migrations::{LATEST_VERSION, MIGRATIONS, Migration};
pub use store::{SqliteStore, SqliteStoreProvider};
