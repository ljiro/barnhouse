use std::collections::HashSet;
use std::fmt;
use std::path::{Component, Path};

use barnhouse_shared::{Slug, WORKSPACE_NAME_MAX_CHARS, WorkspaceName, WorkspaceNameError};
use serde::Serialize;

use crate::model::Config;

/// One validation problem, addressed by a dotted key path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Diagnostic {
    /// Dotted key path, e.g. `indexing.max_parallel_parsers` or `repositories[1].id`.
    pub key: String,
    pub message: String,
}

impl Diagnostic {
    pub fn new(key: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            message: message.into(),
        }
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.key, self.message)
    }
}

const MAX_PARSERS: u32 = 64;
const MAX_AGENTS: u32 = 8;
const MAX_BACKEND_TIMEOUT: u32 = 600;
const MAX_FILE_SIZE: u64 = 512 * 1024 * 1024;

impl Config {
    /// Validate semantic rules that the type system does not capture.
    /// Returns every problem found; an empty vector means valid.
    pub fn validate(&self) -> Vec<Diagnostic> {
        let mut out = Vec::new();
        let mut push = |key: &str, msg: String| out.push(Diagnostic::new(key, msg));

        if let Err(e) = Slug::new(self.workspace.id.clone()) {
            push("workspace.id", e.to_string());
        }
        if let Err(e) = WorkspaceName::new(self.workspace.name.clone()) {
            push(
                "workspace.name",
                match e {
                    WorkspaceNameError::Blank => "must not be blank".into(),
                    WorkspaceNameError::TooLong { .. } => {
                        format!("must be at most {WORKSPACE_NAME_MAX_CHARS} characters")
                    }
                    WorkspaceNameError::ControlChar => "must not contain control characters".into(),
                },
            );
        }

        for (key, value) in [
            ("storage.database", &self.storage.database),
            ("storage.cache", &self.storage.cache),
        ] {
            if let Some(msg) = contained_relative_path_problem(value) {
                push(key, msg);
            }
        }
        if self.storage.database.ends_with('/') {
            push(
                "storage.database",
                "must be a file path, not a directory".into(),
            );
        }

        let ix = &self.indexing;
        if ix.max_parallel_parsers == 0 || ix.max_parallel_parsers > MAX_PARSERS {
            push(
                "indexing.max_parallel_parsers",
                format!(
                    "must be between 1 and {MAX_PARSERS} (got {})",
                    ix.max_parallel_parsers
                ),
            );
        }
        if ix.max_file_size_bytes == 0 || ix.max_file_size_bytes > MAX_FILE_SIZE {
            push(
                "indexing.max_file_size_bytes",
                format!(
                    "must be between 1 and {MAX_FILE_SIZE} (got {})",
                    ix.max_file_size_bytes
                ),
            );
        }
        for (i, pattern) in ix.ignore.iter().enumerate() {
            if pattern.trim().is_empty() {
                push(&format!("indexing.ignore[{i}]"), "must not be empty".into());
            } else if pattern.contains('\0') {
                push(
                    &format!("indexing.ignore[{i}]"),
                    "must not contain NUL".into(),
                );
            }
        }

        if let Some(a) = &self.activity {
            if !(1..=crate::ActivityConfig::MAX_RETENTION_DAYS).contains(&a.retention_days) {
                push(
                    "activity.retention_days",
                    format!(
                        "must be between 1 and {}",
                        crate::ActivityConfig::MAX_RETENTION_DAYS
                    ),
                );
            }
            let (lo, hi) = crate::ActivityConfig::ENTRIES_RANGE;
            if !(lo..=hi).contains(&a.max_entries) {
                push(
                    "activity.max_entries",
                    format!("must be between {lo} and {hi}"),
                );
            }
        }

        if let Some(r) = &self.retention {
            let max = crate::RetentionConfig::MAX_DAYS;
            for (key, days) in [
                ("packet_days", r.packet_days),
                ("feedback_days", r.feedback_days),
                ("event_days", r.event_days),
                ("file_change_days", r.file_change_days),
                ("delivery_days", r.delivery_days),
                ("session_days", r.session_days),
            ] {
                if days.is_some_and(|d| !(1..=max).contains(&d)) {
                    push(
                        &format!("retention.{key}"),
                        format!("must be between 1 and {max}"),
                    );
                }
            }
        }

        if let Some(cx) = &self.context {
            let w = cx.ranking;
            for (key, v) in [
                ("relevance", w.relevance),
                ("dependency_proximity", w.dependency_proximity),
                ("freshness", w.freshness),
                ("memory_relevance", w.memory_relevance),
                ("source_confidence", w.source_confidence),
            ] {
                if !(0.0..=1.0).contains(&v) {
                    push(
                        &format!("context.ranking.{key}"),
                        format!("must be between 0 and 1 (got {v})"),
                    );
                }
            }
            if w.relevance
                + w.dependency_proximity
                + w.freshness
                + w.memory_relevance
                + w.source_confidence
                <= 0.0
            {
                push(
                    "context.ranking",
                    "at least one weight must be positive".into(),
                );
            }
            if cx.max_token_budget == 0 {
                push("context.max_token_budget", "must be greater than 0".into());
            }
            if cx.default_token_budget == 0 {
                push(
                    "context.default_token_budget",
                    "must be greater than 0".into(),
                );
            } else if cx.default_token_budget > cx.max_token_budget {
                push(
                    "context.default_token_budget",
                    format!(
                        "({}) must not exceed context.max_token_budget ({})",
                        cx.default_token_budget, cx.max_token_budget
                    ),
                );
            }
        }

        if let Some(k) = &self.knowledge {
            let mut seen = HashSet::new();
            for (i, b) in k.backends.iter().enumerate() {
                let key = format!("knowledge.backends[{i}]");
                if !crate::model::KNOWN_BACKENDS.contains(&b.as_str()) {
                    push(
                        &key,
                        format!(
                            "unknown backend `{b}` (expected one of: {})",
                            crate::model::KNOWN_BACKENDS.join(", ")
                        ),
                    );
                } else if !seen.insert(b.as_str()) {
                    push(&key, format!("duplicate backend `{b}`"));
                }
            }
            let cm = &k.codebase_memory;
            let cmd = cm.command.trim();
            if cmd.is_empty() {
                push(
                    "knowledge.codebase_memory.command",
                    "must not be empty".into(),
                );
            } else if cmd.contains('\0') || cmd.chars().any(char::is_control) {
                push(
                    "knowledge.codebase_memory.command",
                    "must not contain control characters".into(),
                );
            } else if cmd.contains('/') && !std::path::Path::new(cmd).is_absolute() {
                push(
                    "knowledge.codebase_memory.command",
                    "must be an absolute path or a bare executable name found on PATH".into(),
                );
            }
            if cm.timeout_seconds == 0 || cm.timeout_seconds > MAX_BACKEND_TIMEOUT {
                push(
                    "knowledge.codebase_memory.timeout_seconds",
                    format!(
                        "must be between 1 and {MAX_BACKEND_TIMEOUT} (got {})",
                        cm.timeout_seconds
                    ),
                );
            }
        }

        if let Some(or) = &self.orchestration
            && (or.max_parallel_agents == 0 || or.max_parallel_agents > MAX_AGENTS)
        {
            push(
                "orchestration.max_parallel_agents",
                format!(
                    "must be between 1 and {MAX_AGENTS} (got {})",
                    or.max_parallel_agents
                ),
            );
        }

        let mut seen_ids = HashSet::new();
        let mut seen_paths = HashSet::new();
        for (i, repo) in self.repositories.iter().enumerate() {
            let base = format!("repositories[{i}]");
            match Slug::new(repo.id.clone()) {
                Err(e) => push(&format!("{base}.id"), e.to_string()),
                Ok(_) if !seen_ids.insert(repo.id.as_str()) => push(
                    &format!("{base}.id"),
                    format!("duplicate repository id `{}`", repo.id),
                ),
                Ok(_) => {}
            }
            if repo.path.trim().is_empty() {
                push(&format!("{base}.path"), "must not be empty".into());
            } else if repo.path.contains('\0') {
                push(&format!("{base}.path"), "must not contain NUL".into());
            } else if !seen_paths.insert(repo.path.trim_end_matches('/')) {
                push(
                    &format!("{base}.path"),
                    format!("duplicate repository path `{}`", repo.path),
                );
            }
            if let Some(role) = &repo.role {
                if role.trim().is_empty() {
                    push(
                        &format!("{base}.role"),
                        "must not be blank when present".into(),
                    );
                } else if role.chars().count() > 64 || role.chars().any(char::is_control) {
                    push(
                        &format!("{base}.role"),
                        "must be at most 64 characters without control characters".into(),
                    );
                }
            }
            for (j, lang) in repo.languages.iter().enumerate() {
                if Slug::new(lang.clone()).is_err() {
                    push(
                        &format!("{base}.languages[{j}]"),
                        format!("`{lang}` is not a valid language name (use e.g. \"typescript\")"),
                    );
                }
            }
        }

        out
    }
}

