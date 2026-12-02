//! File discovery.
//!
//! Honors `.gitignore`, `.git/info/exclude`, the user's global Git excludes
//! and `.ignore` files, plus the configured ignore names. Never follows
//! symlinks, never descends into nested Git repositories, and excludes
//! secret-like files entirely (they are not hashed, stored or parsed).

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use barnhouse_shared::CancelToken;
use ignore::WalkBuilder;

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

/// Whether a file name looks like it holds secrets. Such files are never read.
pub fn is_secret_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let exact = [
        ".env",
        ".npmrc",
        ".pypirc",
        ".netrc",
        "_netrc",
        ".git-credentials",
        ".htpasswd",
        "credentials",
        "credentials.json",
        "id_rsa",
        "id_dsa",
        "id_ecdsa",
        "id_ed25519",
    ];
    if exact.contains(&lower.as_str()) {
        return true;
    }
    if let Some(rest) = lower.strip_prefix(".env.") {
        // Templates are safe and useful context.
        return !matches!(
            rest,
            "example" | "sample" | "template" | "dist" | "defaults"
        );
    }
    if lower.starts_with("secrets.") || lower.starts_with("secret.") {
        return true;
    }
    let secret_exts = [
        ".pem",
        ".key",
        ".p12",
        ".pfx",
        ".jks",
        ".keystore",
        ".kdbx",
        ".tfstate",
        ".tfvars",
        ".asc",
        ".gpg",
    ];
    secret_exts.iter().any(|ext| lower.ends_with(ext))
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
    let mut stats = DiscoveryStats::default();
    let ignore_names = options.ignore_names.clone();
    let root_buf = root.to_path_buf();
    let nested_root = root_buf.clone();
    let nested = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let nested_counter = std::sync::Arc::clone(&nested);
    let restriction = options.only.as_deref().map(Restriction::new);
    let filter_root = root_buf.clone();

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
        .filter_entry(move |entry| {
            let name = entry.file_name().to_string_lossy();
            if name == ".git" || ignore_names.iter().any(|n| n.as_str() == name) {
                return false;
            }
            // Nested repositories are separate registrations, not part of this one.
            let is_dir = entry.file_type().is_some_and(|t| t.is_dir());
            if let Some(r) = &restriction
                && entry.path() != filter_root
                && !relative(&filter_root, entry.path()).is_some_and(|rel| r.allows(&rel, is_dir))
            {
                return false;
            }
            if is_dir && entry.path() != nested_root && entry.path().join(".git").exists() {
                nested_counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return false;
            }
            true
        })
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

    #[test]
    fn secret_name_rules() {
        for s in [
            ".env",
            ".ENV.production",
            "prod.key",
            "cert.p12",
            "terraform.tfstate",
            ".git-credentials",
        ] {
            assert!(is_secret_file(s), "{s}");
        }
        for s in [
            ".env.example",
            "keys.ts",
            "environment.ts",
            "monkey.ts",
            "README.md",
            "key.json",
        ] {
            assert!(!is_secret_file(s), "{s}");
        }
    }
}
