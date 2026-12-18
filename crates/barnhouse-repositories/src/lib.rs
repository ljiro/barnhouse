//! Git CLI adapter.
//!
//! Safety properties:
//! - Executes `git` directly with an argument vector; never through a shell.
//! - Read-only commands only (`rev-parse`, `status`, `config --get-regexp`,
//!   `symbolic-ref` reads, `diff`, `log` of a full commit id with signatures,
//!   notes and external diff/textconv disabled).
//! - `GIT_OPTIONAL_LOCKS=0` so `status` never takes the index lock the user's
//!   own Git operations need; `core.fsmonitor=false` so a repository's config
//!   cannot make Barnhouse execute an arbitrary fsmonitor program.
//! - User-supplied revisions are validated (`valid_revision`) and follow
//!   `--end-of-options`; inherited variables that redirect Git to another
//!   repository or program are removed (`REDIRECTING_ENV`).
//! - No terminal prompts (`GIT_TERMINAL_PROMPT=0`), bounded runtime.
//! - No lazy fetches of missing objects in partial clones
//!   (`GIT_NO_LAZY_FETCH=1`).
//! - Remote URLs are credential-redacted before leaving this crate.

mod attributes;
mod flag_cache;
mod gh;
mod porcelain;

use std::collections::HashMap;
use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use barnhouse_domain::ports::{
    AttributeReach, ChangeSet, ChangedPath, FileStatus, GitError, GitInspector, UntrackedCache,
};
use barnhouse_domain::{GitRemote, GitSnapshot};
use barnhouse_shared::redact::redact_url;
use wait_timeout::ChildExt;

pub use gh::{GhCli, parse_review_comments};
pub use porcelain::parse_status_v2;

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

/// How long to wait for a killed Git to be reaped. A process stuck in
/// uninterruptible I/O can ignore a kill; the caller gets its timeout error
/// anyway and the zombie is left to the system.
const REAP_TIMEOUT: Duration = Duration::from_secs(5);

/// Inherited variables that would make Barnhouse's Git calls read another
/// repository, index or object store, inject configuration, or run an
/// external program. Git's own `rev-parse --local-env-vars` list plus the
/// diff/pager/editor hooks. `HOME`, `PATH`, `GIT_CONFIG_GLOBAL`/`NOSYSTEM`,
/// `GIT_CEILING_DIRECTORIES` and `GIT_EXEC_PATH` stay: they are the user's
/// normal setup, and the risky config keys are overridden or disabled per
/// call (`core.fsmonitor=false`, `--no-ext-diff`, `--no-textconv`).
const REDIRECTING_ENV: &[&str] = &[
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
    "GIT_OBJECT_DIRECTORY",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_GRAFT_FILE",
    "GIT_INDEX_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_REPLACE_REF_BASE",
    "GIT_PREFIX",
    "GIT_SHALLOW_FILE",
    "GIT_COMMON_DIR",
    "GIT_NAMESPACE",
    "GIT_EXTERNAL_DIFF",
    "GIT_DIFF_OPTS",
    "GIT_PAGER",
    "GIT_EDITOR",
    "GIT_SEQUENCE_EDITOR",
    "GIT_ASKPASS",
    "GIT_SSH",
    "GIT_SSH_COMMAND",
    "GIT_PROXY_COMMAND",
];

/// Stored statuses by root and by whether they scanned for untracked files
/// (a status without the scan must never answer a look that needs it).
type StatusByRoot = HashMap<(PathBuf, bool), (Instant, Vec<u8>)>;

/// How old a status may be to answer later looks of one query in
/// [`GitInspector::sharing_status`] (the looks of a query are close together;
/// a long refresh between them means Git is asked again).
const SHARED_STATUS_MAX_AGE: Duration = Duration::from_secs(1);

/// [`GitInspector`] backed by the `git` executable.
#[derive(Debug, Clone)]
pub struct GitCli {
    program: PathBuf,
    timeout: Duration,
    /// See [`GitCli::reusing_status`]: outputs not yet reused, by root.
    status_once: Option<Arc<Mutex<StatusByRoot>>>,
    /// With `status_once`: the oldest status that may be reused.
    status_max_age: Option<Duration>,
    /// With `reusing_status`: flag-cache keys (a hash of `.git/index`) already
    /// computed, by root, valid as long as a status would be.
    keys: Option<Arc<Mutex<flag_cache::Keys>>>,
    /// See [`GitInspector::caching_flags`]: where the cache file lives.
    flag_cache: Option<PathBuf>,
    /// Whether `git status` scans the work tree for untracked files; off
    /// only in a copy from [`GitInspector::without_untracked_scan`].
    scan_untracked: bool,
}

