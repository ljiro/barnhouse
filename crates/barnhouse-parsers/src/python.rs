//! Python extraction (Tree-sitter): symbols, imports, FastAPI/Flask route
//! registrations, `requests`/`httpx`-style HTTP calls, call sites and search
//! terms. Syntactic and file-local; modules are resolved at query time.
//!
//! Import specifiers are stored in dotted form, with leading dots for
//! relative imports (`.models`, `..`, `app.models`); `from . import a, b`
//! becomes one import per name (`.a`, `.b`) so each can resolve to its own
//! module.

use barnhouse_domain::{
    ExtractedApiCall, ExtractedImport, ExtractedSymbol, Extraction, ExtractionMethod,
    ImportBinding, ImportKind, Language, SymbolKind,
};
use tree_sitter::{Node, Parser};

use crate::{LanguageAdapter, MAX_SIGNATURE_CHARS, ParseError};

const HTTP_METHODS: &[&str] = &["get", "post", "put", "patch", "delete", "head", "options"];
/// Decorator receivers that register routes (FastAPI, Flask, Starlette, …).
const ROUTE_METHODS: &[&str] = &["route", "api_route"];
/// Receivers that look like HTTP clients.
const CLIENT_RECEIVERS: &[&str] = &["requests", "httpx", "session", "client", "aiohttp", "http"];
/// Heuristic route registrations are less certain than syntax.
const ENDPOINT_CONFIDENCE: f64 = 0.6;
const CONSUMER_CONFIDENCE: f64 = 0.5;
/// Terms per file at most.
const MAX_FILE_TERMS: usize = 20_000;

#[derive(Default)]
pub struct PythonAdapter {
    parser: Option<Parser>,
}

impl std::fmt::Debug for PythonAdapter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PythonAdapter").finish()
    }
}

impl PythonAdapter {
    fn parser(&mut self) -> Result<&mut Parser, ParseError> {
        if self.parser.is_none() {
            let mut p = Parser::new();
            p.set_language(&tree_sitter_python::LANGUAGE.into())
                .map_err(|e| ParseError::Init(e.to_string()))?;
            self.parser = Some(p);
        }
        self.parser
            .as_mut()
            .ok_or_else(|| ParseError::Init("python parser".into()))
    }
}

impl LanguageAdapter for PythonAdapter {
    fn supports(&self, language: Language) -> bool {
        language == Language::Python
    }

    fn extract(&mut self, _path: &str, source: &[u8]) -> Result<Extraction, ParseError> {
        let tree = self
            .parser()?
            .parse(source, None)
            .ok_or(ParseError::NoTree)?;
        let root = tree.root_node();
        let mut ctx = Py {
            src: source,
            out: Extraction::default(),
        };
        ctx.block(root, None, "", false);
        ctx.scan(root);
        ctx.out.terms = terms(root, source);
        Ok(ctx.out)
    }
}

struct Py<'s> {
    src: &'s [u8],
    out: Extraction,
}

fn line(node: Node<'_>) -> u32 {
    u32::try_from(node.start_position().row + 1).unwrap_or(u32::MAX)
}

fn end_line(node: Node<'_>) -> u32 {
    u32::try_from(node.end_position().row + 1).unwrap_or(u32::MAX)
}

fn named_children<'t>(node: Node<'t>) -> Vec<Node<'t>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).collect()
}

fn collapse_ws(text: &str) -> String {
    let mut out = String::new();
    for (i, word) in text.split_whitespace().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.push_str(word);
    }
    if out.chars().count() > MAX_SIGNATURE_CHARS {
        out = out.chars().take(MAX_SIGNATURE_CHARS - 1).collect();
        out.push('…');
    }
    out
}

