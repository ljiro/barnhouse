//! Workspace trust (ADR 0075): where the per-user trust record lives, and how
//! every caller that finds its workspace without `--workspace` resolves it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use barnhouse_workspace::{TrustList, TrustStore, WorkspaceError, WorkspaceLayout};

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
    store.add(root).map(|_| ()).map_err(|e| {
        let text = barnhouse_shared::text::one_line(&e.to_string()).into_owned();
        barnhouse_shared::text::truncate_chars(&text, 300).into_owned()
    })
}

/// An untrusted text on one line, at most 300 characters.
pub(crate) fn shown(path: &Path) -> String {
    barnhouse_shared::text::truncate_chars(
        &barnhouse_shared::text::one_line(&path.to_string_lossy()),
        300,
    )
    .into_owned()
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
