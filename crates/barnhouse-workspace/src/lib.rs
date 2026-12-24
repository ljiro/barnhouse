//! Workspace on-disk layout, discovery and safe filesystem operations.
//!
//! ```text
//! <root>/
//!   .barnhouse/            operational state (ignored by Git via .barnhouse/.gitignore)
//!     config.toml
//!     state/barnhouse.db
//!     cache/
//!     logs/
//!   .barnhouse-context/    human-readable, shareable knowledge
//!     architecture/ decisions/ contracts/ tasks/
//! ```
//!
//! The workspace root does not need to be a Git repository.
//! `config.toml` is the "initialized" marker and is written last.

pub mod scope;
pub mod trust;

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use barnhouse_config::Config;
use barnhouse_shared::text::untrusted_line;

pub use scope::{PathScope, ScopeError};
pub use trust::{TrustEntry, TrustList, TrustStore};

/// How long to wait for another Barnhouse process to release the config lock.
const CONFIG_LOCK_WAIT: Duration = Duration::from_secs(10);

/// How long an index run or database maintenance waits for a repository's
/// index lock. Edit refreshes from hooks hold it for at most 1.5 s; a
/// running index holds it far longer and is still refused.
pub const INDEX_LOCK_WAIT: Duration = Duration::from_secs(5);

pub const STATE_DIR: &str = ".barnhouse";
pub const CONTEXT_DIR: &str = ".barnhouse-context";
pub const CONFIG_FILE: &str = "config.toml";
pub const CONTEXT_SUBDIRS: [&str; 4] = ["architecture", "decisions", "contracts", "tasks"];

#[derive(Debug, thiserror::Error)]
pub enum WorkspaceError {
    #[error("no Barnhouse workspace found at or above {start} (run `barnhouse init`)")]
    NotFound { start: PathBuf },
    #[error("{path} is not a Barnhouse workspace (missing {STATE_DIR}/{CONFIG_FILE})")]
    NotAWorkspace { path: PathBuf },
    #[error("a Barnhouse workspace is already initialized at {root}")]
    AlreadyInitialized { root: PathBuf },
    #[error("{path} is not a directory")]
    NotADirectory { path: PathBuf },
    #[error("{path} resolves outside the workspace root {root}; refusing to follow it")]
    Escape { path: PathBuf, root: PathBuf },
    #[error("workspace path {path} is not valid UTF-8")]
    NonUtf8 { path: PathBuf },
    #[error("another Barnhouse process is modifying {path}; retry when it finishes")]
    Locked { path: PathBuf },
    #[error("repository `{repository}` is already being indexed by another Barnhouse process")]
    IndexInProgress { repository: String },
    #[error("configuration {path} changed on disk while it was being edited; retry")]
    ConcurrentModification { path: PathBuf },
    #[error("filesystem error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    /// A workspace found from the working directory whose `.barnhouse` or
    /// `config.toml` is not the user's (ADR 0075). Paths come from the
    /// candidate, so they are flattened and capped.
    #[error(
        "{path} is not used as a Barnhouse workspace: it is {reason}; an agent must ask the user before using `--workspace`",
        path = shown(.path)
    )]
    NotOwned { path: PathBuf, reason: String },
    /// A workspace found from the working directory that this user has not
    /// trusted (ADR 0075). `note` says why the trust file was not used.
    #[error(
        "the Barnhouse workspace at {root} is not trusted on this computer{note}",
        root = shown(.root),
        note = note_suffix(.note)
    )]
    NotTrusted { root: PathBuf, note: Option<String> },
}

/// A path from an untrusted place on one line, invisible characters written
/// out, at most 300 characters.
fn shown(path: &Path) -> String {
    untrusted_line(&path.to_string_lossy())
}

fn note_suffix(note: &Option<String>) -> String {
    note.as_deref()
        .map_or_else(String::new, |n| format!("; {}", untrusted_line(n)))
}

/// The effective user id of this process.
#[cfg(unix)]
pub(crate) fn effective_uid() -> u32 {
    rustix::process::geteuid().as_raw()
}

/// Not used: there is no owner check outside Unix.
#[cfg(not(unix))]
fn effective_uid() -> u32 {
    0
}

impl WorkspaceError {
    /// A filesystem error at `path`.
    pub fn io(path: &Path, source: std::io::Error) -> Self {
        Self::Io {
            path: path.to_owned(),
            source,
        }
    }
}

/// Replace `path` with `bytes` atomically: write a temporary sibling
/// (`create_new`), `sync_all`, copy the permissions of an existing `path`
/// (through the open handle, before any data is written), rename over it and,
/// on unix, fsync the directory. The temporary file is removed on any error
/// after it was created (a file that already existed at the temporary name is
/// never touched). The directory fsync is best effort: its failure is logged
/// at debug level and ignored, so a replace that happened never returns `Err`.
/// Preconditions (what `path` may be) are the caller's.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let dir = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = dir.join(format!(".{name}.tmp-{}-{n}", std::process::id()));
    write_atomic_via(path, bytes, &tmp)
}

