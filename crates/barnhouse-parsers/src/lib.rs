//! Language detection and structural extraction.
//!
//! Tree-sitter is a parsing dependency only; Barnhouse owns extraction. Each
//! language is handled by a [`LanguageAdapter`]; adding Python, Go, Rust, ...
//! means adding an adapter and registering it in [`Parsers`].
//!
//! Extraction is syntactic and file-local. It does not resolve modules or
//! claim runtime call relationships.

mod detect;
mod ecma;

use barnhouse_domain::{Extraction, Language};

pub use detect::detect_language;

/// Identifies the extractor and grammar versions. Stored with every parsed
/// file; when it changes, previously parsed files are re-parsed.
/// Update when bumping a grammar crate or changing extraction output or what
/// is persisted from it (ecma-4: HTTP client calls are now stored).
pub const PARSER_VERSION: &str = "ecma-5+ts-0.23.2+js-0.25.0";

/// Maximum characters kept for a symbol signature.
pub const MAX_SIGNATURE_CHARS: usize = 200;

#[derive(Debug, thiserror::Error)]
pub enum ParseError {
    #[error("parser could not be initialized: {0}")]
    Init(String),
    #[error("parser produced no syntax tree")]
    NoTree,
}

/// A structural extractor for one family of languages.
pub trait LanguageAdapter: Send {
    fn supports(&self, language: Language) -> bool;
    /// Extract symbols, imports and exports. `path` selects dialects
    /// (e.g. `.tsx`) and is never read from disk.
    fn extract(&mut self, path: &str, source: &[u8]) -> Result<Extraction, ParseError>;
}

/// Per-thread parser set. Not shareable across threads (Tree-sitter parsers
/// are stateful); create one per worker.
pub struct Parsers {
    adapters: Vec<Box<dyn LanguageAdapter>>,
}

impl std::fmt::Debug for Parsers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Parsers")
            .field("adapters", &self.adapters.len())
            .finish()
    }
}

impl Default for Parsers {
    fn default() -> Self {
        Self::new()
    }
}

impl Parsers {
    pub fn new() -> Self {
        Self {
            adapters: vec![Box::new(ecma::EcmaAdapter::default())],
        }
    }

    /// Whether `language` has a structural parser.
    pub fn supports(&self, language: Language) -> bool {
        self.adapters.iter().any(|a| a.supports(language))
    }

    /// Extract structure, or `None` if the language has no adapter.
    pub fn extract(
        &mut self,
        language: Language,
        path: &str,
        source: &[u8],
    ) -> Option<Result<Extraction, ParseError>> {
        self.adapters
            .iter_mut()
            .find(|a| a.supports(language))
            .map(|a| a.extract(path, source))
    }
}
