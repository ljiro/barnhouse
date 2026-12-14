//! Configuration version 2 (ADR 0065): the keys version 1 parsed and ignored
//! are no longer part of the format, and an explicit migration drops them.
//!
//! Nothing here runs by itself: `barnhouse config migrate` is the only caller
//! of [`to_v2`], and it shows the change before writing.

use std::path::Path;

use serde_json::Value as Json;
use toml_edit::{DocumentMut, Item, Value};

use crate::{Config, ConfigError, Diagnostic, DiagnosticList};

/// Keys that exist in version 1 and not in version 2 (dotted paths; removing
/// a table removes everything under it). Version 1 parsed all of them and
/// ignored them, so removing them changes no behaviour.
pub const REMOVED_IN_V2: [&str; 10] = [
    "orchestration",
    "indexing.incremental",
    "indexing.watch_files",
    "context.include_provenance",
    "context.centred_snippets",
    "context.test_links",
    "context.similar_commits_gate",
    "context.similar_commits",
    "context.ranking.agent_access",
    "context.ranking.change_frequency",
];

/// What a version-2 file says about a key of version 1.
pub(crate) const REMOVED_MESSAGE: &str =
    "removed in config version 2; run `barnhouse config migrate`";

/// The removed keys present in a parsed TOML document, in [`REMOVED_IN_V2`] order.
pub(crate) fn present_in(table: &toml::Table) -> Vec<&'static str> {
    REMOVED_IN_V2
        .into_iter()
        .filter(|path| {
            let mut node: Option<&toml::Value> = None;
            for (i, part) in path.split('.').enumerate() {
                let next = if i == 0 {
                    table.get(part)
                } else {
                    node.and_then(toml::Value::as_table)
                        .and_then(|t| t.get(part))
                };
                match next {
                    Some(v) => node = Some(v),
                    None => return false,
                }
            }
            true
        })
        .collect()
}

/// Remove `path` from a TOML item (tables and inline tables alike).
fn remove_path(item: &mut Item, path: &[&str]) -> bool {
    let Some((first, rest)) = path.split_first() else {
        return false;
    };
    let Some(table) = item.as_table_like_mut() else {
        return false;
    };
    if rest.is_empty() {
        return table.remove(first).is_some();
    }
    table
        .get_mut(first)
        .is_some_and(|child| remove_path(child, rest))
}

/// Drop the version-2 removed keys from a document. Returns those removed.
pub(crate) fn strip_removed(doc: &mut DocumentMut) -> Vec<&'static str> {
    let mut removed = Vec::new();
    for path in REMOVED_IN_V2 {
        let parts: Vec<&str> = path.split('.').collect();
        if remove_path(doc.as_item_mut(), &parts) {
            removed.push(path);
        }
    }
    removed
}

/// The result of migrating a version-1 file.
#[derive(Debug, Clone, PartialEq)]
pub struct Migration {
    /// The version-2 text.
    pub text: String,
    /// The version-2 configuration parsed from `text`.
    pub config: Config,
    /// Keys that were present and are gone, as dotted paths.
    pub removed: Vec<String>,
}

/// Compute the version-2 text of a version-1 file: the removed keys are
/// deleted, `version` becomes 2, and every other key, comment and the order
/// of the file stay (`toml_edit`). Returns `Ok(None)` when the file is
/// already version 2. A file that does not load as it is (syntax, unknown
/// keys, invalid values) is refused: migration never builds on a broken file.
///
/// The result is checked: the migrated configuration must equal the original
/// with the removed settings at their defaults, so the effective configuration
/// cannot change.
pub fn to_v2(text: &str, origin: &Path) -> Result<Option<Migration>, ConfigError> {
    let before = crate::parse(text, origin)?;
    if before.version >= 2 {
        return Ok(None);
    }
    let mut doc = text
        .parse::<DocumentMut>()
        .map_err(|e| ConfigError::Syntax {
            path: origin.to_owned(),
            message: e.to_string(),
        })?;
    let removed = strip_removed(&mut doc);
    // Keep the comment after `version = 1 # …`.
    if let Some(Item::Value(v)) = doc.get_mut("version") {
        let decor = v.decor().clone();
        *v = Value::from(2);
        *v.decor_mut() = decor;
    }
    let text = doc.to_string();
    let config = crate::parse(&text, origin)?;
    if config != without_removed(before) {
        return Err(ConfigError::Invalid {
            path: origin.to_owned(),
            diagnostics: DiagnosticList(vec![Diagnostic::new(
                "version",
                "migration would change other settings; nothing written (please report this)",
            )]),
        });
    }
    Ok(Some(Migration {
        text,
        config,
        removed: removed.into_iter().map(str::to_owned).collect(),
    }))
}

/// `config` as version 2 sees it: the removed settings at their defaults.
fn without_removed(mut config: Config) -> Config {
    config.version = 2;
    config.orchestration = None;
    config.indexing.incremental = true;
    config.indexing.watch_files = false;
    if let Some(cx) = &mut config.context {
        cx.include_provenance = true;
        cx.centred_snippets = false;
        cx.test_links = false;
        cx.similar_commits_gate = false;
        cx.similar_commits = false;
        cx.ranking.agent_access = 0.0;
        cx.ranking.change_frequency = 0.0;
    }
    config
}

impl Config {
    /// Removed-in-v2 keys this (version 1) configuration still sets to a value
    /// that triggers a warning. Empty for version 2.
    pub fn legacy_keys(&self) -> Vec<String> {
        if self.version >= 2 {
            return Vec::new();
        }
        self.warnings()
            .into_iter()
            .map(|d| d.key)
            .filter(|k| REMOVED_IN_V2.contains(&k.as_str()))
            .collect()
    }
}

/// The JSON Schema of version 2: version 1's with the removed keys deleted.
pub(crate) fn schema_v2(mut schema: Json) -> Json {
    schema["title"] = Json::from("Barnhouse workspace configuration (version 2)");
    schema["properties"]["version"]["description"] =
        Json::from("Configuration format version. Must be 2.");
    for path in REMOVED_IN_V2 {
        let (def, key) = match path.rsplit_once('.') {
            None => (None, path),
            Some(("indexing", key)) => (Some("IndexingConfig"), key),
            Some(("context", key)) => (Some("ContextConfig"), key),
            Some(("context.ranking", key)) => (Some("RankingWeights"), key),
            Some(_) => continue,
        };
        let props = match def {
            None => schema.get_mut("properties"),
            Some(name) => schema
                .get_mut("$defs")
                .and_then(|d| d.get_mut(name))
                .and_then(|d| d.get_mut("properties")),
        };
        if let Some(props) = props.and_then(Json::as_object_mut) {
            props.remove(key);
        }
        // `indexing` carries its default value inline.
        if def == Some("IndexingConfig")
            && let Some(d) = schema["properties"]["indexing"]
                .get_mut("default")
                .and_then(Json::as_object_mut)
        {
            d.remove(key);
        }
    }
    if let Some(defs) = schema.get_mut("$defs").and_then(Json::as_object_mut) {
        defs.remove("OrchestrationConfig");
    }
    schema
}
