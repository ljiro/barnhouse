//! What Git says about the index, kept between processes.
//!
//! `git ls-files -v` (files `git status` may hide) and the list of tracked
//! `.gitattributes` files are functions of the index file alone, so a result
//! stays valid while the index's bytes do. The key is a hash of the whole
//! file (not its mtime, which can repeat within a timestamp granule). Nothing
//! that depends on configuration or on the working tree is kept here: `git
//! var -l` and the attributes files themselves are read on every call.
//!
//! Safety: the cache lives in the workspace, never in the repository; a
//! missing, unreadable or malformed file is a miss; writes go through a
//! temporary file and a rename, so concurrent processes see the old or the
//! new file whole; a result is stored only if the index still hashes to the
//! key after Git answered.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::GitCli;

/// The cache file of one repository root.
#[derive(Debug, Serialize, Deserialize, Default, PartialEq, Eq)]
pub(crate) struct Entry {
    /// Hash of the index file the lists below were read from.
    pub index: String,
    /// `git ls-files -v` paths whose tag is not `H`.
    pub flagged: Option<Vec<String>>,
    /// Tracked `.gitattributes` paths; absent if some path is not UTF-8.
    pub attributes: Option<Vec<String>>,
}

pub(crate) struct Key {
    file: PathBuf,
    index_path: PathBuf,
    hash: String,
}

fn hash_file(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    Some(blake3::hash(&bytes).to_hex().to_string())
}

impl Key {
    /// `None` where the cache is off or the index cannot be vouched for: a
    /// `.git` that is not a directory (worktrees, submodules) or a split
    /// index, whose content is partly in another file.
    pub fn new(git: &GitCli, root: &Path) -> Option<Self> {
        let dir = git.flag_cache.as_ref()?;
        let git_dir = root.join(".git");
        if !git_dir.is_dir() {
            return None;
        }
        let shared = std::fs::read_dir(&git_dir)
            .ok()?
            .any(|e| e.is_ok_and(|e| e.file_name().to_string_lossy().starts_with("sharedindex.")));
        if shared {
            return None;
        }
        let index_path = git_dir.join("index");
        let hash = hash_file(&index_path)?;
        let name = blake3::hash(root.as_os_str().as_encoded_bytes()).to_hex();
        Some(Self {
            file: dir.join(format!("git-flags-{}.json", &name.as_str()[..16])),
            index_path,
            hash,
        })
    }

    /// The stored entry if it was read from this very index.
    pub fn load(&self) -> Option<Entry> {
        let text = std::fs::read(&self.file).ok()?;
        let entry: Entry = serde_json::from_slice(&text).ok()?;
        (entry.index == self.hash).then_some(entry)
    }

    /// Update the entry and write it, unless the index changed meanwhile.
    pub fn store(&self, update: impl FnOnce(&mut Entry)) {
        if hash_file(&self.index_path).as_deref() != Some(self.hash.as_str()) {
            return;
        }
        let mut entry = self.load().unwrap_or_else(|| Entry {
            index: self.hash.clone(),
            ..Entry::default()
        });
        update(&mut entry);
        let Ok(text) = serde_json::to_vec(&entry) else {
            return;
        };
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let tmp = self.file.with_extension(format!(
            "tmp.{}.{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        if let Some(parent) = tmp.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if std::fs::write(&tmp, text).is_err() || std::fs::rename(&tmp, &self.file).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }
}
