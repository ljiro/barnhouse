//! CLI integration tests, one binary. `concurrency.rs` stays separate: it is
//! run repeatedly and serially by name.

mod agent;
mod cli;
mod codebase_memory;
mod common;
mod config;
mod context;
mod db;
mod index;
mod knowledge;
mod map;
mod mcp;
mod memory;
mod old_schema;
mod repo;
mod setup;
mod trust;
mod typed_flags;
