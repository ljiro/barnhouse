# Changelog fragments

Each task writes its user-visible changes here instead of editing `CHANGELOG.md`, so parallel branches do not conflict. At release, the
orchestrator folds every fragment into `CHANGELOG.md` under the release heading and deletes the fragments.

## Format

One file per task: `changelog.d/<task-id>.md`, for example `changelog.d/41a.md`. It contains one or more of these level-3 headings, each
followed by `- ` bullets written like the existing `CHANGELOG.md` entries:

```markdown
### Added
- ...

### Changed
- ...

### Fixed
- ...

### Removed
- ...

### Deprecated
- ...

### Upgrade notes
- ...
```

Only those headings are allowed. Check a fragment with:

```sh
python3 -I -B scripts/check-changelog-fragments.py
```

Run it before committing a fragment (it is not part of `cargo test`).
