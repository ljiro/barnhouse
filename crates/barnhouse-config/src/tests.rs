use std::path::Path;

use barnhouse_shared::Slug;

use super::*;

const SPEC_EXAMPLE: &str = r#"
version = 1

[workspace]
id = "main-workspace"
name = "Main Software Workspace"

[storage]
mode = "local"
database = ".barnhouse/state/barnhouse.db"
cache = ".barnhouse/cache"

[indexing]
incremental = true
watch_files = true
max_parallel_parsers = 4
max_file_size_bytes = 2000000
ignore = ["node_modules", "vendor", "dist", "build", "coverage", ".git", ".next", "target"]

[context]
default_token_budget = 8000
max_token_budget = 20000
include_provenance = true

[orchestration]
max_parallel_agents = 2
require_plan_approval = true
require_merge_approval = true

[[repositories]]
id = "frontend"
path = "./frontend"
role = "user-interface"
languages = ["typescript", "javascript"]

[[repositories]]
id = "backend"
path = "./backend"
role = "api-service"
languages = ["typescript"]

[[repositories]]
id = "auth-service"
path = "./auth-service"
role = "authentication"
"#;

fn origin() -> &'static Path {
    Path::new("config.toml")
}

#[test]
fn parses_specification_example() {
    let cfg = parse(SPEC_EXAMPLE, origin()).unwrap();
    assert_eq!(cfg.workspace.id, "main-workspace");
    assert_eq!(cfg.repositories.len(), 3);
    assert_eq!(cfg.repositories[2].role.as_deref(), Some("authentication"));
    assert!(cfg.repositories[2].languages.is_empty());
}

#[test]
fn minimal_config_gets_safe_defaults() {
    let cfg = parse(
        "version = 1\n[workspace]\nid = \"w\"\nname = \"W\"\n",
        origin(),
    )
    .unwrap();
    assert_eq!(cfg.storage, StorageConfig::default());
    assert!(cfg.orchestration.is_none());
    assert!(cfg.context.is_none());
    assert!(cfg.warnings().is_empty(), "{:?}", cfg.warnings());
}

#[test]
fn default_config_round_trips() {
    let cfg = Config::new(&Slug::new("dev").unwrap(), "Dev Workspace");
    let text = to_toml_string(&cfg).unwrap();
    let back = parse(&text, origin()).unwrap();
    assert_eq!(back, cfg);
}

#[test]
fn config_with_repositories_round_trips() {
    let cfg = parse(SPEC_EXAMPLE, origin()).unwrap();
    let back = parse(&to_toml_string(&cfg).unwrap(), origin()).unwrap();
    assert_eq!(back, cfg);
}

#[test]
fn missing_version_is_reported() {
    let err = parse("[workspace]\nid = \"w\"\nname = \"W\"\n", origin()).unwrap_err();
    assert!(matches!(err, ConfigError::MissingVersion { .. }), "{err}");
}

#[test]
fn newer_version_is_rejected_with_upgrade_hint() {
    let err = parse("version = 2\n", origin()).unwrap_err();
    assert!(err.to_string().contains("upgrade Barnhouse"), "{err}");
}

#[test]
fn non_integer_version_is_rejected() {
    let err = parse("version = \"1\"\n", origin()).unwrap_err();
    assert_eq!(err.diagnostics()[0].key, "version");
}

#[test]
fn unknown_keys_are_rejected() {
    let err = parse(
        "version = 1\n[workspace]\nid = \"w\"\nname = \"W\"\n[indexing]\nmax_parsers = 3\n",
        origin(),
    )
    .unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("max_parsers"), "{msg}");
}

#[test]
fn syntax_errors_are_reported() {
    let err = parse("version = 1\n[workspace\n", origin()).unwrap_err();
    assert!(matches!(err, ConfigError::Syntax { .. }), "{err}");
}

#[test]
fn collects_all_semantic_errors() {
    let text = r#"
version = 1
[workspace]
id = "Bad ID"
name = "  "
[storage]
database = "../outside.db"
cache = "/abs/cache"
[indexing]
max_parallel_parsers = 0
max_file_size_bytes = 0
ignore = [""]
[context]
default_token_budget = 30000
max_token_budget = 20000
[orchestration]
max_parallel_agents = 0
[[repositories]]
id = "a"
path = "./a"
[[repositories]]
id = "a"
path = "./a"
languages = ["Type Script"]
"#;
    let err = parse(text, origin()).unwrap_err();
    let keys: Vec<&str> = err.diagnostics().iter().map(|d| d.key.as_str()).collect();
    for expected in [
        "workspace.id",
        "workspace.name",
        "storage.database",
        "storage.cache",
        "indexing.max_parallel_parsers",
        "indexing.max_file_size_bytes",
        "indexing.ignore[0]",
        "context.default_token_budget",
        "orchestration.max_parallel_agents",
        "repositories[1].id",
        "repositories[1].path",
        "repositories[1].languages[0]",
    ] {
        assert!(keys.contains(&expected), "missing {expected} in {keys:?}");
    }
}

