//! Path rules shared by the indexer and Git history: which repository paths
//! are valid and which file names look like they hold secrets.

/// A repository-relative, `/`-separated path without `.`/`..` segments.
pub fn is_valid_relative_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.contains('\0')
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_path_rules() {
        for p in ["a.rs", "-x", "a b/c", ".env", "src/lib.rs"] {
            assert!(is_valid_relative_path(p), "{p:?}");
        }
        for p in ["", "/abs", "a\\b", "a//b", "./a", "a/..", "a/", "a\0b"] {
            assert!(!is_valid_relative_path(p), "{p:?}");
        }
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
