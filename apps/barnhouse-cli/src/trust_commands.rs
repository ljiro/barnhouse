//! Workspace trust (ADR 0075): where the per-user trust record lives, and how
//! every caller that finds its workspace without `--workspace` resolves it.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::io::{BufRead, IsTerminal, Write as _};
use std::path::{Component, Path, PathBuf};

use barnhouse_application::workspace::{Check, CheckStatus};
use barnhouse_application::{AppError, AppResult};
use barnhouse_shared::text::untrusted_line;
use barnhouse_workspace::{TrustList, TrustStore, WorkspaceError, WorkspaceLayout};
use serde_json::json;

use crate::cli::Cli;
use crate::commands::{current_dir, locate_owned};
use crate::exit::Exit;
use crate::output::Output;

/// Overrides the directory of the trust record. It adds no power: whoever sets
/// a process's environment can already set `BARNHOUSE_WORKSPACE`. Tests and
/// scripts use it so that they never touch the real file.
pub(crate) const CONFIG_DIR_ENV: &str = "BARNHOUSE_CONFIG_DIR";

/// The directory holding `trusted-workspaces.toml`, in order:
/// 1. `BARNHOUSE_CONFIG_DIR`, if set and not empty (must be absolute);
/// 2. Unix: `$XDG_CONFIG_HOME/barnhouse`, if set and absolute;
/// 3. Unix: `$HOME/.config/barnhouse`;
/// 4. Windows: `%APPDATA%\barnhouse`.
pub(crate) fn pick_trust_dir(
    config_dir: Option<OsString>,
    xdg_config_home: Option<OsString>,
    home: Option<PathBuf>,
    appdata: Option<OsString>,
    windows: bool,
) -> Result<PathBuf, String> {
    if let Some(dir) = config_dir.filter(|d| !d.is_empty()) {
        let dir = PathBuf::from(dir);
        if !dir.is_absolute() {
            return Err(format!(
                "{CONFIG_DIR_ENV} must be an absolute path, not `{}`",
                shown(&dir)
            ));
        }
        return Ok(dir);
    }
    if windows {
        return match appdata.filter(|d| !d.is_empty()).map(PathBuf::from) {
            Some(dir) if dir.is_absolute() => Ok(dir.join("barnhouse")),
            _ => Err(format!(
                "no place for the trust record: set {CONFIG_DIR_ENV} (APPDATA is not set)"
            )),
        };
    }
    if let Some(dir) = xdg_config_home
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .filter(|d| d.is_absolute())
    {
        return Ok(dir.join("barnhouse"));
    }
    match home {
        Some(home) if home.is_absolute() => Ok(home.join(".config").join("barnhouse")),
        _ => Err(format!(
            "no place for the trust record: set {CONFIG_DIR_ENV} (HOME is not set to an absolute path)"
        )),
    }
}

/// The trust record directory for this process.
pub(crate) fn trust_dir() -> Result<PathBuf, String> {
    pick_trust_dir(
        std::env::var_os(CONFIG_DIR_ENV),
        std::env::var_os("XDG_CONFIG_HOME"),
        crate::setup_commands::home().ok(),
        std::env::var_os("APPDATA"),
        cfg!(windows),
    )
}

/// The trust record of this user.
pub(crate) fn trust_store() -> Result<TrustStore, String> {
    trust_dir().map(TrustStore::at)
}

/// The workspaces this user trusts. Fails closed: a missing place, an
/// unreadable file or a file with the wrong owner or mode trusts nothing, and
/// the list carries the reason (`TrustList::problem`).
pub(crate) fn load_trust() -> TrustList {
    match trust_store() {
        Ok(store) => store.load().0,
        Err(problem) => TrustList::unreadable(problem),
    }
}

/// The workspace found from `start`, only if it is owned by this user and
/// trusted. Every caller without `--workspace` goes through here.
pub(crate) fn discover_trusted(start: &Path) -> Result<WorkspaceLayout, WorkspaceError> {
    WorkspaceLayout::discover_trusted(start, &load_trust())
}

/// Record trust for a workspace `init` just created. The text of an error is
/// one line and capped.
pub(crate) fn trust_created(root: &Path) -> Result<(), String> {
    let store = trust_store()?;
    store
        .add(root)
        .map(|_| ())
        .map_err(|e| untrusted_line(&e.to_string()))
}