fn write_atomic_via(path: &Path, bytes: &[u8], tmp: &Path) -> std::io::Result<()> {
    // Not created by us when this fails: nothing to remove.
    let mut f = OpenOptions::new().write(true).create_new(true).open(tmp)?;
    let mut write = || -> std::io::Result<()> {
        // Permissions go through the handle: a path-based call would follow a
        // symlink planted at the temporary name.
        if let Ok(meta) = fs::metadata(path) {
            f.set_permissions(meta.permissions())?;
        }
        f.write_all(bytes)?;
        f.sync_all()?;
        fs::rename(tmp, path)
    };
    write().inspect_err(|_| {
        let _ = fs::remove_file(tmp);
    })?;
    #[cfg(unix)]
    {
        let dir = match path.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => Path::new("."),
        };
        if let Err(e) = File::open(dir).and_then(|d| d.sync_all()) {
            tracing::debug!(error = %e, "directory fsync after rename failed; ignored");
        }
    }
    Ok(())
}

fn io_err(path: &Path) -> impl FnOnce(std::io::Error) -> WorkspaceError + '_ {
    move |source| WorkspaceError::Io {
        path: path.to_owned(),
        source,
    }
}

/// Paths of a workspace rooted at a canonical directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceLayout {
    root: PathBuf,
}

impl WorkspaceLayout {
    /// Layout for `root`, which must be an existing directory. The root is
    /// canonicalized (symlinks resolved) and must be valid UTF-8.
    pub fn at(root: &Path) -> Result<Self, WorkspaceError> {
        let canonical = fs::canonicalize(root).map_err(io_err(root))?;
        if !canonical.is_dir() {
            return Err(WorkspaceError::NotADirectory { path: canonical });
        }
        if canonical.to_str().is_none() {
            return Err(WorkspaceError::NonUtf8 { path: canonical });
        }
        Ok(Self { root: canonical })
    }

    /// Walk up from `start` looking for an initialized workspace.
    pub fn discover(start: &Path) -> Result<Self, WorkspaceError> {
        let start = fs::canonicalize(start).map_err(io_err(start))?;
        let mut dir = Some(start.as_path());
        while let Some(current) = dir {
            if current.join(STATE_DIR).join(CONFIG_FILE).is_file() {
                return Self::at(current);
            }
            dir = current.parent();
        }
        Err(WorkspaceError::NotFound { start })
    }

    /// [`discover`](Self::discover) plus the owner check ([`check_owner`]):
    /// for commands that must work on a workspace before it is trusted
    /// (`workspace trust`, `config validate`, `config path`). It never
    /// reads the trust record. A candidate that fails is not replaced by an
    /// outer workspace.
    pub fn discover_owned(start: &Path) -> Result<Self, WorkspaceError> {
        let layout = Self::discover(start)?;
        check_owner(layout.root())?;
        Ok(layout)
    }

    /// [`discover_owned`](Self::discover_owned) plus the trust check: the
    /// canonical root must be listed in `trust`. Every caller that finds its
    /// workspace without `--workspace` uses this (ADR 0075). Nothing of the
    /// candidate is read before both checks pass.
    pub fn discover_trusted(start: &Path, trust: &TrustList) -> Result<Self, WorkspaceError> {
        let layout = Self::discover_owned(start)?;
        if trust.contains(layout.root()) {
            Ok(layout)
        } else {
            Err(WorkspaceError::NotTrusted {
                root: layout.root,
                note: trust.problem().map(str::to_owned),
            })
        }
    }

    /// Like [`WorkspaceLayout::at`] but requires the workspace to be initialized.
    pub fn open_existing(root: &Path) -> Result<Self, WorkspaceError> {
        let layout = Self::at(root)?;
        if !layout.is_initialized() {
            return Err(WorkspaceError::NotAWorkspace { path: layout.root });
        }
        Ok(layout)
    }

    /// The nearest *ancestor* (excluding the root itself) that is an
    /// initialized workspace, if any.
    pub fn enclosing_workspace(&self) -> Option<PathBuf> {
        let mut dir = self.root.parent();
        while let Some(current) = dir {
            if current.join(STATE_DIR).join(CONFIG_FILE).is_file() {
                return Some(current.to_owned());
            }
            dir = current.parent();
        }
        None
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Root as UTF-8 (guaranteed by construction).
    pub fn root_str(&self) -> &str {
        self.root.to_str().unwrap_or_default()
    }

    pub fn state_dir(&self) -> PathBuf {
        self.root.join(STATE_DIR)
    }

    pub fn config_path(&self) -> PathBuf {
        self.state_dir().join(CONFIG_FILE)
    }

    /// `.barnhouse/config.schema.json`: the schema copy editors read through
    /// the `#:schema` directive.
    pub fn schema_path(&self) -> PathBuf {
        self.state_dir().join(barnhouse_config::SCHEMA_FILE)
    }

    /// Write (or replace, atomically) the schema copy. The state directory
    /// must resolve inside the root; a symlink at the file name is replaced,
    /// never followed. Never touches `config.toml`.
    pub fn write_schema_file(&self, text: &str) -> Result<PathBuf, WorkspaceError> {
        let dir = self.state_dir();
        self.ensure_within_root(&dir)?;
        let path = self.schema_path();
        // `write_atomic` copies the mode of what `path` resolves to; through a
        // symlink that would be the target's. Remove the link itself first
        // (only this file: `write_atomic` is unchanged for other callers).
        if fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink()) {
            fs::remove_file(&path).map_err(io_err(&path))?;
        }
        write_atomic(&path, text.as_bytes()).map_err(|source| WorkspaceError::io(&path, source))?;
        Ok(path)
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.state_dir().join("logs")
    }

