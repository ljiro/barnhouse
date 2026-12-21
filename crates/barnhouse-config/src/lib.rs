//! Barnhouse workspace configuration (`.barnhouse/config.toml`).
//!
//! Configuration is versioned, strictly parsed (unknown keys are rejected),
//! and validated on load. Validation collects *all* problems so users get a
//! complete, actionable diagnostic instead of the first failure only.
//!
//! Version handling: this build writes [`CURRENT_VERSION`] (2) and reads it
//! and version 1. Version 1 files load unchanged; version 2 no longer has the
//! keys version 1 parsed and ignored (ADR 0065), and [`migrate::to_v2`] (run
//! by `barnhouse config migrate`, never automatically) rewrites a version-1
//! file. Unknown or newer versions are rejected.

pub mod edit;
pub mod migrate;
mod model;
mod validate;

use std::fmt;
use std::path::{Path, PathBuf};

pub use model::{
    ActivityConfig, CodebaseMemoryConfig, Config, ContextConfig, IndexingConfig, KNOWN_BACKENDS,
    KnowledgeConfig, OrchestrationConfig, RankingWeights, RepositoryEntry, RetentionConfig,
    StorageConfig, StorageMode, WorkspaceSection,
};
pub use validate::Diagnostic;

/// The configuration format version written by this build.
pub const CURRENT_VERSION: u32 = 2;

/// The oldest version this build still reads.
pub const OLDEST_VERSION: u32 = 1;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("cannot read configuration {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("configuration {path} is not valid TOML: {message}")]
    Syntax { path: PathBuf, message: String },
    #[error(
        "configuration {path} has no `version` key; add `version = {CURRENT_VERSION}` at the top"
    )]
    MissingVersion { path: PathBuf },
    #[error(
        "configuration {path} has version {found}, but this build supports versions \
         {OLDEST_VERSION} and {CURRENT_VERSION}{hint}"
    )]
    UnsupportedVersion {
        path: PathBuf,
        found: i64,
        hint: VersionHint,
    },
    #[error("configuration {path} is invalid:\n{diagnostics}")]
    Invalid {
        path: PathBuf,
        diagnostics: DiagnosticList,
    },
    #[error("cannot serialize configuration: {0}")]
    Serialize(String),
}

/// Extra guidance attached to an unsupported-version error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VersionHint {
    Newer,
    Unknown,
}

impl fmt::Display for VersionHint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VersionHint::Newer => f.write_str("; upgrade Barnhouse to read this workspace"),
            VersionHint::Unknown => f.write_str("; set `version = 2`"),
        }
    }
}

/// A list of validation diagnostics, rendered one per line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticList(pub Vec<Diagnostic>);

impl fmt::Display for DiagnosticList {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, d) in self.0.iter().enumerate() {
            if i > 0 {
                writeln!(f)?;
            }
            write!(f, "  - {d}")?;
        }
        Ok(())
    }
}

impl ConfigError {
    /// Validation diagnostics, if this error is a validation failure.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        match self {
            ConfigError::Invalid { diagnostics, .. } => &diagnostics.0,
            _ => &[],
        }
    }
}

/// Read, parse and validate a configuration file.
pub fn load(path: &Path) -> Result<Config, ConfigError> {
    let text = std::fs::read_to_string(path).map_err(|source| ConfigError::Io {
        path: path.to_owned(),
        source,
    })?;
    parse(&text, path)
}

/// The `version` a configuration text declares, without validating the rest.
pub fn declared_version(text: &str) -> Option<u32> {
    let table: toml::Table = toml::from_str(text).ok()?;
    u32::try_from(table.get("version")?.as_integer()?).ok()
}

