use barnhouse_shared::Slug;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::CURRENT_VERSION;

// One type covers versions 1 and 2. Version 1 files may set the keys version 2
// removed (ADR 0065); `parse` rejects them in version 2 and `to_toml_string`
// does not write them. The version-1 schema file is generated from this type
// (its docs describe version 1); version 2's is derived from it in `migrate`.
// (A plain comment, not a doc comment: doc comments end up in the schema.)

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
    /// Context compilation settings. Omitted from new configs (defaults apply).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<ContextConfig>,
    /// Knowledge backend selection. Omitted from new configs (native only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub knowledge: Option<KnowledgeConfig>,
    /// Agent activity timeline limits. Omitted from new configs (defaults apply).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<ActivityConfig>,
    /// What `barnhouse db maintain` may delete by age. Omitted: nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retention: Option<RetentionConfig>,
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
    /// Background file-watching daemon. **Not implemented**; `true` produces a
    /// warning. Use `barnhouse watch` (foreground) or `auto_refresh`.
    pub watch_files: bool,
    /// Upper bound on concurrent parser workers (1–64).
    pub max_parallel_parsers: u32,
    /// Files larger than this are recorded but not parsed.
    pub max_file_size_bytes: u64,
    /// Directory or file names excluded from discovery, in addition to repository ignore files.
    pub ignore: Vec<String>,
    /// Keep the index current without `barnhouse index`: re-index files that
    /// agent hooks report as edited, and files whose size or modification
    /// time changed before answering knowledge queries (both time-bounded).
    pub auto_refresh: bool,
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
            auto_refresh: true,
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
    /// Agent hooks add context around file edits: approved memories citing the
    /// file before an edit, and what depends on it after.
    pub edit_time: bool,
    /// The prompt hook (`UserPromptSubmit`) adds memories and code matching
    /// each prompt. Reads the prompt, in memory only; it is never stored or
    /// logged. Off unless set.
    pub prompt_time: bool,
    /// When an agent that changed files is about to stop (Claude Code
    /// `Stop`), tell it once per session how to checkpoint and propose
    /// memories for what it learned. The agent writes them; a human approves.
    /// Off unless set.
    pub session_end_nudge: bool,
    /// When a session starts with no focused task, Claude Code's
    /// `SessionStart` hook prints two lines: how many repositories Barnhouse
    /// indexes (ids; those not yet indexed are flagged) and the names of
    /// its lookup tools. Read from the configuration and the database only.
    /// On unless set to `false`.
    pub session_orientation: bool,
    /// Removed in 0.2.0 (ADR 0063): accepted and ignored.
    #[serde(skip_serializing_if = "is_false")]
    #[schemars(extend("deprecated" = true))]
    pub similar_commits: bool,
    /// Removed in 0.2.0 (ADR 0063): accepted and ignored.
    #[serde(skip_serializing_if = "is_false")]
    #[schemars(extend("deprecated" = true))]
    pub similar_commits_gate: bool,
    /// Packets list memories that are not binding as one line each (title and
    /// id, to be read with `memory show`) instead of their text. Off unless
    /// set.
    pub memory_index: bool,
    /// Removed in 0.2.0 (ADR 0063): accepted and ignored.
    #[serde(skip_serializing_if = "is_false")]
    #[schemars(extend("deprecated" = true))]
    pub test_links: bool,
    /// Decide files and symbols in one ranked pass, combining a file's
    /// relevance with its best symbol's, instead of symbols first and the
    /// larger value (ADR 0032). On unless set to `false` (ADR 0036).
    pub one_pass_selection: bool,
    /// Removed in 0.2.0 (ADR 0063): accepted and ignored.
    #[serde(skip_serializing_if = "is_false")]
    #[schemars(extend("deprecated" = true))]
    pub centred_snippets: bool,
    /// End a packet at the first item (after the fifth) scoring below 70% of
    /// the top item's score, instead of filling the budget; mandatory items
    /// stay. On unless set to `false`; saves tokens without recall loss in
    /// offline evals (ADR 0044, ADR 0059).
    pub early_stop: bool,
}

