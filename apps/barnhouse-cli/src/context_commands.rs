//! `barnhouse context ...` and `barnhouse eval` — translation and rendering only.

use barnhouse_application::edit_context::{FileContext, render_after_edit, render_before_edit};
use barnhouse_application::trim::{Budgeted, trim_file_context};
use std::fmt::Write as _;
use std::path::Path;

use barnhouse_application::{
    AppError, AppResult, ContextService, LocalContextService, load_dataset, parse_backend_order,
    run_eval,
};
use barnhouse_context::render_markdown;
use barnhouse_database::SqliteStoreProvider;
use barnhouse_domain::RepositoryId;
use barnhouse_domain::context::{ContextRequest, FeedbackRating};
use barnhouse_domain::memory::Actor;
use barnhouse_repositories::GitCli;
use barnhouse_shared::CancelToken;
use barnhouse_workspace::WorkspaceLayout;

use crate::cli::ContextCommand;
use crate::exit::Exit;
use crate::output::Output;

fn service() -> LocalContextService<SqliteStoreProvider, GitCli> {
    LocalContextService::new(SqliteStoreProvider, GitCli::new())
}

fn short(id: &barnhouse_shared::Uid) -> String {
    let s = id.to_string();
    s[s.len() - 8..].to_owned()
}

pub fn run(
    cmd: &ContextCommand,
    layout: &WorkspaceLayout,
    out: &Output,
    cancel: &CancelToken,
) -> AppResult<Exit> {
    match cmd {
        ContextCommand::Compile(a) => {
            let mut req = ContextRequest::new(a.task.join(" "));
            req.repositories = a
                .repos
                .iter()
                .map(|r| {
                    RepositoryId::new(r).map_err(|e| {
                        AppError::InvalidInput(format!("invalid repository `{r}`: {e}"))
                    })
                })
                .collect::<AppResult<_>>()?;
            req.token_budget = a.budget;
            req.seeds = a.seeds.clone();
            req.include_memories = !a.no_memories;
            req.include_code = !a.no_code;
            req.include_dependencies = !a.no_dependencies;
            req.task_ref = a.task_ref.clone();
            req.session_ref = a.session.clone();
            req.agent_role = a.role.clone();
            let packet = if a.no_store {
                service().compile_unstored(layout, req, cancel)?
            } else {
                service().compile(layout, req, cancel)?
            };
            out.success(&packet, || render_markdown(&packet));
            Ok(Exit::Success)
        }
        ContextCommand::File {
            path,
            no_dependents,
            max_tokens,
        } => {
            use barnhouse_application::edit_context::{
                EditContextService, LocalEditContextService,
            };
            // Plain relative paths are relative to the current directory.
            let target = if Path::new(path).is_absolute() || path.contains(':') {
                path.clone()
            } else {
                std::env::current_dir()
                    .map_err(|e| AppError::Internal(format!("no current directory: {e}")))?
                    .join(path)
                    .display()
                    .to_string()
            };
            let ctx = LocalEditContextService::new(SqliteStoreProvider, GitCli::new())
                .file_context(layout, &target, !no_dependents, &CancelToken::new())?;
            let had = (!ctx.memories.is_empty(), !ctx.dependents.is_empty());
            let text = |v: &Budgeted<FileContext>| file_text(v, had, !no_dependents);
            let ctx: Budgeted<FileContext> = match max_tokens {
                None => ctx.into(),
                Some(max) => trim_file_context(ctx, *max, |v| {
                    if out.is_json() {
                        serde_json::to_string_pretty(v).unwrap_or_default()
                    } else {
                        text(v)
                    }
                }),
            };
            out.success(&ctx, || text(&ctx));
            Ok(Exit::Success)
        }
        ContextCommand::Explain { id } => {
            let ex = service().explain(layout, id)?;
            out.success(&ex, || {
                let p = &ex.packet;
                let mut s = format!(
                    "Packet {} · task: {}\n~{} of {} tokens ({}) · terms: {}\nweights: relevance {} · proximity {} · freshness {} · memory {} · confidence {}\n",
                    short(&p.id),
                    p.request.task.trim(),
                    p.estimated_tokens,
                    p.token_budget,
                    p.token_estimation,
                    p.terms.join(", "),
                    p.weights.relevance,
                    p.weights.dependency_proximity,
                    p.weights.freshness,
                    p.weights.memory_relevance,
                    p.weights.source_confidence,
                );
                if let Some(parent) = &p.parent_id {
                    let _ = writeln!(s, "expanded from {}", short(parent));
                }
                let _ = writeln!(s, "\nIncluded ({}):", p.items.len());
                for i in &p.items {
                    let b = i.score;
                    let _ = writeln!(
                        s,
                        "{:>3}. {:.3} {}{}\n     relevance {:.2} · proximity {:.2} · freshness {:.2} · memory {:.2} · confidence {:.2} · ~{} tokens\n     why: {}",
                        i.rank,
                        b.total,
                        i.key,
                        if i.mandatory { " [mandatory]" } else { "" },
                        b.relevance,
                        b.dependency_proximity,
                        b.freshness,
                        b.memory_relevance,
                        b.source_confidence,
                        i.estimated_tokens,
                        i.reasons.join("; ")
                    );
                }
                let _ = writeln!(s, "\nExcluded ({} total, {} listed):", p.excluded_total, p.excluded.len());
                for e in &p.excluded {
                    let _ = writeln!(s, "     {:.3} {} — {} (~{} tokens)", e.score, e.key, e.reason, e.estimated_tokens);
                }
                if !ex.feedback.is_empty() {
                    let _ = writeln!(s, "\nFeedback:");
                    for f in &ex.feedback {
                        let _ = writeln!(
                            s,
                            "     {} {} by {}{}",
                            f.rating,
                            f.item_key,
                            f.actor,
                            f.note.as_deref().map(|n| format!(": {n}")).unwrap_or_default()
                        );
                    }
                }
                for w in &p.warnings {
                    let _ = writeln!(s, "warning: {w}");
                }
                s
            });
            Ok(Exit::Success)
        }
        ContextCommand::Expand { id, tokens } => {
            let ex = service().expand(layout, id, *tokens, cancel)?;
            out.success(&ex, || {
                let mut s = format!(
                    "Expanded to packet {} (~{} of {} tokens); {} item(s) added:\n",
                    short(&ex.packet.id),
                    ex.packet.estimated_tokens,
                    ex.packet.token_budget,
                    ex.added.len()
                );
                for k in &ex.added {
                    let _ = writeln!(s, "  + {k}");
                }
                s.push('\n');
                s.push_str(&render_markdown(&ex.packet));
                s
            });
            Ok(Exit::Success)
        }
        ContextCommand::Feedback {
            id,
            item,
            rating,
            note,
        } => {
            let rating = FeedbackRating::parse(rating).ok_or_else(|| {
                AppError::InvalidInput(format!(
                    "unknown rating `{rating}` (useful, irrelevant, missing)"
                ))
            })?;
            let fb = service().feedback(
                layout,
                id,
                item,
                rating,
                note.clone(),
                &Actor::human("local-user"),
            )?;
            out.success(&fb, || {
                format!("recorded {} for {}", fb.rating, fb.item_key)
            });
            Ok(Exit::Success)
        }
    }
}

