//! Credential redaction for values that may be displayed, logged or stored.

/// Remove credentials from a Git remote URL.
///
/// * `http(s)://` / `ftp(s)://` URLs: the entire userinfo is removed, because
///   access tokens are commonly passed as the user name.
/// * Other schemes (e.g. `ssh://git@host`): only a password component is removed.
/// * scp-like `user@host:path` and local paths are returned unchanged
///   (they cannot carry a password).
pub fn redact_url(url: &str) -> String {
    let Some(scheme_end) = url.find("://") else {
        return url.to_owned();
    };
    let scheme = url[..scheme_end].to_ascii_lowercase();
    let rest = &url[scheme_end + 3..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let Some(at) = authority.rfind('@') else {
        return url.to_owned();
    };
    let userinfo = &authority[..at];
    let host = &authority[at + 1..];
    let tail = &rest[authority_end..];
    let prefix = &url[..scheme_end + 3];
    if matches!(scheme.as_str(), "http" | "https" | "ftp" | "ftps") {
        format!("{prefix}{host}{tail}")
    } else if let Some(colon) = userinfo.find(':') {
        format!("{prefix}{}@{host}{tail}", &userinfo[..colon])
    } else {
        url.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::redact_url;

    #[test]
    fn strips_https_userinfo() {
        assert_eq!(
            redact_url("https://user:ghp_secret@github.com/o/r.git"),
            "https://github.com/o/r.git"
        );
        assert_eq!(
            redact_url("https://ghp_token@github.com/o/r"),
            "https://github.com/o/r"
        );
        assert_eq!(redact_url("HTTPS://a:b@h"), "HTTPS://h");
    }

    #[test]
    fn strips_password_only_for_other_schemes() {
        assert_eq!(redact_url("ssh://git:pw@host/x"), "ssh://git@host/x");
        assert_eq!(redact_url("ssh://git@host/x"), "ssh://git@host/x");
    }

    #[test]
    fn leaves_safe_urls_untouched() {
        for u in [
            "git@github.com:o/r.git",
            "https://github.com/o/r.git",
            "/srv/git/repo.git",
            "file:///srv/repo",
            "https://github.com/o/r@v1",
        ] {
            assert_eq!(redact_url(u), u);
        }
    }
}
