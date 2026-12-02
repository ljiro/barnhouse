//! TypeScript / JavaScript extraction (TS, TSX, JS, JSX).
//!
//! Declarations are collected at module, namespace and class scope only;
//! locals inside function bodies are not symbols. `require()` and dynamic
//! `import()` calls are collected anywhere in the file.

use barnhouse_domain::{
    ExportKind, ExtractedApiCall, ExtractedExport, ExtractedImport, ExtractedSymbol, Extraction,
    ExtractionMethod, ImportBinding, ImportKind, Language, SymbolKind,
};
use tree_sitter::{Node, Parser};

use crate::{LanguageAdapter, MAX_SIGNATURE_CHARS, ParseError};

const HTTP_METHODS: &[&str] = &[
    "get", "post", "put", "patch", "delete", "options", "head", "all",
];
/// Confidence assigned to heuristic endpoint detection.
const ENDPOINT_CONFIDENCE: f64 = 0.6;
/// Confidence assigned to heuristic HTTP client call detection.
const CONSUMER_CONFIDENCE: f64 = 0.5;
/// Receiver names that indicate route registration.
const SERVER_RECEIVERS: &[&str] = &["app", "router", "server", "route", "fastify"];
/// Receiver names that indicate an HTTP client.
const CLIENT_RECEIVERS: &[&str] = &[
    "axios",
    "http",
    "client",
    "api",
    "request",
    "ky",
    "got",
    "superagent",
    "fetcher",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Dialect {
    TypeScript,
    Tsx,
    JavaScript,
}

#[derive(Default)]
pub struct EcmaAdapter {
    ts: Option<Parser>,
    tsx: Option<Parser>,
    js: Option<Parser>,
}

impl EcmaAdapter {
    fn parser(&mut self, dialect: Dialect) -> Result<&mut Parser, ParseError> {
        let slot = match dialect {
            Dialect::TypeScript => &mut self.ts,
            Dialect::Tsx => &mut self.tsx,
            Dialect::JavaScript => &mut self.js,
        };
        if slot.is_none() {
            let language: tree_sitter::Language = match dialect {
                Dialect::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
                Dialect::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
                Dialect::JavaScript => tree_sitter_javascript::LANGUAGE.into(),
            };
            let mut parser = Parser::new();
            parser
                .set_language(&language)
                .map_err(|e| ParseError::Init(e.to_string()))?;
            *slot = Some(parser);
        }
        slot.as_mut()
            .ok_or_else(|| ParseError::Init("parser unavailable".into()))
    }
}

fn dialect_for(path: &str) -> Dialect {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".tsx") {
        Dialect::Tsx
    } else if lower.ends_with(".ts") || lower.ends_with(".mts") || lower.ends_with(".cts") {
        Dialect::TypeScript
    } else {
        Dialect::JavaScript
    }
}

impl LanguageAdapter for EcmaAdapter {
    fn supports(&self, language: Language) -> bool {
        matches!(language, Language::TypeScript | Language::JavaScript)
    }

    fn extract(&mut self, path: &str, source: &[u8]) -> Result<Extraction, ParseError> {
        let parser = self.parser(dialect_for(path))?;
        let tree = parser.parse(source, None).ok_or(ParseError::NoTree)?;
        let root = tree.root_node();
        let mut ctx = Ctx {
            src: source,
            out: Extraction::default(),
        };
        ctx.scope(root, None, "");
        ctx.scan_calls_and_errors(root);
        ctx.out.terms = collect_terms(root, source);
        Ok(ctx.out)
        // `tree` is dropped here: syntax trees are not retained after extraction.
    }
}

/// Terms per file at most (bounds index size for generated or minified code).
const MAX_FILE_TERMS: usize = 20_000;

/// Node kinds whose text contributes search terms: identifiers of every
/// flavour and comments. String literals are deliberately excluded (they are
/// where keys, URLs and other secrets usually live).
fn term_node(kind: &str) -> bool {
    matches!(
        kind,
        "identifier"
            | "property_identifier"
            | "type_identifier"
            | "shorthand_property_identifier"
            | "shorthand_property_identifier_pattern"
            | "private_property_identifier"
            | "statement_identifier"
            | "comment"
    )
}