impl Py<'_> {
    fn text(&self, node: Node<'_>) -> &str {
        node.utf8_text(self.src).unwrap_or_default()
    }

    fn push_symbol(
        &mut self,
        node: Node<'_>,
        name: &str,
        kind: SymbolKind,
        parent: Option<u32>,
        prefix: &str,
        signature: Option<String>,
    ) -> u32 {
        let local_id = u32::try_from(self.out.symbols.len()).unwrap_or(u32::MAX);
        let qualified_name = if prefix.is_empty() {
            name.to_owned()
        } else {
            format!("{prefix}.{name}")
        };
        self.out.symbols.push(ExtractedSymbol {
            local_id,
            parent,
            name: name.to_owned(),
            qualified_name,
            kind,
            start_line: line(node),
            end_line: end_line(node),
            signature,
            content_hash: blake3::hash(&self.src[node.byte_range()])
                .to_hex()
                .to_string(),
            method: ExtractionMethod::Syntactic,
            confidence: 1.0,
            metadata: serde_json::Value::Null,
        });
        local_id
    }

    /// The declaration header: `def name(params) -> type` or
    /// `class Name(bases)` (ends at the last header part, so comments before
    /// the body are not included).
    fn header(&self, node: Node<'_>) -> Option<String> {
        let end = [
            "return_type",
            "parameters",
            "superclasses",
            "type_parameters",
            "name",
        ]
        .iter()
        .filter_map(|f| node.child_by_field_name(f))
        .map(|n| n.end_byte())
        .max()?;
        let bytes = self.src.get(node.start_byte()..end)?;
        Some(collapse_ws(&String::from_utf8_lossy(bytes)))
    }

    /// Statements of a module or class body. `in_class` marks methods.
    fn block(&mut self, node: Node<'_>, parent: Option<u32>, prefix: &str, in_class: bool) {
        for child in named_children(node) {
            self.statement(child, parent, prefix, in_class);
        }
    }

    fn statement(&mut self, node: Node<'_>, parent: Option<u32>, prefix: &str, in_class: bool) {
        match node.kind() {
            "function_definition" => self.function(node, node, parent, prefix, in_class),
            "class_definition" => self.class(node, node, parent, prefix),
            "decorated_definition" => {
                let Some(def) = node.child_by_field_name("definition") else {
                    return;
                };
                match def.kind() {
                    "function_definition" => self.function(def, node, parent, prefix, in_class),
                    "class_definition" => self.class(def, node, parent, prefix),
                    _ => {}
                }
                if !in_class {
                    self.routes(node, def);
                }
            }
            "expression_statement" => {
                for child in named_children(node) {
                    if child.kind() == "assignment" {
                        self.assignment(child, parent, prefix, in_class);
                    }
                }
            }
            "import_statement" => self.import(node),
            "import_from_statement" => self.import_from(node),
            // Definitions inside `if TYPE_CHECKING:`, `try:` and the like.
            "if_statement" | "try_statement" | "with_statement" => {
                for child in named_children(node) {
                    if matches!(
                        child.kind(),
                        "block" | "else_clause" | "except_clause" | "finally_clause"
                    ) {
                        for inner in named_children(child) {
                            if inner.kind() == "block" {
                                self.block(inner, parent, prefix, in_class);
                            } else {
                                self.statement(inner, parent, prefix, in_class);
                            }
                        }
                    }
                }
            }
            "block" => self.block(node, parent, prefix, in_class),
            _ => {}
        }
    }

    fn function(
        &mut self,
        def: Node<'_>,
        whole: Node<'_>,
        parent: Option<u32>,
        prefix: &str,
        in_class: bool,
    ) {
        let Some(name) = def
            .child_by_field_name("name")
            .map(|n| self.text(n).to_owned())
        else {
            return;
        };
        let kind = match (in_class, name.as_str()) {
            (true, "__init__") => SymbolKind::Constructor,
            (true, _) => SymbolKind::Method,
            (false, _) => SymbolKind::Function,
        };
        let signature = self.header(def);
        self.push_symbol(whole, &name, kind, parent, prefix, signature);
        // Nested functions are not symbols; their calls belong to this one.
    }

    fn class(&mut self, def: Node<'_>, whole: Node<'_>, parent: Option<u32>, prefix: &str) {
        let Some(name) = def
            .child_by_field_name("name")
            .map(|n| self.text(n).to_owned())
        else {
            return;
        };
        let signature = self.header(def);
        let id = self.push_symbol(whole, &name, SymbolKind::Class, parent, prefix, signature);
        let qualified = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}.{name}")
        };
        if let Some(body) = def.child_by_field_name("body") {
            self.block(body, Some(id), &qualified, true);
        }
    }

    fn assignment(&mut self, node: Node<'_>, parent: Option<u32>, prefix: &str, in_class: bool) {
        let Some(left) = node.child_by_field_name("left") else {
            return;
        };
        if left.kind() != "identifier" {
            return;
        }
        let name = self.text(left).to_owned();
        let kind = if in_class {
            SymbolKind::Property
        } else if name
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
            && name.chars().any(|c| c.is_ascii_uppercase())
        {
            SymbolKind::Constant
        } else {
            SymbolKind::Variable
        };
        let signature = Some(collapse_ws(self.text(node)));
        self.push_symbol(node, &name, kind, parent, prefix, signature);
    }

    fn push_import(&mut self, specifier: String, bindings: Vec<ImportBinding>, at: u32) {
        self.out.imports.push(ExtractedImport {
            specifier,
            kind: ImportKind::Static,
            type_only: false,
            bindings,
            line: at,
            method: ExtractionMethod::Syntactic,
            confidence: 1.0,
        });
    }

    /// `import a.b`, `import a.b as c`.
    fn import(&mut self, node: Node<'_>) {
        let mut cursor = node.walk();
        let names: Vec<Node<'_>> = node.children_by_field_name("name", &mut cursor).collect();
        for n in names {
            let (module, local) = match n.kind() {
                "aliased_import" => (
                    n.child_by_field_name("name")
                        .map(|x| self.text(x).to_owned()),
                    n.child_by_field_name("alias")
                        .map(|x| self.text(x).to_owned()),
                ),
                _ => (Some(self.text(n).to_owned()), None),
            };
            let Some(module) = module else { continue };
            // `import a.b` binds `a`; `import a.b as c` binds `c` to `a.b`.
            let local =
                local.unwrap_or_else(|| module.split('.').next().unwrap_or(&module).to_owned());
            self.push_import(
                module.clone(),
                vec![ImportBinding {
                    imported: module,
                    local,
                }],
                line(node),
            );
        }
    }

    /// `from .x import a as b, c`, `from . import m`, `from x import *`.
    fn import_from(&mut self, node: Node<'_>) {
        let Some(module) = node.child_by_field_name("module_name") else {
            return;
        };
        let module = self.text(module).replace(char::is_whitespace, "");
        let mut bindings = Vec::new();
        let mut cursor = node.walk();
        for n in node.children_by_field_name("name", &mut cursor) {
            let (imported, local) = match n.kind() {
                "aliased_import" => {
                    let imported = n
                        .child_by_field_name("name")
                        .map(|x| self.text(x).to_owned())
                        .unwrap_or_default();
                    let local = n
                        .child_by_field_name("alias")
                        .map_or_else(|| imported.clone(), |x| self.text(x).to_owned());
                    (imported, local)
                }
                _ => {
                    let t = self.text(n).to_owned();
                    (t.clone(), t)
                }
            };
            if !imported.is_empty() {
                bindings.push(ImportBinding { imported, local });
            }
        }
        if named_children(node)
            .iter()
            .any(|c| c.kind() == "wildcard_import")
        {
            bindings.push(ImportBinding {
                imported: "*".into(),
                local: "*".into(),
            });
        }
        let at = line(node);
        if module.chars().all(|c| c == '.') {
            // `from . import a, b`: each name may be a submodule.
            for b in bindings {
                let spec = format!("{module}{}", b.imported);
                self.push_import(spec, vec![b], at);
            }
        } else {
            self.push_import(module, bindings, at);
        }
    }

    /// A string literal's value with interpolations as `{}`.
    fn string_value(&self, node: Node<'_>) -> Option<String> {
        if node.kind() != "string" {
            return None;
        }
        let mut out = String::new();
        for part in named_children(node) {
            match part.kind() {
                "string_content" => out.push_str(self.text(part)),
                "interpolation" => out.push_str("{}"),
                _ => {}
            }
        }
        Some(out)
    }

    /// A URL or route path from a string, dropping a leading base-URL
    /// interpolation (`f"{BASE}/api/users"`).
    fn url_pattern(&self, node: Node<'_>) -> Option<String> {
        let raw = self.string_value(node)?;
        let raw = raw
            .strip_prefix("{}")
            .filter(|r| r.starts_with('/'))
            .unwrap_or(&raw);
        barnhouse_domain::api::normalize_route(raw)
    }

    /// Route registrations on a decorated function:
    /// `@app.get("/users/{id}")`, `@router.post(...)`,
    /// `@app.route("/x", methods=["GET", "POST"])`.
    fn routes(&mut self, decorated: Node<'_>, def: Node<'_>) {
        for deco in named_children(decorated) {
            if deco.kind() != "decorator" {
                continue;
            }
            let Some(call) = named_children(deco)
                .into_iter()
                .find(|c| c.kind() == "call")
            else {
                continue;
            };
            let Some(func) = call
                .child_by_field_name("function")
                .filter(|f| f.kind() == "attribute")
            else {
                continue;
            };
            let method = func
                .child_by_field_name("attribute")
                .map(|a| self.text(a).to_ascii_lowercase())
                .unwrap_or_default();
            let receiver = func
                .child_by_field_name("object")
                .map(|o| self.text(o).to_owned())
                .unwrap_or_default();
            let Some(args) = call.child_by_field_name("arguments") else {
                continue;
            };
            let list = named_children(args);
            let Some(path) = list
                .first()
                .and_then(|a| self.string_value(*a))
                .filter(|p| p.starts_with('/'))
            else {
                continue;
            };
            let methods: Vec<String> = if HTTP_METHODS.contains(&method.as_str()) {
                vec![method.to_ascii_uppercase()]
            } else if ROUTE_METHODS.contains(&method.as_str()) {
                let declared: Vec<String> = list
                    .iter()
                    .filter(|a| a.kind() == "keyword_argument")
                    .filter(|a| {
                        a.child_by_field_name("name")
                            .is_some_and(|n| self.text(n) == "methods")
                    })
                    .filter_map(|a| a.child_by_field_name("value"))
                    .flat_map(named_children)
                    .filter_map(|m| self.string_value(m))
                    .map(|m| m.to_ascii_uppercase())
                    .collect();
                if declared.is_empty() {
                    vec!["GET".to_owned()]
                } else {
                    declared
                }
            } else {
                continue;
            };
            let pattern =
                barnhouse_domain::api::normalize_route(&path).unwrap_or_else(|| path.clone());
            let handler = def
                .child_by_field_name("name")
                .map(|n| self.text(n).to_owned())
                .unwrap_or_default();
            for http in methods {
                let name = format!("{http} {path}");
                let signature = collapse_ws(&format!("{} → {handler}", self.text(deco)));
                let id = self.push_symbol(deco, &name, SymbolKind::ApiEndpoint, None, "", None);
                if let Some(sym) = self.out.symbols.get_mut(id as usize) {
                    sym.signature = Some(signature);
                    sym.method = ExtractionMethod::Heuristic;
                    sym.confidence = ENDPOINT_CONFIDENCE;
                    sym.metadata = serde_json::json!({
                        "http_method": http,
                        "path": path,
                        "route_pattern": pattern,
                        "receiver": receiver,
                        "handler": handler,
                        "heuristic": "@receiver.method(path)",
                    });
                }
            }
        }
    }

    /// Whole-tree pass: call sites, HTTP client calls, error count.
    fn scan(&mut self, root: Node<'_>) {
        let mut cursor = root.walk();
        let mut errors = 0u32;
        loop {
            let node = cursor.node();
            if node.is_error() || node.is_missing() {
                errors = errors.saturating_add(1);
            }
            if node.kind() == "call" {
                self.call(node);
            }
            if cursor.goto_first_child() {
                continue;
            }
            loop {
                if cursor.goto_next_sibling() {
                    break;
                }
                if !cursor.goto_parent() {
                    self.out.error_count = errors;
                    return;
                }
            }
        }
    }

    fn call(&mut self, call: Node<'_>) {
        let Some(func) = call.child_by_field_name("function") else {
            return;
        };
        let at = line(call);
        match func.kind() {
            "identifier" => {
                let name = self.text(func).to_owned();
                crate::push_call(&mut self.out, name, None, at);
            }
            "attribute" => {
                let Some(attr) = func.child_by_field_name("attribute") else {
                    return;
                };
                let name = self.text(attr).to_owned();
                let receiver = func
                    .child_by_field_name("object")
                    .map(|o| collapse_ws(self.text(o)));
                // HTTP client call: `requests.get(url)`, `client.post(f"/x/{id}")`.
                let lower = receiver.as_deref().unwrap_or_default().to_ascii_lowercase();
                let method = name.to_ascii_lowercase();
                if HTTP_METHODS.contains(&method.as_str())
                    && CLIENT_RECEIVERS.iter().any(|r| lower.contains(r))
                    && let Some(pattern) = call
                        .child_by_field_name("arguments")
                        .and_then(|a| named_children(a).into_iter().next())
                        .and_then(|a| self.url_pattern(a))
                {
                    self.out.api_calls.push(ExtractedApiCall {
                        http_method: method.to_ascii_uppercase(),
                        pattern,
                        client: collapse_ws(self.text(func)),
                        line: at,
                        method: ExtractionMethod::Heuristic,
                        confidence: CONSUMER_CONFIDENCE,
                    });
                }
                crate::push_call(&mut self.out, name, receiver, at);
            }
            _ => {}
        }
    }
}