impl Default for GitCli {
    fn default() -> Self {
        Self::new()
    }
}

struct Output {
    code: Option<i32>,
    stdout: Vec<u8>,
    stderr: String,
}

impl GitCli {
    pub fn new() -> Self {
        Self {
            program: PathBuf::from("git"),
            timeout: DEFAULT_TIMEOUT,
            status_once: None,
            status_max_age: None,
            keys: None,
            flag_cache: None,
            scan_untracked: true,
        }
    }

    pub fn with_program(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            timeout: DEFAULT_TIMEOUT,
            status_once: None,
            status_max_age: None,
            keys: None,
            flag_cache: None,
            scan_untracked: true,
        }
    }

    /// Let each `git status` of a root answer one further call, shared with
    /// clones. For short-lived processes that look twice at one moment (the
    /// edit hook: refresh, then the check before the query). Never for
    /// long-running ones.
    #[must_use]
    pub fn reusing_status(mut self) -> Self {
        self.status_once = Some(Arc::default());
        self.keys = Some(Arc::default());
        self.status_max_age = None;
        self
    }

    /// Porcelain v2 status of `root`.
    fn status(&self, root: &Path) -> Result<Vec<u8>, GitError> {
        let cache = self.status_once.as_ref();
        let key = (root.to_owned(), self.scan_untracked);
        if let Some(m) = cache {
            let mut shared = m.lock().unwrap_or_else(PoisonError::into_inner);
            match self.status_max_age {
                // One further call, however old (short-lived hook processes).
                None => {
                    if let Some((_, reused)) = shared.remove(&key) {
                        return Ok(reused);
                    }
                }
                // Every call within the window.
                Some(age) => {
                    if let Some((at, reused)) = shared.get(&key)
                        && at.elapsed() <= age
                    {
                        return Ok(reused.clone());
                    }
                }
            }
        }
        let status = self.run_ok(
            Some(root),
            [
                "status",
                "--porcelain=v2",
                "--branch",
                "-z",
                if self.scan_untracked {
                    "--untracked-files=normal"
                } else {
                    "--untracked-files=no"
                },
                "--ignore-submodules=dirty",
            ],
        )?;
        if let Some(m) = cache {
            m.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(key, (Instant::now(), status.clone()));
        }
        Ok(status)
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    fn run<I, S>(&self, cwd: Option<&Path>, args: I) -> Result<Output, GitError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let args: Vec<_> = args.into_iter().map(|a| a.as_ref().to_owned()).collect();
        let display_cmd = format!(
            "git {}",
            args.iter()
                .map(|a| a.to_string_lossy())
                .collect::<Vec<_>>()
                .join(" ")
        );
        let mut cmd = Command::new(&self.program);
        cmd.args(["-c", "core.fsmonitor=false", "-c", "core.quotePath=false"]);
        if let Some(dir) = cwd {
            cmd.arg("-C").arg(dir);
        }
        for var in REDIRECTING_ENV {
            cmd.env_remove(var);
        }
        cmd.args(&args)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_TERMINAL_PROMPT", "0")
            // In a partial clone, an object missing locally would otherwise
            // be fetched from the promisor remote: no network from Barnhouse's
            // reads (see git(1); checked on Git 2.56, older Git ignores it).
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        tracing::debug!(command = %display_cmd, "running git");
        let mut child = cmd.spawn().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                GitError::NotInstalled
            } else {
                GitError::Failed {
                    command: display_cmd.clone(),
                    message: e.to_string(),
                }
            }
        })?;

        // Drain pipes on threads so large outputs cannot deadlock the child.
        let mut out_pipe = child.stdout.take();
        let mut err_pipe = child.stderr.take();
        let out_thread = std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(p) = out_pipe.as_mut() {
                let _ = p.read_to_end(&mut buf);
            }
            buf
        });
        let err_thread = std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(p) = err_pipe.as_mut() {
                let _ = p.read_to_end(&mut buf);
            }
            buf
        });

        let status = match child.wait_timeout(self.timeout) {
            Ok(Some(status)) => status,
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait_timeout(REAP_TIMEOUT);
                return Err(GitError::Timeout {
                    command: display_cmd,
                    millis: u64::try_from(self.timeout.as_millis()).unwrap_or(u64::MAX),
                });
            }
            Err(e) => {
                return Err(GitError::Failed {
                    command: display_cmd,
                    message: e.to_string(),
                });
            }
        };
        let stdout = out_thread.join().unwrap_or_default();
        let stderr = String::from_utf8_lossy(&err_thread.join().unwrap_or_default())
            .trim()
            .to_owned();
        Ok(Output {
            code: status.code(),
            stdout,
            stderr,
        })
    }

    fn run_ok<I, S>(&self, cwd: Option<&Path>, args: I) -> Result<Vec<u8>, GitError>
    where
        I: IntoIterator<Item = S> + Clone,
        S: AsRef<OsStr>,
    {
        let out = self.run(cwd, args.clone())?;
        if out.code == Some(0) {
            Ok(out.stdout)
        } else {
            Err(GitError::Failed {
                command: format!(
                    "git {}",
                    args.into_iter()
                        .map(|a| a.as_ref().to_string_lossy().into_owned())
                        .collect::<Vec<_>>()
                        .join(" ")
                ),
                message: out.stderr,
            })
        }
    }

    fn remotes(&self, root: &Path) -> Result<Vec<GitRemote>, GitError> {
        let out = self.run(
            Some(root),
            ["config", "--local", "--get-regexp", r"^remote\..*\.url$"],
        )?;
        // Exit code 1 means "no matching keys".
        match out.code {
            Some(0) => {}
            Some(1) => return Ok(Vec::new()),
            _ => {
                return Err(GitError::Failed {
                    command: "git config --get-regexp remote urls".into(),
                    message: out.stderr,
                });
            }
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let mut remotes = Vec::new();
        for line in text.lines() {
            let Some((key, url)) = line.split_once(' ') else {
                continue;
            };
            let Some(name) = key
                .strip_prefix("remote.")
                .and_then(|k| k.strip_suffix(".url"))
            else {
                continue;
            };
            remotes.push(GitRemote {
                name: name.to_owned(),
                url: redact_url(url.trim()),
            });
        }
        Ok(remotes)
    }

    fn default_branch(&self, root: &Path) -> Result<Option<String>, GitError> {
        let out = self.run(
            Some(root),
            ["symbolic-ref", "-q", "--short", "refs/remotes/origin/HEAD"],
        )?;
        if out.code != Some(0) {
            return Ok(None);
        }
        let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        Ok(text
            .strip_prefix("origin/")
            .map(str::to_owned)
            .or(Some(text))
            .filter(|s| !s.is_empty()))
    }
}

