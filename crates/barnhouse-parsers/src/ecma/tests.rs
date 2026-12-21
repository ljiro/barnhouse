use barnhouse_domain::{ExportKind, ExtractionMethod, ImportKind, Language, SymbolKind};

use crate::Parsers;

fn extract(path: &str, src: &str) -> barnhouse_domain::Extraction {
    let lang = crate::detect_language(path);
    Parsers::new()
        .extract(lang, path, src.as_bytes())
        .expect("supported")
        .expect("parsed")
}

fn sym<'a>(
    x: &'a barnhouse_domain::Extraction,
    qualified: &str,
) -> &'a barnhouse_domain::ExtractedSymbol {
    x.symbols
        .iter()
        .find(|s| s.qualified_name == qualified)
        .unwrap_or_else(|| {
            panic!(
                "missing {qualified}; have {:?}",
                x.symbols
                    .iter()
                    .map(|s| &s.qualified_name)
                    .collect::<Vec<_>>()
            )
        })
}

const TS: &str = r#"import express, { Router as R, type Request } from "express";
import * as path from 'path';
import type { User } from "./types";
import "./side-effect";
import legacy = require("legacy-lib");

export interface UserRepo {
  find(id: string): Promise<User>;
  readonly name: string;
}

export type Id = string | number;

export enum Role { Admin, User }

export abstract class BaseService {
  protected abstract load(): void;
}

export class UserService extends BaseService implements UserRepo {
  name = "users";
  constructor(private repo: UserRepo) { super(); }
  async find(id: string): Promise<User> {
    const local = 1; // not a symbol
    return this.repo.find(id);
  }
  protected load(): void {}
}

export function createUser(name: string): User {
  function helper() {}
  return { name } as User;
}

export const MAX_USERS = 100;
let counter = 0;
export const handler = async (req: Request) => { return counter; };

namespace Utils {
  export function slug(s: string) { return s; }
}

export default UserService;
export { createUser as makeUser, MAX_USERS };
export * from "./models";
export * as helpers from "./helpers";
export { thing } from "./thing";

const lazy = () => import("./lazy");
const cfg = require("./config.json");

const app = express();
app.get("/users/:id", handler);
router.post('/users', handler);
app.use("/static", handler);
"#;

#[test]
fn extracts_typescript_symbols() {
    let x = extract("src/user.ts", TS);
    assert_eq!(x.error_count, 0, "fixture should parse cleanly");

    assert_eq!(sym(&x, "UserRepo").kind, SymbolKind::Interface);
    assert_eq!(sym(&x, "UserRepo.find").kind, SymbolKind::Method);
    assert_eq!(sym(&x, "UserRepo.name").kind, SymbolKind::Property);
    assert_eq!(sym(&x, "Id").kind, SymbolKind::Type);
    assert_eq!(sym(&x, "Role").kind, SymbolKind::Enum);
    assert_eq!(sym(&x, "BaseService").kind, SymbolKind::Class);
    assert_eq!(sym(&x, "BaseService.load").kind, SymbolKind::Method);

    let class = sym(&x, "UserService");
    assert_eq!(class.kind, SymbolKind::Class);
    assert_eq!(class.start_line, 20);
    assert!(class.end_line > class.start_line);
    assert!(
        class
            .signature
            .as_deref()
            .unwrap()
            .starts_with("class UserService extends BaseService implements UserRepo"),
        "{:?}",
        class.signature
    );
    assert_eq!(
        sym(&x, "UserService.constructor").kind,
        SymbolKind::Constructor
    );
    assert_eq!(sym(&x, "UserService.name").kind, SymbolKind::Property);
    let find = sym(&x, "UserService.find");
    assert_eq!(find.kind, SymbolKind::Method);
    assert_eq!(find.parent, Some(class.local_id));
    assert_eq!(
        find.signature.as_deref(),
        Some("async find(id: string): Promise<User>")
    );

    assert_eq!(sym(&x, "createUser").kind, SymbolKind::Function);
    assert_eq!(sym(&x, "MAX_USERS").kind, SymbolKind::Constant);
    assert_eq!(sym(&x, "counter").kind, SymbolKind::Variable);
    assert_eq!(sym(&x, "handler").kind, SymbolKind::Function);
    assert_eq!(sym(&x, "Utils").kind, SymbolKind::Namespace);
    assert_eq!(sym(&x, "Utils.slug").kind, SymbolKind::Function);

    // Locals inside function bodies are not symbols.
    assert!(
        !x.symbols
            .iter()
            .any(|s| s.name == "local" || s.name == "helper")
    );
    // Parents always precede children.
    for s in &x.symbols {
        if let Some(p) = s.parent {
            assert!(p < s.local_id);
        }
    }
}

