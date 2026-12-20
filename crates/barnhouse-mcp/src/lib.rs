//! Barnhouse MCP server: the Model Context Protocol over stdio, as a thin
//! adapter over the application services (the same ones the CLI uses).
//!
//! - Transport: newline-delimited JSON-RPC 2.0 on stdin/stdout; logs go to
//!   stderr. No network listener.
//! - Protocol: the `initialize` handshake (2024-11-05 to 2025-11-25) and
//!   per-request `_meta` versioning (2026-07-28).
//! - Tools read workspace state or record proposals, packets and feedback in
//!   the Barnhouse database. None modifies source files, Git state or
//!   configuration, runs commands from request input, or approves memories:
//!   callers are identified as agents, and only humans approve.

mod args;
pub mod jsonrpc;
mod prompts;
mod rules;
mod server;
mod slim;
mod terse;
mod tools;

pub use rules::AGENT_RULES;
pub use server::{
    INSTRUCTIONS, LEGACY_VERSIONS, MODERN_VERSIONS, Server, ServerOptions, agent_id, serve,
};
pub use tools::{Access, MAX_RESULT_BYTES, TOOLS, ToolDef, Tools};

#[cfg(test)]
mod tests;