/// The paths in `git ls-files -v -z` output that are flagged (or not):
/// `<tag> <path>` records, `H` being an ordinary tracked file. Paths that are
/// not UTF-8 are skipped.
fn ls_files_paths(out: &[u8], flagged: bool) -> impl Iterator<Item = &str> {
    out.split(|b| *b == 0)
        .filter_map(|r| r.split_at_checked(2))
        .filter(move |(tag, _)| (tag[0] != b'H') == flagged)
        .filter_map(|(_, p)| std::str::from_utf8(p).ok())
}

fn canonical(path: &Path) -> Result<PathBuf, GitError> {
    std::fs::canonicalize(path).map_err(|e| GitError::Failed {
        command: "canonicalize".into(),
        message: format!("{}: {e}", path.display()),
    })
}

impl GitCli {
    /// Attributes files outside the working tree: the repository's
    /// `info/attributes`, the user's and the system's. `None` where Git reads
    /// attributes from a tree as well (not vouched for).
    fn private_attributes(&self, root: &Path) -> Result<Option<Vec<PathBuf>>, GitError> {
        let line = |out: Vec<u8>| String::from_utf8_lossy(&out).trim().to_owned();
        let info = if root.join(".git").is_dir() {
            root.join(".git/info/attributes")
        } else {
            let out = self.run_ok(Some(root), ["rev-parse", "--git-path", "info/attributes"])?;
            root.join(line(out))
        };
        let mut files = vec![info];
        // Git 2.42 and later name the user's and system files themselves.
        let vars = line(self.run_ok(Some(root), ["var", "-l"])?);
        // Attributes read from a tree (`attr.tree`, `GIT_ATTR_SOURCE`) are
        // not these files: not vouched for.
        let from_tree = vars
            .lines()
            .any(|l| l.to_ascii_lowercase().starts_with("attr.tree="));
        if from_tree || std::env::var_os("GIT_ATTR_SOURCE").is_some() {
            return Ok(None);
        }
        let named: Vec<PathBuf> = vars
            .lines()
            .filter_map(|l| l.split_once('='))
            .filter(|(k, _)| matches!(*k, "GIT_ATTR_SYSTEM" | "GIT_ATTR_GLOBAL"))
            .map(|(_, v)| root.join(v))
            .collect();
        if !named.is_empty() {
            files.extend(named);
            return Ok(Some(files));
        }
        files.push(PathBuf::from("/etc/gitattributes"));
        let configured = vars
            .lines()
            .filter_map(|l| l.split_once('='))
            .rfind(|(k, _)| k.eq_ignore_ascii_case("core.attributesfile"))
            .map(|(_, v)| v.to_owned());
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let user = match configured {
            Some(v) => match (v.strip_prefix("~/"), &home) {
                (Some(rest), Some(home)) => Some(home.join(rest)),
                _ => Some(root.join(v)),
            },
            None => std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .or_else(|| home.map(|h| h.join(".config")))
                .map(|c| c.join("git/attributes")),
        };
        files.extend(user);
        Ok(Some(files))
    }
}

