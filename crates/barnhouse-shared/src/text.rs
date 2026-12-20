//! Small text helpers shared by hooks, packets and activity records.

use std::borrow::Cow;

/// Characters that could start a new line or otherwise act as markup
/// when a stored value (title, path) is put into text for an agent.
fn breaks_line(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')
}

/// `text` on one line: each run of control characters (newlines, tabs,
/// Unicode line/paragraph separators) becomes one space, so a planted
/// title or file name cannot add lines to hook text. Values without such
/// characters are returned unchanged.
#[must_use]
pub fn one_line(text: &str) -> Cow<'_, str> {
    if !text.chars().any(breaks_line) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut in_run = false;
    for c in text.chars() {
        if breaks_line(c) {
            if !in_run {
                out.push(' ');
            }
            in_run = true;
        } else {
            out.push(c);
            in_run = false;
        }
    }
    Cow::Owned(out)
}

/// `text` if it has at most `max` characters; otherwise its first
/// `max - 1` characters and `…`, so the result is at most `max`
/// characters long (the ellipsis counts towards the limit). Counts
/// `char`s, not bytes; does not trim whitespace.
#[must_use]
pub fn truncate_chars(text: &str, max: usize) -> Cow<'_, str> {
    if text.chars().count() <= max {
        return Cow::Borrowed(text);
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_line_flattens_control_characters() {
        assert_eq!(one_line("a\nb"), "a b");
        assert_eq!(one_line("a\r\nb"), "a b");
        assert_eq!(one_line("a\tb"), "a b");
        assert_eq!(one_line("a\x1b[31mb"), "a [31mb");
        assert_eq!(one_line("a\0b"), "a b");
        assert_eq!(one_line("a\u{2028}b\u{2029}c"), "a b c");
        assert_eq!(one_line("a\n\n\t\x1bb"), "a b");
        assert!(matches!(one_line("plain ünï"), Cow::Borrowed(_)));
    }

    #[test]
    fn truncate_counts_chars_and_includes_the_ellipsis() {
        assert_eq!(truncate_chars("abc", 3), "abc");
        assert_eq!(truncate_chars("abcd", 3), "ab…");
        assert_eq!(truncate_chars("ééééé", 5), "ééééé");
        assert_eq!(truncate_chars("éééééé", 5), "éééé…");
        assert_eq!(truncate_chars("", 0), "");
        assert_eq!(truncate_chars("a", 0), "…");
        assert!(matches!(truncate_chars("ab", 2), Cow::Borrowed(_)));
    }
}