#[test]
fn storage_mode_must_be_known() {
    let err = parse(
        "version = 1\n[workspace]\nid = \"w\"\nname = \"W\"\n[storage]\nmode = \"cloud\"\n",
        origin(),
    )
    .unwrap_err();
    assert!(err.to_string().contains("cloud"), "{err}");
}

/// Contract test: the committed JSON Schema must match the Rust types.
/// Regenerate with `BARNHOUSE_UPDATE_SCHEMAS=1 cargo test -p barnhouse-config`.
#[test]
fn committed_json_schema_is_current() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/config.v1.schema.json");
    let generated = format!(
        "{}\n",
        serde_json::to_string_pretty(&json_schema()).unwrap()
    );
    if std::env::var_os("BARNHOUSE_UPDATE_SCHEMAS").is_some() {
        std::fs::write(&path, &generated).unwrap();
    }
    let committed = std::fs::read_to_string(&path).unwrap_or_default();
    assert_eq!(
        committed, generated,
        "schemas/config.v1.schema.json is stale; rerun with BARNHOUSE_UPDATE_SCHEMAS=1"
    );
}

#[test]
fn legacy_sections_parse_with_warnings() {
    let cfg = parse(SPEC_EXAMPLE, origin()).unwrap();
    let warnings = cfg.warnings();
    let keys: Vec<&str> = warnings.iter().map(|d| d.key.as_str()).collect();
    assert_eq!(keys, vec!["orchestration", "indexing.watch_files"]);
    // Re-serialization keeps the user's sections (configs are never pruned silently).
    let back = parse(&to_toml_string(&cfg).unwrap(), origin()).unwrap();
    assert!(back.orchestration.is_some() && back.context.is_some());
}

#[test]
fn new_configs_have_no_warnings_or_legacy_sections() {
    let cfg = Config::new(&Slug::new("dev").unwrap(), "Dev");
    let text = to_toml_string(&cfg).unwrap();
    assert!(!text.contains("[orchestration]"));
    assert!(!text.contains("[context]"));
    assert!(text.contains("watch_files = false"));
    assert!(cfg.warnings().is_empty());
}

#[test]
fn incremental_false_warns() {
    let cfg = parse(
        "version = 1\n[workspace]\nid = \"w\"\nname = \"W\"\n[indexing]\nincremental = false\n",
        origin(),
    )
    .unwrap();
    assert_eq!(cfg.warnings()[0].key, "indexing.incremental");
}

#[test]
fn ranking_weights_are_validated() {
    let text = "version = 1\n[workspace]\nid = \"w\"\nname = \"W\"\n[context.ranking]\nrelevance = 1.5\nfreshness = -0.1\n";
    let err = parse(text, origin()).unwrap_err();
    let keys: Vec<&str> = err.diagnostics().iter().map(|d| d.key.as_str()).collect();
    assert!(
        keys.contains(&"context.ranking.relevance") && keys.contains(&"context.ranking.freshness"),
        "{keys:?}"
    );
    let ok = "version = 1\n[workspace]\nid = \"w\"\nname = \"W\"\n[context]\ninclude_provenance = false\n[context.ranking]\nrelevance = 0.5\n";
    let cfg = parse(ok, origin()).unwrap();
    assert_eq!(cfg.context.as_ref().unwrap().ranking.relevance, 0.5);
    assert_eq!(
        cfg.context.as_ref().unwrap().ranking.freshness,
        0.20,
        "unset weights keep defaults"
    );
    assert_eq!(cfg.warnings()[0].key, "context.include_provenance");
}