    pub fn context_dir(&self) -> PathBuf {
        self.root.join(CONTEXT_DIR)
    }

    pub fn is_initialized(&self) -> bool {
        self.config_path().is_file()
    }

    /// Database path from configuration. Config validation guarantees the
    /// value is relative and free of `..`.
    pub fn database_path(&self, config: &Config) -> PathBuf {
        self.root.join(&config.storage.database)
    }

    pub fn cache_dir(&self, config: &Config) -> PathBuf {
        self.root.join(&config.storage.cache)
    }

    /// Every directory a healthy workspace contains.
    pub fn required_dirs(&self, config: &Config) -> Vec<PathBuf> {
        let mut dirs = vec![self.state_dir(), self.logs_dir(), self.cache_dir(config)];
        if let Some(parent) = self.database_path(config).parent() {
            dirs.push(parent.to_owned());
        }
        dirs.push(self.context_dir());
        dirs.extend(CONTEXT_SUBDIRS.iter().map(|s| self.context_dir().join(s)));
        dirs
    }

    /// Directories from [`required_dirs`](Self::required_dirs) that are missing.
    pub fn missing_dirs(&self, config: &Config) -> Vec<PathBuf> {
        self.required_dirs(config)
            .into_iter()
            .filter(|d| !d.is_dir())
            .collect()
    }

    /// Create the workspace directory structure. Existing directories are
    /// kept as-is. Every created or existing directory must resolve inside
    /// the root (defends against symlinked `.barnhouse` escapes).
    /// Returns the directories that were newly created.
    pub fn create_dirs(&self, config: &Config) -> Result<Vec<PathBuf>, WorkspaceError> {
        let mut created = Vec::new();
        for dir in self.required_dirs(config) {
            let existed = dir.exists();
            fs::create_dir_all(&dir).map_err(io_err(&dir))?;
            self.ensure_within_root(&dir)?;
            if !existed {
                created.push(dir);
            }
        }
        // Keep operational state out of Git without touching user files.
        let gitignore = self.state_dir().join(".gitignore");
        if !gitignore.exists() {
            write_new_file(
                &gitignore,
                b"# Barnhouse operational state; do not commit.\n*\n",
            )?;
        }
        Ok(created)
    }

    /// Fail with [`WorkspaceError::Escape`] if `path` resolves outside the root.
    pub fn ensure_within_root(&self, path: &Path) -> Result<PathBuf, WorkspaceError> {
        let canonical = fs::canonicalize(path).map_err(io_err(path))?;
        if canonical.starts_with(&self.root) {
            Ok(canonical)
        } else {
            Err(WorkspaceError::Escape {
                path: path.to_owned(),
                root: self.root.clone(),
            })
        }
    }

    /// Write `config.toml` without ever overwriting an existing file.
    /// Returns [`WorkspaceError::AlreadyInitialized`] if it already exists.
    pub fn write_config_new(&self, text: &str) -> Result<PathBuf, WorkspaceError> {
        let path = self.config_path();
        match write_new_file(&path, text.as_bytes()) {
            Ok(()) => Ok(path),
            Err(WorkspaceError::Io { source, .. })
                if source.kind() == std::io::ErrorKind::AlreadyExists =>
            {
                Err(WorkspaceError::AlreadyInitialized {
                    root: self.root.clone(),
                })
            }
            Err(e) => Err(e),
        }
    }
}

/// The owner check for a discovered workspace root, as the real user
/// (Unix; Windows has no such check, ADR 0075).
pub fn check_owner(root: &Path) -> Result<(), WorkspaceError> {
    check_owner_as(root, effective_uid())
}

/// `<root>/.barnhouse` and `<root>/.barnhouse/config.toml`, looked at with
/// `symlink_metadata` (links are never followed): neither may be a symbolic
/// link, both must be owned by `euid`, neither may be writable by others.
/// Group-writable is allowed (user-private-group systems use umask 002).
/// Does not climb to a parent on failure.
pub fn check_owner_as(root: &Path, euid: u32) -> Result<(), WorkspaceError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let state = root.join(STATE_DIR);
        for path in [state.clone(), state.join(CONFIG_FILE)] {
            let not_owned = |reason: String| WorkspaceError::NotOwned {
                path: path.clone(),
                reason,
            };
            let meta = fs::symlink_metadata(&path)
                .map_err(|e| not_owned(format!("unreadable ({})", e.kind())))?;
            if meta.file_type().is_symlink() {
                return Err(not_owned("a symbolic link".to_owned()));
            }
            if meta.uid() != euid {
                return Err(not_owned(format!("owned by uid {}", meta.uid())));
            }
            if meta.mode() & 0o002 != 0 {
                return Err(not_owned("writable by others".to_owned()));
            }
        }
    }
    #[cfg(not(unix))]
    let _ = (root, euid);
    Ok(())
}

