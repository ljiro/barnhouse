//! Search terms from a natural-language task description.

/// Words that carry no retrieval signal in engineering tasks.
const STOPWORDS: &[&str] = &[
    "the",
    "and",
    "for",
    "with",
    "that",
    "this",
    "from",
    "into",
    "onto",
    "when",
    "then",
    "than",
    "are",
    "was",
    "were",
    "will",
    "would",
    "should",
    "could",
    "can",
    "must",
    "need",
    "needs",
    "have",
    "has",
    "had",
    "not",
    "but",
    "all",
    "any",
    "each",
    "every",
    "our",
    "your",
    "their",
    "its",
    "how",
    "what",
    "where",
    "which",
    "who",
    "why",
    "there",
    "here",
    "also",
    "use",
    "using",
    "add",
    "adds",
    "adding",
    "fix",
    "fixes",
    "fixing",
    "change",
    "changes",
    "update",
    "updates",
    "make",
    "makes",
    "implement",
    "implements",
    "support",
    "new",
    "existing",
    "code",
    "file",
    "files",
    "please",
    "so",
    "it",
    "to",
    "of",
    "in",
    "on",
    "an",
    "a",
    "be",
    "is",
    "or",
    "by",
    "as",
    "at",
    "we",
    "us",
    "do",
    "does",
    "via",
    "should",
    "about",
    "after",
    "before",
    "only",
];

/// Maximum distinct terms used for retrieval.
pub const MAX_TERMS: usize = 12;
const MIN_TERM_CHARS: usize = 3;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Terms {
    /// Lowercase words and identifier parts, first-seen order, deduplicated.
    pub words: Vec<String>,
    /// Identifier-looking tokens as written (`UserService`, `fetch_user`).
    pub identifiers: Vec<String>,
}

/// Split an identifier into lowercase parts (`fetchUserById` → fetch, user, by, id).
fn identifier_parts(token: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let chars: Vec<char> = token.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c == '_' || c == '-' || c == '.' {
            if !current.is_empty() {
                parts.push(std::mem::take(&mut current));
            }
            continue;
        }
        let boundary = i > 0
            && c.is_uppercase()
            && (chars[i - 1].is_lowercase()
                || chars[i - 1].is_ascii_digit()
                || chars.get(i + 1).is_some_and(|n| n.is_lowercase())
                    && chars[i - 1].is_uppercase());
        if boundary && !current.is_empty() {
            parts.push(std::mem::take(&mut current));
        }
        current.extend(c.to_lowercase());
    }
    if !current.is_empty() {
        parts.push(current);
    }
    parts
}

fn is_identifier(token: &str) -> bool {
    let has_inner_upper =
        token.chars().skip(1).any(char::is_uppercase) && token.chars().any(char::is_lowercase);
    has_inner_upper || token.contains('_') || token.contains('.')
}

pub fn extract_terms(text: &str) -> Terms {
    let mut terms = Terms::default();
    let push_word = |w: String, terms: &mut Terms| {
        if w.chars().count() >= MIN_TERM_CHARS
            && !STOPWORDS.contains(&w.as_str())
            && !w.chars().all(|c| c.is_ascii_digit())
            && !terms.words.contains(&w)
            && terms.words.len() < MAX_TERMS
        {
            terms.words.push(w);
        }
    };
    for raw in text.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.' || c == '-')) {
        let token = raw.trim_matches(|c| c == '.' || c == '-' || c == '_');
        if token.is_empty() {
            continue;
        }
        if is_identifier(token) {
            if !terms.identifiers.iter().any(|i| i == token) {
                terms.identifiers.push(token.to_owned());
            }
            // The whole identifier first (exact symbol hits), then its parts.
            push_word(token.to_lowercase(), &mut terms);
            for part in identifier_parts(token) {
                push_word(part, &mut terms);
            }
        } else if token.contains('-') {
            for part in token.split('-') {
                push_word(part.to_lowercase(), &mut terms);
            }
        } else {
            push_word(token.to_lowercase(), &mut terms);
        }
    }
    terms
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_words_and_identifiers() {
        let t = extract_terms(
            "Add pagination to the users API in UserService.findAll and fetch_user_by_id",
        );
        assert_eq!(
            t.identifiers,
            vec!["UserService.findAll", "fetch_user_by_id"]
        );
        assert!(t.words.starts_with(&[
            "pagination".to_owned(),
            "users".to_owned(),
            "api".to_owned()
        ]));
        for w in [
            "userservice.findall",
            "user",
            "service",
            "find",
            "fetch_user_by_id",
            "fetch",
        ] {
            assert!(
                t.words.contains(&w.to_owned()),
                "{w} missing from {:?}",
                t.words
            );
        }
        assert!(!t.words.contains(&"add".to_owned()) && !t.words.contains(&"the".to_owned()));
    }

    #[test]
    fn splits_camel_case_and_acronyms() {
        assert_eq!(
            identifier_parts("fetchUserById"),
            vec!["fetch", "user", "by", "id"]
        );
        assert_eq!(identifier_parts("HTTPServer"), vec!["http", "server"]);
        assert_eq!(identifier_parts("parseJSON2"), vec!["parse", "json2"]);
    }

    #[test]
    fn bounded_and_deduplicated() {
        let text = (0..40)
            .map(|i| format!("word{i} word{i}"))
            .collect::<Vec<_>>()
            .join(" ");
        let t = extract_terms(&text);
        assert_eq!(t.words.len(), MAX_TERMS);
        assert!(extract_terms("a an to 42 12345").words.is_empty());
        assert_eq!(
            extract_terms("auth-service tokens").words,
            vec!["auth", "service", "tokens"]
        );
    }
}