/// Identifier parts and comment words of a file, space-separated.
fn collect_terms(root: Node<'_>, src: &[u8]) -> String {
    let mut tokens: Vec<String> = Vec::new();
    let mut cursor = root.walk();
    'walk: loop {
        let node = cursor.node();
        if term_node(node.kind()) {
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

struct Ctx<'s> {
    src: &'s [u8],
    out: Extraction,
}

fn line(node: Node<'_>) -> u32 {
    u32::try_from(node.start_position().row + 1).unwrap_or(u32::MAX)
}

fn end_line(node: Node<'_>) -> u32 {
    u32::try_from(node.end_position().row + 1).unwrap_or(u32::MAX)
}

fn has_token(node: Node<'_>, token: &str) -> bool {
    let mut cursor = node.walk();
    node.children(&mut cursor)
        .any(|c| !c.is_named() && c.kind() == token)
}

fn named_children<'t>(node: Node<'t>) -> Vec<Node<'t>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).collect()
}

fn collapse_ws(text: &str) -> String {
    let mut out = String::with_capacity(text.len().min(MAX_SIGNATURE_CHARS + 1));
    let mut space = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            space = true;
            continue;
        }
        if space && !out.is_empty() {
            out.push(' ');
        }
        space = false;
        out.push(ch);
        if out.chars().count() >= MAX_SIGNATURE_CHARS {
            out.push('…');
            break;
        }
    }
    out
}