/// Exclusive advisory lock held while a repository is being indexed.
#[derive(Debug)]
pub struct IndexLock {
    _file: File,
    /// Set with `BARNHOUSE_DIAG_FILE`: the repository and when it was taken.
    diag: Option<(String, Instant)>,
}

impl Drop for IndexLock {
    fn drop(&mut self) {
        if let Some((repository, since)) = &self.diag {
            let hold = since.elapsed();
            if hold >= barnhouse_shared::diag::slow() {
                tracing::debug!(
                    target: "barnhouse::diag",
                    kind = "index_lock_hold",
                    pid = std::process::id(),
                    cmd = %barnhouse_shared::diag::command(),
                    repository = %repository,
                    hold_ms = hold.as_millis() as u64,
                    "index lock held"
                );
            }
        }
    }
}

/// Open `path` and take an exclusive advisory lock, waiting up to `wait`.
/// Returns `None` if the lock is still held by someone else.
fn lock_file(path: &Path, wait: Duration) -> Result<Option<File>, WorkspaceError> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .map_err(io_err(path))?;
    let deadline = Instant::now() + wait;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(fs::TryLockError::WouldBlock) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(fs::TryLockError::WouldBlock) => return Ok(None),
            Err(fs::TryLockError::Error(e)) => {
                return Err(WorkspaceError::Io {
                    path: path.to_owned(),
                    source: e,
                });
            }
        }
    }
}

/// Exclusive advisory lock serializing configuration edits across processes.
/// Released when dropped (or when the process exits).
#[derive(Debug)]
pub struct ConfigLock {
    _file: File,
}

impl WorkspaceLayout {
    pub fn lock_path(&self) -> PathBuf {
        self.state_dir().join("config.lock")
    }

    /// Acquire the configuration lock, waiting briefly for other processes.
    pub fn lock_config(&self) -> Result<ConfigLock, WorkspaceError> {
        let path = self.lock_path();
        match lock_file(&path, CONFIG_LOCK_WAIT)? {
            Some(file) => Ok(ConfigLock { _file: file }),
            None => Err(WorkspaceError::Locked { path }),
        }
    }

    /// Exclusive per-repository indexing lock (fails immediately if held).
    pub fn lock_index(&self, repository_id: &str) -> Result<IndexLock, WorkspaceError> {
        self.lock_index_waiting(repository_id, Duration::ZERO)
    }

    /// Exclusive per-repository indexing lock, waiting up to `wait` for the
    /// holder, e.g. a short edit refresh, to finish.
    pub fn lock_index_waiting(
        &self,
        repository_id: &str,
        wait: Duration,
    ) -> Result<IndexLock, WorkspaceError> {
        let dir = self.state_dir().join("locks");
        fs::create_dir_all(&dir).map_err(io_err(&dir))?;
        self.ensure_within_root(&dir)?;
        let path = dir.join(format!("index-{repository_id}.lock"));
        let diag = barnhouse_shared::diag::enabled();
        let started = Instant::now();
        let locked = lock_file(&path, wait)?;
        let waited = started.elapsed();
        if diag && (waited >= barnhouse_shared::diag::slow() || locked.is_none()) {
            tracing::debug!(
                target: "barnhouse::diag",
                kind = if locked.is_some() { "index_lock_wait" } else { "index_lock_refused" },
                pid = std::process::id(),
                cmd = %barnhouse_shared::diag::command(),
                repository = %repository_id,
                wait_ms = waited.as_millis() as u64,
                "index lock wait"
            );
        }
        match locked {
            Some(file) => Ok(IndexLock {
                _file: file,
                diag: diag.then(|| (repository_id.to_owned(), Instant::now())),
            }),
            None => Err(WorkspaceError::IndexInProgress {
                repository: repository_id.to_owned(),
            }),
        }
    }

    /// Read the raw configuration text.
    pub fn read_config_text(&self) -> Result<String, WorkspaceError> {
        let path = self.config_path();
        fs::read_to_string(&path).map_err(io_err(&path))
    }

    /// Atomically replace `config.toml` with `new_text`, provided its current
    /// contents still equal `expected_current`. Requires the config lock.
    pub fn replace_config(
        &self,
        _lock: &ConfigLock,
        expected_current: &str,
        new_text: &str,
    ) -> Result<(), WorkspaceError> {
        let path = self.config_path();
        if self.read_config_text()? != expected_current {
            return Err(WorkspaceError::ConcurrentModification { path });
        }
        write_atomic(&path, new_text.as_bytes()).map_err(|source| WorkspaceError::io(&path, source))
    }
}

