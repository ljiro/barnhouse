use barnhouse_database::SqliteStoreProvider;
use barnhouse_repositories::GitCli;

use super::*;
use crate::edit_context::tests::fixture;
use crate::knowledge::LocalKnowledgeService;

fn knowledge() -> LocalKnowledgeService<SqliteStoreProvider, GitCli> {
    LocalKnowledgeService::new(SqliteStoreProvider, GitCli::new())
}

#[test]
fn neighbourhood_of_a_method_has_both_sides() {
    let f = fixture();
    let g = neighbourhood(
        &knowledge(),
        &f.layout,
        "backend:src/users/service.ts#UserService.find",
        2,
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(
        g.center.as_deref(),
        Some("backend:src/users/service.ts#UserService.find")
    );
    let incoming: Vec<(&str, u8)> = g
        .incoming()
        .iter()
        .map(|e| (e.from.as_str(), e.depth))
        .collect();
    assert!(
        incoming.contains(&("backend:src/server.ts#handle", 1)),
        "{incoming:?} / {:#?}",
        g.edges
    );
    for e in g.incoming() {
        assert!(g.node(&e.from).is_some() && g.node(&e.to).is_some());
    }
    let dot = to_dot(&g);
    assert!(dot.starts_with("digraph barnhouse {"));
    assert!(dot.contains("\"backend:src/users/service.ts#UserService.find\" [label=\"UserService.find\", shape=box, style=bold]"), "{dot}");
    assert!(
        dot.contains("-> \"backend:src/users/service.ts#UserService.find\" [label=\"CALLS\""),
        "{dot}"
    );
}

#[test]
fn neighbourhood_of_a_file_lists_imports_and_importers() {
    let f = fixture();
    let g = neighbourhood(
        &knowledge(),
        &f.layout,
        "backend:src/users/service.ts",
        1,
        &CancelToken::new(),
    )
    .unwrap();
    let out: Vec<&str> = g.outgoing().iter().map(|e| e.to.as_str()).collect();
    let inc: Vec<&str> = g.incoming().iter().map(|e| e.from.as_str()).collect();
    assert!(out.contains(&"backend:src/users/model.ts"), "{out:?}");
    assert!(inc.contains(&"backend:src/server.ts"), "{inc:?}");
}

#[test]
fn repository_graph_from_the_map() {
    let f = fixture();
    let map = knowledge().map(&f.layout).unwrap();
    let g = repository_graph(&map);
    assert_eq!(g.nodes.len(), 2);
    let e = &g.edges[0];
    assert_eq!((e.from.as_str(), e.to.as_str()), ("frontend", "backend"));
    assert!(
        e.relationship.starts_with("http_call GET /api/users/"),
        "{e:?}"
    );
    assert_eq!(e.count, Some(1));
    assert!(to_dot(&g).contains("shape=folder"));
}