impl GitCli {
    /// The text of every attributes file that can apply to `root`, with its
    /// path; `None` where something cannot be vouched for (a tracked file
    /// missing or unreadable, a path that is not UTF-8): callers then
    /// assume attributes can hide changes anywhere.
    #[allow(clippy::type_complexity)]
    fn attribute_texts(
        &self,
        root: &Path,
        reported: &[String],
    ) -> Result<Option<Vec<(PathBuf, Vec<u8>)>>, GitError> {
        let Some(tracked) = self.tracked_attribute_files(root)? else {
            return Ok(None);
        };
        let mut files = std::collections::BTreeSet::new();
        for path in tracked {
            // Git falls back to the committed file when it is missing here.
            if !root.join(&path).is_file() {
                return Ok(None);
            }
            files.insert(root.join(path));
        }
        let new = reported
            .iter()
            .filter(|p| *p == ".gitattributes" || p.ends_with("/.gitattributes"));
        files.extend(new.map(|p| root.join(p)));
        files.insert(root.join(".gitattributes"));
        let Some(private) = self.private_attributes(root)? else {
            return Ok(None);
        };
        files.extend(private);
        let mut texts = Vec::new();
        for file in files {
            match std::fs::read(&file) {
                Ok(text) => texts.push((file, text)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => return Ok(None),
            }
        }
        Ok(Some(texts))
    }
}

impl GitCli {
    /// Tracked `.gitattributes` files, repository-relative; `None` if a path
    /// is not UTF-8 (callers then assume attributes can hide changes).
    fn tracked_attribute_files(&self, root: &Path) -> Result<Option<Vec<String>>, GitError> {
        let key = flag_cache::Key::new(self, root);
        if let Some(cached) = key.as_ref().and_then(flag_cache::Key::load)
            && let Some(files) = cached.attributes
        {
            return Ok(Some(files));
        }
        let tracked = self.run_ok(
            Some(root),
            ["ls-files", "-z", "--", ":(glob)**/.gitattributes"],
        )?;
        let mut files = Vec::new();
        for path in tracked.split(|b| *b == 0).filter(|p| !p.is_empty()) {
            let Ok(path) = std::str::from_utf8(path) else {
                return Ok(None);
            };
            files.push(path.to_owned());
        }
        if let Some(key) = key {
            key.store(|e| e.attributes = Some(files.clone()));
        }
        Ok(Some(files))
    }
}

/// Whether a Git index file has an `UNTR` extension (an extension is its
/// four-byte signature, a big-endian four-byte size and the data; they sit
/// between the entries and the 20-byte checksum). A signature counts only
/// if its size fits before the checksum: a path that happens to contain
/// `UNTR` almost never does. The file is not parsed further.
fn index_has_untracked_cache(bytes: &[u8]) -> bool {
    let Some(end) = bytes.len().checked_sub(20) else {
        return false;
    };
    bytes[..end].windows(8).enumerate().any(|(i, w)| {
        &w[..4] == b"UNTR"
            && <[u8; 4]>::try_from(&w[4..8])
                .map(u32::from_be_bytes)
                .is_ok_and(|n| i + 8 + n as usize <= end)
    })
}

impl GitInspector for GitCli {
    fn sharing_status(&self) -> Self {
        // A process that already reuses statuses (the edit hook) keeps its own rule.
        if self.status_once.is_some() {
            return self.clone();
        }
        Self {
            status_max_age: Some(SHARED_STATUS_MAX_AGE),
            ..self.clone().reusing_status()
        }
    }

