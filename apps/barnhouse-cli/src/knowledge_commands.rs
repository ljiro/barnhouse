//! `barnhouse search|symbol|trace|graph|impact|backends|map`. Translation and rendering only.

use barnhouse_application::trim::{Budgeted, trim_page};
use barnhouse_application::{
    AppError, AppResult, EvidencePage, KnowledgeService, SearchRequest, SearchTarget,
};
use barnhouse_repositories::GitCli;
use barnhouse_shared::CancelToken;

use crate::cli::{Cli, Command, DirectionArg};
use crate::commands::{cancel_on_ctrl_c, services};
use crate::exit::Exit;
use crate::output::Output;
use crate::render::*;

pub(crate) fn run(cli: &Cli, out: &Output, git: &GitCli) -> AppResult<Exit> {
    match &cli.command {
        Command::Search(args) => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let req = SearchRequest {
                text: args.query.join(" "),
                target: if args.files {
                    SearchTarget::Files
                } else {
                    SearchTarget::Symbols
                },
                repositories: args.repos.clone(),
                kinds: args.kinds.clone(),
                languages: args.languages.clone(),
                path_prefix: args.path.clone(),
                limit: args.limit,
                cursor: args.cursor.clone(),
            };
            let mut page: Budgeted<EvidencePage> = svc
                .knowledge
                .search(layout, &req, &CancelToken::new())?
                .into();
            if let Some(max) = args.max_tokens {
                let after = |n: u32| {
                    let next = SearchRequest {
                        limit: n,
                        ..req.clone()
                    };
                    svc.knowledge
                        .search(layout, &next, &CancelToken::new())
                        .map(|p| p.next_cursor)
                };
                page = trim_page(page.result, max, req.cursor.is_none(), Some(&after), |p| {
                    rendered(out, p, || search_text(p))
                })?;
            }
            out.success(&page, || search_text(&page));
            Ok(Exit::Success)
        }

        Command::Symbol {
            qualified_name,
            repo,
        } => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let page = svc
                .knowledge
                .lookup(layout, qualified_name, repo.as_deref())?;
            out.success(&page, || page_text(&page));
            Ok(Exit::Success)
        }

        Command::Trace(args) => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let direction = match args.direction {
                DirectionArg::Outgoing => barnhouse_domain::knowledge::Direction::Outgoing,
                DirectionArg::Incoming => barnhouse_domain::knowledge::Direction::Incoming,
                DirectionArg::Both => barnhouse_domain::knowledge::Direction::Both,
            };
            let report = svc.knowledge.trace(
                layout,
                &args.target,
                direction,
                args.depth,
                args.limit,
                &CancelToken::new(),
            )?;
            let report = budgeted_trace(out, report, args.max_tokens);
            out.success(&report, || steps_text(&report));
            Ok(Exit::Success)
        }

        Command::Graph(args) => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let g = match &args.target {
                Some(t) => barnhouse_application::graph::neighbourhood(
                    &svc.knowledge,
                    layout,
                    t,
                    args.depth,
                    &CancelToken::new(),
                )?,
                None => barnhouse_application::graph::repository_graph(&svc.knowledge.map(layout)?),
            };
            if args.dot && !out.is_json() {
                out.raw(&barnhouse_application::graph::to_dot(&g));
            } else {
                out.success(&g, || barnhouse_application::graph::render_text(&g));
            }
            Ok(Exit::Success)
        }
        Command::Impact(args) if args.tests => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let report = svc.knowledge.affected_tests(
                layout,
                &args.targets,
                args.since.as_deref(),
                &cancel_on_ctrl_c(),
            )?;
            out.success(&report, || barnhouse_application::affected::render(&report));
            Ok(Exit::Success)
        }
        Command::Impact(args) => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let report = svc.knowledge.impact(
                layout,
                &args.targets,
                args.depth,
                args.limit,
                &CancelToken::new(),
            )?;
            let report = budgeted_trace(out, report, args.max_tokens);
            out.success(&report, || steps_text(&report));
            Ok(Exit::Success)
        }

        Command::Backends => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let list = svc.knowledge.backends(layout)?;
            out.success(&list, || backends_text(&list));
            Ok(Exit::Success)
        }

        Command::Map => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let map = svc.knowledge.map(layout)?;
            out.success(&map, || map_text(&map));
            Ok(Exit::Success)
        }

        _ => Err(AppError::Internal(
            "command routed to the wrong module".into(),
        )),
    }
}
