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
            print_json(&json!({
                "schema_version": JSON_SCHEMA_VERSION,
                "ok": false,
                "error": {
                    "kind": err.kind().as_str(),
                    "message": err.to_string(),
                    "diagnostics": err.diagnostics(),
                }
            }));
        } else {
            let mut stderr = std::io::stderr().lock();
            let _ = writeln!(stderr, "error: {err}");
        }
    }
}

fn print_json(value: &serde_json::Value) {
    let mut stdout = std::io::stdout().lock();
    let text = serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".to_owned());
    let _ = writeln!(stdout, "{text}");
}
