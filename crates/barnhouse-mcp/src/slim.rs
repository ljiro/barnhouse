//! Leaner evidence for agents (ADR 0029). Search, lookup, trace and impact
//! results carry the same provenance on every item and many fields at their
//! default; agents pay for each repetition. MCP results state provenance
//! once per repository and leave defaults out. The CLI's `--json` keeps the
//! full form.

use serde_json::{Map, Value};

/// Provenance fields moved to the page's `provenance`, by repository.
const PROVENANCE: [&str; 3] = ["backend", "backend_version", "source_state"];

/// Slim a page of evidence (`items`) or a trace report (`steps`).
pub fn evidence(v: &mut Value) {
    let mut provenance = Map::new();
    if let Some(items) = v.get_mut("items").and_then(Value::as_array_mut) {
        for item in items {
            slim_item(item, &mut provenance);
        }
    }
    let mut keep_notes = false;
    if let Some(steps) = v.get_mut("steps").and_then(Value::as_array_mut) {
        keep_notes = steps.is_empty();
        for step in steps {
            let from = step.get("from").cloned();
            // A path no weaker than its last step goes without saying.
            let own = step.get("evidence").and_then(|e| e.get("evidence"));
            if step.get("path_evidence") == own
                && let Some(obj) = step.as_object_mut()
            {
                obj.remove("path_evidence");
            }
            if let Some(e) = step.get_mut("evidence") {
                keep_notes |= e.get("evidence").and_then(Value::as_str) == Some("inferred");
                slim_item(e, &mut provenance);
                // The evidence sits in the step's source: do not repeat it.
                if let (Some(from), Some(obj)) = (from, e.as_object_mut()) {
                    for key in ["repository_id", "path"] {
                        if obj.get(key).is_some() && obj.get(key) == from.get(key) {
                            obj.remove(key);
                        }
                    }
                }
            }
        }
    }
    if let Some(obj) = v.as_object_mut() {
        // Notes describe what traces can resolve; they help when a trace
        // finds nothing or guesses, not on every page.
        if !keep_notes && obj.contains_key("steps") {
            obj.remove("notes");
        }
        drop_empty(obj);
        if !provenance.is_empty() {
            obj.insert("provenance".into(), Value::Object(provenance));
        }
    }
}

fn slim_item(item: &mut Value, provenance: &mut Map<String, Value>) {
    let Some(obj) = item.as_object_mut() else {
        return;
    };
    if let Some(repo) = obj.get("repository_id").and_then(Value::as_str) {
        let here: Map<String, Value> = PROVENANCE
            .iter()
            .filter_map(|k| obj.get(*k).map(|v| ((*k).to_owned(), v.clone())))
            .collect();
        match provenance.get(repo) {
            None => {
                provenance.insert(repo.to_owned(), Value::Object(here));
                strip(obj);
            }
            // The first item of a repository sets its provenance; items
            // that differ (another backend) keep their own.
            Some(Value::Object(first)) if *first == here => strip(obj),
            Some(_) => {}
        }
    }
    if obj.get("freshness").and_then(Value::as_str) == Some("fresh") {
        obj.remove("freshness");
    }
    drop_empty(obj);
}

fn strip(obj: &mut Map<String, Value>) {
    for k in PROVENANCE {
        obj.remove(k);
    }
}

/// Remove null fields and empty lists (but not the result list itself).
fn drop_empty(obj: &mut Map<String, Value>) {
    obj.retain(|k, v| {
        k == "items" || k == "steps" || !(v.is_null() || v.as_array().is_some_and(Vec::is_empty))
    });
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::evidence;

    fn item(repo: &str, backend: &str, freshness: &str) -> serde_json::Value {
        json!({
            "backend": backend, "backend_version": "1", "native_ref": null,
            "repository_id": repo, "path": "a.ts", "lines": [1, 2],
            "source_state": { "kind": "snapshot", "snapshot_id": "s", "commit_sha": "c" },
            "evidence": "observed", "method": "syntactic", "confidence": null,
            "freshness": freshness, "summary": "function a"
        })
    }

    #[test]
    fn provenance_once_per_repository_and_no_defaults() {
        let mut page = json!({
            "items": [item("r", "native", "fresh"), item("r", "native", "stale"), item("r", "cbm", "fresh")],
            "next_cursor": "2", "total": null, "warnings": []
        });
        evidence(&mut page);
        assert_eq!(page["provenance"]["r"]["backend"], "native");
        let items = page["items"].as_array().unwrap();
        assert!(items[0].get("backend").is_none() && items[0].get("source_state").is_none());
        assert!(items[0].get("freshness").is_none(), "fresh is the default");
        assert_eq!(items[1]["freshness"], "stale");
        assert_eq!(items[2]["backend"], "cbm", "another backend keeps its own");
        assert!(items[0].get("native_ref").is_none() && items[0].get("confidence").is_none());
        assert!(page.get("total").is_none() && page.get("warnings").is_none());
        assert_eq!(page["next_cursor"], "2");
    }

    #[test]
    fn trace_steps_drop_what_the_step_says_and_notes_unless_useful() {
        let step = |class: &str| {
            let mut e = item("r", "native", "fresh");
            e["evidence"] = json!(class);
            json!({ "from": { "kind": "file", "repository_id": "r", "path": "a.ts" },
                    "to": { "kind": "file", "repository_id": "r", "path": "b.ts" },
                    "relationship": "IMPORTS", "depth": 1, "evidence": e })
        };
        let mut report = json!({ "steps": [step("derived")], "notes": ["how traces work"] });
        evidence(&mut report);
        let e = &report["steps"][0]["evidence"];
        assert!(e.get("repository_id").is_none() && e.get("path").is_none());
        assert_eq!(e["lines"], json!([1, 2]));
        assert!(report.get("notes").is_none());

        let mut guessed = json!({ "steps": [step("inferred")], "notes": ["how traces work"] });
        evidence(&mut guessed);
        assert!(guessed.get("notes").is_some());
        let mut empty = json!({ "steps": [], "notes": ["how traces work"] });
        evidence(&mut empty);
        assert!(empty.get("notes").is_some());
    }
}