/// Ages after which `barnhouse db maintain` deletes stored records. Each is
/// off unless set (1–3650 days). Records tied to an open task or a
/// checkpoint are kept. The activity timeline has its own limits
/// (`[activity]`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct RetentionConfig {
    /// Context packets, by creation. A packet with feedback or a follow-up
    /// (child) packet is kept.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub packet_days: Option<u32>,
    /// Context feedback, by creation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feedback_days: Option<u32>,
    /// Audit events, by creation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event_days: Option<u32>,
    /// Files reported as changed, by last change.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_change_days: Option<u32>,
    /// Records of what ended sessions were already given, by delivery.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery_days: Option<u32>,
    /// Ended sessions, by last hook event, with their delivery records. A
    /// session with remaining file changes or activity is kept.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_days: Option<u32>,
}

impl RetentionConfig {
    pub const MAX_DAYS: u32 = 3650;
}

/// How much agent activity is kept. Older entries, and entries beyond the
/// cap, are pruned whenever activity is recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct ActivityConfig {
    /// Days an entry is kept (1–365).
    pub retention_days: u32,
    /// Entries kept per workspace at most (1,000–1,000,000). Hooks enforce the
    /// cap every 256 entries, so it can be exceeded by up to 256 between checks.
    pub max_entries: u32,
}

impl ActivityConfig {
    pub const MAX_RETENTION_DAYS: u32 = 365;
    pub const ENTRIES_RANGE: (u32, u32) = (1_000, 1_000_000);
}

impl Default for ActivityConfig {
    fn default() -> Self {
        Self {
            retention_days: 14,
            max_entries: 50_000,
        }
    }
}

impl Default for ContextConfig {
    fn default() -> Self {
        Self {
            default_token_budget: 8_000,
            max_token_budget: 20_000,
            include_provenance: true,
            ranking: RankingWeights::default(),
            edit_time: true,
            prompt_time: false,
            session_end_nudge: false,
            session_orientation: true,
            similar_commits: false,
            similar_commits_gate: false,
            memory_index: false,
            test_links: false,
            one_pass_selection: true,
            centred_snippets: false,
            early_stop: true,
        }
    }
}

fn is_false(v: &bool) -> bool {
    !*v
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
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
    /// Removed in 0.2.0 (ADR 0063): accepted and ignored.
    #[serde(skip_serializing_if = "is_zero")]
    #[schemars(extend("deprecated" = true))]
    pub change_frequency: f64,
    /// Removed in 0.2.0 (ADR 0063): accepted and ignored.
    #[serde(skip_serializing_if = "is_zero")]
    #[schemars(extend("deprecated" = true))]
    pub agent_access: f64,
}

impl Default for RankingWeights {
    fn default() -> Self {
        Self {
            relevance: 0.30,
            dependency_proximity: 0.25,
            freshness: 0.20,
            memory_relevance: 0.15,
            source_confidence: 0.10,
            change_frequency: 0.0,
            agent_access: 0.0,
        }
    }
}

/// Backend identifiers accepted in `knowledge.backends`.
pub const KNOWN_BACKENDS: [&str; 2] = ["native", "codebase-memory"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct KnowledgeConfig {
    /// Backends in priority order: `native`, `codebase-memory`. Each request
    /// goes to the first usable backend that supports the capability and has
    /// the repository indexed. `native` is always the last-resort fallback,
    /// even when omitted.
    pub backends: Vec<String>,
    /// Optional codebase-memory-mcp adapter (read-only). Used only when
    /// `codebase-memory` is listed in `backends`.
    pub codebase_memory: CodebaseMemoryConfig,
}

impl Default for KnowledgeConfig {
    fn default() -> Self {
        Self {
            backends: vec!["native".to_owned()],
            codebase_memory: CodebaseMemoryConfig::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct CodebaseMemoryConfig {
    /// The user's installed executable: an absolute path, or a bare name
    /// looked up on `PATH`. Barnhouse never bundles or installs it.
    pub command: String,
    /// Per-call timeout in seconds (1–600).
    pub timeout_seconds: u32,
}

impl Default for CodebaseMemoryConfig {
    fn default() -> Self {
        Self {
            command: "codebase-memory-mcp".to_owned(),
            timeout_seconds: 30,
        }
    }
}

impl Config {
    /// Backend ids in priority order, with `native` appended when absent.
    pub fn backend_order(&self) -> Vec<String> {
        let mut order = self
            .knowledge
            .as_ref()
            .map(|k| k.backends.clone())
            .unwrap_or_default();
        if !order.iter().any(|b| b == "native") {
            order.push("native".to_owned());
        }
        order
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
            knowledge: None,
            activity: None,
            retention: None,
            orchestration: None,
            repositories: Vec::new(),
        }
    }
}
