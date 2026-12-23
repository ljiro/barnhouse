//! `barnhouse config migrate`, `schema`, `path` and `validate` (ADR 0065, 42U5).

use std::fmt::Write as _;
use std::io::{BufRead, IsTerminal, Write as _};
use std::path::Path;

use barnhouse_application::config_migrate::{self, ConfigMigration};
use barnhouse_application::{AppError, AppResult};
use barnhouse_shared::text::{one_line, truncate_chars};
use barnhouse_workspace::{WorkspaceError, WorkspaceLayout};
use serde_json::json;

use crate::cli::Cli;
use crate::commands::locate_owned;
use crate::exit::Exit;
use crate::output::Output;

fn render(plan: &ConfigMigration) -> String {
    if !plan.needed {
        return format!(
            "{} is already version 2; nothing to do.\n",
            plan.path.display()
        );
    }
    let mut s = format!(
        "Migrate {} from version {} to version {}:\n",
        plan.path.display(),
        plan.from_version,
        plan.to_version
    );
    if plan.removed.is_empty() {
        s.push_str("  No removed keys are set; only `version` changes.\n");
    } else {
        let _ = writeln!(s, "  Removes: {}", plan.removed.join(", "));
    }
    s.push('\n');
    for line in plan.diff.lines() {
        let _ = writeln!(s, "  {line}");
    }
    s
}

fn confirm() -> AppResult<bool> {
    eprint!("Write the new config.toml? The current one is backed up first. [y/N] ");
    let _ = std::io::stderr().flush();
    let mut answer = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut answer)
        .map_err(|e| AppError::Internal(format!("cannot read the answer: {e}")))?;
    Ok(matches!(answer.trim(), "y" | "Y" | "yes" | "YES" | "Yes"))
}

/// `barnhouse config migrate [--dry-run] [--yes]`. Never runs by itself.
pub fn migrate(
    layout: &WorkspaceLayout,
    dry_run: bool,
    yes: bool,
    out: &Output,
) -> AppResult<Exit> {
    let plan = config_migrate::plan(layout)?;
    if !plan.needed || dry_run {
        out.success(&json!({ "plan": plan, "written": null }), || render(&plan));
        return Ok(Exit::Success);
    }
    if !yes {
        if out.is_json() || !std::io::stdin().is_terminal() {
            return Err(AppError::InvalidInput(
                "not asking without a terminal: pass --dry-run to see the change or --yes to write it"
                    .into(),
            ));
        }
        out.raw(&render(&plan));
        if !confirm()? {
            out.raw("Nothing written.\n");
            return Ok(Exit::Success);
        }
    }
    let applied = config_migrate::apply(layout, &plan)?;
    let note = format!(
        "wrote {} (backup: {})\n",
        applied.path.display(),
        applied.backup.display()
    );
    if yes {
        out.success(&json!({ "plan": plan, "written": applied }), || {
            format!("{}{note}", render(&plan))
        });
    } else {
        out.raw(&note);
    }
    Ok(Exit::Success)
}

/// `barnhouse config schema --install`: write the current version's schema to
/// `.barnhouse/config.schema.json` and print the directive line for the user
/// to add by hand. `config.toml` is never read for writing or changed.
pub fn install_schema(layout: &WorkspaceLayout, out: &Output) -> AppResult<Exit> {
    let version = barnhouse_config::CURRENT_VERSION;
    let text = barnhouse_config::schema_file_text(version)
        .ok_or_else(|| AppError::Internal("no schema for the current version".into()))?;
    let path = layout.write_schema_file(&text)?;
    let directive = barnhouse_config::SCHEMA_DIRECTIVE;
    out.success(
        &json!({ "schema": path, "version": version, "directive": directive }),
        || {
            format!(
                "wrote {}\nAdd this as the first line of {} (nothing was changed there):\n{directive}\n",
                path.display(),
                layout.config_path().display()
            )
        },
    );
    Ok(Exit::Success)
}

/// `barnhouse config path`. The path goes through `one_line` in human output
/// (it can contain control characters); JSON escapes them.
pub fn path(layout: &WorkspaceLayout, out: &Output) -> AppResult<Exit> {
    let path = layout.config_path();
    out.success(&json!({ "path": path }), || {
        format!("{}\n", shown(&path.to_string_lossy(), 1000))
    });
    Ok(Exit::Success)
}

/// Longest config file `validate` reads (a real one is a few KiB).
const MAX_CONFIG_BYTES: u64 = 1024 * 1024;

/// Text for a terminal: one line, bounded.
fn shown(text: &str, max: usize) -> String {
    truncate_chars(&one_line(text), max).into_owned()
}

