//! The per-user record of workspaces this user trusts (ADR 0075).
//!
//! A workspace found by walking up from a directory (nothing pinned with
//! `--workspace`) is used only if its canonical root is listed here. The file
//! lives outside every workspace: a workspace's own `.barnhouse/` is the thing
//! being judged, so nothing in it may grant trust.
//!
//! * **Reading** never creates anything. The file is checked through the open
//!   handle (regular file, at most 1 MiB; on Unix owned by the effective uid and
//!   not writable by group or others) and so is its directory. Any failure gives
//!   an empty list and a problem string: fail closed.
//! * **Writing** takes an exclusive lock in the same directory, re-reads under
//!   it, and replaces the file atomically. A file with a problem (a newer
//!   version, bad permissions) is never overwritten.

use std::fs::{self, OpenOptions};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use barnhouse_shared::Timestamp;
use barnhouse_shared::text::untrusted_line;
use serde::{Deserialize, Serialize};

use crate::{WorkspaceError, lock_file, write_atomic};

/// File name inside the trust directory.
pub const TRUST_FILE: &str = "trusted-workspaces.toml";
/// Lock file next to it.
pub const TRUST_LOCK: &str = "trusted-workspaces.lock";
/// The format this build reads and writes.
pub const FORMAT_VERSION: u32 = 1;

/// More than any real list: a larger file is a problem, not read.
const MAX_BYTES: u64 = 1024 * 1024;
/// How long a writer waits for another Barnhouse process.
const LOCK_WAIT: Duration = Duration::from_secs(10);

const HEADER: &str = "# Workspaces this user trusts. Without --workspace, Barnhouse uses a workspace's\n\
# .barnhouse/config.toml only if its root is listed here.\n\
# Change it with `barnhouse workspace trust` and `barnhouse workspace untrust`.\n";

/// One trusted workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrustEntry {
    /// The canonical root (`WorkspaceLayout::root_str`), compared byte for byte.
    pub root: String,
    /// RFC 3339, informational.
    pub trusted_at: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TrustFileText {
    version: u32,
    #[serde(default)]
    workspaces: Vec<TrustEntry>,
}

/// The workspaces a user trusts, as read by [`TrustStore::load`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrustList {
    entries: Vec<TrustEntry>,
    problem: Option<String>,
}

impl TrustList {
    /// A list that trusts nothing, with the reason the real one was not used.
    pub fn unreadable(problem: impl Into<String>) -> Self {
        Self {
            entries: Vec::new(),
            problem: Some(problem.into()),
        }
    }

    /// Whether `root` (a canonical root) is listed.
    pub fn contains(&self, root: &Path) -> bool {
        root.to_str()
            .is_some_and(|r| self.entries.iter().any(|e| e.root == r))
    }

    /// The entries, sorted by root.
    pub fn entries(&self) -> &[TrustEntry] {
        &self.entries
    }

    /// Why the trust file was not used (already one line and capped).
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }
}

/// An untrusted text on one line, invisible characters written out, at most
/// 300 characters.
fn flat(text: &str) -> String {
    untrusted_line(text)
}

/// The trust record in one directory.
#[derive(Debug, Clone)]
pub struct TrustStore {
    dir: PathBuf,
}

impl TrustStore {
    /// The record kept in `dir` (not created until something is written).
    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn file_path(&self) -> PathBuf {
        self.dir.join(TRUST_FILE)
    }

    pub fn lock_path(&self) -> PathBuf {
        self.dir.join(TRUST_LOCK)
    }

    /// The list, and the problem (also in `list.problem()`) when the file
    /// could not be used. A missing file is an empty list with no problem.
    pub fn load(&self) -> (TrustList, Option<String>) {
        match self.read() {
            Ok(Some(list)) => (list, None),
            Ok(None) => (TrustList::default(), None),
            Err(problem) => (TrustList::unreadable(problem.clone()), Some(problem)),
        }
    }

    /// Whether the file is there at all (a symbolic link counts).
    pub fn exists(&self) -> bool {
        fs::symlink_metadata(self.file_path()).is_ok()
    }

    /// `Ok(None)`: no directory or no file.
    fn read(&self) -> Result<Option<TrustList>, String> {
        let dir_meta = match fs::metadata(&self.dir) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => {
                return Err(flat(&format!(
                    "cannot read {}: {e}",
                    self.dir.to_string_lossy()
                )));
            }
        };
        if !dir_meta.is_dir() {
            return Err(flat(&format!(
                "{} is not a directory",
                self.dir.to_string_lossy()
            )));
        }
        #[cfg(unix)]
        check_private(&dir_meta, &self.dir, "directory")?;