/// Parse and validate configuration text. `origin` is used only in messages.
pub fn parse(text: &str, origin: &Path) -> Result<Config, ConfigError> {
    let syntax = |e: toml::de::Error| ConfigError::Syntax {
        path: origin.to_owned(),
        message: e.to_string(),
    };

    // Check the version first so a newer/unknown format yields a version
    // error rather than a confusing schema error.
    let table: toml::Table = toml::from_str(text).map_err(syntax)?;
    match table.get("version") {
        None => {
            return Err(ConfigError::MissingVersion {
                path: origin.to_owned(),
            });
        }
        Some(toml::Value::Integer(v))
            if (i64::from(OLDEST_VERSION)..=i64::from(CURRENT_VERSION)).contains(v) => {}
        Some(toml::Value::Integer(v)) => {
            let hint = if *v > i64::from(CURRENT_VERSION) {
                VersionHint::Newer
            } else {
                VersionHint::Unknown
            };
            return Err(ConfigError::UnsupportedVersion {
                path: origin.to_owned(),
                found: *v,
                hint,
            });
        }
        Some(_) => {
            return Err(ConfigError::Invalid {
                path: origin.to_owned(),
                diagnostics: DiagnosticList(vec![Diagnostic::new(
                    "version",
                    "must be an integer (e.g. `version = 2`)",
                )]),
            });
        }
    }

    if table.get("version").and_then(toml::Value::as_integer) >= Some(2) {
        let present = migrate::present_in(&table);
        if !present.is_empty() {
            return Err(ConfigError::Invalid {
                path: origin.to_owned(),
                diagnostics: DiagnosticList(
                    present
                        .into_iter()
                        .map(|key| Diagnostic::new(key, migrate::REMOVED_MESSAGE))
                        .collect(),
                ),
            });
        }
    }
    let config: Config = toml::from_str(text).map_err(syntax)?;
    let diagnostics = config.validate();
    if diagnostics.is_empty() {
        Ok(config)
    } else {
        Err(ConfigError::Invalid {
            path: origin.to_owned(),
            diagnostics: DiagnosticList(diagnostics),
        })
    }
}

/// Serialize a configuration to TOML with a short explanatory header.
///
/// A version-2 configuration is written without the keys that version removed
/// (the model still has them for version 1).
pub fn to_toml_string(config: &Config) -> Result<String, ConfigError> {
    let mut body =
        toml::to_string_pretty(config).map_err(|e| ConfigError::Serialize(e.to_string()))?;
    if config.version >= 2 {
        let mut doc = body
            .parse::<toml_edit::DocumentMut>()
            .map_err(|e| ConfigError::Serialize(e.to_string()))?;
        migrate::strip_removed(&mut doc);
        body = doc.to_string();
    }
    Ok(format!(
        "# Barnhouse workspace configuration.\n\
         # Schema: schemas/config.v{}.schema.json in the Barnhouse repository.\n\
         # Paths are relative to the workspace root.\n\n{body}",
        config.version
    ))
}

/// File name of the schema copy next to `config.toml` (`.barnhouse/`).
pub const SCHEMA_FILE: &str = "config.schema.json";

/// Taplo / Even Better TOML header directive pointing at [`SCHEMA_FILE`]. A
/// relative path, no URL: editors fetch nothing, and the schema is the one of
/// the binary that wrote it.
pub const SCHEMA_DIRECTIVE: &str = "#:schema ./config.schema.json";

/// True when a `#:schema` directive already stands in the leading comment
/// block (before the first key), so another one must not be added.
pub fn has_schema_directive(text: &str) -> bool {
    text.lines()
        .map(str::trim_start)
        .take_while(|l| l.is_empty() || l.starts_with('#'))
        .any(|l| l.starts_with("#:schema"))
}

/// `text` with [`SCHEMA_DIRECTIVE`] as its first line, unless a directive is
/// already in the header. Used for new files and by `config migrate`; no
/// other command changes an existing `config.toml`.
pub fn with_schema_directive(text: &str) -> String {
    if has_schema_directive(text) {
        text.to_owned()
    } else {
        format!("{SCHEMA_DIRECTIVE}\n{text}")
    }
}

/// The schema file text for `version`: pretty JSON ending in a newline, the
/// same bytes `barnhouse config schema --config-version <version>` prints.
pub fn schema_file_text(version: u32) -> Option<String> {
    let schema = schema_for_version(version)?;
    serde_json::to_string_pretty(&schema)
        .ok()
        .map(|s| format!("{s}\n"))
}

/// JSON Schema for the current configuration version.
pub fn json_schema() -> serde_json::Value {
    schema_for_version(CURRENT_VERSION).unwrap_or(serde_json::Value::Null)
}

/// JSON Schema of a configuration version (1 or 2), `None` for others.
pub fn schema_for_version(version: u32) -> Option<serde_json::Value> {
    let v1 = || serde_json::to_value(schemars::schema_for!(Config)).ok();
    match version {
        1 => v1(),
        2 => v1().map(migrate::schema_v2),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
