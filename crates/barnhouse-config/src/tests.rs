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
    let err = parse("version = 3\n", origin()).unwrap_err();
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
    for version in [1, 2] {
        let name = format!("schemas/config.v{version}.schema.json");
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(&name);
        let generated = format!(
            "{}\n",
            serde_json::to_string_pretty(&schema_for_version(version).unwrap()).unwrap()
        );
        if std::env::var_os("BARNHOUSE_UPDATE_SCHEMAS").is_some() {
            std::fs::write(&path, &generated).unwrap();
        }
        let committed = std::fs::read_to_string(&path).unwrap_or_default();
        assert_eq!(
            committed, generated,
            "{name} is stale; rerun with BARNHOUSE_UPDATE_SCHEMAS=1"
        );
    }
    assert!(schema_for_version(3).is_none());
}

#[test]
fn version_2_schema_lacks_the_removed_keys() {
    let v1 = schema_for_version(1).unwrap().to_string();
    let v2 = schema_for_version(2).unwrap();
    let text = v2.to_string();
    for key in migrate::REMOVED_IN_V2 {
        let last = key.rsplit('.').next().unwrap();
        assert!(v1.contains(&format!("\"{last}\"")), "{key} not in v1");
        assert!(!text.contains(&format!("\"{last}\"")), "{key} still in v2");
    }
    assert!(!text.contains("\"deprecated\""), "deprecated keys remain");
    assert!(!text.contains("OrchestrationConfig"));
    assert!(text.contains("Must be 2."));
    assert_eq!(json_schema(), v2);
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
    assert_eq!(cfg.version, 2);
    assert!(text.contains("version = 2"));
    for key in migrate::REMOVED_IN_V2 {
        let last = key.rsplit('.').next().unwrap();
        assert!(!text.contains(last), "{key} written:\n{text}");
    }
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
    assert!(ContextConfig::default().early_stop);
}

/// Keys removed in 0.2.0 (ADR 0063) still load, warn and change nothing.
#[test]
fn removed_context_keys_load_and_warn() {
    let head = "version = 1\n[workspace]\nid = \"w\"\nname = \"W\"\n";
    let plain = parse(head, origin()).unwrap();
    assert!(plain.warnings().is_empty());
    for (section, key, value) in [
        ("context", "centred_snippets", "true"),
        ("context", "test_links", "true"),
        ("context", "similar_commits_gate", "true"),
        ("context.ranking", "agent_access", "0.4"),
        ("context", "similar_commits", "true"),
        ("context.ranking", "change_frequency", "0.3"),
    ] {
        let text = format!("{head}[{section}]\n{key} = {value}\n");
        let cfg = parse(&text, origin()).unwrap();
        let warnings = cfg.warnings();
        let full = format!("{section}.{key}");
        assert_eq!(warnings.len(), 1, "{full}: {warnings:?}");
        assert_eq!(warnings[0].key, full);
        assert!(warnings[0].message.contains("removed in 0.2.0, ignored"));
        // Round trips, so a rewrite never drops a user's line silently.
        let back = parse(&to_toml_string(&cfg).unwrap(), origin()).unwrap();
        assert_eq!(back, cfg);
        // `false` / 0 (the old defaults) are quiet and not written.
        let off = if value == "true" { "false" } else { "0.0" };
        let cfg = parse(&format!("{head}[{section}]\n{key} = {off}\n"), origin()).unwrap();
        assert!(cfg.warnings().is_empty(), "{full}");
        assert!(!to_toml_string(&cfg).unwrap().contains(key));
    }
}

/// The configuration reference (`docs/guides/configuration.md`) is generated
/// from the JSON Schema, so it cannot drift from the Rust types.
mod reference {
    use serde_json::Value;

    fn resolve<'a>(root: &'a Value, node: &'a Value) -> &'a Value {
        let target = node
            .get("$ref")
            .or_else(|| {
                node.get("anyOf")?
                    .as_array()?
                    .iter()
                    .find_map(|v| v.get("$ref"))
            })
            .and_then(Value::as_str);
        match target.and_then(|r| r.strip_prefix("#/$defs/")) {
            Some(name) => &root["$defs"][name],
            None => node,
        }
    }

