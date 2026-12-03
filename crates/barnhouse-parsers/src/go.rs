//! Go extraction (Tree-sitter): symbols, imports, route registrations
//! (`net/http`, gin, echo, chi, gorilla/mux), HTTP client calls, call sites
//! and search terms. Syntactic and file-local; packages are resolved at
//! query time.
//!
//! - Functions are `Name`; methods are `Receiver.Name` (pointer and type
//!   parameters stripped). Structs are classes, interfaces interfaces; struct
//!   fields are properties and interface methods methods of their type.
//! - Imports keep the import path as the specifier; the binding's local name
//!   is the alias or the package name guessed from the path (last segment,
//!   ignoring a `/vN` major-version suffix and `.vN`/`go-` decorations).
//! - `go.mod` yields one `module` symbol named after the module path, used
//!   to resolve imports of the repository's own packages.

use barnhouse_domain::{
    ExtractedApiCall, ExtractedImport, ExtractedSymbol, Extraction, ExtractionMethod,
    ImportBinding, ImportKind, Language, SymbolKind,
};
use tree_sitter::{Node, Parser};

use crate::{LanguageAdapter, MAX_SIGNATURE_CHARS, ParseError};

const HTTP_METHODS: &[&str] = &["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];
/// Methods that register a handler for any (or a pattern-declared) method.
const HANDLE_METHODS: &[&str] = &["HandleFunc", "Handle", "Any", "Match"];
/// Client functions taking the URL first: `http.Get(url)`, `client.Post(url, …)`.
const CLIENT_URL_FIRST: &[&str] = &["Get", "Head", "Post", "PostForm"];
const ENDPOINT_CONFIDENCE: f64 = 0.6;
const CONSUMER_CONFIDENCE: f64 = 0.5;
const MAX_FILE_TERMS: usize = 20_000;
/// Go built-in functions (never repository code). Kept here so the same
/// names stay callable in other languages.
const BUILTINS: &[&str] = &[
    "make", "append", "cap", "len", "new", "panic", "recover", "copy", "delete", "print",
    "println", "close", "clear", "min", "max", "complex", "real", "imag",
];

#[derive(Default)]
pub struct GoAdapter {
    parser: Option<Parser>,
}

impl std::fmt::Debug for GoAdapter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GoAdapter").finish()
    }
}

impl GoAdapter {
    fn parser(&mut self) -> Result<&mut Parser, ParseError> {
        if self.parser.is_none() {
            let mut p = Parser::new();
            p.set_language(&tree_sitter_go::LANGUAGE.into())
                .map_err(|e| ParseError::Init(e.to_string()))?;
            self.parser = Some(p);
        }
        self.parser
            .as_mut()
            .ok_or_else(|| ParseError::Init("go parser".into()))
    }
}

impl LanguageAdapter for GoAdapter {
    fn supports(&self, language: Language) -> bool {
        language == Language::Go
    }

    fn extract(&mut self, path: &str, source: &[u8]) -> Result<Extraction, ParseError> {
        if path == "go.mod" || path.ends_with("/go.mod") {
            return Ok(go_mod(source));
        }
        let tree = self
            .parser()?
            .parse(source, None)
            .ok_or(ParseError::NoTree)?;
        let root = tree.root_node();
        let mut ctx = Go {
            src: source,
            out: Extraction::default(),
        };
        for child in named_children(root) {
            ctx.top_level(child);
        }
        ctx.scan(root);
        ctx.out.terms = terms(root, source);
        Ok(ctx.out)
    }
}

/// The `module` directive of a `go.mod` file as a single symbol.
fn go_mod(source: &[u8]) -> Extraction {
    let text = String::from_utf8_lossy(source);
    let mut out = Extraction::default();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.split("//").next().unwrap_or("").trim();
        let Some(rest) = line.strip_prefix("module") else {
            continue;
        };
        if !rest.starts_with([' ', '\t']) {
            continue;
        }
        let name = rest.trim().trim_matches('"').to_owned();
        if name.is_empty() || name.contains(char::is_whitespace) {
            continue;
        }
        let at = u32::try_from(i + 1).unwrap_or(u32::MAX);
        out.symbols.push(ExtractedSymbol {
            local_id: 0,
            parent: None,
            qualified_name: name.clone(),
            signature: Some(format!("module {name}")),
            name,
            kind: SymbolKind::Module,
            start_line: at,
            end_line: at,
            content_hash: blake3::hash(raw.as_bytes()).to_hex().to_string(),
            method: ExtractionMethod::Syntactic,
            confidence: 1.0,
            metadata: serde_json::Value::Null,
        });
        break;
    }
    out
}