    fn without_untracked_scan(&self) -> Self {
        Self {
            scan_untracked: false,
            ..self.clone()
        }
    }

    fn version(&self) -> Result<String, GitError> {
        let out = self.run_ok(None, ["--version"])?;
        Ok(String::from_utf8_lossy(&out).trim().to_owned())
    }

    fn discover_root(&self, path: &Path) -> Result<PathBuf, GitError> {
        let out = self.run(
            Some(path),
            ["rev-parse", "--is-bare-repository", "--show-toplevel"],
        )?;
        let text = String::from_utf8_lossy(&out.stdout);
        let mut lines = text.lines();
        let bare = lines.next().map(str::trim);
        if bare == Some("true") {
            return Err(GitError::Bare {
                path: path.to_owned(),
            });
        }
        if out.code != Some(0) {
            if out.stderr.contains("not a git repository")
                || out.stderr.contains("must be run in a work tree")
            {
                return Err(GitError::NotARepository {
                    path: path.to_owned(),
                });
            }
            return Err(GitError::Failed {
                command: "git rev-parse --show-toplevel".into(),
                message: out.stderr,
            });
        }
        let top = lines
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| GitError::NotARepository {
                path: path.to_owned(),
            })?;
        canonical(Path::new(top))
    }

    fn working_state(
        &self,
        root: &Path,
    ) -> Result<barnhouse_domain::ports::WorkingState, GitError> {
        let root = canonical(root)?;
        let status = self.status(&root)?;
        let parsed = parse_status_v2(&status)?;
        Ok(barnhouse_domain::ports::WorkingState {
            head_commit: parsed.head_commit,
            changes: parsed.changes,
            paths: parsed.paths,
        })
    }

    fn caching_flags(&self, dir: PathBuf) -> Self {
        Self {
            flag_cache: Some(dir),
            ..self.clone()
        }
    }

    fn tracked_paths(&self, root: &Path, flagged: bool) -> Result<Vec<String>, GitError> {
        let root = canonical(root)?;
        // Only the (normally empty) list of flagged files is worth keeping.
        let key = flagged.then(|| flag_cache::Key::new(self, &root)).flatten();
        if let Some(cached) = key.as_ref().and_then(flag_cache::Key::load)
            && let Some(paths) = cached.flagged
        {
            return Ok(paths);
        }
        let out = self.run_ok(Some(&root), ["ls-files", "-v", "-z", "--", "."])?;
        let paths: Vec<String> = ls_files_paths(&out, flagged).map(str::to_owned).collect();
        if let Some(key) = key {
            key.store(|e| e.flagged = Some(paths.clone()));
        }
        Ok(paths)
    }

    fn untracked_cache(&self, root: &Path) -> Result<UntrackedCache, GitError> {
        let root = canonical(root)?;
        // `git config --get` exits 1 when the key is unset.
        let out = self.run(Some(&root), ["config", "--get", "core.untrackedCache"]);
        let configured = match out {
            Ok(o) if o.code == Some(0) => Some(
                String::from_utf8_lossy(&o.stdout)
                    .trim()
                    .to_ascii_lowercase(),
            ),
            _ => None,
        };
        match configured.as_deref() {
            Some("true" | "keep" | "yes" | "on" | "1") => return Ok(UntrackedCache::On),
            Some("false" | "no" | "off" | "0") => return Ok(UntrackedCache::Off),
            _ => {}
        }
        // Unset: `git update-index --untracked-cache` leaves the cache in the
        // index as an `UNTR` extension, and Git keeps using it.
        let git_dir = self.run_ok(Some(&root), ["rev-parse", "--absolute-git-dir"])?;
        let git_dir = PathBuf::from(String::from_utf8_lossy(&git_dir).trim());
        Ok(match std::fs::read(git_dir.join("index")) {
            Ok(bytes) if index_has_untracked_cache(&bytes) => UntrackedCache::On,
            Ok(_) => UntrackedCache::Off,
            Err(_) => UntrackedCache::Unknown,
        })
    }

