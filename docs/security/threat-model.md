# Threat model and security tests

Spec §10 lists the security requirements. Status per requirement:

| # | Requirement | Status |
|---|---|---|
| 1 | Canonicalize paths; defend against traversal and symlink escapes | **Partial (M1)**: workspace root canonicalized; state dirs must resolve inside root; config storage paths must be relative without `..`. Repository scopes in M2. |
| 2 | Scope operations to registered repositories | M2 |
| 3 | Read-only mode | **Partial (M1)**: read-only store mode used by `doctor` |
| 4 | Command allowlists | M9 |
| 5 | Approval for merges/destructive ops | M8–M9 |
| 6 | Isolated worktrees | M9 |
| 7 | Preserve user modifications | **M1**: `init` never overwrites config; existing dirs untouched |
| 8 | Exclude secrets; redact logs | **Partial (M1)**: logging policy, no source content logged. Redaction in M3 |
| 9 | Validate every MCP request | M7 |
| 10 | No network listeners by default | **M1**: none exist |
| 11 | No shell string execution | **M1**: no command execution exists |
| 12 | No source upload via sync | M11 |

## Security tests in M1

- `barnhouse-workspace`: `refuses_symlinked_state_dir_escaping_root`, `config_is_never_overwritten`
- `barnhouse-config`: rejects absolute / `..` storage paths
- `barnhouse-shared`: slug IDs reject `/`, `..`, control characters
- CLI: `reinit_exits_5_and_preserves_config`, `doctor_detects_missing_database_without_recreating_it`
