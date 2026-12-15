//! File discovery.
//!
//! Honors `.gitignore`, `.git/info/exclude`, the user's global Git excludes
//! and `.ignore` files, plus the configured ignore names. Never follows
//! symlinks, never descends into nested Git repositories, and excludes
//! secret-like files entirely (they are not hashed, stored or parsed).

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use barnhouse_shared::CancelToken;
use barnhouse_shared::paths::is_secret_file;
use ignore::WalkBuilder;

mod restricted;

/// Options controlling which files are discovered.
#[derive(Debug, Clone, Default)]
pub struct DiscoveryOptions {
    /// File or directory *names* to skip anywhere in the tree (e.g. `node_modules`).
    pub ignore_names: Vec<String>,
    /// Restrict the walk to these repository-relative paths (`/`-separated):
    /// only their ancestor directories are entered and only they are
    /// reported, under exactly the same rules as a full walk. `None` walks
    /// everything.
    pub only: Option<Vec<String>>,
}

/// Directories to enter and files to report for a restricted walk.
struct Restriction {
    files: std::collections::HashSet<String>,
    dirs: std::collections::HashSet<String>,
}

impl Restriction {
    fn new(paths: &[String]) -> Self {
        let mut files = std::collections::HashSet::new();
        let mut dirs = std::collections::HashSet::new();
        for p in paths {
            let mut prefix = String::new();
            let parts: Vec<&str> = p.split('/').collect();
            for part in &parts[..parts.len().saturating_sub(1)] {
                if !prefix.is_empty() {
                    prefix.push('/');
                }
                prefix.push_str(part);
                dirs.insert(prefix.clone());
            }
            files.insert(p.clone());
        }
        Self { files, dirs }
    }

    fn allows(&self, rel: &str, is_dir: bool) -> bool {
        if is_dir {
            self.dirs.contains(rel)
        } else {
            self.files.contains(rel)
        }
    }
}

/// `path` relative to `root` with `/` separators, if valid UTF-8.
fn relative(root: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(root).ok()?;
    let parts: Option<Vec<&str>> = rel.components().map(|c| c.as_os_str().to_str()).collect();
    parts.map(|p| p.join("/"))
}

/// A discovered regular file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// Repository-relative path with `/` separators.
    pub path: String,
    pub abs_path: PathBuf,
    pub size_bytes: u64,
    pub mtime_ns: Option<i64>,
}

/// Counts of entries that were deliberately not indexed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DiscoveryStats {
    pub files: u64,
    pub excluded_secrets: u64,
    pub skipped_symlinks: u64,
    pub skipped_non_utf8: u64,
    pub nested_repositories: u64,
    pub errors: u64,
}

fn mtime_ns(meta: &std::fs::Metadata) -> Option<i64> {
    let d = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    i64::try_from(d.as_nanos()).ok()
}

/// Walk `root`, calling `on_file` for every indexable file in a stable
/// (sorted) order. Stops early when `cancel` is set.
pub fn discover(
    root: &Path,
    options: &DiscoveryOptions,
    cancel: &CancelToken,
    mut on_file: impl FnMut(Candidate),
) -> DiscoveryStats {
    if let Some(only) = &options.only
        && let Some(stats) = restricted::discover(root, &options.ignore_names, only, cancel, |c| {
            on_file(c);
        })
    {
        return stats;
    }
    if options.only.is_none() {
        return walk_parallel(root, options, cancel, on_file);
    }
    walk(root, options, cancel, on_file)
}