    fn for_each_tracked_path(
        &self,
        root: &Path,
        flagged: bool,
        each: &mut dyn FnMut(&str),
    ) -> Result<(), GitError> {
        if flagged {
            // The flagged list is tiny and cached; keep one code path.
            for path in self.tracked_paths(root, flagged)? {
                each(&path);
            }
            return Ok(());
        }
        let root = canonical(root)?;
        let out = self.run_ok(Some(&root), ["ls-files", "-v", "-z", "--", "."])?;
        ls_files_paths(&out, flagged).for_each(each);
        Ok(())
    }

    fn can_hide_changes(&self, root: &Path, reported: &[String]) -> Result<bool, GitError> {
        let root = canonical(root)?;
        Ok(match self.attribute_texts(&root, reported)? {
            Some(texts) => texts.iter().any(|(_, t)| attributes::hides_content(t)),
            None => true,
        })
    }

    fn attribute_reach(
        &self,
        root: &Path,
        reported: &[String],
    ) -> Result<AttributeReach, GitError> {
        let root = canonical(root)?;
        let Some(texts) = self.attribute_texts(&root, reported)? else {
            return Ok(AttributeReach::Everything);
        };
        if !texts.iter().any(|(_, t)| attributes::hides_content(t)) {
            return Ok(AttributeReach::Nothing);
        }
        // Some line assigns a conversion: ask Git which files it reaches.
        // The answer is a function of the index and of these files' bytes.
        let digest = {
            let mut h = blake3::Hasher::new();
            for (path, text) in &texts {
                h.update(path.as_os_str().as_encoded_bytes());
                h.update(&[0]);
                h.update(&(text.len() as u64).to_le_bytes());
                h.update(text);
            }
            h.finalize().to_hex().to_string()
        };
        let key = flag_cache::Key::new(self, &root);
        if let Some(cached) = key.as_ref().and_then(flag_cache::Key::load)
            && let Some(hit) = cached.reach
            && hit.attributes == digest
        {
            return Ok(AttributeReach::Files(hit.paths));
        }
        // Everything with a conversion attribute set, set to a value or
        // unset (a superset: `-filter` cannot convert and is still listed).
        // Macros, nested files and private files are Git's to evaluate. A Git
        // without attribute pathspecs fails here, and then everything is
        // checked.
        let out = self.run_ok(
            Some(&root),
            [
                "ls-files",
                "-z",
                "--",
                ".",
                ":(exclude,attr:!filter !ident !working-tree-encoding)",
            ],
        )?;
        let mut paths = Vec::new();
        for path in out.split(|b| *b == 0).filter(|p| !p.is_empty()) {
            let Ok(path) = std::str::from_utf8(path) else {
                return Ok(AttributeReach::Everything);
            };
            paths.push(path.to_owned());
        }
        // Stored only if no attributes file changed while Git ran.
        let unchanged = texts
            .iter()
            .all(|(file, text)| std::fs::read(file).is_ok_and(|now| now == *text));
        if let (Some(key), true) = (key, unchanged) {
            key.store(|e| {
                e.reach = Some(flag_cache::Reach {
                    attributes: digest,
                    paths: paths.clone(),
                });
            });
        }
        Ok(AttributeReach::Files(paths))
    }

    fn untracked_paths(&self, root: &Path, limit: usize) -> Result<Vec<String>, GitError> {
        let root = canonical(root)?;
        let out = self.run_ok(
            Some(&root),
            [
                "ls-files",
                "--others",
                "--exclude-standard",
                "-z",
                "--",
                ".",
            ],
        )?;
        Ok(out
            .split(|b| *b == 0)
            .filter(|p| !p.is_empty())
            .filter_map(|p| std::str::from_utf8(p).ok())
            .take(limit.saturating_add(1))
            .map(str::to_owned)
            .collect())
    }