    fn is_table(root: &Value, node: &Value) -> bool {
        resolve(root, node).get("properties").is_some()
    }

    fn cell(text: &str) -> String {
        text.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .replace('|', "\\|")
    }

    fn kind(root: &Value, node: &Value) -> String {
        let node = resolve(root, node);
        if let Some(one) = node.get("oneOf").and_then(Value::as_array) {
            let values: Vec<String> = one
                .iter()
                .filter_map(|v| v.get("const").and_then(Value::as_str))
                .map(|v| format!("`\"{v}\"`"))
                .collect();
            return values.join(" or ");
        }
        match node.get("type") {
            Some(Value::String(t)) if t == "array" => {
                let item = node["items"].get("type").and_then(Value::as_str);
                match item {
                    Some(i) => format!("array of {i}"),
                    None => "array of tables".into(),
                }
            }
            Some(Value::String(t)) => t.clone(),
            Some(Value::Array(ts)) => {
                let named: Vec<&str> = ts
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|t| *t != "null")
                    .collect();
                format!("{} (optional)", named.join(" or "))
            }
            _ => "table".into(),
        }
    }

    fn section(root: &Value, out: &mut String, path: &str, node: &Value, heading: &str) {
        let def = resolve(root, node);
        out.push_str(&format!("\n{heading} `{path}`\n\n"));
        if let Some(d) = def
            .get("description")
            .or_else(|| node.get("description"))
            .and_then(Value::as_str)
        {
            out.push_str(&format!("{}\n\n", cell(d)));
        }
        out.push_str("| Key | Type | Default | Description |\n|---|---|---|---|\n");
        let required: Vec<&str> = def
            .get("required")
            .and_then(Value::as_array)
            .map(|r| r.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let mut nested = Vec::new();
        for (key, prop) in def["properties"].as_object().into_iter().flatten() {
            if is_table(root, prop) {
                nested.push((key.clone(), prop));
                continue;
            }
            let default = match prop.get("default") {
                Some(v) => format!("`{}`", cell(&v.to_string())),
                None if required.contains(&key.as_str()) => "required".into(),
                None => "unset".into(),
            };
            let deprecated = prop.get("deprecated").is_some_and(|d| d == true);
            let description = prop
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_default();
            out.push_str(&format!(
                "| `{key}` | {} | {default} | {}{} |\n",
                kind(root, prop),
                cell(description),
                if deprecated { " (deprecated)" } else { "" },
            ));
        }
        for (key, prop) in nested {
            section(root, out, &format!("{path}.{key}"), prop, "###");
        }
    }

    pub fn generate(schema: &Value) -> String {
        let mut out = String::from(
            "# Configuration reference\n\n\
             Generated from [`schemas/config.v2.schema.json`](../../schemas/config.v2.schema.json), \
             which is generated from the Rust types: do not edit by hand. Regenerate with \
             `BARNHOUSE_UPDATE_SCHEMAS=1 cargo test -p barnhouse-config`; the test \
             `committed_configuration_reference_is_current` fails when this file is stale.\n\n\
             The file is `.barnhouse/config.toml` in the workspace. Keys the schema does not list are \
             rejected (`additionalProperties: false`), so a configuration that sets a key added in a \
             newer version is refused by an older binary. \"Unset\" in the Default column means the key is \
             absent unless you add it (the description says what absence means). Barnhouse never \
             rewrites the file on its own.\n\n\
             ## Editor validation\n\n\
             `barnhouse init` writes `#:schema ./config.schema.json` as the first line of a new \
             `config.toml` and the matching schema to `.barnhouse/config.schema.json` (Taplo and Even \
             Better TOML read the directive; relative paths resolve from the file's directory; no URL, \
             nothing is fetched, and the schema always matches the binary that wrote the file). \
             `barnhouse config migrate` does the same for the file it rewrites, unless it already has a \
             `#:schema` line. An existing config is never changed otherwise: run \
             `barnhouse config schema --install` to write the schema file, then add the printed line at \
             the top yourself. `barnhouse config path` prints the file's location and \
             `barnhouse config validate [FILE]` checks it without opening the database (exit 3 with \
             every diagnostic when invalid).\n\n\
             ## Version 1\n\n\
             This reference describes configuration version 2. A `version = 1` file still loads \
             unchanged: it may set keys that were parsed and ignored (the `[orchestration]` table, \
             `indexing.incremental`, `indexing.watch_files`, `context.include_provenance` and the keys \
             removed in ADR 0063), each with a warning. Version 2 rejects them. `barnhouse config migrate` \
             shows the change and rewrites a version 1 file after you confirm; see the \
             [upgrading guide](upgrading.md) and ADR 0065. The version 1 schema stays in \
             [`schemas/config.v1.schema.json`](../../schemas/config.v1.schema.json).\n\n\
             This is the whole configuration file; omitted sections use defaults.\n",
        );
        let required: Vec<&str> = schema["required"]
            .as_array()
            .map(|r| r.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        out.push_str(
            "\n## Top-level keys\n\n| Key | Type | Default | Description |\n|---|---|---|---|\n",
        );
        let mut tables = Vec::new();
        for (key, prop) in schema["properties"].as_object().into_iter().flatten() {
            let is_array_of_tables = prop["type"] == "array" && is_table(schema, &prop["items"]);
            if is_table(schema, prop) || is_array_of_tables {
                tables.push((key.clone(), prop));
                continue;
            }
            let default = match prop.get("default") {
                Some(v) => format!("`{v}`"),
                None if required.contains(&key.as_str()) => "required".into(),
                None => "unset".into(),
            };
            out.push_str(&format!(
                "| `{key}` | {} | {default} | {} |\n",
                kind(schema, prop),
                cell(
                    prop.get("description")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                ),
            ));
        }
        out.push_str("\nThe sections below are tables, except `repositories`, which is an array of tables (`[[repositories]]`).\n");
        for (key, prop) in tables {
            if prop["type"] == "array" {
                let items = &prop["items"];
                let mut text = String::new();
                section(schema, &mut text, &format!("[{key}]"), items, "##");
                let text = text.replacen(&format!("`[{key}]`"), &format!("`[[{key}]]`"), 1);
                if let Some(d) = prop.get("description").and_then(Value::as_str) {
                    out.push_str(&text.replacen("\n\n", &format!("\n\n{}\n\n", cell(d)), 1));
                } else {
                    out.push_str(&text);
                }
            } else {
                section(schema, &mut out, &format!("[{key}]"), prop, "##");
            }
        }
        out
    }
}

/// Contract test: the committed configuration reference matches the schema.
/// Regenerate with `BARNHOUSE_UPDATE_SCHEMAS=1 cargo test -p barnhouse-config`.
#[test]
fn committed_configuration_reference_is_current() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/guides/configuration.md");
    let generated = reference::generate(&json_schema());
    if std::env::var_os("BARNHOUSE_UPDATE_SCHEMAS").is_some() {
        std::fs::write(&path, &generated).unwrap();
    }
    let committed = std::fs::read_to_string(&path).unwrap_or_default();
    assert_eq!(
        committed, generated,
        "docs/guides/configuration.md is stale; rerun with BARNHOUSE_UPDATE_SCHEMAS=1"
    );
}