/// Write a file that must not already exist. The content is written to a
/// temporary sibling and hard-linked into place, so readers never observe a
/// partially written file and an existing file is never replaced. Falls back
/// to an exclusive create on filesystems without hard-link support.
fn write_new_file(path: &Path, contents: &[u8]) -> Result<(), WorkspaceError> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp = parent.join(format!(".{file_name}.tmp-{}", std::process::id()));

    let write_tmp = || -> std::io::Result<()> {
        let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(contents)?;
        f.sync_all()
    };
    if let Err(e) = write_tmp() {
        let _ = fs::remove_file(&tmp);
        return Err(WorkspaceError::Io {
            path: tmp,
            source: e,
        });
    }

    let linked = fs::hard_link(&tmp, path);
    let _ = fs::remove_file(&tmp);
    match linked {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(WorkspaceError::Io {
            path: path.to_owned(),
            source: e,
        }),
        Err(e) => {
            tracing::debug!(error = %e, "hard link unsupported; falling back to exclusive create");
            let mut f = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
                .map_err(io_err(path))?;
            f.write_all(contents).map_err(io_err(path))?;
            f.sync_all().map_err(io_err(path))
        }
    }
}

#[cfg(test)]
mod tests {
    use barnhouse_config::Config;
    use barnhouse_config::to_toml_string;

    use super::*;

    fn cfg() -> Config {
        Config::new(&"w".parse().unwrap(), "W")
    }

