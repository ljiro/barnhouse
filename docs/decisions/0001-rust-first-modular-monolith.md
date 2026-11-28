# ADR 0001: Rust-first modular monolith

- Status: accepted
- Date: 2026-11-28

## Context

The specification (§2) replaces a TypeScript-first core with Rust to control
CPU-bound indexing, hashing, concurrency and memory.

## Decision

A single Cargo workspace of small crates; one process per runtime mode (CLI,
MCP stdio, optional daemon). All adapters call the same application services.
Crates are introduced only when the milestone that needs them begins.

## Consequences

- Performance is a hypothesis to be verified with benchmarks (spec §11), not a claim.
- Crate boundaries enforce layering at compile time.
