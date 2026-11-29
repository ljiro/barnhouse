//! Detection of credential-like text in content Barnhouse would store
//! (memories, events). Detection is conservative and pattern-based: it
//! prevents obvious leaks, it does not prove text is secret-free.

use std::sync::OnceLock;

use regex::Regex;

/// A secret-like pattern found in text (the matched text is never returned).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SecretFinding {
    pub kind: &'static str,
}

fn patterns() -> &'static [(&'static str, Regex)] {
    static PATTERNS: OnceLock<Vec<(&'static str, Regex)>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        [
            ("private key", r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----"),
            ("AWS access key", r"\b(AKIA|ASIA)[0-9A-Z]{16}\b"),
            ("GitHub token", r"\b(gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{30,})\b"),
            ("Slack token", r"\bxox[abposr]-[A-Za-z0-9-]{10,}"),
            ("API secret key", r"\b(sk|rk)[-_](live[-_]|test[-_]|proj-)?[A-Za-z0-9_-]{20,}"),
            ("Google API key", r"\bAIza[0-9A-Za-z_-]{35}\b"),
            ("JSON Web Token", r"\beyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}"),
            (
                "credential assignment",
                r#"(?i)(password|passwd|secret|api[_-]?key|access[_-]?token|auth[_-]?token)\s*[:=]\s*["']?[^\s"'<>{}$]{8,}"#,
            ),
            ("URL with credentials", r"(?i)\b[a-z][a-z0-9+.-]*://[^/\s:@]+:[^/\s@]+@"),
        ]
        .into_iter()
        .filter_map(|(kind, re)| Regex::new(re).ok().map(|r| (kind, r)))
        .collect()
    })
}

/// Kinds of credential-like content found in `text` (deduplicated).
pub fn find_secrets(text: &str) -> Vec<SecretFinding> {
    patterns()
        .iter()
        .filter(|(_, re)| re.is_match(text))
        .map(|(kind, _)| SecretFinding { kind })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(text: &str) -> Vec<&'static str> {
        find_secrets(text).into_iter().map(|f| f.kind).collect()
    }

    #[test]
    fn all_patterns_compile() {
        assert_eq!(patterns().len(), 9);
    }

    /// Test tokens are assembled at runtime so no credential-shaped literal
    /// appears in the source (secret scanners would flag it).
    fn token(parts: &[&str]) -> String {
        parts.concat()
    }

    #[test]
    fn detects_common_credentials() {
        let cases = [
            (
                token(&["-----BEGIN RSA PRIV", "ATE KEY-----\nMIIE"]),
                "private key",
            ),
            (
                token(&["key AKIA", "ABCDEFGHIJKLMNOP here"]),
                "AWS access key",
            ),
            (
                token(&["gh", "p_", "abcdefghijklmnopqrstuvwxyz0123456789"]),
                "GitHub token",
            ),
            (
                token(&["xox", "b-", "1234567890-abcdefghij"]),
                "Slack token",
            ),
            (
                token(&["sk", "_live_", "abcdefghijklmnopqrstuvwx"]),
                "API secret key",
            ),
            (
                token(&["AIza", "SyA1234567890abcdefghijklmnopqrstuv"]),
                "Google API key",
            ),
            (
                token(&[
                    "eyJhbGciOiJIUzI1NiJ9",
                    ".",
                    "eyJzdWIiOiIxMjM0NTY3ODkwIn0",
                    ".",
                    "dozjgNryP4J3jVmNHl0w5N",
                ]),
                "JSON Web Token",
            ),
            (
                token(&["DB_PASSWORD=", "hunter2hunter2"]),
                "credential assignment",
            ),
            (
                token(&["api_key: '", "abcd1234efgh5678'"]),
                "credential assignment",
            ),
            (
                token(&["https://bob:", "pa55word@example.com/repo"]),
                "URL with credentials",
            ),
        ];
        for (text, kind) in &cases {
            assert!(kinds(text).contains(kind), "{text:?} -> {:?}", kinds(text));
        }
    }

    #[test]
    fn ignores_ordinary_engineering_text() {
        for text in [
            "Use the password reset flow in auth-service; tokens expire after 15 minutes.",
            "The API key is read from the ANTHROPIC_API_KEY environment variable.",
            "password: ${DB_PASSWORD}",
            "secret = <redacted>",
            "Call https://api.example.com/v1/users with a bearer token.",
            "UserService.find returns undefined for unknown ids.",
            "sk-short",
        ] {
            assert!(kinds(text).is_empty(), "{text:?} -> {:?}", kinds(text));
        }
    }
}
