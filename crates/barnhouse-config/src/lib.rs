//! Barnhouse workspace configuration (`.barnhouse/config.toml`).
//!
//! Configuration is versioned, strictly parsed (unknown keys are rejected),
//! and validated on load. Validation collects *all* problems so users get a
//! complete, actionable diagnostic instead of the first failure only.
//!
//! Version handling: this build understands [`CURRENT_VERSION`]. Older
//! versions will be migrated explicitly by dedicated migration functions when
//! a new version is introduced; unknown or newer versions are rejected.

pub mod edit;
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

/// The configuration format version produced and understood by this build.
pub const CURRENT_VERSION: u32 = 1;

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
        "configuration {path} has version {found}, but this build supports version \
         {CURRENT_VERSION}{hint}"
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
            VersionHint::Unknown => f.write_str("; set `version = 1`"),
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
        Some(toml::Value::Integer(v)) if *v == i64::from(CURRENT_VERSION) => {}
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
                    "must be an integer (e.g. `version = 1`)",
                )]),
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
pub fn to_toml_string(config: &Config) -> Result<String, ConfigError> {
    let body = toml::to_string_pretty(config).map_err(|e| ConfigError::Serialize(e.to_string()))?;
    Ok(format!(
        "# Barnhouse workspace configuration.\n\
         # Schema: schemas/config.v1.schema.json in the Barnhouse repository.\n\
         # Paths are relative to the workspace root.\n\n{body}"
    ))
}

/// JSON Schema for the current configuration version.
pub fn json_schema() -> serde_json::Value {
    serde_json::to_value(schemars::schema_for!(Config)).unwrap_or(serde_json::Value::Null)
}

#[cfg(test)]
mod tests;
