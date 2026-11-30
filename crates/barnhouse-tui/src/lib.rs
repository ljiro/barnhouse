//! Barnhouse terminal interfaces over the application services:
//!
//! - [`dashboard`]: a full-screen view of the workspace (`barnhouse ui`).
//! - [`shell`]: an interactive prompt with slash commands whose results
//!   print inline (`barnhouse shell`).
//!
//! Both are local, deterministic and model-free. They act as the local
//! human (like the CLI): the only changes they make are approving or
//! rejecting memories, which the services record and audit.

pub mod dashboard;
pub mod data;
pub mod shell;
pub mod views;

pub use data::Services;

#[cfg(test)]
mod tests;