#[test]
fn extracts_typescript_imports() {
    let x = extract("src/user.ts", TS);
    let by_spec = |s: &str| {
        x.imports
            .iter()
            .find(|i| i.specifier == s)
            .unwrap_or_else(|| panic!("missing import {s}: {:?}", x.imports))
    };
    let express = by_spec("express");
    assert_eq!(express.kind, ImportKind::Static);
    let names: Vec<(&str, &str)> = express
        .bindings
        .iter()
        .map(|b| (b.imported.as_str(), b.local.as_str()))
        .collect();
    assert_eq!(
        names,
        vec![
            ("default", "express"),
            ("Router", "R"),
            ("Request", "Request")
        ]
    );
    assert_eq!(by_spec("path").bindings[0].imported, "*");
    assert!(by_spec("./types").type_only);
    assert!(by_spec("./side-effect").bindings.is_empty());
    assert_eq!(by_spec("legacy-lib").kind, ImportKind::Require);
    assert_eq!(by_spec("./lazy").kind, ImportKind::Dynamic);
    assert_eq!(by_spec("./config.json").kind, ImportKind::Require);
    assert_eq!(by_spec("./models").kind, ImportKind::ReExport);
    assert_eq!(by_spec("./helpers").kind, ImportKind::ReExport);
    assert_eq!(by_spec("./thing").kind, ImportKind::ReExport);
    assert!(
        x.imports
            .iter()
            .all(|i| i.method == ExtractionMethod::Syntactic)
    );
}

#[test]
fn extracts_typescript_exports() {
    let x = extract("src/user.ts", TS);
    let find = |name: &str, kind: ExportKind| {
        x.exports
            .iter()
            .find(|e| e.name == name && e.kind == kind)
            .unwrap_or_else(|| panic!("missing export {name} {kind:?}: {:?}", x.exports))
    };
    find("UserRepo", ExportKind::Named);
    find("UserService", ExportKind::Named);
    find("createUser", ExportKind::Named);
    find("handler", ExportKind::Named);
    assert_eq!(
        find("default", ExportKind::Default).local_name.as_deref(),
        Some("UserService")
    );
    assert_eq!(
        find("makeUser", ExportKind::Named).local_name.as_deref(),
        Some("createUser")
    );
    find("MAX_USERS", ExportKind::Named);
    assert_eq!(
        find("*", ExportKind::All).source.as_deref(),
        Some("./models")
    );
    assert_eq!(
        find("helpers", ExportKind::ReExport).source.as_deref(),
        Some("./helpers")
    );
    find("thing", ExportKind::ReExport);
}

#[test]
fn detects_http_endpoints_heuristically() {
    let x = extract("src/server.ts", TS);
    let endpoints: Vec<_> = x
        .symbols
        .iter()
        .filter(|s| s.kind == SymbolKind::ApiEndpoint)
        .collect();
    let names: Vec<&str> = endpoints.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, vec!["GET /users/:id", "POST /users"]);
    for e in endpoints {
        assert_eq!(e.method, ExtractionMethod::Heuristic);
        assert!(e.confidence < 1.0);
        assert_eq!(
            e.metadata["path"].as_str().unwrap().chars().next(),
            Some('/')
        );
    }
}

#[test]
fn extracts_javascript_and_commonjs() {
    let src = r#"
const fs = require('fs');
class Store {
  items = [];
  constructor() {}
  add(x) { this.items.push(x); }
}
function* gen() {}
module.exports = Store;
module.exports.helper = function () {};
exports.other = 1;
export default function () {}
"#;
    let x = extract("lib/store.js", src);
    assert_eq!(sym(&x, "Store").kind, SymbolKind::Class);
    assert_eq!(sym(&x, "Store.items").kind, SymbolKind::Property);
    assert_eq!(sym(&x, "Store.add").kind, SymbolKind::Method);
    assert_eq!(sym(&x, "gen").kind, SymbolKind::Function);
    assert_eq!(x.imports[0].specifier, "fs");
    let cjs: Vec<&str> = x
        .exports
        .iter()
        .filter(|e| e.kind == ExportKind::CommonJs)
        .map(|e| e.name.as_str())
        .collect();
    assert_eq!(cjs, vec!["default", "helper", "other"]);
    assert!(
        x.exports
            .iter()
            .any(|e| e.kind == ExportKind::Default && e.local_name.is_none())
    );
}