    fn leftovers(dir: &Path) -> usize {
        fs::read_dir(dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
            .count()
    }

    #[test]
    fn write_atomic_creates_and_replaces() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("f.txt");
        write_atomic(&path, b"one").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"one");
        write_atomic(&path, "zwei ü".as_bytes()).unwrap();
        assert_eq!(fs::read(&path).unwrap(), "zwei ü".as_bytes());
        write_atomic(&path, b"").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"");
        assert_eq!(leftovers(tmp.path()), 0);
    }

    #[cfg(unix)]
    #[test]
    fn schema_file_replaces_a_symlink_and_does_not_take_the_targets_mode() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let layout = WorkspaceLayout::at(tmp.path()).unwrap();
        fs::create_dir_all(layout.state_dir()).unwrap();
        let target = tmp.path().join("target.txt");
        fs::write(&target, "keep").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o777)).unwrap();
        std::os::unix::fs::symlink(&target, layout.schema_path()).unwrap();
        layout.write_schema_file("{}\n").unwrap();
        let meta = fs::symlink_metadata(layout.schema_path()).unwrap();
        assert!(meta.file_type().is_file());
        assert_ne!(meta.permissions().mode() & 0o777, 0o777);
        assert_eq!(fs::read_to_string(&target).unwrap(), "keep");
        assert_eq!(
            fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o777
        );
        assert_eq!(fs::read_to_string(layout.schema_path()).unwrap(), "{}\n");
    }

    #[cfg(unix)]
    #[test]
    fn write_atomic_keeps_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("secret");
        fs::write(&path, "a").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        write_atomic(&path, b"b").unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(fs::read(&path).unwrap(), b"b");
    }

    #[cfg(unix)]
    #[test]
    fn temp_file_is_restrictive_before_any_data_is_written() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        for mode in [0o600, 0o400] {
            let target = tmp.path().join(format!("t{mode:o}"));
            fs::write(&target, "old").unwrap();
            fs::set_permissions(&target, fs::Permissions::from_mode(mode)).unwrap();
            let temp = tmp.path().join(format!(".t{mode:o}.tmp-x"));
            // What `write_atomic_via` has done before its first write: the
            // handle's permissions are set while the file is still empty.
            let mut f = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)
                .unwrap();
            f.set_permissions(fs::metadata(&target).unwrap().permissions())
                .unwrap();
            assert_eq!(fs::metadata(&temp).unwrap().len(), 0);
            assert_eq!(
                fs::metadata(&temp).unwrap().permissions().mode() & 0o777,
                mode
            );
            // The handle stays writable even for a read-only target.
            f.write_all(b"data").unwrap();
        }
        // And end to end, a read-only target is replaced and stays read-only.
        let target = tmp.path().join("t400");
        write_atomic(&target, b"new").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new");
        assert_eq!(
            fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o400
        );
    }

    #[test]
    fn write_atomic_never_touches_a_file_it_did_not_create() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("f.txt");
        fs::write(&target, "old").unwrap();
        let squatter = tmp.path().join(".f.txt.tmp-fixed");
        fs::write(&squatter, "not ours").unwrap();
        let err = write_atomic_via(&target, b"new", &squatter).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&squatter).unwrap(), "not ours");
        assert_eq!(fs::read_to_string(&target).unwrap(), "old");
    }

    #[test]
    fn write_atomic_failed_rename_removes_temp_and_keeps_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("dir");
        fs::create_dir(&target).unwrap();
        fs::write(target.join("inner"), "x").unwrap();
        assert!(write_atomic(&target, b"data").is_err());
        assert!(target.is_dir());
        assert_eq!(fs::read_to_string(target.join("inner")).unwrap(), "x");
        assert_eq!(leftovers(tmp.path()), 0);
    }

    #[cfg(unix)]
    #[test]
    fn write_atomic_failure_removes_temp_and_keeps_old_file() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("f.txt");
        fs::write(&path, "old").unwrap();
        fs::set_permissions(tmp.path(), fs::Permissions::from_mode(0o500)).unwrap();
        let result = write_atomic(&path, b"new");
        fs::set_permissions(tmp.path(), fs::Permissions::from_mode(0o700)).unwrap();
        if fs::write(tmp.path().join("probe"), "").is_ok() && result.is_ok() {
            return; // running as a user that ignores directory modes
        }
        assert!(result.is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "old");
        assert_eq!(leftovers(tmp.path()), 0);
    }

    #[test]
    fn create_dirs_builds_layout_and_is_idempotent() {
        let tmp = tempfile::tempdir().unwrap();
        let layout = WorkspaceLayout::at(tmp.path()).unwrap();
        let created = layout.create_dirs(&cfg()).unwrap();
        assert!(!created.is_empty());
        assert!(layout.missing_dirs(&cfg()).is_empty());
        assert!(layout.state_dir().join(".gitignore").is_file());
        for sub in CONTEXT_SUBDIRS {
            assert!(layout.context_dir().join(sub).is_dir());
        }
        assert!(layout.create_dirs(&cfg()).unwrap().is_empty());
    }

    #[test]
    fn config_is_never_overwritten() {
        let tmp = tempfile::tempdir().unwrap();
        let layout = WorkspaceLayout::at(tmp.path()).unwrap();
        layout.create_dirs(&cfg()).unwrap();
        let text = to_toml_string(&cfg()).unwrap();
        layout.write_config_new(&text).unwrap();
        let err = layout.write_config_new("garbage").unwrap_err();
        assert!(matches!(err, WorkspaceError::AlreadyInitialized { .. }));
        assert_eq!(fs::read_to_string(layout.config_path()).unwrap(), text);
        // No temporary files are left behind.
        let leftovers: Vec<_> = fs::read_dir(layout.state_dir())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn discover_walks_up_from_subdirectories() {
        let tmp = tempfile::tempdir().unwrap();
        let layout = WorkspaceLayout::at(tmp.path()).unwrap();
        layout.create_dirs(&cfg()).unwrap();
        layout
            .write_config_new(&to_toml_string(&cfg()).unwrap())
            .unwrap();
        let nested = tmp.path().join("a/b/c");
        fs::create_dir_all(&nested).unwrap();
        let found = WorkspaceLayout::discover(&nested).unwrap();
        assert_eq!(found.root(), layout.root());

        let child = WorkspaceLayout::at(&nested).unwrap();
        assert_eq!(child.enclosing_workspace().as_deref(), Some(layout.root()));
    }

    #[test]
    fn discover_fails_outside_a_workspace() {
        let tmp = tempfile::tempdir().unwrap();
        let err = WorkspaceLayout::discover(tmp.path()).unwrap_err();
        assert!(matches!(err, WorkspaceError::NotFound { .. }));
        let err = WorkspaceLayout::open_existing(tmp.path()).unwrap_err();
        assert!(matches!(err, WorkspaceError::NotAWorkspace { .. }));
    }

    #[test]
    fn root_must_be_a_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("f");
        fs::write(&file, "x").unwrap();
        assert!(matches!(
            WorkspaceLayout::at(&file).unwrap_err(),
            WorkspaceError::NotADirectory { .. }
        ));
    }

    #[test]
    fn replace_config_is_atomic_and_detects_concurrent_edits() {
        let tmp = tempfile::tempdir().unwrap();
        let layout = WorkspaceLayout::at(tmp.path()).unwrap();
        layout.create_dirs(&cfg()).unwrap();
        let original = to_toml_string(&cfg()).unwrap();
        layout.write_config_new(&original).unwrap();

        let lock = layout.lock_config().unwrap();
        layout
            .replace_config(&lock, &original, "version = 1\n# new\n")
            .unwrap();
        assert_eq!(layout.read_config_text().unwrap(), "version = 1\n# new\n");
        let err = layout.replace_config(&lock, &original, "x").unwrap_err();
        assert!(matches!(err, WorkspaceError::ConcurrentModification { .. }));
        assert_eq!(layout.read_config_text().unwrap(), "version = 1\n# new\n");
    }

    #[test]
    fn replace_config_matches_its_old_body() {
        // The body before 42Q6, inlined.
        fn old(layout: &WorkspaceLayout, new_text: &str) -> std::io::Result<()> {
            let path = layout.config_path();
            let tmp = layout
                .state_dir()
                .join(format!(".config.toml.tmp-{}", std::process::id()));
            let write = || -> std::io::Result<()> {
                let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
                f.write_all(new_text.as_bytes())?;
                f.sync_all()?;
                fs::rename(&tmp, &path)?;
                #[cfg(unix)]
                File::open(layout.state_dir())?.sync_all()?;
                Ok(())
            };
            write().inspect_err(|_| {
                let _ = fs::remove_file(&tmp);
            })
        }
        let tmp = tempfile::tempdir().unwrap();
        let layout = WorkspaceLayout::at(tmp.path()).unwrap();
        layout.create_dirs(&cfg()).unwrap();
        let original = to_toml_string(&cfg()).unwrap();
        layout.write_config_new(&original).unwrap();
        let lock = layout.lock_config().unwrap();
        let mut current = original;
        for text in ["", "version = 1\n", "# ü\u{1F600}\n", "x = \"y\"\n"] {
            old(&layout, "old\n").unwrap();
            assert_eq!(layout.read_config_text().unwrap(), "old\n");
            let before = "old\n".to_owned();
            layout.replace_config(&lock, &before, text).unwrap();
            assert_eq!(layout.read_config_text().unwrap(), text);
            current = text.to_owned();
        }
        // A stale expectation is still refused, with the file untouched.
        let err = layout.replace_config(&lock, "stale", "z").unwrap_err();
        assert!(matches!(err, WorkspaceError::ConcurrentModification { .. }));
        assert_eq!(layout.read_config_text().unwrap(), current);
        assert_eq!(leftovers(&layout.state_dir()), 0);
    }

    #[cfg(unix)]
    #[test]
    fn replace_config_keeps_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let layout = WorkspaceLayout::at(tmp.path()).unwrap();
        layout.create_dirs(&cfg()).unwrap();
        let original = to_toml_string(&cfg()).unwrap();
        layout.write_config_new(&original).unwrap();
        fs::set_permissions(layout.config_path(), fs::Permissions::from_mode(0o600)).unwrap();
        let lock = layout.lock_config().unwrap();
        layout.replace_config(&lock, &original, "# new\n").unwrap();
        let mode = fs::metadata(layout.config_path())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn config_lock_is_exclusive() {
        let tmp = tempfile::tempdir().unwrap();
        let layout = WorkspaceLayout::at(tmp.path()).unwrap();
        layout.create_dirs(&cfg()).unwrap();
        let held = layout.lock_config().unwrap();
        // A second handle in the same process contends for the same lock.
        let file = OpenOptions::new()
            .write(true)
            .open(layout.lock_path())
            .unwrap();
        assert!(matches!(file.try_lock(), Err(fs::TryLockError::WouldBlock)));
        drop(held);
        assert!(file.try_lock().is_ok());
    }

    #[test]
    fn index_lock_is_per_repository_and_exclusive() {
        let tmp = tempfile::tempdir().unwrap();
        let layout = WorkspaceLayout::at(tmp.path()).unwrap();
        layout.create_dirs(&cfg()).unwrap();
        let a = layout.lock_index("a").unwrap();
        let _b = layout.lock_index("b").unwrap();
        // A second handle contends for the same lock file.
        let file = OpenOptions::new()
            .write(true)
            .open(layout.state_dir().join("locks/index-a.lock"))
            .unwrap();
        assert!(matches!(file.try_lock(), Err(fs::TryLockError::WouldBlock)));
        drop(a);
        assert!(file.try_lock().is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn refuses_symlinked_state_dir_escaping_root() {
        let outside = tempfile::tempdir().unwrap();
        let ws = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), ws.path().join(STATE_DIR)).unwrap();
        let layout = WorkspaceLayout::at(ws.path()).unwrap();
        let err = layout.create_dirs(&cfg()).unwrap_err();
        assert!(matches!(err, WorkspaceError::Escape { .. }), "{err}");
    }

    /// An initialized workspace in a fresh directory.
    fn workspace(tmp: &Path) -> WorkspaceLayout {
        let layout = WorkspaceLayout::at(tmp).unwrap();
        layout.create_dirs(&cfg()).unwrap();
        layout
            .write_config_new(&to_toml_string(&cfg()).unwrap())
            .unwrap();
        layout
    }

    // T2: the owner check.
    #[cfg(unix)]
    mod owner {
        use std::os::unix::fs::PermissionsExt;

        use super::*;

        fn not_owned(result: Result<(), WorkspaceError>) -> String {
            match result.unwrap_err() {
                WorkspaceError::NotOwned { reason, .. } => reason,
                other => panic!("expected NotOwned, got {other}"),
            }
        }

        fn skip_as_root() -> bool {
            effective_uid() == 0
        }

        #[test]
        fn the_real_euid_passes_and_another_one_does_not() {
            if skip_as_root() {
                return;
            }
            let tmp = tempfile::tempdir().unwrap();
            let layout = workspace(tmp.path());
            check_owner(layout.root()).unwrap();
            check_owner_as(layout.root(), effective_uid()).unwrap();
            let reason = not_owned(check_owner_as(layout.root(), effective_uid() + 1));
            assert!(reason.starts_with("owned by uid "), "{reason}");
        }

        #[test]
        fn a_symbolic_link_is_refused_never_followed() {
            if skip_as_root() {
                return;
            }
            // `.barnhouse` a link to a real, owned directory.
            let tmp = tempfile::tempdir().unwrap();
            let elsewhere = tempfile::tempdir().unwrap();
            let real = workspace(elsewhere.path());
            std::os::unix::fs::symlink(real.state_dir(), tmp.path().join(STATE_DIR)).unwrap();
            let root = fs::canonicalize(tmp.path()).unwrap();
            assert_eq!(
                not_owned(check_owner(&root)),
                "a symbolic link",
                "`.barnhouse` as a link"
            );
            // `config.toml` a link to a real file.
            let tmp = tempfile::tempdir().unwrap();
            let layout = workspace(tmp.path());
            let target = tmp.path().join("real.toml");
            fs::rename(layout.config_path(), &target).unwrap();
            std::os::unix::fs::symlink(&target, layout.config_path()).unwrap();
            assert_eq!(
                not_owned(check_owner(layout.root())),
                "a symbolic link",
                "`config.toml` as a link"
            );
        }

        #[test]
        fn writable_by_others_is_refused_and_group_writable_passes() {
            if skip_as_root() {
                return;
            }
            let tmp = tempfile::tempdir().unwrap();
            let layout = workspace(tmp.path());
            let set = |path: &Path, mode| {
                fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
            };
            set(&layout.config_path(), 0o666);
            assert_eq!(not_owned(check_owner(layout.root())), "writable by others");
            set(&layout.config_path(), 0o664);
            check_owner(layout.root()).unwrap();
            set(&layout.config_path(), 0o600);
            set(&layout.state_dir(), 0o777);
            assert_eq!(not_owned(check_owner(layout.root())), "writable by others");
            set(&layout.state_dir(), 0o775);
            check_owner(layout.root()).unwrap();
        }

        #[test]
        fn the_message_is_one_line_with_a_hint_to_pass_the_workspace() {
            if skip_as_root() {
                return;
            }
            let tmp = tempfile::tempdir().unwrap();
            let hostile = tmp.path().join("a\nb\u{1b}[31m");
            fs::create_dir(&hostile).unwrap();
            let layout = workspace(&hostile);
            let err = check_owner_as(layout.root(), effective_uid() + 1).unwrap_err();
            let text = err.to_string();
            assert!(!text.contains('\n') && !text.contains('\u{1b}'), "{text:?}");
            assert!(text.contains("--workspace"), "{text}");
        }
    }

    // T3: resolution.
    fn trust_list(roots: &[&Path]) -> (tempfile::TempDir, TrustList) {
        let tmp = tempfile::tempdir().unwrap();
        let store = TrustStore::at(tmp.path().join("cfg"));
        for root in roots {
            store.add(root).unwrap();
        }
        let list = store.load().0;
        (tmp, list)
    }

    #[test]
    fn discover_trusted_needs_the_root_to_be_listed() {
        let tmp = tempfile::tempdir().unwrap();
        let layout = workspace(tmp.path());
        let nested = tmp.path().join("a/b");
        fs::create_dir_all(&nested).unwrap();

        let (_keep, empty) = trust_list(&[]);
        match WorkspaceLayout::discover_trusted(&nested, &empty).unwrap_err() {
            WorkspaceError::NotTrusted { root, note } => {
                assert_eq!(root, layout.root());
                assert_eq!(note, None);
            }
            other => panic!("expected NotTrusted, got {other}"),
        }
        // Owned but unlisted still passes `discover_owned`.
        assert_eq!(
            WorkspaceLayout::discover_owned(&nested).unwrap().root(),
            layout.root()
        );

        let (_keep, listed) = trust_list(&[layout.root()]);
        let found = WorkspaceLayout::discover_trusted(&nested, &listed).unwrap();
        assert_eq!(found.root(), layout.root());
    }

    #[test]
    fn a_trust_file_problem_is_reported_in_the_error() {
        let tmp = tempfile::tempdir().unwrap();
        workspace(tmp.path());
        let list = TrustList::unreadable("the trust file is damaged");
        let err = WorkspaceLayout::discover_trusted(tmp.path(), &list).unwrap_err();
        assert!(
            err.to_string().ends_with("; the trust file is damaged"),
            "{err}"
        );
    }

    #[test]
    fn an_untrusted_inner_workspace_never_falls_back_to_a_trusted_outer_one() {
        let tmp = tempfile::tempdir().unwrap();
        let outer = workspace(tmp.path());
        let inner_dir = tmp.path().join("inner");
        fs::create_dir(&inner_dir).unwrap();
        let inner = workspace(&inner_dir);
        let (_keep, list) = trust_list(&[outer.root()]);
        fs::create_dir(inner_dir.join("src")).unwrap();
        match WorkspaceLayout::discover_trusted(&inner_dir.join("src"), &list).unwrap_err() {
            WorkspaceError::NotTrusted { root, .. } => assert_eq!(root, inner.root()),
            other => panic!("expected NotTrusted for the inner workspace, got {other}"),
        }
        // The outer one, from where only it is found, is fine.
        let found = WorkspaceLayout::discover_trusted(tmp.path(), &list).unwrap();
        assert_eq!(found.root(), outer.root());
    }

    #[test]
    fn discover_still_reports_not_found_outside_any_workspace() {
        let tmp = tempfile::tempdir().unwrap();
        let (_keep, list) = trust_list(&[]);
        assert!(matches!(
            WorkspaceLayout::discover_trusted(tmp.path(), &list).unwrap_err(),
            WorkspaceError::NotFound { .. }
        ));
    }
}