/// Whether a string node is a docstring: the first statement of a module,
/// class or function body.
fn is_docstring(node: Node<'_>) -> bool {
    let Some(stmt) = node.parent().filter(|p| p.kind() == "expression_statement") else {
        return false;
    };
    let Some(body) = stmt.parent() else {
        return false;
    };
    matches!(body.kind(), "module" | "block")
        && body
            .named_child(0)
            .is_some_and(|first| first.id() == stmt.id())
}

/// Identifier parts, comment words and docstring words (other strings are
/// never indexed).
fn terms(root: Node<'_>, src: &[u8]) -> String {
    let mut tokens: Vec<String> = Vec::new();
    let mut cursor = root.walk();
    'walk: loop {
        let node = cursor.node();
        let take = match node.kind() {
            "identifier" | "comment" => true,
            "string" => is_docstring(node),
            _ => false,
        };
        if take {
            if let Ok(text) = node.utf8_text(src) {
                tokens.extend(barnhouse_domain::search::search_tokens(text));
                if tokens.len() >= MAX_FILE_TERMS {
                    tokens.truncate(MAX_FILE_TERMS);
                    break 'walk;
                }
            }
        } else if cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                break 'walk;
            }
        }
    }
    tokens.join(" ")
}

#[cfg(test)]
#[path = "python_tests.rs"]
mod tests;