#[test]
fn parses_tsx_and_jsx() {
    let tsx =
        "export function App(props: { title: string }) { return <div>{props.title}</div>; }\n";
    let x = extract("src/App.tsx", tsx);
    assert_eq!(x.error_count, 0);
    assert_eq!(sym(&x, "App").kind, SymbolKind::Function);

    let jsx = "export const Button = () => <button>ok</button>;\n";
    let x = extract("src/Button.jsx", jsx);
    assert_eq!(x.error_count, 0);
    assert_eq!(sym(&x, "Button").kind, SymbolKind::Function);
}

#[test]
fn recovers_from_syntax_errors() {
    let x = extract(
        "src/broken.ts",
        "export function ok() {}\nclass {{{ \nexport const z = ;\n",
    );
    assert!(x.error_count > 0);
    assert!(x.symbols.iter().any(|s| s.name == "ok"));
}

#[test]
fn content_hash_tracks_symbol_text() {
    let a = extract(
        "a.ts",
        "export function f() { return 1; }\nexport function g() {}\n",
    );
    let b = extract(
        "a.ts",
        "export function f() { return 2; }\nexport function g() {}\n",
    );
    assert_ne!(sym(&a, "f").content_hash, sym(&b, "f").content_hash);
    assert_eq!(sym(&a, "g").content_hash, sym(&b, "g").content_hash);
}

#[test]
fn signatures_are_bounded() {
    let long = format!(
        "export function f({}) {{}}\n",
        "a: number, ".repeat(100) + "z: number"
    );
    let x = extract("a.ts", &long);
    let sig = sym(&x, "f").signature.clone().unwrap();
    assert!(sig.chars().count() <= crate::MAX_SIGNATURE_CHARS + 1);
}

#[test]
fn unsupported_languages_return_none() {
    assert!(
        Parsers::new()
            .extract(Language::Rust, "a.rs", b"fn a() {}")
            .is_none()
    );
    assert!(Parsers::new().supports(Language::TypeScript));
    assert!(!Parsers::new().supports(Language::Rust));
    assert!(Parsers::new().supports(Language::Go));
}

#[test]
fn extracts_http_client_calls() {
    let src = r#"
export async function load(id: string) {
  await fetch(`/api/users/${id}?full=1`);
  await fetch('/api/users', { method: 'post', body: '{}' });
  await axios.get(`https://api.example.com/v1/orders/${id}`);
  await apiClient.delete('/api/users/' + id); // concatenation is not a literal: skipped
  await http.put('/api/settings', { a: 1 });
}
app.get('/health', (req, res) => res.send('ok'));
apiRouter.post('/api/users', validate, (req, res) => {});
"#;
    let x = extract("src/client.ts", src);
    let calls: Vec<(&str, &str, &str)> = x
        .api_calls
        .iter()
        .map(|c| {
            (
                c.http_method.as_str(),
                c.pattern.as_str(),
                c.client.as_str(),
            )
        })
        .collect();
    assert_eq!(
        calls,
        vec![
            ("GET", "/api/users/{}", "fetch"),
            ("POST", "/api/users", "fetch"),
            ("GET", "/v1/orders/{}", "axios.get"),
            ("PUT", "/api/settings", "http.put"),
        ]
    );
    assert!(
        x.api_calls
            .iter()
            .all(|c| c.method == ExtractionMethod::Heuristic)
    );
    let endpoints: Vec<&str> = x
        .symbols
        .iter()
        .filter(|s| s.kind == SymbolKind::ApiEndpoint)
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(endpoints, vec!["GET /health", "POST /api/users"]);
    let ep = x
        .symbols
        .iter()
        .find(|s| s.name == "POST /api/users")
        .unwrap();
    assert_eq!(ep.metadata["route_pattern"], "/api/users");
}

#[test]
fn records_class_and_interface_heritage() {
    let ts = "class A extends B.C<T> implements I, J<K> {}\ninterface X extends Y, Z<T> {}\nclass Plain {}\n";
    let x = extract("a.ts", ts);
    assert_eq!(sym(&x, "A").metadata["extends"], serde_json::json!(["B.C"]));
    assert_eq!(
        sym(&x, "A").metadata["implements"],
        serde_json::json!(["I", "J"])
    );
    assert_eq!(
        sym(&x, "X").metadata["extends"],
        serde_json::json!(["Y", "Z"])
    );
    assert!(sym(&x, "Plain").metadata.is_null());

    let js = "class A extends mixin(B) {}\nclass D extends E {}\n";
    let x = extract("a.js", js);
    assert!(
        sym(&x, "A").metadata.is_null(),
        "dynamic heritage is not claimed"
    );
    assert_eq!(sym(&x, "D").metadata["extends"], serde_json::json!(["E"]));
}

