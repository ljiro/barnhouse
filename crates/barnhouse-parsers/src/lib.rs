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
mod go;
mod python;

use barnhouse_domain::{Extraction, Language};

pub use detect::detect_language;
pub use go::package_name as go_package_name;

/// Identifies the extractor and grammar versions. Stored with every parsed
/// file; when it changes, previously parsed files are re-parsed.
/// Update when bumping a grammar crate or changing extraction output or what
/// is persisted from it (ecma-4: HTTP client calls are now stored; ecma-5:
/// content terms; ecma-6/py-1: call sites and the Python extractor; go-1:
/// the Go extractor and `go.mod`).
pub const PARSER_VERSION: &str = "ecma-6+py-1+go-1+ts-0.23.2+js-0.25.0+python-0.25.0+go-0.25.0";

/// Maximum characters kept for a symbol signature.
pub const MAX_SIGNATURE_CHARS: usize = 200;
/// Call sites kept per file.
pub const MAX_CALLS_PER_FILE: usize = 5_000;
/// Longest receiver expression kept for a call site.
const MAX_RECEIVER_CHARS: usize = 80;

/// Plain calls that can never resolve to repository code: test-framework
/// functions and language built-ins.
const IGNORED_CALLEES: &[&str] = &[
    "expect",
    "expectTypeOf",
    "it",
    "test",
    "describe",
    "beforeEach",
    "afterEach",
    "beforeAll",
    "afterAll",
    "require",
    "print",
    "len",
    "isinstance",
    "issubclass",
    "str",
    "int",
    "float",
    "bool",
    "list",
    "dict",
    "set",
    "tuple",
    "range",
    "super",
    "getattr",
    "setattr",
    "hasattr",
    "repr",
    "sorted",
    "enumerate",
    "zip",
    "min",
    "max",
    "sum",
    "any",
    "all",
    "type",
    "iter",
    "next",
    "callable",
    "abs",
    "round",
    // Go built-ins.
    "make",
    "append",
    "cap",
    "new",
    "panic",
    "recover",
    "copy",
    "delete",
    "println",
    "close",
    "clear",
];
/// Receivers that are built-in or test-framework objects.
const IGNORED_RECEIVERS: &[&str] = &[
    "console", "Math", "JSON", "Object", "Array", "Promise", "Number", "String", "Symbol",
    "Reflect", "vi", "jest", "pytest",
];

/// Record a call site (bounded per file). Callers are attributed later.
/// Calls that cannot resolve to repository code are not kept: built-ins,
/// test-framework calls, and calls on the result of another call
/// (`expect(x).toBe(y)`).
pub(crate) fn push_call(x: &mut Extraction, name: String, receiver: Option<String>, line: u32) {
    if x.calls.len() >= MAX_CALLS_PER_FILE || name.is_empty() || name.len() > 100 {
        return;
    }
    match receiver.as_deref() {
        None if IGNORED_CALLEES.contains(&name.as_str()) => return,
        Some(r) if r.contains('(') || IGNORED_RECEIVERS.contains(&r) => return,
        _ => {}
    }
    let receiver = receiver
        .filter(|r| !r.is_empty())
        .map(|r| r.chars().take(MAX_RECEIVER_CHARS).collect());
    x.calls.push(barnhouse_domain::ExtractedCall {
        caller: None,
        name,
        receiver,
        line,
    });
}

/// Attribute each call site to the innermost function, method, constructor
/// or class whose lines contain it (module level otherwise).
pub(crate) fn attribute_callers(x: &mut Extraction) {
    use barnhouse_domain::SymbolKind;
    let scopes: Vec<(u32, u32, u32)> = x
        .symbols
        .iter()
        .filter(|s| {
            matches!(
                s.kind,
                SymbolKind::Function
                    | SymbolKind::Method
                    | SymbolKind::Constructor
                    | SymbolKind::Class
            )
        })
        .map(|s| (s.local_id, s.start_line, s.end_line))
        .collect();
    for c in &mut x.calls {
        c.caller = scopes
            .iter()
            .filter(|(_, a, b)| *a <= c.line && c.line <= *b)
            .min_by_key(|(id, a, b)| (b - a, *id))
            .map(|(id, _, _)| *id);
    }
}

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
            adapters: vec![
                Box::new(ecma::EcmaAdapter::default()),
                Box::new(python::PythonAdapter::default()),
                Box::new(go::GoAdapter::default()),
            ],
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
            .map(|a| {
                a.extract(path, source).map(|mut x| {
                    attribute_callers(&mut x);
                    x
                })
            })
    }
}