const HEAD_V2: &str = "version = 2\n[workspace]\nid = \"w\"\nname = \"W\"\n";
const HEAD_V1: &str = "version = 1\n[workspace]\nid = \"w\"\nname = \"W\"\n";

/// Every removed key with a section and a value to set it to.
const REMOVED_SAMPLES: [(&str, &str, &str); 9] = [
    ("indexing", "incremental", "true"),
    ("indexing", "watch_files", "true"),
    ("context", "include_provenance", "true"),
    ("context", "centred_snippets", "true"),
    ("context", "test_links", "true"),
    ("context", "similar_commits_gate", "true"),
    ("context", "similar_commits", "true"),
    ("context.ranking", "agent_access", "0.4"),
    ("context.ranking", "change_frequency", "0.3"),
];

#[test]
fn version_1_still_loads_every_removed_key() {
    for (section, key, value) in REMOVED_SAMPLES {
        let text = format!("{HEAD_V1}[{section}]\n{key} = {value}\n");
        let cfg = parse(&text, origin()).unwrap_or_else(|e| panic!("{section}.{key}: {e}"));
        assert_eq!(cfg.version, 1);
    }
    let cfg = parse(
        &format!("{HEAD_V1}[orchestration]\nmax_parallel_agents = 3\n"),
        origin(),
    )
    .unwrap();
    assert_eq!(cfg.warnings()[0].key, "orchestration");
    // The version 1 reading is the one SPEC_EXAMPLE exercises above.
    assert_eq!(cfg.legacy_keys(), vec!["orchestration"]);
}