    fn changed_since(&self, root: &Path, base: Option<&str>) -> Result<ChangeSet, GitError> {
        let root = canonical(root)?;
        let commit = |out: Vec<u8>| -> Result<String, GitError> {
            let s = String::from_utf8_lossy(&out).trim().to_owned();
            if s.len() >= 7 && s.chars().all(|c| c.is_ascii_hexdigit()) {
                Ok(s)
            } else {
                Err(GitError::InvalidOutput(format!(
                    "expected a commit id, got `{s}`"
                )))
            }
        };
        let compared_to = match base {
            Some(b) => {
                if !valid_revision(b) {
                    return Err(GitError::Failed {
                        command: "rev-parse".into(),
                        message: format!("`{b}` is not a valid revision name"),
                    });
                }
                let spec = format!("{b}^{{commit}}");
                let base_commit = commit(self.run_ok(
                    Some(&root),
                    [
                        "rev-parse",
                        "--verify",
                        "--quiet",
                        "--end-of-options",
                        spec.as_str(),
                    ],
                )?)?;
                // The fork point, as a pull request compares; unrelated
                // histories fall back to the base itself.
                match self.run_ok(Some(&root), ["merge-base", "HEAD", base_commit.as_str()]) {
                    Ok(out) => commit(out)?,
                    Err(_) => base_commit,
                }
            }
            None => commit(self.run_ok(
                Some(&root),
                ["rev-parse", "--verify", "--quiet", "HEAD^{commit}"],
            )?)?,
        };
        let out = self.run_ok(
            Some(&root),
            [
                "diff",
                "--name-status",
                "-z",
                "--no-renames",
                "--no-ext-diff",
                "--no-textconv",
                "--ignore-submodules",
                compared_to.as_str(),
                "--",
            ],
        )?;
        let mut files = Vec::new();
        let mut fields = out
            .split(|b| *b == 0)
            .filter(|f| !f.is_empty())
            .filter_map(|f| std::str::from_utf8(f).ok());
        while let (Some(status), Some(path)) = (fields.next(), fields.next()) {
            let status = match status.chars().next() {
                Some('A') => FileStatus::Added,
                Some('D') => FileStatus::Deleted,
                _ => FileStatus::Modified,
            };
            files.push(ChangedPath {
                path: path.to_owned(),
                status,
            });
        }
        for path in self.untracked_paths(&root, 10_000)? {
            files.push(ChangedPath {
                path,
                status: FileStatus::Added,
            });
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
        files.dedup_by(|a, b| a.path == b.path);
        Ok(ChangeSet {
            compared_to: Some(compared_to),
            files,
        })
    }

    fn inspect(&self, root: &Path) -> Result<GitSnapshot, GitError> {
        let root = canonical(root)?;
        let mut snapshot = self.inspect_status(&root)?;
        snapshot.default_branch = self.default_branch(&root)?;
        snapshot.remotes = self.remotes(&root)?;
        Ok(snapshot)
    }

    fn inspect_basic(&self, root: &Path) -> Result<GitSnapshot, GitError> {
        self.inspect_status(&canonical(root)?)
    }
}

impl GitCli {
    /// The part of an inspection that one `git status` answers.
    fn inspect_status(&self, root: &Path) -> Result<GitSnapshot, GitError> {
        let status = self.status(root)?;
        let parsed = parse_status_v2(&status)?;
        Ok(GitSnapshot {
            head_commit: parsed.head_commit,
            branch: parsed.branch,
            detached: parsed.detached,
            upstream: parsed.upstream,
            ahead: parsed.ahead,
            behind: parsed.behind,
            default_branch: None,
            remotes: Vec::new(),
            changes: parsed.changes,
            root: root.to_owned(),
        })
    }
}

#[cfg(test)]
mod tests;

/// A branch, tag or commit name safe to pass to Git: no option-like or
/// range syntax, no whitespace or control characters.
pub fn valid_revision(rev: &str) -> bool {
    !rev.is_empty()
        && rev.len() <= 256
        && !rev.starts_with('-')
        && !rev.contains("..")
        && !rev.contains([':', '?', '*', '[', '\\'])
        && !rev.chars().any(|c| c.is_whitespace() || c.is_control())
}