#[test]
fn similar_commits_defaults_off_and_parses() {
    assert!(!ContextConfig::default().similar_commits);
    let head = "version = 1\n[workspace]\nid = \"w\"\nname = \"W\"\n";
    let cfg = parse(&format!("{head}[context]\nprompt_time = true\n"), origin()).unwrap();
    assert!(!cfg.context.as_ref().unwrap().similar_commits);
    let cfg = parse(
        &format!("{head}[context]\nsimilar_commits = true\n"),
        origin(),
    )
    .unwrap();
    assert!(cfg.context.as_ref().unwrap().similar_commits);
    assert!(cfg.warnings().is_empty());
    let text = to_toml_string(&cfg).unwrap();
    assert!(text.contains("similar_commits = true"), "{text}");
    assert_eq!(parse(&text, origin()).unwrap(), cfg);
}

#[test]
fn knowledge_backends_are_validated() {
    let head = "version = 1\n[workspace]\nid = \"w\"\nname = \"W\"\n";
    // Absolute on this platform.
    let command = if cfg!(windows) {
        r"C:\cbm\codebase-memory-mcp.exe"
    } else {
        "/opt/cbm/bin/codebase-memory-mcp"
    };
    let ok = format!(
        "{head}[knowledge]\nbackends = [\"codebase-memory\", \"native\"]\n[knowledge.codebase_memory]\ncommand = '{command}'\ntimeout_seconds = 10\n"
    );
    let cfg = parse(&ok, origin()).unwrap();
    assert_eq!(cfg.backend_order(), vec!["codebase-memory", "native"]);
    assert!(cfg.warnings().is_empty());

    let only_cbm = format!("{head}[knowledge]\nbackends = [\"codebase-memory\"]\n");
    let cfg = parse(&only_cbm, origin()).unwrap();
    assert_eq!(
        cfg.backend_order(),
        vec!["codebase-memory", "native"],
        "native is always the fallback"
    );
    let default = parse(head, origin()).unwrap();
    assert_eq!(default.backend_order(), vec!["native"]);

    let bad = format!(
        "{head}[knowledge]\nbackends = [\"graphdb\", \"native\", \"native\"]\n[knowledge.codebase_memory]\ncommand = \"bin/cbm\"\ntimeout_seconds = 0\n"
    );
    let err = parse(&bad, origin()).unwrap_err();
    let keys: Vec<&str> = err.diagnostics().iter().map(|d| d.key.as_str()).collect();
    for k in [
        "knowledge.backends[0]",
        "knowledge.backends[2]",
        "knowledge.codebase_memory.command",
        "knowledge.codebase_memory.timeout_seconds",
    ] {
        assert!(keys.contains(&k), "{k} missing from {keys:?}");
    }
}

#[test]
fn codebase_memory_settings_without_enabling_warn() {
    let text = "version = 1\n[workspace]\nid = \"w\"\nname = \"W\"\n[knowledge.codebase_memory]\ntimeout_seconds = 5\n";
    let cfg = parse(text, origin()).unwrap();
    assert_eq!(cfg.warnings()[0].key, "knowledge.codebase_memory");
}

#[test]
fn activity_limits_are_optional_and_bounded() {
    let base = "version = 1\n[workspace]\nid = \"w\"\nname = \"W\"\n";
    assert!(parse(base, origin()).unwrap().activity.is_none());
    let cfg = parse(
        &format!("{base}[activity]\nretention_days = 30\n"),
        origin(),
    )
    .unwrap();
    let a = cfg.activity.unwrap();
    assert_eq!((a.retention_days, a.max_entries), (30, 50_000));
    let err = parse(
        &format!("{base}[activity]\nretention_days = 0\nmax_entries = 10\n"),
        origin(),
    )
    .unwrap_err();
    let keys: Vec<&str> = err.diagnostics().iter().map(|d| d.key.as_str()).collect();
    assert_eq!(keys, ["activity.retention_days", "activity.max_entries"]);
}

#[test]
fn memory_index_defaults_off_and_parses() {
    assert!(!ContextConfig::default().memory_index);
    let head = "version = 1\n[workspace]\nid = \"w\"\nname = \"W\"\n";
    let cfg = parse(&format!("{head}[context]\nmemory_index = true\n"), origin()).unwrap();
    assert!(cfg.context.as_ref().unwrap().memory_index);
    assert!(cfg.warnings().is_empty());
}

#[test]
fn ranking_defaults_follow_adr_0036() {
    assert!(ContextConfig::default().one_pass_selection);
    assert!(!ContextConfig::default().similar_commits_gate);
    assert!(!ContextConfig::default().test_links);
    assert!(!ContextConfig::default().centred_snippets);
    assert!(!ContextConfig::default().early_stop);
}
