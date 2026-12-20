//! Rendering. With `--json`, every command prints exactly one JSON document
//! to stdout: `{"ok": true, "data": ...}` or `{"ok": false, "error": ...}`.
//! Human output goes to stdout; errors and logs go to stderr.

use std::io::Write;

use barnhouse_application::AppError;
use serde::Serialize;
use serde_json::json;

/// Version of the CLI JSON envelope. Bump on breaking changes.
pub const JSON_SCHEMA_VERSION: u32 = 1;

#[derive(Debug)]
pub struct Output {
    json: bool,
    quiet: bool,
}

impl Output {
    pub fn new(json: bool, quiet: bool) -> Self {
        Self { json, quiet }
    }

    pub fn is_json(&self) -> bool {
        self.json
    }

    /// Print a successful result: JSON envelope, or the human text produced by `human`.
    pub fn success<T: Serialize>(&self, data: &T, human: impl FnOnce() -> String) {
        if self.json {
            print_json(&json!({ "schema_version": JSON_SCHEMA_VERSION, "ok": true, "data": data }));
        } else if !self.quiet {
            let text = human();
            let mut stdout = std::io::stdout().lock();
            let _ = writeln!(stdout, "{}", text.trim_end());
        }
    }

    /// Print raw text (e.g. `config show` TOML) in human mode.
    pub fn raw(&self, text: &str) {
        let mut stdout = std::io::stdout().lock();
        let _ = write!(stdout, "{text}");
    }

    pub fn error(&self, err: &AppError) {
        if self.json {
            print_json(&error_envelope(err));
        } else {
            let mut stderr = std::io::stderr().lock();
            let _ = write!(stderr, "{}", human_error(err));
        }
    }
}

/// The JSON error envelope. `error.hint` is present only when a hint exists.
fn error_envelope(err: &AppError) -> serde_json::Value {
    let mut error = json!({
        "kind": err.kind().as_str(),
        "message": err.to_string(),
        "diagnostics": err.diagnostics(),
    });
    if let Some(hint) = err.hint() {
        error["hint"] = json!(hint);
    }
    json!({ "schema_version": JSON_SCHEMA_VERSION, "ok": false, "error": error })
}

/// Human stderr text: `error: …`, then `hint: …` when a hint exists.
fn human_error(err: &AppError) -> String {
    let mut text = format!("error: {err}\n");
    if let Some(hint) = err.hint() {
        text.push_str(&format!("hint: {hint}\n"));
    }
    text
}

fn print_json(value: &serde_json::Value) {
    let mut stdout = std::io::stdout().lock();
    let text = serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".to_owned());
    let _ = writeln!(stdout, "{text}");
}

#[cfg(test)]
mod tests {
    use super::*;
    use barnhouse_domain::ports::StoreError;
    use barnhouse_workspace::WorkspaceError;

    #[test]
    fn hinted_errors_render_in_both_modes_and_others_do_not() {
        let hinted = [
            AppError::Workspace(WorkspaceError::IndexInProgress {
                repository: "r".into(),
            }),
            AppError::from(StoreError::Corrupt("bad".into())),
            AppError::Backend("down".into()),
            AppError::Internal("oops".into()),
        ];
        for e in &hinted {
            let hint = e.hint().unwrap();
            assert!(human_error(e).ends_with(&format!("\nhint: {hint}\n")));
            assert_eq!(error_envelope(e)["error"]["hint"], hint);
            assert_eq!(error_envelope(e)["schema_version"], 1);
        }
        let plain = AppError::NotFound("x".into());
        assert_eq!(human_error(&plain), "error: x\n");
        assert!(error_envelope(&plain)["error"].get("hint").is_none());
    }
}