#[test]
fn version_2_rejects_every_removed_key_with_the_migrate_hint() {
    for (section, key, value) in REMOVED_SAMPLES {
        let text = format!("{HEAD_V2}[{section}]\n{key} = {value}\n");
        let err = parse(&text, origin()).unwrap_err();
        let path = format!("{section}.{key}");
        let d = err.diagnostics();
        assert_eq!(d.len(), 1, "{path}: {err}");
        assert_eq!(d[0].key, path);
        assert!(
            d[0].message
                .contains("removed in config version 2; run `barnhouse config migrate`"),
            "{err}"
        );
    }
    let err = parse(
        &format!("{HEAD_V2}[orchestration]\nmax_parallel_agents = 3\n"),
        origin(),
    )
    .unwrap_err();
    assert_eq!(err.diagnostics()[0].key, "orchestration");
    // All of them are reported at once, in a stable order.
    let all = format!(
        "{HEAD_V2}[orchestration]\n[indexing]\nwatch_files = false\n[context]\ntest_links = false\n"
    );
    let keys: Vec<String> = parse(&all, origin())
        .unwrap_err()
        .diagnostics()
        .iter()
        .map(|d| d.key.clone())
        .collect();
    assert_eq!(
        keys,
        [
            "orchestration",
            "indexing.watch_files",
            "context.test_links"
        ]
    );
    // Other unknown keys keep their ordinary error.
    let err = parse(&format!("{HEAD_V2}[indexing]\nmax_parsers = 3\n"), origin()).unwrap_err();
    assert!(err.to_string().contains("max_parsers"), "{err}");
}

const V1_FILE: &str = r#"# my workspace
version = 1 # format

[workspace]
id = "w" # the id
name = "W"

[indexing]
# keep this comment
incremental = true
watch_files = true
max_parallel_parsers = 2

[context]
include_provenance = false
test_links = true
edit_time = false # quiet

[context.ranking]
relevance = 0.5
agent_access = 0.4

[orchestration]
max_parallel_agents = 3

[[repositories]]
id = "a"
path = "./a"
role = "x" # role
"#;

#[test]
fn migration_removes_only_the_removed_keys() {
    let before = parse(V1_FILE, origin()).unwrap();
    let m = migrate::to_v2(V1_FILE, origin()).unwrap().unwrap();
    assert_eq!(
        m.removed,
        [
            "orchestration",
            "indexing.incremental",
            "indexing.watch_files",
            "context.include_provenance",
            "context.test_links",
            "context.ranking.agent_access"
        ]
    );
    let after = parse(&m.text, origin()).unwrap();
    assert_eq!(after, m.config);
    assert_eq!(after.version, 2);
    // Every setting that survives has the value it had.
    assert_eq!(after.indexing.max_parallel_parsers, 2);
    assert!(!after.context.as_ref().unwrap().edit_time);
    assert_eq!(after.context.as_ref().unwrap().ranking.relevance, 0.5);
    assert_eq!(after.repositories, before.repositories);
    assert_eq!(after.workspace, before.workspace);
    assert!(after.warnings().is_empty());
    // Comments, ordering and trailing comments of the remaining keys survive,
    // and so does the comment after `version`. A comment on its own line above
    // a removed key goes with that key.
    assert!(m.text.starts_with("# my workspace\nversion = 2 # format\n"));
    for kept in ["# the id", "# quiet", "# role", "max_parallel_parsers = 2"] {
        assert!(m.text.contains(kept), "{kept} lost:\n{}", m.text);
    }
    assert!(!m.text.contains("# keep this comment"));
    assert!(!m.text.contains("orchestration"));
    let order = |k: &str| m.text.find(k).unwrap();
    assert!(order("[workspace]") < order("[indexing]"));
    assert!(order("[indexing]") < order("[context]"));
    assert!(order("[context]") < order("[[repositories]]"));
}

