# ADR 0003: Strict, versioned TOML configuration

- Status: accepted
- Date: 2026-11-28

## Decision

`.barnhouse/config.toml` carries a required integer `version` (currently 1).
The version is checked before schema parsing so newer/unknown files produce a
clear version error. Unknown keys are rejected (`deny_unknown_fields`).
Omitted sections take documented safe defaults (approvals required, local
storage). Semantic validation reports **all** problems with dotted key paths.
A JSON Schema is generated from the Rust types and committed at
`schemas/config.v1.schema.json`; a test fails if it drifts.

Future versions get explicit migration functions; Barnhouse never silently
rewrites a user's configuration.
