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

/// Invisible and direction-changing characters that make a path or a name
/// read differently from what it is (zero-width and bidirectional controls,
/// word joiners and invisible operators, the byte order mark, tag characters).
fn is_deceptive(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{061C}'
            | '\u{115F}'
            | '\u{1160}'
            | '\u{180B}'..='\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{3164}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{E0000}'..='\u{E007F}'
            | '\u{E0100}'..='\u{E01EF}'
    )
}

/// `text` with every invisible or direction-changing character (see
/// [`is_deceptive`]: soft hyphen, combining grapheme joiner, Arabic letter
/// mark, Hangul fillers, Mongolian free variation selectors, U+200B–U+200F,
/// U+202A–U+202E, U+2060–U+206F, variation selectors, U+FEFF, interlinear
/// annotation marks, tag characters) written out as `\u{XXXX}`
/// (uppercase hex), so a name such as `a<RLO>b` is shown as it is. Text
/// without such characters is returned unchanged. Does not touch line
/// breaks: use it after [`one_line`] (see [`untrusted_line`]).
#[must_use]
pub fn visible(text: &str) -> Cow<'_, str> {
    if !text.chars().any(is_deceptive) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if is_deceptive(c) {
            out.push_str(&format!("\\u{{{:X}}}", c as u32));
        } else {
            out.push(c);
        }
    }
    Cow::Owned(out)
}

/// A text from an untrusted place (a path, a name, a parser message) for a
/// terminal or an agent: on one line, invisible characters written out, at
/// most 300 characters.
#[must_use]
pub fn untrusted_line(text: &str) -> String {
    truncate_chars(&visible(&one_line(text)), 300).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_writes_out_invisible_and_direction_changing_characters() {
        assert_eq!(visible("a\u{202E}b"), "a\\u{202E}b");
        assert_eq!(
            visible("\u{200B}\u{200F}\u{FEFF}"),
            "\\u{200B}\\u{200F}\\u{FEFF}"
        );
        assert_eq!(visible("\u{2066}x\u{2069}"), "\\u{2066}x\\u{2069}");
        assert_eq!(visible("\u{2060}\u{2064}"), "\\u{2060}\\u{2064}");
        assert_eq!(visible("\u{E0041}\u{E007F}"), "\\u{E0041}\\u{E007F}");
        assert_eq!(visible("\u{202A}\u{202D}"), "\\u{202A}\\u{202D}");
        // Added in 42C8a round 2: the whole U+2060..=U+206F block (U+2065 is unassigned,
        // U+206A..=U+206F are deprecated format controls), the Arabic letter mark and more.
        assert_eq!(
            visible("\u{2065}\u{206A}\u{206F}"),
            "\\u{2065}\\u{206A}\\u{206F}"
        );
        assert_eq!(visible("\u{061C}"), "\\u{61C}");
        for c in [
            '\u{00AD}',
            '\u{034F}',
            '\u{115F}',
            '\u{1160}',
            '\u{180B}',
            '\u{180E}',
            '\u{3164}',
            '\u{FE00}',
            '\u{FE0F}',
            '\u{FFA0}',
            '\u{FFF9}',
            '\u{FFFB}',
            '\u{E0100}',
            '\u{E01EF}',
        ] {
            assert_eq!(
                visible(&c.to_string()),
                format!("\\u{{{:X}}}", c as u32),
                "{c:?}"
            );
        }
        // The ends of every range are covered, the characters just outside are not.
        for c in [
            '\u{00AC}',
            '\u{00AE}',
            '\u{034E}',
            '\u{0350}',
            '\u{061B}',
            '\u{061D}',
            '\u{115E}',
            '\u{1161}',
            '\u{180A}',
            '\u{180F}',
            '\u{200A}',
            '\u{2010}',
            '\u{2029}',
            '\u{202F}',
            '\u{205F}',
            '\u{2070}',
            '\u{3163}',
            '\u{3165}',
            '\u{FDFF}',
            '\u{FE10}',
            '\u{FEFE}',
            '\u{FF9F}',
            '\u{FFA1}',
            '\u{FFF8}',
            '\u{FFFC}',
            '\u{DFFFF}',
            '\u{E0080}',
            '\u{E00FF}',
            '\u{E01F0}',
        ] {
            assert!(matches!(visible(&c.to_string()), Cow::Borrowed(_)), "{c:?}");
        }
        assert!(matches!(visible("plain ünï 日本"), Cow::Borrowed(_)));
        // `one_line` is unchanged by this: newlines are its job.
        assert_eq!(one_line("a\u{202E}b"), "a\u{202E}b");
    }

    #[test]
    fn untrusted_line_is_one_line_visible_and_capped() {
        let line = untrusted_line("a\n\u{1b}[0m\u{202E}b");
        assert_eq!(line, "a [0m\\u{202E}b");
        assert_eq!(untrusted_line(&"x".repeat(400)).chars().count(), 300);
        assert_eq!(untrusted_line("plain"), "plain");
    }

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