impl<'s> Ctx<'s> {
    fn text(&self, node: Node<'_>) -> &'s str {
        std::str::from_utf8(&self.src[node.byte_range()]).unwrap_or("")
    }

    fn string_value(&self, node: Node<'_>) -> Option<String> {
        match node.kind() {
            "string" => {
                let raw = self.text(node);
                Some(raw.trim_matches(|c| c == '"' || c == '\'').to_owned())
            }
            "template_string" => {
                // Only plain templates without substitutions.
                if named_children(node)
                    .iter()
                    .any(|c| c.kind() == "template_substitution")
                {
                    return None;
                }
                Some(self.text(node).trim_matches('`').to_owned())
            }
            _ => None,
        }
    }

    /// Declaration header: from the node start up to its body (if any).
    fn signature(&self, node: Node<'_>, body: Option<Node<'_>>) -> Option<String> {
        let end = body.map_or(node.end_byte(), |b| b.start_byte());
        let raw = std::str::from_utf8(&self.src[node.start_byte()..end]).ok()?;
        let sig = collapse_ws(raw.trim_end_matches(['{', '=', ' ', '\n']));
        (!sig.is_empty()).then_some(sig)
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

    fn qualified(&self, parent: Option<u32>) -> String {
        parent
            .and_then(|p| self.out.symbols.get(p as usize))
            .map(|s| s.qualified_name.clone())
            .unwrap_or_default()
    }

    /// Walk statements of a module / namespace body.
    fn scope(&mut self, node: Node<'_>, parent: Option<u32>, prefix: &str) {
        for child in named_children(node) {
            self.statement(child, parent, prefix);
        }
    }

    /// Handle one scope-level statement. Returns names declared (for exports).
    fn statement(&mut self, node: Node<'_>, parent: Option<u32>, prefix: &str) -> Vec<String> {
        match node.kind() {
            "import_statement" => {
                self.import_statement(node);
                Vec::new()
            }
            "export_statement" => {
                self.export_statement(node, parent, prefix);
                Vec::new()
            }
            "expression_statement" => {
                for child in named_children(node) {
                    match child.kind() {
                        "internal_module" | "module" => {
                            self.declaration(child, parent, prefix);
                        }
                        "assignment_expression" if parent.is_none() => {
                            self.commonjs_export(child);
                        }
                        _ => {}
                    }
                }
                Vec::new()
            }
            "ambient_declaration" => named_children(node)
                .into_iter()
                .flat_map(|c| self.declaration(c, parent, prefix))
                .collect(),
            _ => self.declaration(node, parent, prefix),
        }
    }

    /// Record a declaration; returns the declared names.
    fn declaration(&mut self, node: Node<'_>, parent: Option<u32>, prefix: &str) -> Vec<String> {
        let name_of = |ctx: &Self, n: Node<'_>| {
            n.child_by_field_name("name")
                .map(|x| ctx.text(x).to_owned())
                .filter(|s| !s.is_empty())
        };
        match node.kind() {
            "function_declaration" | "generator_function_declaration" | "function_signature" => {
                let Some(name) = name_of(self, node) else {
                    return Vec::new();
                };
                let sig = self.signature(node, node.child_by_field_name("body"));
                self.push_symbol(node, &name, SymbolKind::Function, parent, prefix, sig);
                vec![name]
            }
            "class_declaration" | "abstract_class_declaration" | "class" => {
                let Some(name) = name_of(self, node) else {
                    return Vec::new();
                };
                let body = node.child_by_field_name("body");
                let sig = self.signature(node, body);
                let id = self.push_symbol(node, &name, SymbolKind::Class, parent, prefix, sig);
                self.set_heritage(id, node);
                if let Some(body) = body {
                    let q = self.qualified(Some(id));
                    self.class_body(body, id, &q);
                }
                vec![name]
            }
            "interface_declaration" => {
                let Some(name) = name_of(self, node) else {
                    return Vec::new();
                };
                let body = node.child_by_field_name("body");
                let sig = self.signature(node, body);
                let id = self.push_symbol(node, &name, SymbolKind::Interface, parent, prefix, sig);
                self.set_heritage(id, node);
                if let Some(body) = body {
                    let q = self.qualified(Some(id));
                    self.type_members(body, id, &q);
                }
                vec![name]
            }
            "type_alias_declaration" => {
                let Some(name) = name_of(self, node) else {
                    return Vec::new();
                };
                let sig = self.signature(node, node.child_by_field_name("value"));
                self.push_symbol(node, &name, SymbolKind::Type, parent, prefix, sig);
                vec![name]
            }
            "enum_declaration" => {
                let Some(name) = name_of(self, node) else {
                    return Vec::new();
                };
                let sig = self.signature(node, node.child_by_field_name("body"));
                self.push_symbol(node, &name, SymbolKind::Enum, parent, prefix, sig);
                vec![name]
            }
            "internal_module" | "module" => {
                let Some(name) = name_of(self, node) else {
                    return Vec::new();
                };
                let body = node.child_by_field_name("body");
                let sig = self.signature(node, body);
                let kind = if node.kind() == "module" {
                    SymbolKind::Module
                } else {
                    SymbolKind::Namespace
                };
                let id = self.push_symbol(node, &name, kind, parent, prefix, sig);
                if let Some(body) = body {
                    let q = self.qualified(Some(id));
                    self.scope(body, Some(id), &q);
                }
                vec![name]
            }
            "lexical_declaration" | "variable_declaration" => {
                let constant = has_token(node, "const");
                let mut names = Vec::new();
                for decl in named_children(node) {
                    if decl.kind() != "variable_declarator" {
                        continue;
                    }
                    let Some(name_node) = decl.child_by_field_name("name") else {
                        continue;
                    };
                    if name_node.kind() != "identifier" {
                        continue; // destructuring patterns are not symbols
                    }
                    let name = self.text(name_node).to_owned();
                    let value = decl.child_by_field_name("value");
                    let is_fn = value.is_some_and(|v| {
                        matches!(
                            v.kind(),
                            "arrow_function"
                                | "function_expression"
                                | "function"
                                | "generator_function"
                        )
                    });
                    let kind = match (is_fn, constant) {
                        (true, _) => SymbolKind::Function,
                        (false, true) => SymbolKind::Constant,
                        (false, false) => SymbolKind::Variable,
                    };
                    let keyword = if constant { "const" } else { "let" };
                    let body = if is_fn {
                        value.and_then(|v| v.child_by_field_name("body"))
                    } else {
                        value
                    };
                    let sig = self.signature(decl, body).map(|s| format!("{keyword} {s}"));
                    // Use the declarator's range, but include the whole statement for
                    // single-declarator statements so the hash covers the keyword.
                    self.push_symbol(decl, &name, kind, parent, prefix, sig);
                    names.push(name);
                }
                names
            }
            _ => Vec::new(),
        }
    }

    /// Name of a heritage type/expression, without type arguments. Dynamic
    /// expressions (e.g. `mixin(B)`) yield `None`.
    fn heritage_name(&self, node: Node<'_>) -> Option<String> {
        match node.kind() {
            "identifier" | "type_identifier" | "member_expression" | "nested_type_identifier" => {
                Some(collapse_ws(self.text(node)))
            }
            "generic_type" => node
                .child_by_field_name("name")
                .and_then(|n| self.heritage_name(n)),
            _ => None,
        }
    }

    /// Record `extends` / `implements` names in the symbol's metadata.
    fn set_heritage(&mut self, id: u32, decl: Node<'_>) {
        let mut extends = Vec::new();
        let mut implements = Vec::new();
        for child in named_children(decl) {
            match child.kind() {
                "class_heritage" => {
                    for part in named_children(child) {
                        match part.kind() {
                            "extends_clause" => {
                                if let Some(v) = part
                                    .child_by_field_name("value")
                                    .and_then(|v| self.heritage_name(v))
                                {
                                    extends.push(v);
                                }
                            }
                            "implements_clause" => implements.extend(
                                named_children(part)
                                    .into_iter()
                                    .filter_map(|t| self.heritage_name(t)),
                            ),
                            // JavaScript: the heritage expression is a direct child.
                            _ => extends.extend(self.heritage_name(part)),
                        }
                    }
                }
                "extends_type_clause" => extends.extend(
                    named_children(child)
                        .into_iter()
                        .filter_map(|t| self.heritage_name(t)),
                ),
                _ => {}
            }
        }
        if extends.is_empty() && implements.is_empty() {
            return;
        }
        if let Some(sym) = self.out.symbols.get_mut(id as usize) {
            let mut meta = serde_json::Map::new();
            if !extends.is_empty() {
                meta.insert("extends".into(), serde_json::json!(extends));
            }
            if !implements.is_empty() {
                meta.insert("implements".into(), serde_json::json!(implements));
            }
            sym.metadata = serde_json::Value::Object(meta);
        }
    }

    fn class_body(&mut self, body: Node<'_>, parent: u32, prefix: &str) {
        for member in named_children(body) {
            match member.kind() {
                "method_definition" | "abstract_method_signature" | "method_signature" => {
                    let Some(name_node) = member.child_by_field_name("name") else {
                        continue;
                    };
                    let name = self.text(name_node).to_owned();
                    let kind = if name == "constructor" {
                        SymbolKind::Constructor
                    } else {
                        SymbolKind::Method
                    };
                    let sig = self.signature(member, member.child_by_field_name("body"));
                    self.push_symbol(member, &name, kind, Some(parent), prefix, sig);
                }
                "public_field_definition" | "field_definition" => {
                    let name_node = member
                        .child_by_field_name("name")
                        .or_else(|| member.child_by_field_name("property"));
                    let Some(name_node) = name_node else {
                        continue;
                    };
                    let name = self.text(name_node).to_owned();
                    let sig = self.signature(member, member.child_by_field_name("value"));
                    self.push_symbol(
                        member,
                        &name,
                        SymbolKind::Property,
                        Some(parent),
                        prefix,
                        sig,
                    );
                }
                _ => {}
            }
        }
    }

    fn type_members(&mut self, body: Node<'_>, parent: u32, prefix: &str) {
        for member in named_children(body) {
            let kind = match member.kind() {
                "property_signature" => SymbolKind::Property,
                "method_signature" => SymbolKind::Method,
                _ => continue,
            };
            let Some(name_node) = member.child_by_field_name("name") else {
                continue;
            };
            let name = self.text(name_node).to_owned();
            let sig = self.signature(member, None);
            self.push_symbol(member, &name, kind, Some(parent), prefix, sig);
        }
    }

    fn import_statement(&mut self, node: Node<'_>) {
        let type_only = has_token(node, "type");
        let mut bindings = Vec::new();
        let mut kind = ImportKind::Static;
        let mut specifier = node
            .child_by_field_name("source")
            .and_then(|s| self.string_value(s));
        for child in named_children(node) {
            match child.kind() {
                "import_clause" => {
                    for part in named_children(child) {
                        match part.kind() {
                            "identifier" => bindings.push(ImportBinding {
                                imported: "default".into(),
                                local: self.text(part).to_owned(),
                            }),
                            "namespace_import" => {
                                if let Some(id) = named_children(part)
                                    .into_iter()
                                    .find(|n| n.kind() == "identifier")
                                {
                                    bindings.push(ImportBinding {
                                        imported: "*".into(),
                                        local: self.text(id).to_owned(),
                                    });
                                }
                            }
                            "named_imports" => {
                                for spec in named_children(part) {
                                    if spec.kind() != "import_specifier" {
                                        continue;
                                    }
                                    let Some(name) = spec.child_by_field_name("name") else {
                                        continue;
                                    };
                                    let imported = self.text(name).to_owned();
                                    let local = spec.child_by_field_name("alias").map_or_else(
                                        || imported.clone(),
                                        |a| self.text(a).to_owned(),
                                    );
                                    bindings.push(ImportBinding { imported, local });
                                }
                            }
                            _ => {}
                        }
                    }
                }
                // TS: import x = require('y')
                "import_require_clause" => {
                    kind = ImportKind::Require;
                    for part in named_children(child) {
                        match part.kind() {
                            "identifier" => bindings.push(ImportBinding {
                                imported: "*".into(),
                                local: self.text(part).to_owned(),
                            }),
                            "string" => specifier = self.string_value(part),
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(specifier) = specifier {
            self.out.imports.push(ExtractedImport {
                specifier,
                kind,
                type_only,
                bindings,
                line: line(node),
                method: ExtractionMethod::Syntactic,
                confidence: 1.0,
            });
        }
    }

    fn push_export(
        &mut self,
        node: Node<'_>,
        name: String,
        local_name: Option<String>,
        kind: ExportKind,
        source: Option<String>,
    ) {
        self.out.exports.push(ExtractedExport {
            name,
            local_name,
            kind,
            source,
            line: line(node),
            method: ExtractionMethod::Syntactic,
            confidence: 1.0,
        });
    }

    fn export_statement(&mut self, node: Node<'_>, parent: Option<u32>, prefix: &str) {
        let is_default = has_token(node, "default");
        let source = node
            .child_by_field_name("source")
            .and_then(|s| self.string_value(s));

        if let Some(decl) = node.child_by_field_name("declaration") {
            let names = self.statement(decl, parent, prefix);
            if names.is_empty() && is_default {
                self.push_export(node, "default".into(), None, ExportKind::Default, None);
            }
            for name in names {
                if is_default {
                    self.push_export(
                        node,
                        "default".into(),
                        Some(name),
                        ExportKind::Default,
                        None,
                    );
                } else {
                    self.push_export(node, name, None, ExportKind::Named, None);
                }
            }
            return;
        }

        if is_default {
            // `export default <expr>` (class/function expressions may be named).
            let value = node.child_by_field_name("value").or_else(|| {
                named_children(node)
                    .into_iter()
                    .find(|c| !matches!(c.kind(), "comment" | "decorator"))
            });
            let local = value.and_then(|v| match v.kind() {
                "identifier" => Some(self.text(v).to_owned()),
                "class"
                | "function_expression"
                | "function"
                | "class_declaration"
                | "function_declaration" => {
                    let names = self.declaration(v, parent, prefix);
                    names.into_iter().next()
                }
                _ => None,
            });
            self.push_export(node, "default".into(), local, ExportKind::Default, None);
            return;
        }

        let mut handled = false;
        for child in named_children(node) {
            match child.kind() {
                "export_clause" => {
                    handled = true;
                    for spec in named_children(child) {
                        if spec.kind() != "export_specifier" {
                            continue;
                        }
                        let Some(name) = spec.child_by_field_name("name") else {
                            continue;
                        };
                        let local = self.text(name).to_owned();
                        let exported = spec
                            .child_by_field_name("alias")
                            .map_or_else(|| local.clone(), |a| self.text(a).to_owned());
                        let kind = if source.is_some() {
                            ExportKind::ReExport
                        } else {
                            ExportKind::Named
                        };
                        let local_name = (local != exported).then_some(local);
                        self.push_export(node, exported, local_name, kind, source.clone());
                    }
                }
                "namespace_export" => {
                    handled = true;
                    let name = named_children(child)
                        .into_iter()
                        .next()
                        .map_or_else(|| "*".to_owned(), |n| self.text(n).to_owned());
                    self.push_export(node, name, None, ExportKind::ReExport, source.clone());
                }
                _ => {}
            }
        }
        if !handled && source.is_some() && has_token(node, "*") {
            self.push_export(node, "*".into(), None, ExportKind::All, source.clone());
            handled = true;
        }
        if handled && let Some(spec) = source {
            self.out.imports.push(ExtractedImport {
                specifier: spec,
                kind: ImportKind::ReExport,
                type_only: has_token(node, "type"),
                bindings: Vec::new(),
                line: line(node),
                method: ExtractionMethod::Syntactic,
                confidence: 1.0,
            });
        }
    }

    /// `module.exports = ...`, `module.exports.x = ...`, `exports.x = ...`.
    fn commonjs_export(&mut self, assign: Node<'_>) {
        let Some(left) = assign.child_by_field_name("left") else {
            return;
        };
        if left.kind() != "member_expression" {
            return;
        }
        let target = self.text(left);
        let name = if target == "module.exports" {
            "default".to_owned()
        } else if let Some(rest) = target
            .strip_prefix("module.exports.")
            .or_else(|| target.strip_prefix("exports."))
        {
            if rest.is_empty() || rest.contains('.') {
                return;
            }
            rest.to_owned()
        } else {
            return;
        };
        self.push_export(assign, name, None, ExportKind::CommonJs, None);
    }

    /// Whole-tree pass: `require()`, `import()`, heuristic HTTP endpoints, and
    /// syntax-error counting. Iterative to avoid deep recursion.
    fn scan_calls_and_errors(&mut self, root: Node<'_>) {
        let mut cursor = root.walk();
        let mut errors = 0u32;
        loop {
            let node = cursor.node();
            if node.is_error() || node.is_missing() {
                errors = errors.saturating_add(1);
            }
            if node.kind() == "call_expression" {
                self.record_call(node);
                self.call(node);
            }
            if node.kind() == "new_expression"
                && let Some(ctor) = node.child_by_field_name("constructor")
            {
                self.push_call(ctor, line(node));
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

    /// A call site for the call graph: `f()`, `a.b.f()`, `new F()`.
    fn record_call(&mut self, call: Node<'_>) {
        if let Some(callee) = call.child_by_field_name("function") {
            self.push_call(callee, line(call));
        }
    }

    fn push_call(&mut self, callee: Node<'_>, at: u32) {
        let (name, receiver) = match callee.kind() {
            "identifier" => (self.text(callee).to_owned(), None),
            "member_expression" => {
                let Some(prop) = callee.child_by_field_name("property") else {
                    return;
                };
                let receiver = callee
                    .child_by_field_name("object")
                    .map(|o| collapse_ws(self.text(o)));
                (self.text(prop).to_owned(), receiver)
            }
            _ => return,
        };
        crate::push_call(&mut self.out, name, receiver, at);
    }

    fn call(&mut self, call: Node<'_>) {
        let Some(callee) = call.child_by_field_name("function") else {
            return;
        };
        let args = call.child_by_field_name("arguments");
        let first_arg = args.and_then(|a| named_children(a).into_iter().next());
        match callee.kind() {
            "identifier" if self.text(callee) == "require" => {
                if let Some(spec) = first_arg.and_then(|a| self.string_value(a)) {
                    self.out.imports.push(ExtractedImport {
                        specifier: spec,
                        kind: ImportKind::Require,
                        type_only: false,
                        bindings: Vec::new(),
                        line: line(call),
                        method: ExtractionMethod::Syntactic,
                        confidence: 1.0,
                    });
                }
            }
            "import" => {
                if let Some(spec) = first_arg.and_then(|a| self.string_value(a)) {
                    self.out.imports.push(ExtractedImport {
                        specifier: spec,
                        kind: ImportKind::Dynamic,
                        type_only: false,
                        bindings: Vec::new(),
                        line: line(call),
                        method: ExtractionMethod::Syntactic,
                        confidence: 1.0,
                    });
                }
            }
            "identifier" if self.text(callee) == "fetch" => {
                if let Some(args) = args {
                    self.fetch_call(call, args);
                }
            }
            "member_expression" => {
                if let Some(args) = args {
                    self.http_member_call(call, callee, args);
                }
            }
            _ => {}
        }
    }

    /// URL pattern from a string or template literal (`${x}` becomes `{}`).
    fn url_pattern(&self, node: Node<'_>) -> Option<String> {
        let raw = match node.kind() {
            "string" => self.string_value(node)?,
            "template_string" => {
                let mut out = String::new();
                let mut cursor = node.walk();
                for part in node.children(&mut cursor) {
                    match part.kind() {
                        "template_substitution" => out.push_str("{}"),
                        "string_fragment" => out.push_str(self.text(part)),
                        "`" => {}
                        _ if !part.is_named() => {}
                        _ => out.push_str(self.text(part)),
                    }
                }
                // Grammars without string_fragment nodes: fall back to raw text.
                if out.is_empty() {
                    let text = self.text(node).trim_matches('`');
                    let mut fallback = String::new();
                    let mut rest = text;
                    while let Some(start) = rest.find("${") {
                        fallback.push_str(&rest[..start]);
                        match rest[start..].find('}') {
                            Some(end) => {
                                fallback.push_str("{}");
                                rest = &rest[start + end + 1..];
                            }
                            None => {
                                rest = "";
                            }
                        }
                    }
                    fallback.push_str(rest);
                    out = fallback;
                }
                out
            }
            _ => return None,
        };
        barnhouse_domain::api::normalize_route(&raw)
    }

    fn push_api_call(
        &mut self,
        call: Node<'_>,
        http: &str,
        pattern: String,
        client: &str,
        confidence: f64,
    ) {
        self.out.api_calls.push(ExtractedApiCall {
            http_method: http.to_owned(),
            pattern,
            client: collapse_ws(client),
            line: line(call),
            method: ExtractionMethod::Heuristic,
            confidence,
        });
    }

    /// `fetch(url, { method: 'POST' })`.
    fn fetch_call(&mut self, call: Node<'_>, args: Node<'_>) {
        let list = named_children(args);
        let Some(pattern) = list.first().and_then(|a| self.url_pattern(*a)) else {
            return;
        };
        let mut http = "GET".to_owned();
        if let Some(opts) = list.get(1).filter(|o| o.kind() == "object") {
            for pair in named_children(*opts) {
                if pair.kind() != "pair" {
                    continue;
                }
                let key = pair
                    .child_by_field_name("key")
                    .map(|k| self.text(k).trim_matches(|c| c == '"' || c == '\''));
                if key == Some("method")
                    && let Some(v) = pair
                        .child_by_field_name("value")
                        .and_then(|v| self.string_value(v))
                {
                    http = v.to_ascii_uppercase();
                }
            }
        }
        self.push_api_call(call, &http, pattern, "fetch", CONSUMER_CONFIDENCE);
    }

    /// `<receiver>.<httpMethod>(path, ...)`: a server route registration
    /// (Express, Koa-router, Fastify, ...) or a client call (axios, ky, ...).
    fn http_member_call(&mut self, call: Node<'_>, callee: Node<'_>, args: Node<'_>) {
        let Some(property) = callee.child_by_field_name("property") else {
            return;
        };
        let method = self.text(property).to_ascii_lowercase();
        if !HTTP_METHODS.contains(&method.as_str()) {
            return;
        }
        let list = named_children(args);
        let Some(first) = list.first().copied() else {
            return;
        };
        let receiver = callee
            .child_by_field_name("object")
            .map(|o| self.text(o).to_owned())
            .unwrap_or_default();
        let lower = receiver.to_ascii_lowercase();
        let handler_last = list.len() >= 2
            && list.last().is_some_and(|a| {
                matches!(
                    a.kind(),
                    "arrow_function" | "function_expression" | "function"
                )
            });
        let server = SERVER_RECEIVERS.iter().any(|r| lower.contains(r));
        let client = CLIENT_RECEIVERS.iter().any(|r| lower.contains(r));
        let http = method.to_ascii_uppercase();

        if server || (handler_last && !client) {
            let Some(path) = self.string_value(first).filter(|p| p.starts_with('/')) else {
                return;
            };
            let pattern =
                barnhouse_domain::api::normalize_route(&path).unwrap_or_else(|| path.clone());
            let name = format!("{http} {path}");
            let id = self.push_symbol(call, &name, SymbolKind::ApiEndpoint, None, "", None);
            let signature = format!("{}({path:?}, …)", collapse_ws(self.text(callee)));
            if let Some(sym) = self.out.symbols.get_mut(id as usize) {
                sym.signature = Some(signature);
                sym.method = ExtractionMethod::Heuristic;
                sym.confidence = ENDPOINT_CONFIDENCE;
                sym.metadata = serde_json::json!({
                    "http_method": http,
                    "path": path,
                    "route_pattern": pattern,
                    "receiver": receiver,
                    "heuristic": "receiver.method(path, handler)",
                });
            }
        } else if client && let Some(pattern) = self.url_pattern(first) {
            let client_text = self.text(callee).to_owned();
            self.push_api_call(call, &http, pattern, &client_text, CONSUMER_CONFIDENCE);
        }
    }
}

#[cfg(test)]
mod tests;
