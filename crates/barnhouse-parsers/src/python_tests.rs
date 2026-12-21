#![allow(clippy::unwrap_used)]

use barnhouse_domain::{Extraction, Language, SymbolKind};

use crate::Parsers;

fn extract(src: &str) -> Extraction {
    Parsers::new()
        .extract(Language::Python, "app/api/routes.py", src.as_bytes())
        .unwrap()
        .unwrap()
}

const APP: &str = r#""""User API routes."""
import os
import app.db as database
from .models import User, Invoice as Bill
from .. import config, utils
from services.billing import *
from fastapi import APIRouter

router = APIRouter()
MAX_PAGE = 100


class UserService(BaseService):
    """Loads users and paginates them."""

    cache_ttl = 30

    def __init__(self, repo):
        self.repo = repo

    async def list_users(self, cursor: str | None = None) -> list[User]:
        # Fetch one page of users from the repository.
        rows = self.repo.find_page(cursor, MAX_PAGE)
        return [self.to_user(r) for r in rows]

    def to_user(self, row):
        return User(**row)


@router.get("/api/users/{user_id}")
def get_user(user_id: int):
    return UserService(database.repo()).get(user_id)


@app.route("/api/invoices/<int:invoice_id>", methods=["GET", "DELETE"])
def invoice(invoice_id):
    secret = "sk-live-do-not-index"
    resp = requests.get(f"{BASE_URL}/api/billing/{invoice_id}")
    return httpx.post("https://pay.example.com/v1/charges", json={})
"#;

#[test]
fn symbols_with_kinds_and_signatures() {
    let x = extract(APP);
    let find = |q: &str| x.symbols.iter().find(|s| s.qualified_name == q).unwrap();
    assert_eq!(find("UserService").kind, SymbolKind::Class);
    assert_eq!(
        find("UserService").signature.as_deref(),
        Some("class UserService(BaseService)")
    );
    assert_eq!(find("UserService.__init__").kind, SymbolKind::Constructor);
    let list = find("UserService.list_users");
    assert_eq!(list.kind, SymbolKind::Method);
    assert_eq!(
        list.signature.as_deref(),
        Some("async def list_users(self, cursor: str | None = None) -> list[User]")
    );
    assert_eq!(find("UserService.cache_ttl").kind, SymbolKind::Property);
    assert_eq!(find("get_user").kind, SymbolKind::Function);
    assert_eq!(find("MAX_PAGE").kind, SymbolKind::Constant);
    assert_eq!(find("router").kind, SymbolKind::Variable);
    // Decorated definitions span their decorators.
    assert!(find("get_user").start_line < find("get_user").end_line);
}

#[test]
fn imports_relative_absolute_and_aliased() {
    let x = extract(APP);
    let specs: Vec<(&str, Vec<(&str, &str)>)> = x
        .imports
        .iter()
        .map(|i| {
            (
                i.specifier.as_str(),
                i.bindings
                    .iter()
                    .map(|b| (b.imported.as_str(), b.local.as_str()))
                    .collect(),
            )
        })
        .collect();
    assert_eq!(
        specs,
        vec![
            ("os", vec![("os", "os")]),
            ("app.db", vec![("app.db", "database")]),
            (".models", vec![("User", "User"), ("Invoice", "Bill")]),
            ("..config", vec![("config", "config")]),
            ("..utils", vec![("utils", "utils")]),
            ("services.billing", vec![("*", "*")]),
            ("fastapi", vec![("APIRouter", "APIRouter")]),
        ]
    );
}

#[test]
fn routes_and_http_calls() {
    let x = extract(APP);
    let endpoints: Vec<(String, String)> = x
        .symbols
        .iter()
        .filter(|s| s.kind == SymbolKind::ApiEndpoint)
        .map(|s| {
            (
                s.metadata["http_method"].as_str().unwrap().to_owned(),
                s.metadata["route_pattern"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        endpoints,
        vec![
            ("GET".to_owned(), "/api/users/{}".to_owned()),
            ("GET".to_owned(), "/api/invoices/{}".to_owned()),
            ("DELETE".to_owned(), "/api/invoices/{}".to_owned()),
        ]
    );
    let calls: Vec<(&str, &str)> = x
        .api_calls
        .iter()
        .map(|c| (c.http_method.as_str(), c.pattern.as_str()))
        .collect();
    assert_eq!(
        calls,
        vec![("GET", "/api/billing/{}"), ("POST", "/v1/charges")]
    );
}

#[test]
fn call_sites_are_attributed_to_their_enclosing_symbol() {
    let x = extract(APP);
    let caller = |name: &str| {
        x.calls
            .iter()
            .find(|c| c.name == name)
            .and_then(|c| c.caller)
            .map(|id| x.symbols[id as usize].qualified_name.as_str())
    };
    assert_eq!(caller("find_page"), Some("UserService.list_users"));
    assert_eq!(caller("to_user"), Some("UserService.list_users"));
    assert_eq!(caller("repo"), Some("get_user"));
    assert_eq!(caller("APIRouter"), None, "module level");
    let find_page = x.calls.iter().find(|c| c.name == "find_page").unwrap();
    assert_eq!(find_page.receiver.as_deref(), Some("self.repo"));
}

#[test]
fn terms_include_docstrings_and_comments_but_not_other_strings() {
    let x = extract(APP);
    let t: Vec<&str> = x.terms.split(' ').collect();
    for want in ["paginates", "fetch", "page", "users", "list", "cursor"] {
        assert!(t.contains(&want), "missing {want}");
    }
    assert!(
        !x.terms.contains("live") && !x.terms.contains("index"),
        "{}",
        x.terms
    );
}

#[test]
fn broken_source_is_counted_not_fatal() {
    let x = extract("def ok():\n    return 1\n\nclass (:\n");
    assert!(x.error_count > 0);
    assert!(x.symbols.iter().any(|s| s.name == "ok"));
}

/// The pre-42Q2 body of `collapse_ws`, inlined.
fn old_collapse_ws(text: &str) -> String {
    let mut out = String::new();
    for (i, word) in text.split_whitespace().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.push_str(word);
    }
    if out.chars().count() > crate::MAX_SIGNATURE_CHARS {
        out = out.chars().take(crate::MAX_SIGNATURE_CHARS - 1).collect();
        out.push('…');
    }
    out
}

#[test]
fn collapse_ws_matches_the_old_body() {
    let inputs = [
        String::new(),
        "  a \n b\t c ".into(),
        "é".repeat(crate::MAX_SIGNATURE_CHARS - 1),
        "é".repeat(crate::MAX_SIGNATURE_CHARS),
        "é".repeat(crate::MAX_SIGNATURE_CHARS + 1),
        "日本 語\n".repeat(300),
    ];
    for i in &inputs {
        assert_eq!(super::collapse_ws(i), old_collapse_ws(i), "{i:?}");
    }
}

/// 42P4's half-narrow impact reads symbols by `name`, which is only complete
/// if `name` is the last `.` segment of `qualified_name`.
#[test]
fn symbol_name_is_the_last_qualified_segment() {
    let nested = "class A:\n    class B:\n        def m(self):\n            pass\n    x = 1\n\ndef f():\n    def inner():\n        pass\n\nasync def g(): pass\n@d\nclass C:\n    @property\n    def p(self): pass\n";
    for src in [APP, nested] {
        let x = extract(src);
        assert!(!x.symbols.is_empty());
        for s in &x.symbols {
            assert_eq!(
                s.name,
                s.qualified_name.rsplit('.').next().unwrap(),
                "{s:?}"
            );
        }
    }
}
