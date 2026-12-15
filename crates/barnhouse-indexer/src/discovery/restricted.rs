//! Restricted discovery: report only the requested paths, deciding each one
//! from its ancestors instead of walking whole directories.
//!
//! The result is exactly what the filtered walk in [`super::walk`] returns
//! for the same inputs (same files, same order, same counters). The walk
//! reads every entry of each ancestor directory, matches it against the
//! ignore rules and discards it; this reads each ancestor directory once,
//! looks up only the requested names, and applies the rules of the `ignore`
//! crate (0.4.35, `require_git(false)`, `parents(false)`, hidden files
//! allowed) to those entries:
//!
//! - every entered directory contributes `.ignore`, `.gitignore` and (the
//!   root only: nested repositories are never entered) `.git/info/exclude`
//!   matchers, rooted at that directory;
//! - an entry is matched nearest directory first, per rule kind, and the
//!   first kind with an opinion wins in the order `.ignore`, `.gitignore`,
//!   `info/exclude`, global excludes; only an `Ignore` result skips it;
//! - then the name filters (`.git`, configured names), the request, and the
//!   nested-repository check, in the walk's order, so the counters agree.
//!
//! Names are matched byte for byte against the directory listing, so a
//! request that differs only in case (or Unicode normalization) finds
//! nothing on case-insensitive file systems, as in the walk.
//!
//! [`discover`] declines (returns `None` before reporting anything) when the
//! root's `.git` is a file (a worktree or submodule: the ignore crate then
//! follows `gitdir:` and `commondir` files); the caller uses the walk.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use barnhouse_shared::CancelToken;
use barnhouse_shared::paths::is_secret_file;
use ignore::Match;
use ignore::gitignore::{Gitignore, GitignoreBuilder};

use super::{Candidate, DiscoveryStats, mtime_ns};

/// The requested paths as a tree of names.
#[derive(Default)]
struct Node {
    /// Requested as a file (reported when it is a regular file).
    leaf: bool,
    /// An ancestor of a request (entered when it is a directory).
    dir: bool,
    children: BTreeMap<String, Node>,
}

impl Node {
    fn insert(&mut self, path: &str) {
        let parts: Vec<&str> = path.split('/').collect();
        let last = parts.len() - 1;
        let mut node = self;
        for (i, part) in parts.iter().enumerate() {
            // The walk never yields these names, so nothing below can match.
            if part.is_empty() || *part == "." || *part == ".." {
                return;
            }
            node = node.children.entry((*part).to_owned()).or_default();
            if i == last {
                node.leaf = true;
            } else {
                node.dir = true;
            }
        }
    }
}

/// The ignore rules one entered directory contributes.
struct Level {
    ignore: Gitignore,
    git_ignore: Gitignore,
    exclude: Gitignore,
}

struct Ctx<'a> {
    root: &'a Path,
    ignore_names: &'a [String],
    cancel: &'a CancelToken,
    global: Gitignore,
    stats: DiscoveryStats,
}

pub(super) fn discover(
    root: &Path,
    ignore_names: &[String],
    only: &[String],
    cancel: &CancelToken,
    mut on_file: impl FnMut(Candidate),
) -> Option<DiscoveryStats> {
    if fs::metadata(root.join(".git")).is_ok_and(|m| m.is_file()) {
        return None;
    }
    let mut tree = Node::default();
    for path in only {
        tree.insert(path);
    }
    let mut ctx = Ctx {
        root,
        ignore_names,
        cancel,
        global: Gitignore::global().0,
        stats: DiscoveryStats::default(),
    };
    let mut levels = Vec::new();
    ctx.enter(root, &tree, &mut levels, true, &mut on_file);
    Some(ctx.stats)
}

fn build(dir: &Path, file: &Path) -> Gitignore {
    let mut builder = GitignoreBuilder::new(dir);
    // Partial errors (unreadable file, bad glob) keep the valid rules, as in
    // the walk.
    let _ = builder.add(file);
    builder.build().unwrap_or_else(|_| Gitignore::empty())
}

