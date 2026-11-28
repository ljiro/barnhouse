# Security Policy

## Reporting a vulnerability

Please report vulnerabilities privately through the repository's GitHub
security advisory form ("Report a vulnerability"). Do not open public issues
for security problems. We aim to acknowledge reports within 5 business days.

## Security model (summary)

Barnhouse is local-first. By default it:

- opens no network listeners;
- uploads nothing;
- keeps operational state in `<workspace>/.barnhouse/` (ignored by Git);
- canonicalizes paths and refuses state directories that resolve outside the
  workspace root (symlink-escape defence);
- never overwrites an existing workspace configuration;
- treats `barnhouse doctor` as strictly read-only.

Command execution, worktrees, MCP input validation and approvals arrive in
later milestones; see [docs/security/threat-model.md](docs/security/threat-model.md)
for the full model and its current implementation status.