/// An untrusted path on one line, invisible characters written out, at most
/// 300 characters.
pub(crate) fn shown(path: &Path) -> String {
    untrusted_line(&path.to_string_lossy())
}

/// One untrusted text on one line, invisible characters written out, at most
/// 300 characters.
fn flat(text: &str) -> String {
    untrusted_line(text)
}

fn store_or_error() -> AppResult<TrustStore> {
    trust_store().map_err(|problem| AppError::InvalidInput(flat(&problem)))
}

/// A path as the user would type it after a command name: quoted for a POSIX
/// shell unless it only holds plain path characters.
pub(crate) fn quoted(path: &str) -> String {
    let plain = !path.is_empty()
        && path
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c));
    if plain {
        path.to_owned()
    } else {
        format!("'{}'", path.replace('\'', "'\\''"))
    }
}

/// `path` with `.` and `..` resolved lexically (for a path that is not on disk).
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// A configured repository path as `RepositoryService` resolves it: relative
/// to the workspace root or absolute, symbolic links resolved when it exists.
fn resolve_repository(root: &Path, configured: &str) -> PathBuf {
    let raw = Path::new(configured);
    let joined = if raw.is_absolute() {
        raw.to_owned()
    } else {
        root.join(raw)
    };
    std::fs::canonicalize(&joined).unwrap_or_else(|_| normalize(&joined))
}

/// What trusting `layout` lets a hook or an MCP server do, from its
/// configuration (read bounded; a configuration that does not parse is an
/// error and nothing is trusted). Every value is on one line and capped.
pub(crate) fn review(layout: &WorkspaceLayout) -> AppResult<String> {
    let path = layout.config_path();
    let text = crate::config_commands::read_bounded(&path)?;
    let cfg = crate::config_commands::parse_flat(&text, &path)?;
    let root = layout.root();
    let mut s = String::new();
    let _ = writeln!(s, "Workspace      {}", shown(root));
    let _ = writeln!(s, "Config         {}", shown(&path));
    // The database is not vouched for by trust: whatever is there is used as it is.
    let database = layout.database_path(&cfg);
    let _ = writeln!(
        s,
        "Database       {}  {}",
        shown(&database),
        if std::fs::symlink_metadata(&database).is_ok() {
            "(exists: its contents are used as they are)"
        } else {
            "(not created yet)"
        }
    );
    if cfg.repositories.is_empty() {
        let _ = writeln!(s, "Repositories   none");
    }
    for (i, entry) in cfg.repositories.iter().enumerate() {
        let resolved = resolve_repository(root, &entry.path);
        let outside = if resolved.starts_with(root) {
            ""
        } else {
            "  (outside the workspace)"
        };
        let _ = writeln!(
            s,
            "{}{}  {}{outside}",
            if i == 0 {
                "Repositories   "
            } else {
                "               "
            },
            flat(&entry.id),
            shown(&resolved)
        );
    }
    let runs = cfg
        .knowledge
        .as_ref()
        .filter(|k| k.backends.iter().any(|b| b == "codebase-memory"))
        .map(|k| flat(&k.codebase_memory.command));
    match runs {
        Some(command) => {
            let _ = writeln!(s, "Runs programs  codebase-memory: {command}");
        }
        None => {
            let _ = writeln!(s, "Runs programs  none");
        }
    }
    let prompt = cfg.context.as_ref().is_some_and(|c| c.prompt_time);
    let _ = writeln!(s, "Prompt hook    {}", if prompt { "on" } else { "off" });
    let _ = writeln!(
        s,
        "Hooks and MCP servers started here without --workspace will read this configuration and may run the program above."
    );
    Ok(s)
}

fn confirm() -> AppResult<bool> {
    eprint!("Trust this workspace? [y/N] ");
    let _ = std::io::stderr().flush();
    let mut answer = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut answer)
        .map_err(|e| AppError::Internal(format!("cannot read the answer: {e}")))?;
    Ok(matches!(answer.trim(), "y" | "Y" | "yes" | "YES" | "Yes"))
}

/// The workspace an explicit PATH, `--workspace` or the working directory names.
fn target(cli: &Cli, path: Option<&Path>) -> AppResult<WorkspaceLayout> {
    match path {
        Some(p) => Ok(WorkspaceLayout::open_existing(p)?),
        None => locate_owned(cli),
    }
}