        let path = self.file_path();
        let shown = flat(&path.to_string_lossy());
        let mut options = OpenOptions::new();
        options.read(true);
        // A FIFO at the path must not block the open; the handle is checked
        // below and a non-regular file is a problem.
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32);
        }
        let file = match options.open(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(flat(&format!("cannot open {shown}: {e}"))),
        };
        let meta = file
            .metadata()
            .map_err(|e| flat(&format!("cannot read {shown}: {e}")))?;
        if !meta.is_file() {
            return Err(format!("{shown} is not a regular file"));
        }
        if meta.len() > MAX_BYTES {
            return Err(format!("{shown} is larger than 1 MiB"));
        }
        #[cfg(unix)]
        check_private(&meta, &path, "file")?;

        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| flat(&format!("cannot read {shown}: {e}")))?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(format!("{shown} is larger than 1 MiB"));
        }
        // What an interrupted first write leaves behind: trusts nothing.
        if bytes.is_empty() {
            return Ok(Some(TrustList::default()));
        }
        let text = String::from_utf8(bytes).map_err(|_| format!("{shown} is not valid UTF-8"))?;
        parse(&text, &shown).map(Some)
    }

    /// Trust `root` (a canonical root). `Ok(false)` when it was already listed
    /// (nothing is written).
    pub fn add(&self, root: &Path) -> Result<bool, WorkspaceError> {
        let root = root
            .to_str()
            .ok_or_else(|| WorkspaceError::NonUtf8 {
                path: root.to_owned(),
            })?
            .to_owned();
        self.modify(|entries| {
            if entries.iter().any(|e| e.root == root) {
                return false;
            }
            entries.push(TrustEntry {
                root: root.clone(),
                trusted_at: Timestamp::now().to_rfc3339(),
            });
            true
        })
    }

    /// Stop trusting `root`. `Ok(false)` when it was not listed (nothing is
    /// written, and nothing is created when there is no file).
    pub fn remove(&self, root: &Path) -> Result<bool, WorkspaceError> {
        let Some(root) = root.to_str() else {
            return Ok(false);
        };
        if !self.exists() {
            return Ok(false);
        }
        self.modify(|entries| {
            let before = entries.len();
            entries.retain(|e| e.root != root);
            entries.len() != before
        })
    }

    /// Change the list under the lock; `change` returns whether it changed
    /// anything. A file with a problem is never written over.
    fn modify(
        &self,
        change: impl FnOnce(&mut Vec<TrustEntry>) -> bool,
    ) -> Result<bool, WorkspaceError> {
        let file = self.file_path();
        let mut dir = fs::DirBuilder::new();
        dir.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            dir.mode(0o700);
        }
        dir.create(&self.dir)
            .map_err(|e| WorkspaceError::io(&self.dir, e))?;
        // Before the lock file is created in it: a directory others can write
        // to is refused without leaving anything behind.
        #[cfg(unix)]
        {
            let problem = fs::metadata(&self.dir)
                .map_err(|e| WorkspaceError::io(&self.dir, e))
                .and_then(|meta| {
                    check_private(&meta, &self.dir, "directory").map_err(|problem| {
                        WorkspaceError::io(
                            &file,
                            std::io::Error::new(std::io::ErrorKind::InvalidData, problem),
                        )
                    })
                });
            problem?;
        }

        let lock_path = self.lock_path();
        let _lock =
            lock_file(&lock_path, LOCK_WAIT)?.ok_or(WorkspaceError::Locked { path: lock_path })?;

        let current = self.read().map_err(|problem| {
            WorkspaceError::io(
                &file,
                std::io::Error::new(std::io::ErrorKind::InvalidData, problem),
            )
        })?;
        let existed = current.is_some();
        let mut entries = current.map(|l| l.entries).unwrap_or_default();
        if !change(&mut entries) {
            return Ok(false);
        }
        entries.sort_by(|a, b| a.root.cmp(&b.root));
        entries.dedup_by(|a, b| a.root == b.root);

        let body = toml::to_string(&TrustFileText {
            version: FORMAT_VERSION,
            workspaces: entries,
        })
        .map_err(|e| {
            WorkspaceError::io(
                &file,
                std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()),
            )
        })?;
        // `write_atomic` copies the mode of the file it replaces: start from a
        // private empty file so a umask of 002 cannot make the new one group
        // writable (the reader would refuse Barnhouse's own file).
        #[cfg(unix)]
        if !existed {
            use std::os::unix::fs::OpenOptionsExt;
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&file)
            {
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(WorkspaceError::io(&file, e)),
            }
        }
        #[cfg(not(unix))]
        let _ = existed;
        write_atomic(&file, format!("{HEADER}{body}").as_bytes())
            .map_err(|e| WorkspaceError::io(&file, e))?;
        Ok(true)
    }
}

