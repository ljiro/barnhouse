//! `barnhouse config migrate`, `schema`, `path` and `validate` (ADR 0065, 42U5).

use std::fmt::Write as _;
use std::io::{BufRead, IsTerminal, Write as _};
use std::path::Path;

use barnhouse_application::config_migrate::{self, ConfigMigration};
use barnhouse_application::{AppError, AppResult};
use barnhouse_workspace::WorkspaceLayout;
use serde_json::json;

use crate::cli::Cli;
use crate::commands::locate;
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

/// `barnhouse config path`.
pub fn path(layout: &WorkspaceLayout, out: &Output) -> AppResult<Exit> {
    let path = layout.config_path();
    out.success(&json!({ "path": path }), || format!("{}\n", path.display()));
    Ok(Exit::Success)
}

/// `barnhouse config validate [FILE]`: parse and validate without opening the
/// database. Errors (invalid config: exit 3 with every diagnostic) go through
/// the usual error path.
pub fn validate(cli: &Cli, file: Option<&Path>, out: &Output) -> AppResult<Exit> {
    let path = match file {
        Some(f) => f.to_owned(),
        None => locate(cli)?.config_path(),
    };
    let cfg = barnhouse_config::load(&path)?;
    let warnings: Vec<String> = cfg.warnings().iter().map(ToString::to_string).collect();
    if !cli.global.quiet {
        for w in &warnings {
            eprintln!("warning: config.toml {w}");
        }
    }
    out.success(
        &json!({ "path": path, "valid": true, "version": cfg.version, "warnings": warnings }),
        || format!("{} is valid (version {}).\n", path.display(), cfg.version),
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