/// The package name an import path most likely declares.
pub fn package_name(import_path: &str) -> String {
    let mut parts: Vec<&str> = import_path.split('/').filter(|s| !s.is_empty()).collect();
    // `example.com/mod/v2` declares the package of `mod`.
    if parts.len() > 1
        && parts.last().is_some_and(|l| {
            l.len() > 1 && l.starts_with('v') && l[1..].chars().all(|c| c.is_ascii_digit())
        })
    {
        parts.pop();
    }
    let last = parts.last().copied().unwrap_or(import_path);
    // `gopkg.in/yaml.v3` → `yaml`; `go-redis` → `redis`.
    let last = last.split('.').next().unwrap_or(last);
    let last = last.strip_prefix("go-").unwrap_or(last);
    last.replace('-', "_")
}

struct Go<'s> {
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

fn exported(name: &str) -> bool {
    name.chars().next().is_some_and(char::is_uppercase)
}

impl Go<'_> {
    fn text(&self, node: Node<'_>) -> &str {
        node.utf8_text(self.src).unwrap_or_default()
    }

    #[allow(clippy::too_many_arguments)]
    fn push_symbol(
        &mut self,
        node: Node<'_>,
        name: &str,
        qualified: String,
        kind: SymbolKind,
        parent: Option<u32>,
        signature: Option<String>,
    ) -> u32 {
        let local_id = u32::try_from(self.out.symbols.len()).unwrap_or(u32::MAX);
        self.out.symbols.push(ExtractedSymbol {
            local_id,
            parent,
            name: name.to_owned(),
            qualified_name: qualified,
            kind,
            start_line: line(node),
            end_line: end_line(node),
            signature,
            content_hash: blake3::hash(&self.src[node.byte_range()])
                .to_hex()
                .to_string(),
            method: ExtractionMethod::Syntactic,
            confidence: 1.0,
            metadata: serde_json::json!({ "exported": exported(name) }),
        });
        local_id
    }

    /// Declaration text up to (not including) the body.
    fn header(&self, node: Node<'_>) -> String {
        let end = node
            .child_by_field_name("body")
            .map_or(node.end_byte(), |b| b.start_byte());
        collapse_ws(&String::from_utf8_lossy(&self.src[node.start_byte()..end]))
    }

    fn top_level(&mut self, node: Node<'_>) {
        match node.kind() {
            "function_declaration" => {
                if let Some(n) = node.child_by_field_name("name") {
                    let name = self.text(n).to_owned();
                    let sig = Some(self.header(node));
                    self.push_symbol(node, &name, name.clone(), SymbolKind::Function, None, sig);
                }
            }
            "method_declaration" => self.method(node),
            "type_declaration" => {
                for spec in named_children(node) {
                    if matches!(spec.kind(), "type_spec" | "type_alias") {
                        self.type_spec(spec);
                    }
                }
            }
            "const_declaration" | "var_declaration" => {
                let constant = node.kind() == "const_declaration";
                let mut specs = Vec::new();
                for c in named_children(node) {
                    match c.kind() {
                        "const_spec" | "var_spec" => specs.push(c),
                        "var_spec_list" => specs.extend(
                            named_children(c)
                                .into_iter()
                                .filter(|s| s.kind() == "var_spec"),
                        ),
                        _ => {}
                    }
                }
                for spec in specs {
                    let mut cursor = spec.walk();
                    let names: Vec<Node<'_>> = spec
                        .children_by_field_name("name", &mut cursor)
                        .filter(|n| n.kind() == "identifier")
                        .collect();
                    for n in names {
                        let name = self.text(n).to_owned();
                        if name == "_" {
                            continue;
                        }
                        let kind = if constant {
                            SymbolKind::Constant
                        } else {
                            SymbolKind::Variable
                        };
                        let sig = Some(collapse_ws(self.text(spec)));
                        self.push_symbol(spec, &name, name.clone(), kind, None, sig);
                    }
                }
            }
            "import_declaration" => self.imports(node),
            _ => {}
        }
    }

    /// The receiver's type name: `(s *Server[T])` → `Server`.
    fn receiver_type(&self, receiver: Node<'_>) -> Option<String> {
        let decl = named_children(receiver)
            .into_iter()
            .find(|c| c.kind() == "parameter_declaration")?;
        let mut ty = decl.child_by_field_name("type")?;
        loop {
            match ty.kind() {
                "pointer_type" => ty = named_children(ty).into_iter().next()?,
                "generic_type" => ty = ty.child_by_field_name("type")?,
                "type_identifier" => return Some(self.text(ty).to_owned()),
                _ => return None,
            }
        }
    }

    fn method(&mut self, node: Node<'_>) {
        let (Some(n), Some(recv)) = (
            node.child_by_field_name("name"),
            node.child_by_field_name("receiver"),
        ) else {
            return;
        };
        let name = self.text(n).to_owned();
        let qualified = match self.receiver_type(recv) {
            Some(t) => format!("{t}.{name}"),
            None => name.clone(),
        };
        let parent = self
            .out
            .symbols
            .iter()
            .find(|s| {
                s.parent.is_none()
                    && matches!(s.kind, SymbolKind::Class | SymbolKind::Type)
                    && qualified.strip_suffix(&format!(".{name}")) == Some(s.name.as_str())
            })
            .map(|s| s.local_id);
        let sig = Some(self.header(node));
        self.push_symbol(node, &name, qualified, SymbolKind::Method, parent, sig);
    }

    fn type_spec(&mut self, spec: Node<'_>) {
        let (Some(n), Some(ty)) = (
            spec.child_by_field_name("name"),
            spec.child_by_field_name("type"),
        ) else {
            return;
        };
        let name = self.text(n).to_owned();
        let kind = match ty.kind() {
            "struct_type" => SymbolKind::Class,
            "interface_type" => SymbolKind::Interface,
            _ => SymbolKind::Type,
        };
        let sig = match kind {
            SymbolKind::Class | SymbolKind::Interface => {
                format!(
                    "type {name} {}",
                    if kind == SymbolKind::Class {
                        "struct"
                    } else {
                        "interface"
                    }
                )
            }
            _ => collapse_ws(&format!("type {}", self.text(spec))),
        };
        let id = self.push_symbol(spec, &name, name.clone(), kind, None, Some(sig));
        match ty.kind() {
            "struct_type" => {
                for list in named_children(ty) {
                    for field in named_children(list) {
                        if field.kind() != "field_declaration" {
                            continue;
                        }
                        let mut cursor = field.walk();
                        let names: Vec<Node<'_>> =
                            field.children_by_field_name("name", &mut cursor).collect();
                        for f in names {
                            let fname = self.text(f).to_owned();
                            let sig = Some(collapse_ws(self.text(field)));
                            self.push_symbol(
                                field,
                                &fname,
                                format!("{name}.{fname}"),
                                SymbolKind::Property,
                                Some(id),
                                sig,
                            );
                        }
                    }
                }
            }
            "interface_type" => {
                for elem in named_children(ty) {
                    if elem.kind() != "method_elem" {
                        continue;
                    }
                    if let Some(m) = elem.child_by_field_name("name") {
                        let mname = self.text(m).to_owned();
                        let sig = Some(collapse_ws(self.text(elem)));
                        self.push_symbol(
                            elem,
                            &mname,
                            format!("{name}.{mname}"),
                            SymbolKind::Method,
                            Some(id),
                            sig,
                        );
                    }
                }
            }
            _ => {}
        }
    }

    fn imports(&mut self, node: Node<'_>) {
        let mut specs = Vec::new();
        for c in named_children(node) {
            match c.kind() {
                "import_spec" => specs.push(c),
                "import_spec_list" => specs.extend(
                    named_children(c)
                        .into_iter()
                        .filter(|s| s.kind() == "import_spec"),
                ),
                _ => {}
            }
        }
        for spec in specs {
            let Some(path) = spec
                .child_by_field_name("path")
                .and_then(|p| self.string_value(p))
            else {
                continue;
            };
            let alias = spec
                .child_by_field_name("name")
                .map(|n| self.text(n).to_owned());
            let bindings = match alias.as_deref() {
                // `import _ "x"`: side effects only.
                Some("_") => vec![],
                // `import . "x"`: names used unqualified.
                Some(".") => vec![ImportBinding {
                    imported: "*".into(),
                    local: "*".into(),
                }],
                Some(a) => vec![ImportBinding {
                    imported: path.clone(),
                    local: a.to_owned(),
                }],
                None => vec![ImportBinding {
                    imported: path.clone(),
                    local: package_name(&path),
                }],
            };
            self.out.imports.push(ExtractedImport {
                specifier: path,
                kind: ImportKind::Static,
                type_only: false,
                bindings,
                line: line(spec),
                method: ExtractionMethod::Syntactic,
                confidence: 1.0,
            });
        }
    }

    /// A string literal's value (interpreted or raw).
    fn string_value(&self, node: Node<'_>) -> Option<String> {
        match node.kind() {
            "interpreted_string_literal" | "raw_string_literal" => {
                let t = self.text(node);
                Some(t.get(1..t.len().saturating_sub(1)).unwrap_or("").to_owned())
            }
            _ => None,
        }
    }

    /// A URL from a literal, `fmt.Sprintf("/x/%d", id)` or a concatenation
    /// (`base + "/users/" + id`), with dynamic parts as `{}` and a leading
    /// base URL dropped.
    fn url_text(&self, node: Node<'_>) -> Option<String> {
        match node.kind() {
            "interpreted_string_literal" | "raw_string_literal" => self.string_value(node),
            "binary_expression" => {
                let l = node.child_by_field_name("left")?;
                let r = node.child_by_field_name("right")?;
                let part = |n: Node<'_>| self.url_text(n).unwrap_or_else(|| "{}".into());
                Some(format!("{}{}", part(l), part(r)))
            }
            "call_expression" => {
                let f = node.child_by_field_name("function")?;
                if !self.text(f).ends_with("Sprintf") {
                    return None;
                }
                let first = named_children(node.child_by_field_name("arguments")?)
                    .into_iter()
                    .next()?;
                let fmt = self.string_value(first)?;
                let mut out = String::new();
                let mut chars = fmt.chars().peekable();
                while let Some(c) = chars.next() {
                    if c == '%' {
                        if chars.peek() == Some(&'%') {
                            chars.next();
                            out.push('%');
                            continue;
                        }
                        // Skip flags and width up to the verb letter.
                        for v in chars.by_ref() {
                            if v.is_ascii_alphabetic() {
                                break;
                            }
                        }
                        out.push_str("{}");
                    } else {
                        out.push(c);
                    }
                }
                Some(out)
            }
            _ => None,
        }
    }

    fn url_pattern(&self, node: Node<'_>) -> Option<String> {
        let raw = self.url_text(node)?;
        let raw = raw
            .strip_prefix("{}")
            .filter(|r| r.starts_with('/'))
            .unwrap_or(&raw);
        barnhouse_domain::api::normalize_route(raw)
    }

    /// Whole-tree pass: call sites, routes, HTTP client calls, errors.
    fn scan(&mut self, root: Node<'_>) {
        let mut cursor = root.walk();
        let mut errors = 0u32;
        loop {
            let node = cursor.node();
            if node.is_error() || node.is_missing() {
                errors = errors.saturating_add(1);
            }
            if node.kind() == "call_expression" {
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
        let args: Vec<Node<'_>> = call
            .child_by_field_name("arguments")
            .map(named_children)
            .unwrap_or_default();
        match func.kind() {
            "identifier" => {
                let name = self.text(func).to_owned();
                if !BUILTINS.contains(&name.as_str()) {
                    crate::push_call(&mut self.out, name, None, at);
                }
            }
            "selector_expression" => {
                let Some(field) = func.child_by_field_name("field") else {
                    return;
                };
                let name = self.text(field).to_owned();
                let receiver = func
                    .child_by_field_name("operand")
                    .map(|o| collapse_ws(self.text(o)));
                self.route(call, func, &name, receiver.as_deref(), &args);
                self.client_call(func, &name, receiver.as_deref(), &args, at);
                crate::push_call(&mut self.out, name, receiver, at);
            }
            _ => {}
        }
    }

    /// `mux.HandleFunc("GET /users/{id}", h)`, `r.GET("/users/:id", h)`,
    /// `r.Get("/users/{id}", h)`, `http.Handle("/x", h)`.
    fn route(
        &mut self,
        call: Node<'_>,
        func: Node<'_>,
        name: &str,
        receiver: Option<&str>,
        args: &[Node<'_>],
    ) {
        let Some(first) = args.first().and_then(|a| self.string_value(*a)) else {
            return;
        };
        let upper = name.to_ascii_uppercase();
        let (http, path) = if HTTP_METHODS.contains(&upper.as_str())
            && (name == upper || name[1..] == name[1..].to_ascii_lowercase())
        {
            (upper, first)
        } else if HANDLE_METHODS.contains(&name) {
            // Go 1.22 patterns may start with a method: "GET /users/{id}".
            match first.split_once(' ') {
                Some((m, p)) if HTTP_METHODS.contains(&m) => (m.to_owned(), p.trim().to_owned()),
                _ => ("ANY".to_owned(), first),
            }
        } else {
            return;
        };
        if !path.starts_with('/') || args.len() < 2 {
            return;
        }
        let Some(pattern) = barnhouse_domain::api::normalize_route(&path) else {
            return;
        };
        let handler = args
            .last()
            .map(|h| collapse_ws(self.text(*h)))
            .unwrap_or_default();
        let label = format!("{http} {path}");
        let signature = collapse_ws(&format!("{} → {handler}", self.text(func)));
        let id = self.push_symbol(
            call,
            &label,
            label.clone(),
            SymbolKind::ApiEndpoint,
            None,
            None,
        );
        if let Some(sym) = self.out.symbols.get_mut(id as usize) {
            sym.signature = Some(signature);
            sym.method = ExtractionMethod::Heuristic;
            sym.confidence = ENDPOINT_CONFIDENCE;
            sym.metadata = serde_json::json!({
                "http_method": http,
                "path": path,
                "route_pattern": pattern,
                "receiver": receiver.unwrap_or_default(),
                "handler": handler,
                "heuristic": "receiver.Method(path, handler)",
            });
        }
    }

    /// `http.Get(url)`, `client.Post(url, …)`,
    /// `http.NewRequest("GET", url, …)`, `http.NewRequestWithContext(ctx, "POST", url, …)`.
    fn client_call(
        &mut self,
        func: Node<'_>,
        name: &str,
        receiver: Option<&str>,
        args: &[Node<'_>],
        at: u32,
    ) {
        let lower = receiver.unwrap_or_default().to_ascii_lowercase();
        let (method, url) = match name {
            "NewRequest" => (args.first(), args.get(1)),
            "NewRequestWithContext" => (args.get(1), args.get(2)),
            n if CLIENT_URL_FIRST.contains(&n) && (lower == "http" || lower.contains("client")) => {
                (None, args.first())
            }
            _ => return,
        };
        let http = match method {
            Some(m) => match self.string_value(*m) {
                Some(v) => v.to_ascii_uppercase(),
                // `http.MethodPost`
                None => self
                    .text(*m)
                    .rsplit('.')
                    .next()
                    .and_then(|c| c.strip_prefix("Method"))
                    .map(str::to_ascii_uppercase)
                    .unwrap_or_default(),
            },
            None if name == "PostForm" => "POST".into(),
            None => name.to_ascii_uppercase(),
        };
        if !HTTP_METHODS.contains(&http.as_str()) {
            return;
        }
        let Some(pattern) = url.and_then(|u| self.url_pattern(*u)) else {
            return;
        };
        self.out.api_calls.push(ExtractedApiCall {
            http_method: http,
            pattern,
            client: collapse_ws(self.text(func)),
            line: at,
            method: ExtractionMethod::Heuristic,
            confidence: CONSUMER_CONFIDENCE,
        });
    }
}

/// Identifier parts and comment words (string literals are never indexed).
fn terms(root: Node<'_>, src: &[u8]) -> String {
    let mut tokens: Vec<String> = Vec::new();
    let mut cursor = root.walk();
    'walk: loop {
        let node = cursor.node();
        let take = matches!(
            node.kind(),
            "identifier"
                | "field_identifier"
                | "type_identifier"
                | "package_identifier"
                | "comment"
        );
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
#[path = "go_tests.rs"]
mod tests;
