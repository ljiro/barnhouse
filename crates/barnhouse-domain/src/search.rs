//! Rows returned by the native search store. Results are always restricted
//! to each repository's **current** (last complete) snapshot.

use barnhouse_shared::Uid;
use serde::{Deserialize, Serialize};

use crate::index::{ExtractionMethod, FileStatus, ImportKind, Language, SymbolKind};
use crate::repository::RepositoryId;

/// Parameters for a native symbol or file search.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StoreSearch {
    /// Search terms; all must match (case-insensitive substring).
    pub terms: Vec<String>,
    /// The full query text, used to rank exact name matches first.
    pub exact: String,
    /// Empty means all repositories.
    pub repositories: Vec<RepositoryId>,
    /// Symbol kinds to include (symbol search only); empty means all.
    pub kinds: Vec<SymbolKind>,
    pub languages: Vec<Language>,
    /// Repository-relative path prefix.
    pub path_prefix: Option<String>,
    pub limit: u32,
    pub offset: u32,
}

/// Where a row came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotRef {
    pub repository_id: RepositoryId,
    pub snapshot_id: Uid,
    pub commit_sha: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SymbolHit {
    pub snapshot: SnapshotRef,
    pub path: String,
    pub language: Language,
    pub name: String,
    pub qualified_name: String,
    pub kind: SymbolKind,
    pub start_line: u32,
    pub end_line: u32,
    pub signature: Option<String>,
    pub method: ExtractionMethod,
    pub confidence: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileHit {
    pub snapshot: SnapshotRef,
    pub path: String,
    pub language: Language,
    pub status: FileStatus,
    pub error: Option<String>,
    /// BLAKE3 of the indexed file version (empty if unreadable when indexed).
    pub content_hash: String,
}

/// A route registration (API endpoint symbol) in a repository's current snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndpointRow {
    pub path: String,
    pub line: u32,
    /// Upper-case HTTP method.
    pub http_method: String,
    /// Normalized route pattern.
    pub pattern: String,
}

/// An outgoing HTTP call in a repository's current snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiCallRow {
    pub path: String,
    pub line: u32,
    pub http_method: String,
    pub pattern: String,
    pub client: String,
}

/// One import statement of a file in a current snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportRow {
    pub path: String,
    pub specifier: String,
    pub kind: ImportKind,
    pub type_only: bool,
    pub line: u32,
    /// Imported names and their local aliases.
    #[serde(default)]
    pub bindings: Vec<crate::index::ImportBinding>,
}

/// A call site in a repository's current snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallRow {
    pub path: String,
    pub line: u32,
    /// Qualified name of the enclosing symbol; `None` at module level.
    pub caller: Option<String>,
    pub callee: String,
    pub receiver: Option<String>,
}

/// Content search over the indexed terms of current files (BM25-ranked).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentQuery {
    /// Normalized terms (see [`search_tokens`]); a file matches any of them.
    pub terms: Vec<String>,
    /// Empty means all repositories.
    pub repositories: Vec<RepositoryId>,
    pub limit: u32,
}

/// A file matching a content query; higher `score` is better.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContentHit {
    pub file: FileHit,
    pub score: f64,
}

/// Longest token kept.
const MAX_TOKEN_CHARS: usize = 40;

/// A token that looks like a key, hash or id rather than a word: long, with
/// several digits. Such tokens are never indexed.
fn random_looking(t: &str) -> bool {
    t.len() >= 16 && t.chars().filter(char::is_ascii_digit).count() >= 4
}

/// Split text into normalized search tokens: words and identifiers, with
/// camelCase, PascalCase, snake_case and kebab-case identifiers split into
/// their parts (the joined form is kept too), lower-cased. Tokens shorter
/// than 2 characters, longer than 40, or random-looking are dropped.
pub fn search_tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for word in text.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$')) {
        let word = word.trim_matches(|c| c == '_' || c == '$');
        if word.is_empty() {
            continue;
        }
        let mut parts: Vec<String> = Vec::new();
        for chunk in word.split(['_', '$']).filter(|c| !c.is_empty()) {
            let chars: Vec<char> = chunk.chars().collect();
            let mut current = String::new();
            for (i, &c) in chars.iter().enumerate() {
                let boundary = i > 0
                    && ((c.is_uppercase() && chars[i - 1].is_lowercase())
                        || (c.is_uppercase()
                            && chars[i - 1].is_uppercase()
                            && chars.get(i + 1).is_some_and(|n| n.is_lowercase()))
                        || (c.is_ascii_digit() != chars[i - 1].is_ascii_digit()));
                if boundary && !current.is_empty() {
                    parts.push(std::mem::take(&mut current));
                }
                current.push(c);
            }
            if !current.is_empty() {
                parts.push(current);
            }
        }
        let joined = word.replace(['_', '$'], "").to_lowercase();
        let mut push = |t: String| {
            let n = t.chars().count();
            if (2..=MAX_TOKEN_CHARS).contains(&n)
                && !random_looking(&t)
                && !t.chars().all(|c| c.is_ascii_digit())
            {
                out.push(t);
            }
        };
        if parts.len() > 1 {
            for p in &parts {
                push(p.to_lowercase());
            }
        }
        push(joined);
    }
    out
}

#[cfg(test)]
mod token_tests {
    use super::*;

    #[test]
    fn identifiers_split_into_parts() {
        assert_eq!(
            search_tokens("parseBody"),
            vec!["parse", "body", "parsebody"]
        );
        assert_eq!(
            search_tokens("HTTPServer max_retry_count"),
            vec![
                "http",
                "server",
                "httpserver",
                "max",
                "retry",
                "count",
                "maxretrycount"
            ]
        );
        assert_eq!(
            search_tokens("// Unwind the memoizer's stack!"),
            vec!["unwind", "the", "memoizer", "stack"]
        );
        assert_eq!(search_tokens("v4 a 2024"), vec!["v4"]);
    }

    #[test]
    fn random_looking_tokens_are_dropped() {
        let key = format!("AKIA{}", "7Q3X9Z1K5M2N8P4R");
        assert!(
            search_tokens(&key).iter().all(|t| !t.contains("7q3x")),
            "{:?}",
            search_tokens(&key)
        );
        assert!(search_tokens(&"x".repeat(41)).is_empty());
    }
}
