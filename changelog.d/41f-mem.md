### Changed
- A full index keeps the set of tracked paths it uses to verify file freshness in one sorted buffer instead of a `HashSet<String>`: the cold index of a 100,000-file repository peaks at a lower memory use, and which files are verified is unchanged (ADR 0070).
