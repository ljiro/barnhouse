# Security Policy

## Reporting a vulnerability

Please report vulnerabilities privately through the repository's GitHub
security advisory form ("Report a vulnerability"). Do not open public issues
for security problems. We aim to acknowledge reports within 5 business days.

## Security model (summary)

Barnhouse is local-first. By default it:

- opens no network listeners;
- uploads nothing, and makes network requests only when you run
  `barnhouse memory capture reviews` (through your own `gh` login);
- keeps operational state in `<workspace>/.barnhouse/` (ignored by Git);
- canonicalizes paths and refuses state directories that resolve outside the
  workspace root (symlink-escape defence);
- never overwrites an existing workspace configuration;
- treats `barnhouse doctor` as strictly read-only;
- deletes files in one place only: `barnhouse db maintain --prune-backups`, on explicit request, removes Barnhouse's own automatic backups (pre-migration, pre-restore, setup, config) in the three known directories, matched by exact name shape (a file saved there under exactly such a name would be pruned), skipping symbolic links, always keeping the newest of each kind (`--dry-run` lists them first). Ancestor directories are not checked for links, and the check-then-delete is not atomic; this assumes no hostile local writer to `.barnhouse/`.

Barnhouse never edits source files or runs commands on behalf of agents. It
changes agent settings only through `barnhouse setup`, after showing the
exact diff and asking, and keeps a backup.
Database migrations are preceded by automatic backups. The MCP server is stdio
only, validates every request, and identifies callers as agents who can
propose memories but never approve them. Claude Code hooks fail open and store
paths, never prompts, transcripts or file contents. See
[docs/security/threat-model.md](docs/security/threat-model.md) for the full
model and its current implementation status.