pub fn eval(
    dataset: &Path,
    budget: Option<u32>,
    backends: Option<&str>,
    layout: &WorkspaceLayout,
    out: &Output,
    cancel: &CancelToken,
) -> AppResult<Exit> {
    let ds = load_dataset(dataset)?;
    let order = backends.map(parse_backend_order).transpose()?;
    let report = run_eval(
        &SqliteStoreProvider,
        &GitCli::new(),
        layout,
        &ds,
        budget,
        order.as_deref(),
        cancel,
    )?;
    out.success(&report, || {
        let mut s = format!(
            "{} case(s), budget {} tokens, backends {} (used: {})\n\n",
            report.cases.len(),
            report.token_budget,
            report.backend_order.join(" > "),
            report.backends_used.join(", ")
        );
        let _ = writeln!(
            s,
            "{:<12} {:>7} {:>7} {:>7} {:>7} {:>10} {:>10}",
            "system", "P@5", "R@10", "MRR", "dup", "tokens", "ms"
        );
        for (name, m) in [
            ("barnhouse", &report.barnhouse),
            ("baseline", &report.baseline),
        ] {
            let _ = writeln!(
                s,
                "{:<12} {:>7.3} {:>7.3} {:>7.3} {:>7.3} {:>10.0} {:>10.1}",
                name,
                m.precision_at_5,
                m.recall_at_10,
                m.mrr,
                m.duplicate_rate,
                m.mean_estimated_tokens,
                m.mean_latency_ms
            );
        }
        let _ = writeln!(s, "\nPer case (P@5 / R@10 / MRR, barnhouse vs baseline):");
        for c in &report.cases {
            let _ = writeln!(
                s,
                "  {:<24} {:.2}/{:.2}/{:.2}  vs  {:.2}/{:.2}/{:.2}",
                c.id,
                c.barnhouse.precision_at_5,
                c.barnhouse.recall_at_10,
                c.barnhouse.reciprocal_rank,
                c.baseline.precision_at_5,
                c.baseline.recall_at_10,
                c.baseline.reciprocal_rank
            );
        }
        let _ = writeln!(s, "\nMethod: {}", report.method);
        let _ = writeln!(s, "Results describe this dataset and machine only.");
        s
    });
    Ok(Exit::Success)
}

/// `context file` for people. `had` says whether there were memories and
/// dependents before any budget, so left-out items are not reported absent.
fn file_text(v: &Budgeted<FileContext>, had: (bool, bool), dependents: bool) -> String {
    let ctx = &v.result;
    let file = format!("{}:{}", ctx.repository_id, ctx.path);
    let mut s = String::new();
    if !ctx.memories.is_empty() {
        let memories = render_before_edit(&file, &ctx.memories, usize::MAX).0;
        let _ = writeln!(s, "{memories}");
    } else if !had.0 {
        let _ = writeln!(s, "No approved memories cite {file}.");
    }
    if dependents {
        if !ctx.dependents.is_empty() {
            let _ = writeln!(s, "{}", render_after_edit(&file, ctx, usize::MAX).0);
        } else if !had.1 {
            let _ = writeln!(s, "Nothing in the index depends on {file}.");
        }
    }
    for w in &ctx.warnings {
        let _ = writeln!(s, "warning: {w}");
    }
    if let Some(b) = v.budget {
        let _ = match b.total {
            Some(total) => writeln!(s, "shown: {} of {total}", b.shown),
            None => writeln!(s, "shown: {} (total unknown)", b.shown),
        };
    }
    s
}