fn parse(text: &str, shown: &str) -> Result<TrustList, String> {
    let table: toml::Table = text
        .parse()
        .map_err(|e: toml::de::Error| flat(&format!("{shown}: {}", e.message())))?;
    match table.get("version") {
        None => return Err(format!("{shown} has no `version`")),
        Some(toml::Value::Integer(v)) if *v == i64::from(FORMAT_VERSION) => {}
        Some(toml::Value::Integer(v)) if *v > i64::from(FORMAT_VERSION) => {
            return Err(format!(
                "{shown} is version {v}, written by a newer Barnhouse (this one reads version {FORMAT_VERSION})"
            ));
        }
        Some(_) => return Err(format!("{shown} has an unsupported `version`")),
    }
    let file: TrustFileText =
        toml::from_str(text).map_err(|e| flat(&format!("{shown}: {}", e.message())))?;
    let mut entries = file.workspaces;
    entries.sort_by(|a, b| a.root.cmp(&b.root));
    entries.dedup_by(|a, b| a.root == b.root);
    Ok(TrustList {
        entries,
        problem: None,
    })
}

/// Owned by the effective uid and not writable by group or others.
#[cfg(unix)]
fn check_private(meta: &fs::Metadata, path: &Path, what: &str) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let euid = crate::effective_uid();
    let shown = flat(&path.to_string_lossy());
    if meta.uid() != euid {
        return Err(format!(
            "the {what} {shown} is owned by uid {}, not by you (uid {euid})",
            meta.uid()
        ));
    }
    if meta.mode() & 0o022 != 0 {
        return Err(format!(
            "the {what} {shown} is writable by group or others (mode {:o}); run `chmod go-w` on it",
            meta.mode() & 0o777
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, TrustStore) {
        let tmp = tempfile::tempdir().unwrap();
        let store = TrustStore::at(tmp.path().join("cfg"));
        (tmp, store)
    }

    fn root(name: &str) -> PathBuf {
        PathBuf::from(format!("/work/{name}"))
    }

    fn roots(list: &TrustList) -> Vec<&str> {
        list.entries().iter().map(|e| e.root.as_str()).collect()
    }

    #[test]
    fn a_missing_file_is_an_empty_list_with_no_problem() {
        let (_tmp, store) = store();
        let (list, problem) = store.load();
        assert!(list.entries().is_empty());
        assert_eq!(problem, None);
        assert_eq!(list.problem(), None);
        // Reading creates nothing.
        assert!(!store.dir().exists());
        // Removing from nothing creates nothing either.
        assert!(!store.remove(&root("a")).unwrap());
        assert!(!store.dir().exists());
    }

    #[test]
    fn add_and_remove_round_trip_sorted_without_duplicates() {
        let (_tmp, store) = store();
        assert!(store.add(&root("b")).unwrap());
        assert!(store.add(&root("a")).unwrap());
        assert!(store.add(&root("c")).unwrap());
        assert!(!store.add(&root("a")).unwrap(), "no duplicate");
        let (list, problem) = store.load();
        assert_eq!(problem, None);
        assert_eq!(roots(&list), ["/work/a", "/work/b", "/work/c"]);
        assert!(list.contains(&root("b")));
        assert!(!list.contains(&root("d")));
        assert!(list.entries().iter().all(|e| e.trusted_at.ends_with('Z')));

        assert!(store.remove(&root("b")).unwrap());
        assert!(!store.remove(&root("b")).unwrap(), "removing twice");
        assert_eq!(roots(&store.load().0), ["/work/a", "/work/c"]);

        let text = fs::read_to_string(store.file_path()).unwrap();
        assert!(text.starts_with("# Workspaces this user trusts."), "{text}");
        assert!(text.contains("version = 1"), "{text}");
        let leftovers = fs::read_dir(store.dir())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
            .count();
        assert_eq!(leftovers, 0);
    }

    #[test]
    fn an_unsorted_file_is_read_sorted() {
        let (_tmp, store) = store();
        store.add(&root("a")).unwrap();
        let text = "version = 1\n\n[[workspaces]]\nroot = \"/z\"\ntrusted_at = \"t\"\n\n[[workspaces]]\nroot = \"/m\"\ntrusted_at = \"t\"\n\n[[workspaces]]\nroot = \"/m\"\ntrusted_at = \"t\"\n";
        fs::write(store.file_path(), text).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(store.file_path(), fs::Permissions::from_mode(0o600)).unwrap();
        }
        assert_eq!(roots(&store.load().0), ["/m", "/z"]);
    }

    #[test]
    fn a_newer_version_is_a_problem_and_is_never_overwritten() {
        let (_tmp, store) = store();
        store.add(&root("a")).unwrap();
        let newer = "version = 2\nfuture = true\n";
        fs::write(store.file_path(), newer).unwrap();
        let (list, problem) = store.load();
        let problem = problem.expect("a problem");
        assert!(problem.contains("newer Barnhouse"), "{problem}");
        assert!(list.entries().is_empty());
        assert_eq!(list.problem(), Some(problem.as_str()));
        assert!(store.add(&root("b")).is_err());
        assert!(store.remove(&root("a")).is_err());
        assert_eq!(fs::read_to_string(store.file_path()).unwrap(), newer);
    }

    #[test]
    fn a_missing_version_an_unknown_field_and_bad_toml_are_problems() {
        let (_tmp, store) = store();
        store.add(&root("a")).unwrap();
        for text in [
            "[[workspaces]]\nroot = \"/a\"\ntrusted_at = \"t\"\n",
            "version = 1\nextra = 1\n",
            "version = 1\n[[workspaces]]\nroot = \"/a\"\ntrusted_at = \"t\"\nextra = 1\n",
            "version = 1\n[[workspaces]]\nroot = \"/a\"\n",
            "version = \"one\"\n",
            "version = 0\n",
            "version = [[[\n",
        ] {
            fs::write(store.file_path(), text).unwrap();
            let (list, problem) = store.load();
            assert!(problem.is_some(), "{text:?}");
            assert!(list.entries().is_empty(), "{text:?}");
            assert!(!problem.unwrap().contains('\n'), "{text:?}");
        }
    }

    #[test]
    fn an_empty_file_trusts_nothing_and_is_not_a_problem() {
        let (_tmp, store) = store();
        store.add(&root("a")).unwrap();
        fs::write(store.file_path(), "").unwrap();
        let (list, problem) = store.load();
        assert!(list.entries().is_empty());
        assert_eq!(problem, None);
        assert!(store.add(&root("b")).unwrap());
        assert_eq!(roots(&store.load().0), ["/work/b"]);
    }

    #[test]
    fn a_file_over_one_mebibyte_is_a_problem() {
        let (_tmp, store) = store();
        store.add(&root("a")).unwrap();
        let big = format!("version = 1\n# {}\n", "x".repeat(1024 * 1024));
        fs::write(store.file_path(), big).unwrap();
        let problem = store.load().1.expect("a problem");
        assert!(problem.contains("larger than 1 MiB"), "{problem}");
    }

    #[test]
    fn a_path_with_control_characters_round_trips() {
        let (_tmp, store) = store();
        let odd = PathBuf::from("/w/\u{1b}[31m\nx\"y\\z");
        assert!(store.add(&odd).unwrap());
        let (list, problem) = store.load();
        assert_eq!(problem, None);
        assert!(list.contains(&odd));
        let text = fs::read_to_string(store.file_path()).unwrap();
        assert!(!text.contains('\u{1b}'), "escaped in the file: {text:?}");
    }

    /// A problem naming a hostile path stays on one line. Unix only: Windows
    /// refuses control characters in directory names, so the directory cannot
    /// be created there.
    #[cfg(unix)]
    #[test]
    fn a_problem_naming_a_path_with_control_characters_is_one_line() {
        let (_tmp, store) = store();
        let hostile = TrustStore::at(store.dir().join("a\nb\u{1b}[0m"));
        fs::create_dir_all(hostile.dir()).unwrap();
        fs::write(hostile.file_path(), "version = [[[\n").unwrap();
        let problem = hostile.load().1.expect("a problem");
        assert!(
            !problem.contains('\n') && !problem.contains('\u{1b}'),
            "{problem:?}"
        );
        assert!(problem.chars().count() <= 300);
    }

    #[cfg(unix)]
    mod unix {
        use std::os::unix::fs::PermissionsExt;

        use super::*;

        fn mode(path: &Path) -> u32 {
            fs::metadata(path).unwrap().permissions().mode() & 0o777
        }

        #[test]
        fn a_group_or_world_writable_file_is_a_problem() {
            let (_tmp, store) = store();
            store.add(&root("a")).unwrap();
            for bad in [0o666, 0o620, 0o602] {
                fs::set_permissions(store.file_path(), fs::Permissions::from_mode(bad)).unwrap();
                let (list, problem) = store.load();
                let problem = problem.unwrap_or_else(|| panic!("mode {bad:o} was accepted"));
                assert!(problem.contains("writable by group or others"), "{problem}");
                assert!(list.entries().is_empty());
                assert!(store.add(&root("b")).is_err(), "no write over a bad file");
            }
            fs::set_permissions(store.file_path(), fs::Permissions::from_mode(0o644)).unwrap();
            assert_eq!(store.load().1, None, "readable by others is fine");
        }

        #[test]
        fn a_writable_directory_is_a_problem() {
            let (_tmp, store) = store();
            store.add(&root("a")).unwrap();
            fs::set_permissions(store.dir(), fs::Permissions::from_mode(0o777)).unwrap();
            let (list, problem) = store.load();
            let problem = problem.expect("a problem");
            assert!(problem.contains("directory"), "{problem}");
            assert!(problem.ends_with("run `chmod go-w` on it"), "{problem}");
            assert!(list.entries().is_empty());
            assert!(store.add(&root("b")).is_err());
            fs::set_permissions(store.dir(), fs::Permissions::from_mode(0o700)).unwrap();
            assert_eq!(roots(&store.load().0), ["/work/a"]);
        }

        #[test]
        fn a_fresh_writable_directory_is_refused_before_the_lock_file_is_made() {
            let (_tmp, store) = store();
            fs::create_dir(store.dir()).unwrap();
            fs::set_permissions(store.dir(), fs::Permissions::from_mode(0o777)).unwrap();
            let err = store.add(&root("a")).unwrap_err().to_string();
            assert!(err.contains("writable by group or others"), "{err}");
            assert!(
                !store.lock_path().exists(),
                "the lock file was created in a directory others can write to"
            );
            assert!(!store.file_path().exists());
            assert!(
                store.remove(&root("a")).is_ok(),
                "nothing to remove, nothing created"
            );
            assert!(!store.lock_path().exists());
        }

        #[test]
        fn files_and_directory_are_created_private_even_under_umask_002() {
            let (_tmp, store) = store();
            let previous = rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o002));
            let added = store.add(&root("a"));
            rustix::process::umask(previous);
            assert!(added.unwrap());
            assert_eq!(mode(store.dir()), 0o700);
            assert_eq!(mode(&store.file_path()), 0o600);
            assert_eq!(store.load().1, None, "Barnhouse reads its own file");
            // And a replacement keeps it.
            store.add(&root("b")).unwrap();
            assert_eq!(mode(&store.file_path()), 0o600);
        }

        #[test]
        fn a_fifo_at_the_file_path_is_a_problem_and_does_not_block() {
            let (_tmp, store) = store();
            store.add(&root("a")).unwrap();
            fs::remove_file(store.file_path()).unwrap();
            let made = std::process::Command::new("mkfifo")
                .arg(store.file_path())
                .status()
                .unwrap();
            assert!(made.success());
            let (tx, rx) = std::sync::mpsc::channel();
            let reader = store.clone();
            std::thread::spawn(move || {
                let _ = tx.send(reader.load());
            });
            let (list, problem) = rx
                .recv_timeout(Duration::from_secs(5))
                .expect("load blocked on a FIFO");
            let problem = problem.expect("a problem");
            assert!(problem.contains("not a regular file"), "{problem}");
            assert!(list.entries().is_empty());
        }

        #[test]
        fn a_symlinked_directory_is_followed_but_checked() {
            let (tmp, store) = store();
            store.add(&root("a")).unwrap();
            let link = tmp.path().join("linked");
            std::os::unix::fs::symlink(store.dir(), &link).unwrap();
            let through = TrustStore::at(&link);
            assert_eq!(roots(&through.load().0), ["/work/a"]);
        }
    }

    #[test]
    fn concurrent_writers_all_land() {
        let (_tmp, store) = store();
        let handles: Vec<_> = (0..8)
            .map(|i| {
                let store = store.clone();
                std::thread::spawn(move || store.add(&root(&format!("w{i}"))).unwrap())
            })
            .collect();
        for h in handles {
            assert!(h.join().unwrap());
        }
        assert_eq!(store.load().0.entries().len(), 8);
        assert_eq!(store.load().1, None);
    }
}