impl Config {
    /// Settings that are accepted but deprecated or not implemented yet.
    /// These never make a configuration invalid.
    pub fn warnings(&self) -> Vec<Diagnostic> {
        let mut out = Vec::new();
        if self.orchestration.is_some() {
            out.push(Diagnostic::new(
                "orchestration",
                "deprecated and ignored: Barnhouse does not orchestrate agents or merges; \
                 remove this section (configuration version 2 rejects it; `barnhouse config migrate` removes it)",
            ));
        }
        if let Some(c) = &self.context {
            for (key, set) in [
                ("context.centred_snippets", c.centred_snippets),
                ("context.test_links", c.test_links),
                ("context.similar_commits_gate", c.similar_commits_gate),
                (
                    "context.ranking.agent_access",
                    c.ranking.agent_access != 0.0,
                ),
                ("context.similar_commits", c.similar_commits),
                (
                    "context.ranking.change_frequency",
                    c.ranking.change_frequency != 0.0,
                ),
            ] {
                if set {
                    out.push(removed_key(key));
                }
            }
        }
        if self.context.as_ref().is_some_and(|c| !c.include_provenance) {
            out.push(Diagnostic::new(
                "context.include_provenance",
                "`false` is not supported: context packets always carry provenance",
            ));
        }
        if let Some(k) = &self.knowledge
            && k.codebase_memory != crate::model::CodebaseMemoryConfig::default()
            && !k.backends.iter().any(|b| b == "codebase-memory")
        {
            out.push(Diagnostic::new(
                "knowledge.codebase_memory",
                "configured but not enabled: add \"codebase-memory\" to knowledge.backends to use it",
            ));
        }
        if self.indexing.watch_files {
            out.push(Diagnostic::new(
                "indexing.watch_files",
                "no background daemon: use `barnhouse watch` (foreground) or `indexing.auto_refresh`; setting ignored",
            ));
        }
        if !self.indexing.incremental {
            out.push(Diagnostic::new(
                "indexing.incremental",
                "not supported: indexing is always incremental; use `barnhouse index --full` to rebuild",
            ));
        }
        out
    }
}

/// Warning for a key that earlier versions read and this one ignores (ADR 0063).
fn removed_key(key: &str) -> Diagnostic {
    Diagnostic::new(
        key,
        "removed in 0.2.0, ignored: delete this line (see ADR 0063)",
    )
}

/// Returns a problem description if `value` is not a non-empty relative path
/// that stays inside the workspace root.
fn contained_relative_path_problem(value: &str) -> Option<String> {
    if value.trim().is_empty() {
        return Some("must not be empty".into());
    }
    if value.contains('\0') {
        return Some("must not contain NUL".into());
    }
    let path = Path::new(value);
    if path.is_absolute() || path.has_root() {
        return Some(format!(
            "`{value}` must be relative to the workspace root, not absolute"
        ));
    }
    for component in path.components() {
        match component {
            Component::ParentDir => {
                return Some(format!(
                    "`{value}` must not contain `..`; state must stay inside the workspace"
                ));
            }
            Component::Prefix(_) | Component::RootDir => {
                return Some(format!("`{value}` must be a relative path"));
            }
            Component::CurDir | Component::Normal(_) => {}
        }
    }
    None
}
