use barnhouse_shared::Slug;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::CURRENT_VERSION;

/// Root of `.barnhouse/config.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "Barnhouse workspace configuration (version 1)")]
pub struct Config {
    /// Configuration format version. Must be 1.
    pub version: u32,
    pub workspace: WorkspaceSection,
    #[serde(default)]
    pub storage: StorageConfig,
    #[serde(default)]
    pub indexing: IndexingConfig,
    /// Context compilation settings. **Not used yet**: accepted for forward
    /// compatibility and reported as a warning. Omitted from new configs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<ContextConfig>,
    /// **Deprecated**: Barnhouse no longer orchestrates agents or merges.
    /// Parsed and ignored with a warning; removed in configuration version 2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("deprecated" = true))]
    pub orchestration: Option<OrchestrationConfig>,
    /// Registered repositories. Paths may be relative to the workspace root or absolute.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repositories: Vec<RepositoryEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceSection {
    /// Stable workspace identifier: lowercase letters, digits, '-' and '_' (max 64).
    pub id: String,
    /// Human-readable workspace name.
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum StorageMode {
    /// All state is stored on the local machine. The only mode in v1.
    Local,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct StorageConfig {
    pub mode: StorageMode,
    /// SQLite database path, relative to the workspace root.
    pub database: String,
    /// Cache directory, relative to the workspace root.
    pub cache: String,
}

impl Default for StorageConfig {
    fn default() -> Self {
        Self {
            mode: StorageMode::Local,
            database: ".barnhouse/state/barnhouse.db".to_owned(),
            cache: ".barnhouse/cache".to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct IndexingConfig {
    /// Indexing is always incremental; `false` is not supported (use `barnhouse index --full`).
    pub incremental: bool,
    /// File watching (daemon). **Not implemented yet**; `true` produces a warning.
    pub watch_files: bool,
    /// Upper bound on concurrent parser workers (1–64).
    pub max_parallel_parsers: u32,
    /// Files larger than this are recorded but not parsed.
    pub max_file_size_bytes: u64,
    /// Directory or file names excluded from discovery, in addition to repository ignore files.
    pub ignore: Vec<String>,
}

impl Default for IndexingConfig {
    fn default() -> Self {
        Self {
            incremental: true,
            watch_files: false,
            max_parallel_parsers: 4,
            max_file_size_bytes: 2_000_000,
            ignore: [
                "node_modules",
                "vendor",
                "dist",
                "build",
                "coverage",
                ".git",
                ".next",
                "target",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct ContextConfig {
    /// Default estimated-token budget for compiled context packets.
    pub default_token_budget: u32,
    /// Hard ceiling for any requested budget.
    pub max_token_budget: u32,
    /// Provenance is always included; `false` is not supported (warning).
    pub include_provenance: bool,
    /// Ranking weights. These are tunable hypotheses, not established values;
    /// evaluate changes with `barnhouse eval`.
    pub ranking: RankingWeights,
}

impl Default for ContextConfig {
    fn default() -> Self {
        Self {
            default_token_budget: 8_000,
            max_token_budget: 20_000,
            include_provenance: true,
            ranking: RankingWeights::default(),
        }
    }
}

/// Weights of the context ranking score (each 0–1; they need not sum to 1).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct RankingWeights {
    /// Match between the task text and the item.
    pub relevance: f64,
    /// Direct hit (1.0) versus reached through a dependency (0.5).
    pub dependency_proximity: f64,
    /// Fresh evidence scores higher than stale or dirty evidence.
    pub freshness: f64,
    /// Match between the task and engineering memory.
    pub memory_relevance: f64,
    /// Confidence reported for the evidence.
    pub source_confidence: f64,
}

impl Default for RankingWeights {
    fn default() -> Self {
        Self {
            relevance: 0.30,
            dependency_proximity: 0.25,
            freshness: 0.20,
            memory_relevance: 0.15,
            source_confidence: 0.10,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct OrchestrationConfig {
    /// Maximum concurrent implementation agents (1–8; v1 recommends 2).
    pub max_parallel_agents: u32,
    pub require_plan_approval: bool,
    pub require_merge_approval: bool,
}

impl Default for OrchestrationConfig {
    fn default() -> Self {
        Self {
            max_parallel_agents: 2,
            require_plan_approval: true,
            require_merge_approval: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RepositoryEntry {
    /// Stable repository identifier (slug rules).
    pub id: String,
    /// Repository path, relative to the workspace root or absolute.
    pub path: String,
    /// Free-form role, e.g. "api-service".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// Languages expected in the repository (hints; detection is automatic).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub languages: Vec<String>,
}

impl Config {
    /// A default configuration for a new workspace. Callers should validate
    /// `id`/`name` first; [`Config::validate`] re-checks them.
    pub fn new(id: &Slug, name: &str) -> Self {
        Self {
            version: CURRENT_VERSION,
            workspace: WorkspaceSection {
                id: id.as_str().to_owned(),
                name: name.to_owned(),
            },
            storage: StorageConfig::default(),
            indexing: IndexingConfig::default(),
            context: None,
            orchestration: None,
            repositories: Vec::new(),
        }
    }
}