#[test]
fn migration_of_inline_tables_and_idempotence() {
    let text = format!("{HEAD_V1}indexing = {{ watch_files = true, auto_refresh = false }}\n");
    // `indexing = {...}` after [workspace] belongs to [workspace]: put it first.
    let text = format!(
        "version = 1\nindexing = {{ watch_files = true, auto_refresh = false }}\n{}",
        text.split_once('\n').unwrap().1.replace(
            "indexing = { watch_files = true, auto_refresh = false }\n",
            ""
        )
    );
    let m = migrate::to_v2(&text, origin()).unwrap().unwrap();
    assert_eq!(m.removed, ["indexing.watch_files"]);
    assert!(!m.config.indexing.auto_refresh);
    // Already version 2 (also the migrated result): nothing to do.
    assert!(migrate::to_v2(&m.text, origin()).unwrap().is_none());
    assert!(migrate::to_v2(HEAD_V2, origin()).unwrap().is_none());
    // A version 1 file with none of the keys only gets its version changed.
    let plain = migrate::to_v2(HEAD_V1, origin()).unwrap().unwrap();
    assert_eq!(plain.text, HEAD_V2);
    assert!(plain.removed.is_empty());
}

#[test]
fn migration_refuses_files_that_do_not_load() {
    for bad in [
        "version = 1\n[workspace\n",
        "version = 1\n[workspace]\nid = \"BAD ID\"\nname = \"W\"\n",
        &format!("{HEAD_V1}[indexing]\nmax_parsers = 3\n"),
        "[workspace]\nid = \"w\"\nname = \"W\"\n",
        "version = 3\n",
    ] {
        assert!(migrate::to_v2(bad, origin()).is_err(), "{bad}");
    }
}

#[test]
fn migrated_file_equals_the_original_effective_configuration() {
    for (section, key, value) in REMOVED_SAMPLES {
        let text = format!("{HEAD_V1}[{section}]\n{key} = {value}\n");
        let m = migrate::to_v2(&text, origin()).unwrap().unwrap();
        assert_eq!(m.removed, [format!("{section}.{key}")]);
        // The migrated configuration writes and reads back unchanged, and
        // `to_v2` itself checked it against the original.
        let back = parse(&to_toml_string(&m.config).unwrap(), origin()).unwrap();
        assert_eq!(back, m.config);
    }
}

#[test]
fn schema_directive_is_added_once_and_survives_an_edit() {
    let cfg = Config::new(&Slug::new("w").unwrap(), "W");
    let text = with_schema_directive(&to_toml_string(&cfg).unwrap());
    assert_eq!(text.lines().next(), Some(SCHEMA_DIRECTIVE));
    assert!(has_schema_directive(&text));
    assert_eq!(with_schema_directive(&text), text, "not added twice");
    // A directive after the first key does not count (Taplo ignores it too).
    assert!(!has_schema_directive("version = 2\n#:schema ./x.json\n"));
    // The format-preserving edit keeps line 1.
    let entry = RepositoryEntry {
        id: "app".into(),
        path: "./app".into(),
        role: None,
        languages: vec![],
    };
    let (edited, _) = edit::add_repository(&text, origin(), &entry).unwrap();
    assert_eq!(edited.lines().next(), Some(SCHEMA_DIRECTIVE));
    // The schema file text is what `config schema` prints.
    let schema = serde_json::to_string_pretty(&json_schema()).unwrap();
    assert_eq!(schema_file_text(2).unwrap(), format!("{schema}\n"));
    assert!(schema_file_text(3).is_none());
}