fn io_failure(path: &Path, message: &str, kind: std::io::ErrorKind) -> AppError {
    AppError::Workspace(WorkspaceError::io(path, std::io::Error::new(kind, message)))
}

/// Read a config file for `validate`: regular files only (a FIFO or device
/// would block or never end), at most [`MAX_CONFIG_BYTES`]. `config::load`
/// is unchanged for its other callers.
pub(crate) fn read_bounded(path: &Path) -> AppResult<String> {
    use std::io::Read as _;
    let io = |e: std::io::Error| AppError::Workspace(WorkspaceError::io(path, e));
    // Look before opening: opening a FIFO for reading blocks.
    if !std::fs::metadata(path).map_err(io)?.is_file() {
        return Err(io_failure(
            path,
            "not a regular file",
            std::io::ErrorKind::InvalidInput,
        ));
    }
    let file = std::fs::File::open(path).map_err(io)?;
    if !file.metadata().map_err(io)?.is_file() {
        return Err(io_failure(
            path,
            "not a regular file",
            std::io::ErrorKind::InvalidInput,
        ));
    }
    let mut bytes = Vec::new();
    file.take(MAX_CONFIG_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(io)?;
    if bytes.len() as u64 > MAX_CONFIG_BYTES {
        return Err(io_failure(
            path,
            "too large (more than 1 MiB)",
            std::io::ErrorKind::InvalidInput,
        ));
    }
    String::from_utf8(bytes)
        .map_err(|_| io_failure(path, "not valid UTF-8", std::io::ErrorKind::InvalidData))
}

/// Parse a config with every text that can quote the file (diagnostics, TOML
/// syntax errors) flattened to one line and capped, so errors cannot carry ESC.
pub(crate) fn parse_flat(
    text: &str,
    origin: &Path,
) -> Result<barnhouse_config::Config, barnhouse_config::ConfigError> {
    use barnhouse_config::{ConfigError, Diagnostic, DiagnosticList};
    let clean = |s: &str| shown(s, 400);
    barnhouse_config::parse(text, origin).map_err(|e| match e {
        ConfigError::Invalid { path, diagnostics } => ConfigError::Invalid {
            path,
            diagnostics: DiagnosticList(
                diagnostics
                    .0
                    .iter()
                    .map(|d| Diagnostic::new(clean(&d.key), clean(&d.message)))
                    .collect(),
            ),
        },
        ConfigError::Syntax { path, message } => ConfigError::Syntax {
            path,
            message: clean(&message),
        },
        other => other,
    })
}

/// `barnhouse config validate [FILE]`: parse and validate without opening the
/// database. Invalid configs exit 3 with every diagnostic through the usual
/// error path; every text that can quote the file (diagnostics, TOML syntax
/// errors, the path) is flattened first.
pub fn validate(cli: &Cli, file: Option<&Path>, out: &Output) -> AppResult<Exit> {
    let path = match file {
        Some(f) => f.to_owned(),
        // Reads and parses only (no program is resolved or run): the owner
        // check applies, trust is not needed (ADR 0075).
        None => locate_owned(cli)?.config_path(),
    };
    // Used only in messages: a flattened copy, so errors cannot carry ESC.
    let origin = std::path::PathBuf::from(shown(&path.to_string_lossy(), 1000));
    let text = read_bounded(&path)?;
    let cfg = parse_flat(&text, &origin)?;
    let warnings: Vec<String> = cfg
        .warnings()
        .iter()
        .map(|w| shown(&w.to_string(), 400))
        .collect();
    if !cli.global.quiet {
        for w in &warnings {
            eprintln!("warning: {} {w}", origin.display());
        }
    }
    out.success(
        &json!({ "path": path, "valid": true, "version": cfg.version, "warnings": warnings }),
        || format!("{} is valid (version {}).\n", origin.display(), cfg.version),
    );
    Ok(Exit::Success)
}

/// The schema of `version`, or of the version the workspace's file has (when
/// there is one), or of the current version.
pub fn schema(
    layout: Option<&WorkspaceLayout>,
    version: Option<u32>,
) -> AppResult<serde_json::Value> {
    let in_use = || {
        let text = layout?.read_config_text().ok()?;
        barnhouse_config::declared_version(&text)
            .filter(|v| barnhouse_config::schema_for_version(*v).is_some())
    };
    let version = version
        .or_else(in_use)
        .unwrap_or(barnhouse_config::CURRENT_VERSION);
    barnhouse_config::schema_for_version(version).ok_or_else(|| {
        AppError::InvalidInput(format!(
            "no schema for configuration version {version} (use 1 or 2)"
        ))
    })
}