/// `barnhouse workspace trust [PATH] [--yes]`.
pub(crate) fn trust(cli: &Cli, path: Option<&Path>, yes: bool, out: &Output) -> AppResult<Exit> {
    let layout = target(cli, path)?;
    // An explicit PATH or --workspace skips discovery, not the owner check;
    // there is no override.
    barnhouse_workspace::check_owner(layout.root())?;
    let root = layout.root();
    let store = store_or_error()?;
    let (list, problem) = store.load();
    if let Some(problem) = problem {
        return Err(AppError::InvalidInput(format!(
            "the trust file cannot be used: {problem}"
        )));
    }
    if list.contains(root) {
        out.success(&json!({ "root": root, "added": false }), || {
            format!("Already trusted: {}\n", shown(root))
        });
        return Ok(Exit::Success);
    }
    let review = review(&layout)?;
    if !yes {
        if out.is_json() || !std::io::stdin().is_terminal() {
            return Err(AppError::InvalidInput(
                "not asking without a terminal: review .barnhouse/config.toml in the workspace, then pass --yes to trust it"
                    .into(),
            ));
        }
        out.raw(&review);
        if !confirm()? {
            out.raw("Nothing trusted.\n");
            return Ok(Exit::Success);
        }
    }
    let added = store.add(root)?;
    out.success(&json!({ "root": root, "added": added }), || {
        let mut s = String::new();
        if yes {
            s.push_str(&review);
        }
        let name = root.to_string_lossy();
        // A path `shown` rewrites would name a directory that matches nothing.
        if shown(root) == name {
            let _ = writeln!(
                s,
                "Trusted {}. Undo with `barnhouse workspace untrust {}`.",
                shown(root),
                flat(&quoted(&name))
            );
        } else {
            let _ = writeln!(
                s,
                "Trusted {}. Undo by running `barnhouse workspace untrust` in that directory.",
                shown(root)
            );
        }
        s
    });
    Ok(Exit::Success)
}

/// `barnhouse workspace untrust [PATH]`: no confirmation (this only removes
/// access) and no owner check; the directory may be gone.
pub(crate) fn untrust(cli: &Cli, path: Option<&Path>, out: &Output) -> AppResult<Exit> {
    let root = match path.or(cli.global.workspace.as_deref()) {
        Some(p) => resolve_existing_or_absolute(p)?,
        // Only finds the root: nothing of the workspace is read.
        None => WorkspaceLayout::discover(&current_dir()?)?
            .root()
            .to_owned(),
    };
    let removed = store_or_error()?.remove(&root)?;
    out.success(&json!({ "root": root, "removed": removed }), || {
        if removed {
            format!("Untrusted {}\n", shown(&root))
        } else {
            format!("Not trusted: {}\n", shown(&root))
        }
    });
    Ok(Exit::Success)
}

/// The canonical form of `path` if it exists (so it matches what `trust`
/// recorded), else `path` itself, which must then be absolute.
fn resolve_existing_or_absolute(path: &Path) -> AppResult<PathBuf> {
    match std::fs::canonicalize(path) {
        Ok(canonical) => Ok(canonical),
        Err(_) if path.is_absolute() => Ok(path.to_owned()),
        Err(_) => Err(AppError::InvalidInput(format!(
            "{} does not exist; give the absolute path that was trusted (see `barnhouse workspace trusted`)",
            shown(path)
        ))),
    }
}

/// `barnhouse workspace trusted`: the list, whether each root still exists,
/// the file, and why it was not used when it was not.
pub(crate) fn trusted(out: &Output) -> AppResult<Exit> {
    let (file, list, problem) = match trust_store() {
        Ok(store) => {
            let (list, problem) = store.load();
            (Some(store.file_path()), list, problem)
        }
        Err(problem) => (None, TrustList::default(), Some(problem)),
    };
    let rows: Vec<_> = list
        .entries()
        .iter()
        .map(|e| {
            json!({
                "root": e.root,
                "trusted_at": e.trusted_at,
                "exists": Path::new(&e.root).exists(),
            })
        })
        .collect();
    out.success(
        &json!({ "file": file, "problem": problem, "workspaces": rows }),
        || {
            let mut s = String::new();
            match &file {
                Some(f) => {
                    let _ = writeln!(s, "Trust file: {}", shown(f));
                }
                None => s.push_str("Trust file: none (no place for it)\n"),
            }
            if let Some(problem) = &problem {
                let _ = writeln!(s, "Problem: {}", flat(problem));
            }
            if list.entries().is_empty() {
                s.push_str("No trusted workspaces.\n");
            }
            for e in list.entries() {
                let _ = writeln!(
                    s,
                    "{}  trusted {}{}",
                    flat(&e.root),
                    flat(&e.trusted_at),
                    if Path::new(&e.root).exists() {
                        ""
                    } else {
                        "  (no longer exists)"
                    }
                );
            }
            s
        },
    );
    Ok(Exit::Success)
}

