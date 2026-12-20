use barnhouse_domain::{Extraction, SymbolKind};

use super::*;

fn extract(path: &str, src: &str) -> Extraction {
    let mut x = GoAdapter::default().extract(path, src.as_bytes()).unwrap();
    crate::attribute_callers(&mut x);
    x
}

fn names(x: &Extraction) -> Vec<(String, SymbolKind)> {
    x.symbols
        .iter()
        .map(|s| (s.qualified_name.clone(), s.kind))
        .collect()
}

const SERVER: &str = r#"package api

import (
	"fmt"
	"net/http"

	"github.com/acme/shop/internal/store"
	db "github.com/acme/shop/internal/database"
	_ "github.com/lib/pq"
	"gopkg.in/yaml.v3"
	"github.com/go-chi/chi/v5"
)

// MaxItems bounds a page.
const MaxItems, minItems = 100, 1

var registry = map[string]int{}

// Server serves the shop API.
type Server struct {
	store *store.Store
	Name  string
}

type Handler interface {
	Serve(w http.ResponseWriter) error
}

type ID = string

func NewServer(s *store.Store) *Server {
	return &Server{store: s}
}

func (s *Server) Routes(mux *http.ServeMux, r chi.Router) {
	mux.HandleFunc("GET /users/{id}", s.getUser)
	mux.Handle("/health", http.HandlerFunc(s.health))
	r.Get("/orders/{id}", s.getOrder)
	r.POST("/orders/:id/pay", s.pay)
	fmt.Println(len(registry))
}

func (s *Server) getUser(w http.ResponseWriter, r *http.Request) {
	u := s.store.Find(r.PathValue("id"))
	db.Save(u)
	helper()
	_ = yaml.Marshal
}

func helper() {
	resp, _ := http.Get(base + "/users/" + id)
	req, _ := http.NewRequest(http.MethodPost, fmt.Sprintf("%s/orders/%d/pay", base, 3), nil)
	_, _ = resp, req
	_ = "zebrafish"
}
"#;

#[test]
fn symbols_methods_and_types() {
    let x = extract("api/server.go", SERVER);
    let got = names(&x);
    for want in [
        ("MaxItems", SymbolKind::Constant),
        ("minItems", SymbolKind::Constant),
        ("registry", SymbolKind::Variable),
        ("Server", SymbolKind::Class),
        ("Server.store", SymbolKind::Property),
        ("Server.Name", SymbolKind::Property),
        ("Handler", SymbolKind::Interface),
        ("Handler.Serve", SymbolKind::Method),
        ("ID", SymbolKind::Type),
        ("NewServer", SymbolKind::Function),
        ("Server.Routes", SymbolKind::Method),
        ("Server.getUser", SymbolKind::Method),
        ("helper", SymbolKind::Function),
    ] {
        assert!(
            got.contains(&(want.0.to_owned(), want.1)),
            "{want:?} missing from {got:?}"
        );
    }
    let routes = x
        .symbols
        .iter()
        .find(|s| s.qualified_name == "Server.Routes")
        .unwrap();
    let server = x
        .symbols
        .iter()
        .find(|s| s.qualified_name == "Server")
        .unwrap();
    assert_eq!(routes.parent, Some(server.local_id));
    assert_eq!(
        routes.signature.as_deref(),
        Some("func (s *Server) Routes(mux *http.ServeMux, r chi.Router)")
    );
    assert_eq!(routes.metadata["exported"], true);
    assert_eq!(x.error_count, 0);
}

#[test]
fn imports_bind_package_names() {
    let x = extract("api/server.go", SERVER);
    let b: Vec<(String, Vec<String>)> = x
        .imports
        .iter()
        .map(|i| {
            (
                i.specifier.clone(),
                i.bindings.iter().map(|b| b.local.clone()).collect(),
            )
        })
        .collect();
    assert_eq!(
        b,
        vec![
            ("fmt".into(), vec!["fmt".into()]),
            ("net/http".into(), vec!["http".into()]),
            (
                "github.com/acme/shop/internal/store".into(),
                vec!["store".into()]
            ),
            (
                "github.com/acme/shop/internal/database".into(),
                vec!["db".into()]
            ),
            ("github.com/lib/pq".into(), vec![]),
            ("gopkg.in/yaml.v3".into(), vec!["yaml".into()]),
            ("github.com/go-chi/chi/v5".into(), vec!["chi".into()]),
        ]
    );
    assert_eq!(package_name("github.com/go-redis/redis/v9"), "redis");
    assert_eq!(package_name("github.com/acme/go-kit"), "kit");
}

#[test]
fn routes_and_http_calls() {
    let x = extract("api/server.go", SERVER);
    let routes: Vec<(String, String)> = x
        .symbols
        .iter()
        .filter(|s| s.kind == SymbolKind::ApiEndpoint)
        .map(|s| {
            (
                s.name.clone(),
                s.metadata["route_pattern"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        routes,
        vec![
            ("GET /users/{id}".into(), "/users/{}".into()),
            ("ANY /health".into(), "/health".into()),
            ("GET /orders/{id}".into(), "/orders/{}".into()),
            ("POST /orders/:id/pay".into(), "/orders/{}/pay".into()),
        ]
    );
    let calls: Vec<(String, String)> = x
        .api_calls
        .iter()
        .map(|c| (c.http_method.clone(), c.pattern.clone()))
        .collect();
    assert_eq!(
        calls,
        vec![
            ("GET".into(), "/users/{}".into()),
            ("POST".into(), "/orders/{}/pay".into()),
        ]
    );
}

#[test]
fn call_sites_are_attributed() {
    let x = extract("api/server.go", SERVER);
    let get = |name: &str| {
        x.calls
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| panic!("{name}: {:?}", x.calls))
    };
    let find = get("Find");
    assert_eq!(find.receiver.as_deref(), Some("s.store"));
    let caller = find.caller.unwrap();
    assert_eq!(x.symbols[caller as usize].qualified_name, "Server.getUser");
    assert_eq!(get("Save").receiver.as_deref(), Some("db"));
    assert_eq!(get("helper").receiver, None);
    assert!(
        !x.calls.iter().any(|c| c.name == "len"),
        "built-ins dropped"
    );
    assert!(x.terms.contains("shop") && x.terms.contains("page"));
    assert!(
        !x.terms.contains("zebrafish"),
        "string literals are not terms"
    );
}

#[test]
fn go_mod_names_the_module() {
    let x = extract(
        "go.mod",
        "// comment\nmodule github.com/acme/shop // trailing\n\ngo 1.22\n\nrequire github.com/go-chi/chi/v5 v5.0.0\n",
    );
    assert_eq!(
        names(&x),
        vec![("github.com/acme/shop".into(), SymbolKind::Module)]
    );
    assert_eq!(x.symbols[0].start_line, 2);
    assert!(extract("sub/go.mod", "go 1.22\n").symbols.is_empty());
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
    if out.chars().count() > MAX_SIGNATURE_CHARS {
        out = out.chars().take(MAX_SIGNATURE_CHARS - 1).collect();
        out.push('…');
    }
    out
}

#[test]
fn collapse_ws_matches_the_old_body() {
    let inputs = [
        String::new(),
        "  a \n b\t c ".into(),
        "é".repeat(MAX_SIGNATURE_CHARS - 1),
        "é".repeat(MAX_SIGNATURE_CHARS),
        "é".repeat(MAX_SIGNATURE_CHARS + 1),
        "日本 語\n".repeat(300),
    ];
    for i in &inputs {
        assert_eq!(super::collapse_ws(i), old_collapse_ws(i), "{i:?}");
    }
}