#[test]
fn search_terms_come_from_identifiers_and_comments_only() {
    let x = extract(
        "a.ts",
        "// Unwind the memoizer stack when a parse throws.\nexport function parseBody(rawInput: string) {\n  const apiKey = 'sk-live-not-a-word';\n  return rawInput.trim();\n}\n",
    );
    let terms: Vec<&str> = x.terms.split(' ').collect();
    for want in [
        "unwind",
        "memoizer",
        "throws",
        "parse",
        "body",
        "parsebody",
        "raw",
        "input",
        "api",
        "key",
        "trim",
    ] {
        assert!(terms.contains(&want), "missing {want}: {terms:?}");
    }
    assert!(
        !x.terms.contains("live") && !x.terms.contains("word"),
        "string literals are not indexed: {}",
        x.terms
    );
}

#[test]
fn records_call_sites_with_callers() {
    let src = "import { UserRepository } from './repository';\nexport class UserService {\n  constructor(private repo: UserRepository) {}\n  listUsers() {\n    return this.repo.findPage(0, 10);\n  }\n}\nexport function make() { return new UserService(new UserRepository()); }\nconsole.log(make());\n";
    let x = Parsers::new()
        .extract(Language::TypeScript, "a.ts", src.as_bytes())
        .unwrap()
        .unwrap();
    let calls: Vec<(String, Option<String>, Option<String>)> = x
        .calls
        .iter()
        .map(|c| {
            (
                c.name.clone(),
                c.receiver.clone(),
                c.caller
                    .map(|id| x.symbols[id as usize].qualified_name.clone()),
            )
        })
        .collect();
    let has = |n: &str, r: Option<&str>, caller: Option<&str>| {
        calls.contains(&(
            n.to_owned(),
            r.map(str::to_owned),
            caller.map(str::to_owned),
        ))
    };
    assert!(
        has("findPage", Some("this.repo"), Some("UserService.listUsers")),
        "{calls:?}"
    );
    assert!(has("UserService", None, Some("make")), "{calls:?}");
    assert!(has("UserRepository", None, Some("make")), "{calls:?}");
    // Built-ins and chained calls are not kept.
    assert!(!calls.iter().any(|c| c.0 == "log"), "{calls:?}");
}

/// 42P4's half-narrow impact reads symbols by `name`, which is only complete
/// if `name` is the last `.` segment of `qualified_name`. TS, TSX, JS and JSX
/// keep it except for a dotted `namespace A.B` (name `A.B`); that is why
/// `half_narrow` falls back to the full index for any non-Python call or key.
#[test]
fn symbol_name_is_the_last_qualified_segment() {
    let js = "const fs = require('fs');\nclass Store {\n  items = [];\n  static s = 1;\n  #priv = 2;\n  constructor() {}\n  add(x) {}\n  get size() { return 1; }\n  static make() {}\n}\nfunction* gen() {}\nmodule.exports = Store;\nmodule.exports.helper = function () {};\nexports.other = 1;\nexport default function () {}\nconst obj = { m() {}, n: () => 1 };\n";
    let ts = "export enum Color { Red, Green }\nnamespace A.B { export function f() {} }\ndeclare module 'x' { export function g(): void; }\nexport abstract class K<T> { abstract run(): void; private a = 1; constructor(public b: number) {} }\nexport default class {}\nexport type T = { a: number };\nexport interface I { m(): void; p: string; [k: string]: any }\nexport const h = () => 1;\nexport const { d1, d2 } = o;\n";
    let tsx = "export const C = () => <div/>;\nexport default function App() { return <C/>; }\nclass W { render() { return <b/>; } }\n";
    let cases = [
        ("a.ts", TS),
        ("a.ts", ts),
        ("a.tsx", tsx),
        ("a.js", js),
        ("a.jsx", tsx),
        ("a.mjs", js),
    ];
    let (mut seen, mut dotted) = (0, 0);
    for (path, src) in cases {
        let x = extract(path, src);
        for s in &x.symbols {
            seen += 1;
            if s.name != s.qualified_name.rsplit('.').next().unwrap() {
                // The only known exception: the whole dotted namespace name.
                assert_eq!(s.kind, SymbolKind::Namespace, "{path}: {s:?}");
                assert_eq!(s.name, s.qualified_name, "{path}: {s:?}");
                dotted += 1;
            }
        }
    }
    assert!(seen > 30, "{seen}");
    assert_eq!(dotted, 1, "the dotted namespace is the one exception");
}
