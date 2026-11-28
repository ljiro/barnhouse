//! Path scopes: resolve untrusted relative paths inside a trusted root.
//!
//! Used for every path that comes from configuration, MCP input or the index.
//! Defends against `..` traversal, absolute-path injection, NUL bytes and
//! symlinks that point outside the root.

use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ScopeError {
    #[error("path must not be empty")]
    Empty,
    #[error("path must not contain NUL bytes")]
    Nul,
    #[error("`{0}` must be relative to the scope root")]
    Absolute(String),
    #[error("`{0}` escapes the scope root")]
    Traversal(String),
    #[error("`{path}` resolves outside the scope root through a symlink")]
    SymlinkEscape { path: String },
    #[error("cannot resolve scope root {root}: {message}")]
    Root { root: String, message: String },
    #[error("cannot resolve `{path}`: {message}")]
    Io { path: String, message: String },
}

/// A canonical directory that untrusted relative paths are resolved against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathScope {
    root: PathBuf,
}

impl PathScope {
    pub fn new(root: &Path) -> Result<Self, ScopeError> {
        let root = std::fs::canonicalize(root).map_err(|e| ScopeError::Root {
            root: root.display().to_string(),
            message: e.to_string(),
        })?;
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Whether an absolute, canonical path lies inside this scope.
    pub fn contains(&self, canonical: &Path) -> bool {
        canonical.starts_with(&self.root)
    }

    /// Resolve `relative` to an absolute path inside the scope.
    ///
    /// Existing path prefixes are canonicalized (following symlinks) and must
    /// stay within the root; non-existent trailing components are appended
    /// lexically (they cannot be symlinks because they do not exist).
    pub fn resolve(&self, relative: &str) -> Result<PathBuf, ScopeError> {
        if relative.is_empty() {
            return Err(ScopeError::Empty);
        }
        if relative.contains('\0') {
            return Err(ScopeError::Nul);
        }
        let rel = Path::new(relative);
        if rel.is_absolute() || rel.has_root() {
            return Err(ScopeError::Absolute(relative.to_owned()));
        }

        // Lexical normalization; any `..` that would climb above the root fails.
        let mut parts: Vec<&OsStr> = Vec::new();
        for c in rel.components() {
            match c {
                Component::Normal(p) => parts.push(p),
                Component::CurDir => {}
                Component::ParentDir => {
                    if parts.pop().is_none() {
                        return Err(ScopeError::Traversal(relative.to_owned()));
                    }
                }
                Component::RootDir | Component::Prefix(_) => {
                    return Err(ScopeError::Absolute(relative.to_owned()));
                }
            }
        }

        // Find the longest existing prefix and canonicalize it.
        let mut existing = self.root.clone();
        let mut consumed = 0;
        for part in &parts {
            let next = existing.join(part);
            match std::fs::symlink_metadata(&next) {
                Ok(_) => {
                    existing = std::fs::canonicalize(&next).map_err(|e| ScopeError::Io {
                        path: relative.to_owned(),
                        message: e.to_string(),
                    })?;
                    if !self.contains(&existing) {
                        return Err(ScopeError::SymlinkEscape {
                            path: relative.to_owned(),
                        });
                    }
                    consumed += 1;
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
                Err(e) => {
                    return Err(ScopeError::Io {
                        path: relative.to_owned(),
                        message: e.to_string(),
                    });
                }
            }
        }
        let mut resolved = existing;
        for part in &parts[consumed..] {
            resolved.push(part);
        }
        Ok(resolved)
    }

    /// Path of `canonical` relative to the root, using `/` separators.
    pub fn relative(&self, canonical: &Path) -> Option<String> {
        let rel = canonical.strip_prefix(&self.root).ok()?;
        let parts: Option<Vec<&str>> = rel.components().map(|c| c.as_os_str().to_str()).collect();
        Some(parts?.join("/"))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn scope() -> (tempfile::TempDir, PathScope) {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("root/src/lib")).unwrap();
        fs::write(tmp.path().join("root/src/lib/a.ts"), "x").unwrap();
        let s = PathScope::new(&tmp.path().join("root")).unwrap();
        (tmp, s)
    }

    #[test]
    fn resolves_existing_and_new_paths() {
        let (_t, s) = scope();
        assert_eq!(
            s.resolve("src/lib/a.ts").unwrap(),
            s.root().join("src/lib/a.ts")
        );
        assert_eq!(s.resolve("./src/./lib").unwrap(), s.root().join("src/lib"));
        assert_eq!(
            s.resolve("src/new/file.ts").unwrap(),
            s.root().join("src/new/file.ts")
        );
        assert_eq!(
            s.resolve("src/lib/../lib/a.ts").unwrap(),
            s.root().join("src/lib/a.ts")
        );
    }

    #[test]
    fn rejects_traversal_absolute_nul_and_empty() {
        let (_t, s) = scope();
        assert!(matches!(
            s.resolve("../outside"),
            Err(ScopeError::Traversal(_))
        ));
        assert!(matches!(
            s.resolve("src/../../x"),
            Err(ScopeError::Traversal(_))
        ));
        assert!(matches!(
            s.resolve("/etc/passwd"),
            Err(ScopeError::Absolute(_))
        ));
        assert!(matches!(s.resolve("a\0b"), Err(ScopeError::Nul)));
        assert!(matches!(s.resolve(""), Err(ScopeError::Empty)));
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_escapes_but_allows_internal_symlinks() {
        let (t, s) = scope();
        let outside = t.path().join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("secret"), "s").unwrap();
        std::os::unix::fs::symlink(&outside, s.root().join("escape")).unwrap();
        std::os::unix::fs::symlink(s.root().join("src"), s.root().join("alias")).unwrap();

        assert!(matches!(
            s.resolve("escape/secret"),
            Err(ScopeError::SymlinkEscape { .. })
        ));
        assert!(matches!(
            s.resolve("escape/not-yet-created"),
            Err(ScopeError::SymlinkEscape { .. })
        ));
        assert_eq!(
            s.resolve("alias/lib/a.ts").unwrap(),
            s.root().join("src/lib/a.ts")
        );
    }

    #[test]
    fn relative_round_trip() {
        let (_t, s) = scope();
        let abs = s.resolve("src/lib/a.ts").unwrap();
        assert_eq!(s.relative(&abs).as_deref(), Some("src/lib/a.ts"));
        assert_eq!(s.relative(Path::new("/elsewhere")), None);
    }
}