/// The full walk on `ignore`'s parallel walker, with the rules of [`walk`].
///
/// Worker threads classify entries and send candidates to a channel; after
/// the walk the candidates are sorted into the serial walk's order (see below) and handed to
/// `on_file` on the calling thread, so callers see the same sorted stream
/// and need no thread safety. Cancellation makes every worker quit; once
/// the token is set no further candidate is delivered (those already
/// handed to `on_file` stay delivered).
fn walk_parallel(
    root: &Path,
    options: &DiscoveryOptions,
    cancel: &CancelToken,
    mut on_file: impl FnMut(Candidate),
) -> DiscoveryStats {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    #[derive(Default)]
    struct Counters {
        excluded_secrets: AtomicU64,
        skipped_symlinks: AtomicU64,
        skipped_non_utf8: AtomicU64,
        errors: AtomicU64,
    }
    let counters = Counters::default();
    let (tx, rx) = std::sync::mpsc::channel::<Candidate>();
    let nested = std::sync::Arc::new(AtomicU64::new(0));
    let counters_ref = &counters;

    WalkBuilder::new(root)
        .hidden(false)
        .parents(false)
        .ignore(true)
        .git_ignore(true)
        .git_exclude(true)
        .git_global(true)
        .require_git(false)
        .follow_links(false)
        // The same filter as the serial walk. The parallel walker applies it
        // when it queues an entry (so skipped directories are never read)
        // and never to the root, as the serial walker does.
        .filter_entry(discovery_filter(
            root,
            &options.ignore_names,
            None,
            std::sync::Arc::clone(&nested),
        ))
        .build_parallel()
        .run(|| {
            let tx = tx.clone();
            Box::new(move |result| {
                use ignore::WalkState::{Continue, Quit};
                if cancel.is_cancelled() {
                    return Quit;
                }
                let entry = match result {
                    Ok(e) => e,
                    Err(e) => {
                        tracing::debug!(error = %e, "discovery error");
                        counters_ref.errors.fetch_add(1, Relaxed);
                        return Continue;
                    }
                };
                let name = entry.file_name().to_string_lossy();
                let Some(file_type) = entry.file_type() else {
                    return Continue;
                };
                if file_type.is_symlink() {
                    counters_ref.skipped_symlinks.fetch_add(1, Relaxed);
                    return Continue;
                }
                if !file_type.is_file() {
                    return Continue;
                }
                if is_secret_file(&name) {
                    counters_ref.excluded_secrets.fetch_add(1, Relaxed);
                    return Continue;
                }
                let Some(path) = relative(root, entry.path()) else {
                    if entry.path().strip_prefix(root).is_ok() {
                        counters_ref.skipped_non_utf8.fetch_add(1, Relaxed);
                    }
                    return Continue;
                };
                let meta = match entry.metadata() {
                    Ok(m) => m,
                    Err(_) => {
                        counters_ref.errors.fetch_add(1, Relaxed);
                        return Continue;
                    }
                };
                let _ = tx.send(Candidate {
                    path,
                    abs_path: entry.path().to_path_buf(),
                    size_bytes: meta.len(),
                    mtime_ns: mtime_ns(&meta),
                });
                Continue
            })
        });
    drop(tx);

    let mut candidates: Vec<Candidate> = rx.into_iter().collect();
    // The serial walk yields a directory's entries sorted by file name and
    // finishes a directory before the next sibling, which is the order of
    // the paths split at `/`, compared component by component.
    candidates.sort_by(|a, b| a.path.split('/').cmp(b.path.split('/')));
    let mut stats = DiscoveryStats {
        excluded_secrets: counters.excluded_secrets.load(Relaxed),
        // The serial walk reports a symlinked root as a skipped symlink (and
        // still walks it); the parallel walker hands the visitor the target.
        skipped_symlinks: counters.skipped_symlinks.load(Relaxed)
            + u64::from(std::fs::symlink_metadata(root).is_ok_and(|m| m.file_type().is_symlink())),
        skipped_non_utf8: counters.skipped_non_utf8.load(Relaxed),
        nested_repositories: nested.load(Relaxed),
        errors: counters.errors.load(Relaxed),
        files: 0,
    };
    for candidate in candidates {
        if cancel.is_cancelled() {
            break;
        }
        stats.files += 1;
        on_file(candidate);
    }
    stats
}

/// The rules both walks share, as a `filter_entry` predicate: skip `.git`
/// and the configured names, apply the restriction (if any) and skip nested
/// repositories, counting them in `nested`. `ignore` applies it after its
/// own ignore rules and not to the root, so a repository checked out in a
/// directory with an ignored name (`build`, `target`) is still walked.
fn discovery_filter(
    root: &Path,
    ignore_names: &[String],
    restriction: Option<Restriction>,
    nested: std::sync::Arc<std::sync::atomic::AtomicU64>,
) -> impl Fn(&ignore::DirEntry) -> bool + Send + Sync + 'static {
    let ignore_names = ignore_names.to_vec();
    let root = root.to_path_buf();
    move |entry| {
        let name = entry.file_name().to_string_lossy();
        if name == ".git" || ignore_names.iter().any(|n| n.as_str() == name) {
            return false;
        }
        let is_dir = entry.file_type().is_some_and(|t| t.is_dir());
        if let Some(r) = &restriction
            && entry.path() != root
            && !relative(&root, entry.path()).is_some_and(|rel| r.allows(&rel, is_dir))
        {
            return false;
        }
        // Nested repositories are separate registrations, not part of this one.
        if is_dir && entry.path() != root && entry.path().join(".git").exists() {
            nested.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            return false;
        }
        true
    }
}