/// The doctor check `workspace.trust`.
pub(crate) fn doctor_check(layout: &WorkspaceLayout, pinned: bool) -> Check {
    let (list, problem) = match trust_store() {
        Ok(store) => store.load(),
        Err(problem) => (TrustList::default(), Some(problem)),
    };
    let (status, detail) = if let Some(problem) = problem {
        (
            CheckStatus::Warn,
            format!("trust file ignored: {}", flat(&problem)),
        )
    } else if list.contains(layout.root()) {
        (CheckStatus::Pass, "trusted on this computer".to_owned())
    } else if pinned {
        (
            CheckStatus::Pass,
            "used through --workspace; not in the trust list, so hooks and MCP servers without --workspace ignore it"
                .to_owned(),
        )
    } else {
        (
            CheckStatus::Warn,
            "not in the trust list; run `barnhouse workspace trust`".to_owned(),
        )
    };
    Check::new("workspace.trust", status, detail)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(
        config: Option<&str>,
        xdg: Option<&str>,
        home: Option<&str>,
        appdata: Option<&str>,
        windows: bool,
    ) -> Result<PathBuf, String> {
        pick_trust_dir(
            config.map(Into::into),
            xdg.map(Into::into),
            home.map(PathBuf::from),
            appdata.map(Into::into),
            windows,
        )
    }

    #[cfg(unix)]
    #[test]
    fn the_unix_order_is_override_xdg_then_home() {
        assert_eq!(
            pick(Some("/c"), Some("/x"), Some("/h"), None, false).unwrap(),
            PathBuf::from("/c")
        );
        assert_eq!(
            pick(None, Some("/x"), Some("/h"), None, false).unwrap(),
            PathBuf::from("/x/barnhouse")
        );
        assert_eq!(
            pick(None, None, Some("/h"), None, false).unwrap(),
            PathBuf::from("/h/.config/barnhouse")
        );
        // Empty and relative values are skipped for XDG (as its spec says).
        assert_eq!(
            pick(Some(""), Some(""), Some("/h"), None, false).unwrap(),
            PathBuf::from("/h/.config/barnhouse")
        );
        assert_eq!(
            pick(None, Some("rel"), Some("/h"), None, false).unwrap(),
            PathBuf::from("/h/.config/barnhouse")
        );
        // The platform directory of macOS is not used.
        assert!(
            !pick(None, None, Some("/Users/me"), None, false)
                .unwrap()
                .to_string_lossy()
                .contains("Library")
        );
    }

    #[test]
    fn a_relative_override_is_an_error_not_resolved_against_the_working_directory() {
        let err = pick(Some("rel/dir"), None, Some("/h"), None, false).unwrap_err();
        assert!(err.contains("absolute"), "{err}");
    }

    #[test]
    fn nothing_available_is_an_error() {
        assert!(pick(None, None, None, None, false).is_err());
        assert!(pick(None, None, Some("rel"), None, false).is_err());
        assert!(pick(None, None, Some("/h"), None, true).is_err());
    }

    #[test]
    fn windows_uses_appdata() {
        let dir = if cfg!(windows) {
            "C:\\Users\\me\\AppData\\Roaming"
        } else {
            "/appdata"
        };
        let picked = pick(None, Some("/x"), Some("/h"), Some(dir), true).unwrap();
        assert_eq!(picked, PathBuf::from(dir).join("barnhouse"));
    }

    #[test]
    fn a_hostile_override_is_shown_on_one_line() {
        let err = pick(Some("a\n\u{1b}[31mb"), None, None, None, false).unwrap_err();
        assert!(!err.contains('\n') && !err.contains('\u{1b}'), "{err:?}");
    }
}
