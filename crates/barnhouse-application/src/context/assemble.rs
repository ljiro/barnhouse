//! Selection and the final packet (a stage of `compile_with`).

use std::collections::{BTreeMap, BTreeSet};

use barnhouse_context::{Candidate, estimate_text, select, select_one_pass};
use barnhouse_domain::context::{ContextItem, ContextPacket, ItemKind, TOKEN_ESTIMATION_METHOD};
use barnhouse_domain::knowledge::{BackendHealth, EvidenceFreshness};
use barnhouse_domain::{Event, EventType};
use barnhouse_shared::{Timestamp, Uid};

use super::candidates::CodeCandidates;
use super::{
    Compile, FRAME_TOKENS, MAX_LISTED_EXCLUSIONS, OUTLINE_SHARE, Payload, context_item,
    fit_rendered, item_cost,
};
use crate::error::{AppError, AppResult};

impl<S: crate::stores::ContextStores, G: barnhouse_domain::ports::GitInspector> Compile<'_, S, G> {
    /// Select within the budget, order and rank the items, and build (and
    /// when asked, store) the packet.
    pub(super) fn assemble(
        self,
        code: CodeCandidates,
        delivered: BTreeMap<String, u64>,
    ) -> AppResult<ContextPacket> {
        let CodeCandidates {
            candidates,
            snippets,
            short_snippets,
            excluded_early,
        } = code;
        let Self {
            cx,
            ws,
            request,
            parent,
            persist,
            budget,
            repos,
            store,
            backends,
            terms,
            mut warnings,
            used_backends,
            w,
            ..
        } = self;
        let delivered_of = |key: &str| delivered.get(key).copied().unwrap_or(0);
        // The packet's own lines (title, repositories, section headings,
        // footer) come out of the same budget.
        let frame = estimate_text(&barnhouse_context::title(&request.task)) + FRAME_TOKENS;
        let full_budget = budget.saturating_sub(frame);
        // Code that does not fit in full is shown as one signature line
        // (ADR 0025). Up to a fifth of the budget is held back for those
        // lines, but only as much as the cut items need; room they leave
        // stays with full items.
        let outlines: BTreeMap<String, (u32, Candidate<Payload>)> = candidates
            .iter()
            .filter(|c| c.kind != ItemKind::Memory)
            .map(|c| {
                let line = context_item(c.clone(), None, true);
                (c.key.clone(), (item_cost(line), c.clone()))
            })
            .collect();
        let select = if cx.one_pass_selection {
            select_one_pass::<Payload>
        } else {
            select::<Payload>
        };
        let first = select(candidates.clone(), &w, full_budget);
        let cut: u32 = first
            .excluded
            .iter()
            .filter(|e| e.reason == "budget")
            .filter_map(|e| outlines.get(&e.key).map(|(cost, _)| *cost))
            .sum();
        let reserve = cut.min(budget / OUTLINE_SHARE);
        let mut selection = if reserve == 0 {
            first
        } else {
            select(candidates, &w, full_budget - reserve)
        };
        let mut room = full_budget.saturating_sub(selection.estimated_tokens);
        let mut outlined: Vec<Candidate<Payload>> = Vec::new();
        selection.excluded.retain(|e| {
            let Some((cost, c)) = outlines.get(&e.key) else {
                return true;
            };
            if e.reason != "budget" || *cost > room {
                return true;
            }
            room -= cost;
            let mut c = c.clone();
            c.features = c.features.weighted(&w);
            c.estimated_tokens = *cost;
            outlined.push(c);
            false
        });
        if selection.mandatory_over_budget {
            warnings.push(format!(
                "mandatory items (seeds, matching constraints and decisions) exceed the {budget}-token budget and were all included"
            ));
        }
        for b in &backends {
            if let BackendHealth::Degraded(reason) = b.health() {
                warnings.push(reason);
            }
        }
        let stale_repos: BTreeSet<String> = selection
            .included
            .iter()
            .filter_map(|c| match &c.payload {
                Payload::Code(e)
                    if matches!(
                        e.freshness,
                        EvidenceFreshness::Stale | EvidenceFreshness::Dirty
                    ) =>
                {
                    Some(format!("`{}` ({})", e.repository_id, e.freshness))
                }
                _ => None,
            })
            .collect();
        if !stale_repos.is_empty() {
            warnings.push(format!(
                "{} is stale: usable, may miss edits; only the user runs `barnhouse index`",
                stale_repos.into_iter().collect::<Vec<_>>().join(", ")
            ));
        }

        let mut items: Vec<ContextItem> = selection
            .included
            .into_iter()
            .map(|c| {
                let snippet = if c.shortened {
                    short_snippets.get(&c.key).cloned()
                } else {
                    snippets.get(&c.key).cloned()
                };
                context_item(c, snippet, false)
            })
            .chain(outlined.into_iter().map(|c| context_item(c, None, true)))
            .collect();
        items.sort_by(|a, b| {
            b.mandatory
                .cmp(&a.mandatory)
                .then(b.score.total.total_cmp(&a.score.total))
                .then(delivered_of(&b.key).cmp(&delivered_of(&a.key)))
                .then(a.key.cmp(&b.key))
        });
        for (i, item) in items.iter_mut().enumerate() {
            item.rank = u32::try_from(i + 1).unwrap_or(u32::MAX);
        }
        let mut excluded = selection.excluded;
        if cx.early_stop {
            // End below a share of the top score (ADR 0044). Items are in rank
            // order; the dropped ones are listed as exclusions.
            let scores: Vec<(bool, f64)> =
                items.iter().map(|i| (i.mandatory, i.score.total)).collect();
            let keep = barnhouse_context::early_stop_len(&scores);
            for item in items.split_off(keep) {
                selection.estimated_tokens = selection
                    .estimated_tokens
                    .saturating_sub(item.estimated_tokens);
                excluded.push(barnhouse_domain::context::Exclusion {
                    key: item.key,
                    kind: item.kind,
                    reason: "early stop: score below the early-stop floor".into(),
                    estimated_tokens: item.estimated_tokens,
                    score: item.score.total,
                });
            }
        }
        excluded.extend(excluded_early);
        excluded.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.key.cmp(&b.key)));
        let excluded_total = u32::try_from(excluded.len()).unwrap_or(u32::MAX);
        excluded.truncate(MAX_LISTED_EXCLUSIONS);

        let mut packet = ContextPacket {
            id: Uid::new(),
            parent_id: parent,
            workspace_id: ws.clone(),
            created_at: Timestamp::now(),
            terms: terms.words,
            repositories: repos.into_iter().collect(),
            backends: used_backends.into_iter().collect(),
            weights: w,
            items,
            excluded,
            excluded_total,
            estimated_tokens: selection.estimated_tokens,
            token_budget: budget,
            token_estimation: TOKEN_ESTIMATION_METHOD.to_owned(),
            warnings,
            request,
        };
        fit_rendered(&mut packet);
        let event = Event::new(
            ws,
            EventType::ContextCompiled,
            serde_json::json!({
                "packet_id": packet.id,
                "parent_id": packet.parent_id,
                "items": packet.items.len(),
                "estimated_tokens": packet.estimated_tokens,
                "token_budget": packet.token_budget,
                "task_ref": packet.request.task_ref,
                "session_ref": packet.request.session_ref,
            }),
        );
        if persist {
            store
                .insert_packet(&packet.without_snippets(), &event)
                .map_err(|e| AppError::store_context("cannot store context packet", e))?;
        }
        Ok(packet)
    }
}