/// The filtered walk: a full walk, or a restricted one where the ancestor
/// check in [`restricted`] does not apply (it declines for a worktree
/// root, whose `.git` is a file).
fn walk(
    root: &Path,
    options: &DiscoveryOptions,
    cancel: &CancelToken,
    mut on_file: impl FnMut(Candidate),
) -> DiscoveryStats {
    let mut stats = DiscoveryStats::default();
    let root_buf = root.to_path_buf();
    let nested = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let restriction = options.only.as_deref().map(Restriction::new);

    let walker = WalkBuilder::new(root)
        .hidden(false)
        .parents(false)
        .ignore(true)
        .git_ignore(true)
        .git_exclude(true)
        .git_global(true)
        .require_git(false)
        .follow_links(false)
        .sort_by_file_name(|a, b| a.cmp(b))
        .filter_entry(discovery_filter(
            root,
            &options.ignore_names,
            restriction,
            std::sync::Arc::clone(&nested),
        ))
        .build();

    for result in walker {
        if cancel.is_cancelled() {
            break;
        }
        let entry = match result {
            Ok(e) => e,
            Err(e) => {
                tracing::debug!(error = %e, "discovery error");
                stats.errors += 1;
                continue;
            }
        };
        let Some(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            stats.skipped_symlinks += 1;
            continue;
        }
        if file_type.is_dir() {
            continue;
        }
        if !file_type.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy();
        if is_secret_file(&name) {
            stats.excluded_secrets += 1;
            continue;
        }
        if entry.path().strip_prefix(&root_buf).is_err() {
            continue;
        }
        let Some(path) = relative(&root_buf, entry.path()) else {
            stats.skipped_non_utf8 += 1;
            continue;
        };
        let meta = match entry.metadata() {
            Ok(m) => m,
            Err(_) => {
                stats.errors += 1;
                continue;
            }
        };
        stats.files += 1;
        on_file(Candidate {
            path,
            abs_path: entry.path().to_path_buf(),
            size_bytes: meta.len(),
            mtime_ns: mtime_ns(&meta),
        });
    }
    stats.nested_repositories = nested.load(std::sync::atomic::Ordering::Relaxed);
    stats
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn write(root: &Path, rel: &str, content: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, content).unwrap();
    }

    fn paths(root: &Path, names: &[&str]) -> (Vec<String>, DiscoveryStats) {
        let mut out = Vec::new();
        let opts = DiscoveryOptions {
            ignore_names: names.iter().map(|s| s.to_string()).collect(),
            ..DiscoveryOptions::default()
        };
        let stats = discover(root, &opts, &CancelToken::new(), |c| out.push(c.path));
        (out, stats)
    }

    #[test]
    fn honors_gitignore_and_configured_names() {
        let tmp = tempfile::tempdir().unwrap();
        let r = tmp.path();
        fs::create_dir(r.join(".git")).unwrap();
        write(r, ".git/config", "x");
        write(r, ".gitignore", "*.log\n/generated/\n");
        write(r, "src/a.ts", "a");
        write(r, "src/b.log", "b");
        write(r, "generated/x.ts", "x");
        write(r, "node_modules/pkg/index.js", "n");
        write(r, "packages/app/node_modules/y.js", "y");
        write(r, ".eslintrc.json", "{}");
        let (found, _) = paths(r, &["node_modules"]);
        assert_eq!(found, vec![".eslintrc.json", ".gitignore", "src/a.ts"]);
    }

    #[test]
    fn excludes_secret_files_without_reading_them() {
        let tmp = tempfile::tempdir().unwrap();
        let r = tmp.path();
        for f in [
            ".env",
            ".env.local",
            "config/server.pem",
            "id_rsa",
            ".npmrc",
            "secrets.yaml",
        ] {
            write(r, f, "SECRET=1");
        }
        write(r, ".env.example", "SECRET=");
        write(r, "index.ts", "x");
        let (found, stats) = paths(r, &[]);
        assert_eq!(found, vec![".env.example", "index.ts"]);
        assert_eq!(stats.excluded_secrets, 6);
    }

    #[test]
    fn skips_nested_repositories() {
        let tmp = tempfile::tempdir().unwrap();
        let r = tmp.path();
        write(r, "a.ts", "a");
        write(r, "vendor/lib/.git/HEAD", "ref");
        write(r, "vendor/lib/x.ts", "x");
        let (found, stats) = paths(r, &[]);
        assert_eq!(found, vec!["a.ts"]);
        assert_eq!(stats.nested_repositories, 1);
    }

    #[cfg(unix)]
    #[test]
    fn never_follows_symlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        write(outside.path(), "secret.ts", "s");
        let r = tmp.path();
        write(r, "a.ts", "a");
        std::os::unix::fs::symlink(outside.path(), r.join("link")).unwrap();
        std::os::unix::fs::symlink(r.join("a.ts"), r.join("alias.ts")).unwrap();
        let (found, stats) = paths(r, &[]);
        assert_eq!(found, vec!["a.ts"]);
        assert_eq!(stats.skipped_symlinks, 2);
    }

    #[test]
    fn reports_size_and_mtime() {
        let tmp = tempfile::tempdir().unwrap();
        write(tmp.path(), "a.ts", "12345");
        let mut got = Vec::new();
        discover(
            tmp.path(),
            &DiscoveryOptions::default(),
            &CancelToken::new(),
            |c| got.push(c),
        );
        assert_eq!(got[0].size_bytes, 5);
        assert!(got[0].mtime_ns.is_some());
    }

    #[test]
    fn stops_when_cancelled() {
        let tmp = tempfile::tempdir().unwrap();
        for i in 0..20 {
            write(tmp.path(), &format!("f{i:02}.ts"), "x");
        }
        let cancel = CancelToken::new();
        let mut n = 0;
        discover(tmp.path(), &DiscoveryOptions::default(), &cancel, |_| {
            n += 1;
            if n == 3 {
                cancel.cancel();
            }
        });
        assert_eq!(n, 3);
    }

    #[test]
    fn restricted_walk_reports_only_requested_paths_under_the_same_rules() {
        let tmp = tempfile::tempdir().unwrap();
        let r = tmp.path();
        write(r, ".gitignore", "/generated/\n*.log\n");
        write(r, "src/a.ts", "a");
        write(r, "src/b.ts", "b");
        write(r, "src/deep/c.ts", "c");
        write(r, "src/x.log", "x");
        write(r, "generated/g.ts", "g");
        write(r, "node_modules/p/i.js", "n");
        write(r, "config/.env", "S=1");
        write(r, "vendor/lib/.git/HEAD", "ref");
        write(r, "vendor/lib/v.ts", "v");
        let only = [
            "src/a.ts",
            "src/deep/c.ts",
            "src/x.log",
            "generated/g.ts",
            "node_modules/p/i.js",
            "config/.env",
            "vendor/lib/v.ts",
            "src/missing.ts",
        ];
        let opts = DiscoveryOptions {
            ignore_names: vec!["node_modules".into()],
            only: Some(only.iter().map(|s| s.to_string()).collect()),
        };
        let mut found = Vec::new();
        let stats = discover(r, &opts, &CancelToken::new(), |c| found.push(c.path));
        assert_eq!(found, vec!["src/a.ts", "src/deep/c.ts"]);
        assert_eq!(stats.excluded_secrets, 1);
    }

    /// The parallel and the serial full walk on `root`: the same files in
    /// the same order with the same counters.
    fn assert_parallel_matches_serial(root: &Path, names: &[&str], what: &str) -> usize {
        let opts = DiscoveryOptions {
            ignore_names: names.iter().map(|s| s.to_string()).collect(),
            only: None,
        };
        let mut old = Vec::new();
        let old_stats = walk(root, &opts, &CancelToken::new(), |c| old.push(c));
        let mut new = Vec::new();
        let new_stats = walk_parallel(root, &opts, &CancelToken::new(), |c| new.push(c));
        assert_eq!(new, old, "{what} names={names:?}");
        assert_eq!(new_stats, old_stats, "{what} names={names:?}");
        new.len()
    }

    /// The parallel full walk returns the serial walk's files, in its
    /// order, with the same counters, on the fixture (with and without a
    /// `.git` directory). Repeated, because the parallel walk's thread
    /// interleaving varies.
    #[test]
    fn parallel_full_walk_matches_the_serial_walk() {
        for git in [true, false] {
            let tmp = tempfile::tempdir().unwrap();
            let r = tmp.path();
            fixture(r, git);
            for iteration in 0..25 {
                for names in [&["node_modules"][..], &[][..], &["src", "vendor"][..]] {
                    let n = assert_parallel_matches_serial(
                        r,
                        names,
                        &format!("git={git} iteration={iteration}"),
                    );
                    assert!(n > 15);
                }
            }
        }
    }

    /// A repository checked out in a directory whose name is a configured
    /// ignore name (`build`, `target`, ...) must still be walked: `ignore`
    /// never filters the root.
    #[test]
    fn parallel_full_walk_does_not_filter_the_root_directory() {
        for root_name in ["build", "target", "vendor", "dist", "coverage"] {
            for git in [true, false] {
                let tmp = tempfile::tempdir().unwrap();
                let r = tmp.path().join(root_name);
                fixture(&r, git);
                let names = [
                    "build",
                    "target",
                    "vendor",
                    "dist",
                    "coverage",
                    "node_modules",
                ];
                for iteration in 0..5 {
                    let n = assert_parallel_matches_serial(
                        &r,
                        &names,
                        &format!("root={root_name} git={git} iteration={iteration}"),
                    );
                    assert!(n > 10, "root {root_name} indexed {n} files");
                }
                let opts = DiscoveryOptions {
                    ignore_names: names.iter().map(|s| s.to_string()).collect(),
                    only: None,
                };
                let mut found = Vec::new();
                let stats = discover(&r, &opts, &CancelToken::new(), |c| found.push(c.path));
                assert!(found.contains(&"a.ts".to_owned()), "{root_name}: {found:?}");
                assert!(stats.files > 10);
            }
        }
    }

    /// The root given as a symlink to the repository is walked like the
    /// repository itself (and is not counted as a skipped symlink).
    #[cfg(unix)]
    #[test]
    fn parallel_full_walk_follows_a_symlinked_root_like_the_serial_walk() {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("real");
        fixture(&real, true);
        let link = tmp.path().join("build");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        for _ in 0..10 {
            let n =
                assert_parallel_matches_serial(&link, &["node_modules", "build"], "symlinked root");
            assert!(n > 15);
        }
        let n_real = assert_parallel_matches_serial(&real, &["node_modules"], "real root");
        let n_link = assert_parallel_matches_serial(&link, &["node_modules"], "symlinked root");
        assert_eq!(n_real, n_link);
    }

    /// Skipped directories are not read: a directory that cannot be listed
    /// but is filtered out causes no error in either walk.
    #[cfg(unix)]
    #[test]
    fn parallel_full_walk_does_not_read_skipped_directories() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let r = tmp.path();
        write(r, "a.ts", "a");
        write(r, "node_modules/p/i.js", "n");
        let locked = r.join("node_modules");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        // Root can read anything; the assertion only holds for other users.
        let unreadable = fs::read_dir(&locked).is_err();
        let opts = DiscoveryOptions {
            ignore_names: vec!["node_modules".into()],
            only: None,
        };
        let mut found = Vec::new();
        let stats = walk_parallel(r, &opts, &CancelToken::new(), |c| found.push(c.path));
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(found, vec!["a.ts"]);
        if unreadable {
            assert_eq!(stats.errors, 0);
        }
    }

    #[test]
    fn parallel_full_walk_stops_when_cancelled() {
        let tmp = tempfile::tempdir().unwrap();
        for d in 0..50 {
            for i in 0..100 {
                write(tmp.path(), &format!("d{d:02}/f{i:03}.ts"), "x");
            }
        }
        let opts = DiscoveryOptions::default();
        // Cancelled during delivery: nothing more is delivered.
        let cancel = CancelToken::new();
        let mut n = 0;
        walk_parallel(tmp.path(), &opts, &cancel, |_| {
            n += 1;
            if n == 3 {
                cancel.cancel();
            }
        });
        assert_eq!(n, 3);
        // Cancelled before the walk starts: nothing is delivered and the
        // 5,000 files are not even stat-ed into candidates.
        let mut m = 0;
        let stats = walk_parallel(tmp.path(), &opts, &cancel, |_| m += 1);
        assert_eq!(m, 0);
        assert_eq!(stats.files, 0);
        // Cancelled from another thread while the walk runs: it returns,
        // and what was delivered is what was counted.
        let cancel = CancelToken::new();
        let remote = cancel.clone();
        let thread = std::thread::spawn(move || remote.cancel());
        let mut k = 0u64;
        let stats = walk_parallel(tmp.path(), &opts, &cancel, |_| k += 1);
        thread.join().unwrap();
        assert_eq!(stats.files, k);
        assert!(k <= 5000);
    }

    // --- Differential tests: `discover` (restricted by ancestors) against
    // `walk` (the filtered walk, the oracle) on the same inputs. ---

    /// Fixture with nested ignore files, negations, ignored directories,
    /// `.ignore`, `.git/info/exclude`, symlinks, a nested repository and
    /// secrets. `git` adds a `.git` directory at the root.
    fn fixture(r: &Path, git: bool) {
        if git {
            write(r, ".git/HEAD", "ref");
            write(
                r,
                ".git/info/exclude",
                "excluded-*\n/only-root-excluded.ts\n",
            );
        }
        write(
            r,
            ".gitignore",
            "/generated/\n*.log\n!important.log\n/build/\nlocal-*\n\
             /docs/*.md\n!/docs/readme.md\nsrc/inner/skipme.ts\n",
        );
        write(r, ".ignore", "*.ignored\n/scratch/\n");
        write(
            r,
            "src/.gitignore",
            "*.gen.ts\n!keep.gen.ts\n/inner/\n!/inner/keep.ts\n",
        );
        write(r, "src/deep/.gitignore", "!x.log\n*.ts.bak\n");
        write(r, "src/deep/.ignore", "c2.ts\n");
        write(r, "pkg/.gitignore", "*\n!*.ts\n!*/\n");
        write(r, "neg/.gitignore", "sub/*\n!sub/kept.ts\n");
        write(r, "a.ts", "a");
        write(r, "src/a.ts", "a");
        write(r, "src/b.ts", "bb");
        write(r, "src/x.gen.ts", "g");
        write(r, "src/keep.gen.ts", "g");
        write(r, "src/inner/i.ts", "i");
        write(r, "src/inner/keep.ts", "i");
        write(r, "src/inner/skipme.ts", "i");
        write(r, "src/deep/c.ts", "c");
        write(r, "src/deep/c2.ts", "c");
        write(r, "src/deep/x.log", "x");
        write(r, "src/deep/y.log", "y");
        write(r, "src/deep/d.ts.bak", "d");
        write(r, "src/deep/er/e.ts", "e");
        write(r, "important.log", "l");
        write(r, "other.log", "l");
        write(r, "excluded-1.ts", "e");
        write(r, "only-root-excluded.ts", "e");
        write(r, "src/only-root-excluded.ts", "e");
        write(r, "t.ignored", "i");
        write(r, "scratch/s.ts", "s");
        write(r, "src/scratch/s.ts", "s");
        write(r, "generated/g.ts", "g");
        write(r, "src/generated/g.ts", "g");
        write(r, "build/b.ts", "b");
        write(r, "local-x/l.ts", "l");
        write(r, "docs/readme.md", "r");
        write(r, "docs/other.md", "o");
        write(r, "docs/sub/z.md", "z");
        write(r, "node_modules/p/i.js", "n");
        write(r, "packages/app/node_modules/y.js", "y");
        write(r, "pkg/m.ts", "m");
        write(r, "pkg/m.js", "m");
        write(r, "pkg/dir/n.ts", "n");
        write(r, "pkg/dir/n.txt", "n");
        write(r, "neg/sub/kept.ts", "k");
        write(r, "neg/sub/other.ts", "k");
        write(r, "config/.env", "S=1");
        write(r, "config/.env.example", "S=");
        write(r, "config/server.pem", "k");
        write(r, "id_rsa", "k");
        write(r, "vendor/lib/.git/HEAD", "ref");
        write(r, "vendor/lib/v.ts", "v");
        write(r, "vendor/plain/p.ts", "p");
        write(r, ".hidden/h.ts", "h");
        write(r, "Mixed/Case.ts", "m");
        write(r, "UPPER.ts", "u");
        write(r, "café/ü.ts", "u");
        #[cfg(unix)]
        {
            let outside = r.parent().unwrap().join(format!(
                "outside-{}",
                r.file_name().unwrap().to_string_lossy()
            ));
            fs::create_dir_all(&outside).unwrap();
            fs::write(outside.join("secret.ts"), "s").unwrap();
            std::os::unix::fs::symlink(&outside, r.join("link-dir")).unwrap();
            std::os::unix::fs::symlink(r.join("src/a.ts"), r.join("alias.ts")).unwrap();
            std::os::unix::fs::symlink(r.join("src/a.ts"), r.join("src/deep/linkfile.ts")).unwrap();
            std::os::unix::fs::symlink("nowhere", r.join("dangling.ts")).unwrap();
        }
    }

    /// Every path under `r` (files, directories, symlinks), repository-relative.
    fn everything(r: &Path) -> Vec<String> {
        fn go(dir: &Path, prefix: &str, out: &mut Vec<String>) {
            let mut names: Vec<_> = fs::read_dir(dir).unwrap().map(|e| e.unwrap()).collect();
            names.sort_by_key(|e| e.file_name());
            for e in names {
                let rel = format!("{prefix}{}", e.file_name().to_string_lossy());
                out.push(rel.clone());
                if e.file_type().unwrap().is_dir() {
                    go(&e.path(), &format!("{rel}/"), out);
                }
            }
        }
        let mut out = Vec::new();
        go(r, "", &mut out);
        out
    }

    /// Requests that exist, do not exist, are directories, are malformed or
    /// differ only in case.
    fn pool(r: &Path) -> Vec<String> {
        let mut pool = everything(r);
        for extra in [
            "missing.ts",
            "src/missing.ts",
            "missing/dir/f.ts",
            "src/deep/missing/f.ts",
            "../a.ts",
            "src/../a.ts",
            "/abs/a.ts",
            "./a.ts",
            "src//a.ts",
            "src/",
            "",
            ".",
            "SRC/a.ts",
            "src/A.ts",
            "mixed/case.ts",
            "MIXED/CASE.TS",
            "upper.ts",
            "cafe\u{301}/u\u{308}.ts",
            "link-dir/secret.ts",
            "alias.ts/x",
            "a.ts/b",
            ".git/HEAD",
            ".git/info/exclude",
            "vendor/lib/.git/HEAD",
            "vendor/lib/v.ts",
            "node_modules/p/i.js",
            "back\\slash.ts",
        ] {
            pool.push(extra.to_owned());
        }
        pool.sort();
        pool.dedup();
        pool
    }

    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self, n: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((self.0 >> 33) as usize) % n
        }
    }

    fn run(
        f: impl Fn(&Path, &DiscoveryOptions, &CancelToken, &mut dyn FnMut(Candidate)) -> DiscoveryStats,
        r: &Path,
        names: &[&str],
        only: &[String],
    ) -> (Vec<Candidate>, DiscoveryStats) {
        let opts = DiscoveryOptions {
            ignore_names: names.iter().map(|s| s.to_string()).collect(),
            only: Some(only.to_vec()),
        };
        let mut out = Vec::new();
        let stats = f(r, &opts, &CancelToken::new(), &mut |c| out.push(c));
        (out, stats)
    }

    fn oracle(r: &Path, names: &[&str], only: &[String]) -> (Vec<Candidate>, DiscoveryStats) {
        run(|r, o, c, f| walk(r, o, c, f), r, names, only)
    }

    fn candidate_run(
        r: &Path,
        names: &[&str],
        only: &[String],
    ) -> (Vec<Candidate>, DiscoveryStats) {
        run(|r, o, c, f| discover(r, o, c, f), r, names, only)
    }

    fn check_equivalent(r: &Path, names: &[&str], only: &[String]) {
        let old = oracle(r, names, only);
        let new = candidate_run(r, names, only);
        assert_eq!(new.0, old.0, "files differ for {only:?}");
        assert_eq!(new.1, old.1, "stats differ for {only:?}");
    }

    fn differential(git: bool) {
        let tmp = tempfile::tempdir().unwrap();
        let r = tmp.path();
        fixture(r, git);
        let pool = pool(r);
        let names = ["node_modules"];
        // The whole pool, every request alone, and many random sets.
        check_equivalent(r, &names, &pool);
        for p in &pool {
            check_equivalent(r, &names, std::slice::from_ref(p));
        }
        let mut rng = Lcg(0x5eed);
        for _ in 0..400 {
            let n = 1 + rng.next(10);
            let only: Vec<String> = (0..n).map(|_| pool[rng.next(pool.len())].clone()).collect();
            check_equivalent(r, &names, &only);
        }
        // No configured names, and an empty request.
        check_equivalent(r, &[], &pool);
        check_equivalent(r, &["src", "vendor"], &pool);
        check_equivalent(r, &names, &[]);
        // Something was reported and something was excluded, so the
        // comparison is not vacuous.
        let (found, stats) = candidate_run(r, &names, &pool);
        assert!(found.len() > 15, "{found:?}");
        assert!(stats.excluded_secrets > 0 && stats.nested_repositories > 0);
        #[cfg(unix)]
        assert!(stats.skipped_symlinks > 0);
        // The ancestor check applies (no fallback) on this fixture.
        let called = restricted::discover(r, &[], &pool, &CancelToken::new(), |_| {});
        assert!(called.is_some());
    }

    #[test]
    fn restricted_discovery_matches_the_walk_in_a_git_repository() {
        differential(true);
    }

    #[test]
    fn restricted_discovery_matches_the_walk_without_a_git_directory() {
        differential(false);
    }

    #[test]
    fn restricted_discovery_reports_files_in_the_walks_order() {
        let tmp = tempfile::tempdir().unwrap();
        let r = tmp.path();
        write(r, "a/x.ts", "x");
        write(r, "a-b/x.ts", "x");
        write(r, "a.ts", "x");
        write(r, "b/c.ts", "x");
        let only: Vec<String> = ["b/c.ts", "a-b/x.ts", "a.ts", "a/x.ts"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let (found, _) = candidate_run(r, &[], &only);
        let paths: Vec<_> = found.iter().map(|c| c.path.as_str()).collect();
        assert_eq!(paths, ["a/x.ts", "a-b/x.ts", "a.ts", "b/c.ts"]);
        check_equivalent(r, &[], &only);
    }

    #[test]
    fn restricted_discovery_falls_back_for_a_worktree_root() {
        let tmp = tempfile::tempdir().unwrap();
        let r = tmp.path();
        write(r, ".git", "gitdir: /nowhere\n");
        write(r, "src/a.ts", "a");
        let only = vec!["src/a.ts".to_owned()];
        assert!(restricted::discover(r, &[], &only, &CancelToken::new(), |_| {}).is_none());
        check_equivalent(r, &[], &only);
        assert_eq!(candidate_run(r, &[], &only).0.len(), 1);
    }

    #[test]
    fn restricted_discovery_stops_when_cancelled() {
        let tmp = tempfile::tempdir().unwrap();
        let r = tmp.path();
        let only: Vec<String> = (0..20)
            .map(|i| {
                write(r, &format!("f{i:02}.ts"), "x");
                format!("f{i:02}.ts")
            })
            .collect();
        let cancel = CancelToken::new();
        let mut n = 0;
        let opts = DiscoveryOptions {
            only: Some(only),
            ..DiscoveryOptions::default()
        };
        discover(r, &opts, &cancel, |_| {
            n += 1;
            if n == 3 {
                cancel.cancel();
            }
        });
        assert_eq!(n, 3);
    }

    /// The global excludes file is read from the process environment, so
    /// the comparison runs in a child process with its own
    /// `GIT_CONFIG_GLOBAL` (this crate forbids `unsafe`, which setting
    /// environment variables needs).
    #[test]
    fn restricted_discovery_matches_the_walk_with_a_global_excludes_file() {
        const CHILD: &str = "BARNHOUSE_DISCOVERY_GLOBAL_CHILD";
        if std::env::var_os(CHILD).is_some() {
            let tmp = tempfile::tempdir().unwrap();
            let r = tmp.path();
            fixture(r, true);
            write(r, "g/a.globally", "x");
            write(r, "g/b.ts", "x");
            write(r, "src/c.globally", "x");
            write(r, "src/deep/keepme.globally", "x");
            write(r, "src/deep/.gitignore", "!keepme.globally\n*.ts.bak\n");
            write(r, "g/d.ts", "x");
            write(r, "nested/.gitignore", "!d.globally\n");
            write(r, "nested/d.globally", "x");
            let mut pool = pool(r);
            pool.sort();
            check_equivalent(r, &["node_modules"], &pool);
            for p in &pool {
                check_equivalent(r, &["node_modules"], std::slice::from_ref(p));
            }
            let (found, _) = candidate_run(r, &["node_modules"], &pool);
            let names: Vec<_> = found.iter().map(|c| c.path.as_str()).collect();
            assert!(!names.contains(&"g/a.globally"), "{names:?}");
            assert!(names.contains(&"g/b.ts"));
            assert!(names.contains(&"src/deep/keepme.globally"), "{names:?}");
            assert!(names.contains(&"nested/d.globally"), "{names:?}");
            return;
        }
        let cfg = tempfile::tempdir().unwrap();
        let excludes = cfg.path().join("global-ignore");
        fs::write(&excludes, "*.globally\n/g/d.ts\n").unwrap();
        let config = cfg.path().join("gitconfig");
        // Forward slashes parse on Windows too; raw backslashes are escapes.
        let excludes_path = excludes.display().to_string().replace('\\', "/");
        fs::write(
            &config,
            format!("[core]\n\texcludesFile = {excludes_path}\n"),
        )
        .unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "discovery::tests::restricted_discovery_matches_the_walk_with_a_global_excludes_file",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("GIT_CONFIG_GLOBAL", &config)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// Directory entries the two strategies touch for one requested path.
    /// Both read the listing of each ancestor directory; the walk then
    /// matches, sorts and filters every entry of it, the ancestor check
    /// looks up only the requested name. Run with `--ignored --nocapture`;
    /// `BARNHOUSE_DISCOVERY_TREE` names a repository to measure too.
    #[test]
    #[ignore = "reports counts; builds a 100,000-file tree"]
    fn report_entries_visited_for_one_requested_path() {
        use std::sync::atomic::{AtomicU64, Ordering};

        fn report(label: &str, root: &Path, request: &str) {
            let only = vec![request.to_owned()];
            // Entries read from the ancestors' listings.
            let mut read = 0u64;
            let mut dir = root.to_path_buf();
            let parts: Vec<&str> = request.split('/').collect();
            read += fs::read_dir(&dir).unwrap().count() as u64;
            for part in &parts[..parts.len() - 1] {
                dir.push(part);
                read += fs::read_dir(&dir).unwrap().count() as u64;
            }
            // Entries the walk's filter sees (those the ignore rules kept).
            let seen = std::sync::Arc::new(AtomicU64::new(0));
            let counter = std::sync::Arc::clone(&seen);
            let (root_owned, request_owned) = (root.to_path_buf(), request.to_owned());
            let walker = WalkBuilder::new(root)
                .hidden(false)
                .parents(false)
                .git_global(true)
                .require_git(false)
                .follow_links(false)
                .sort_by_file_name(|a, b| a.cmp(b))
                .filter_entry(move |e| {
                    counter.fetch_add(1, Ordering::Relaxed);
                    let rel = relative(&root_owned, e.path()).unwrap_or_default();
                    rel.is_empty()
                        || request_owned == rel
                        || request_owned.starts_with(&format!("{rel}/"))
                })
                .build();
            let start = std::time::Instant::now();
            let n = walker.count();
            let walk_ms = start.elapsed().as_secs_f64() * 1e3;
            let start = std::time::Instant::now();
            let (found, _) = candidate_run(root, &[], &only);
            let new_ms = start.elapsed().as_secs_f64() * 1e3;
            let start = std::time::Instant::now();
            let (old_found, _) = oracle(root, &[], &only);
            let old_ms = start.elapsed().as_secs_f64() * 1e3;
            assert_eq!(found, old_found);
            println!(
                "{label}: request {request}: entries in ancestor listings {read}; \
                 walk filter calls {}; ancestor check lookups {}; yielded {n}; \
                 walk {old_ms:.2} ms vs ancestors {new_ms:.2} ms (bare walk {walk_ms:.2} ms)",
                seen.load(Ordering::Relaxed),
                parts.len(),
            );
        }

        let tmp = tempfile::tempdir().unwrap();
        for d in 0..1000 {
            let dir = tmp.path().join(format!("src/d{d:04}"));
            fs::create_dir_all(&dir).unwrap();
            for f in 0..100 {
                fs::write(dir.join(format!("m{:06}.ts", d * 100 + f)), "x").unwrap();
            }
        }
        report(
            "synthetic 100,000 files",
            tmp.path(),
            "src/d0500/m050042.ts",
        );
        if let Some(tree) = std::env::var_os("BARNHOUSE_DISCOVERY_TREE") {
            let tree = PathBuf::from(tree);
            let request = std::env::var("BARNHOUSE_DISCOVERY_PATH")
                .unwrap_or_else(|_| "django/db/models/query.py".into());
            report("repository", &tree, &request);
        }
    }
}