impl Ctx<'_> {
    /// Visit the requested children of `dir` in sorted order.
    fn enter(
        &mut self,
        dir: &Path,
        node: &Node,
        levels: &mut Vec<Level>,
        is_root: bool,
        on_file: &mut impl FnMut(Candidate),
    ) {
        if node.children.is_empty() {
            return;
        }
        let listing = match fs::read_dir(dir) {
            Ok(l) => l,
            Err(e) => {
                tracing::debug!(error = %e, "discovery error");
                self.stats.errors += 1;
                return;
            }
        };
        let mut found: BTreeMap<&str, fs::DirEntry> = BTreeMap::new();
        let (mut has_ignore, mut has_git_ignore) = (false, false);
        for entry in listing {
            let Ok(entry) = entry else {
                self.stats.errors += 1;
                continue;
            };
            let name = entry.file_name();
            if name == ".ignore" {
                has_ignore = true;
            } else if name == ".gitignore" {
                has_git_ignore = true;
            }
            if let Some((key, _)) = name.to_str().and_then(|n| node.children.get_key_value(n)) {
                found.insert(key.as_str(), entry);
            }
        }
        let level = Level {
            ignore: if has_ignore {
                build(dir, &dir.join(".ignore"))
            } else {
                Gitignore::empty()
            },
            git_ignore: if has_git_ignore {
                build(dir, &dir.join(".gitignore"))
            } else {
                Gitignore::empty()
            },
            exclude: if is_root {
                let file = dir.join(".git").join("info").join("exclude");
                if file.exists() {
                    build(dir, &file)
                } else {
                    Gitignore::empty()
                }
            } else {
                Gitignore::empty()
            },
        };
        levels.push(level);
        for (name, child) in &node.children {
            if self.cancel.is_cancelled() {
                break;
            }
            let Some(entry) = found.remove(name.as_str()) else {
                continue;
            };
            self.visit(dir, &entry, name, child, levels, on_file);
        }
        levels.pop();
    }

    fn visit(
        &mut self,
        dir: &Path,
        entry: &fs::DirEntry,
        name: &str,
        node: &Node,
        levels: &mut Vec<Level>,
        on_file: &mut impl FnMut(Candidate),
    ) {
        let Ok(file_type) = entry.file_type() else {
            return;
        };
        let is_dir = file_type.is_dir();
        let path = dir.join(name);
        if self.ignored(&path, is_dir, levels) {
            return;
        }
        if name == ".git" || self.ignore_names.iter().any(|n| n == name) {
            return;
        }
        if !(if is_dir { node.dir } else { node.leaf }) {
            return;
        }
        if is_dir {
            if path.join(".git").exists() {
                self.stats.nested_repositories += 1;
                return;
            }
            self.enter(&path, node, levels, false, on_file);
            return;
        }
        if file_type.is_symlink() {
            self.stats.skipped_symlinks += 1;
            return;
        }
        if !file_type.is_file() {
            return;
        }
        if is_secret_file(name) {
            self.stats.excluded_secrets += 1;
            return;
        }
        let Ok(rel) = path.strip_prefix(self.root) else {
            return;
        };
        let Some(rel) = rel
            .components()
            .map(|c| c.as_os_str().to_str())
            .collect::<Option<Vec<_>>>()
            .map(|p| p.join("/"))
        else {
            self.stats.skipped_non_utf8 += 1;
            return;
        };
        let Ok(meta) = entry.metadata() else {
            self.stats.errors += 1;
            return;
        };
        self.stats.files += 1;
        on_file(Candidate {
            path: rel,
            abs_path: path,
            size_bytes: meta.len(),
            mtime_ns: mtime_ns(&meta),
        });
    }

    /// The `ignore` crate's decision for `path`, with `levels` the matchers
    /// of the root down to the entry's directory.
    fn ignored(&self, path: &Path, is_dir: bool, levels: &[Level]) -> bool {
        let path: PathBuf = path.strip_prefix("./").unwrap_or(path).to_path_buf();
        let (mut m_ignore, mut m_git, mut m_exclude) = (Match::None, Match::None, Match::None);
        for level in levels.iter().rev() {
            if m_ignore.is_none() {
                m_ignore = level.ignore.matched(&path, is_dir).map(|_| ());
            }
            if m_git.is_none() {
                m_git = level.git_ignore.matched(&path, is_dir).map(|_| ());
            }
            if m_exclude.is_none() {
                m_exclude = level.exclude.matched(&path, is_dir).map(|_| ());
            }
        }
        let m_global = self.global.matched(&path, is_dir).map(|_| ());
        m_ignore.or(m_git).or(m_exclude).or(m_global).is_ignore()
    }
}
