//! Whether Git attributes let a content change stay out of `git status`.
//!
//! Git compares a file with its index through the *clean* conversion, so two
//! different contents that clean to the same blob can both count as
//! unchanged. Which conversions matter:
//!
//! * `filter` (any driver, e.g. Git LFS), `ident` and
//!   `working-tree-encoding` can hide arbitrary text.
//! * `text`, `eol`, `crlf` and `core.autocrlf` only turn CRLF into LF. They
//!   can hide carriage returns before newlines and nothing else, which
//!   changes no line number, name or search term, so they do not count.

/// Whether the text of an attributes file assigns a conversion that can hide
/// content. Errs towards `true`: patterns are not matched against files.
pub(crate) fn hides_content(attributes: &[u8]) -> bool {
    String::from_utf8_lossy(attributes).lines().any(|line| {
        let line = line.trim_start();
        // The first word is the pattern (or a macro's name).
        !line.starts_with('#')
            && line.split_ascii_whitespace().skip(1).any(|word| {
                let name = word.split_once('=').map_or(word, |(name, _)| name);
                matches!(name, "filter" | "ident" | "working-tree-encoding")
            })
    })
}

#[cfg(test)]
mod tests {
    use super::hides_content;

    #[test]
    fn only_conversions_that_can_hide_content_count() {
        for harmless in [
            "* text=auto eol=lf\n",
            "*.bat text eol=crlf\n*.png binary\n*.c crlf diff=cpp\n",
            "*.ts -filter -ident !working-tree-encoding\n",
            "# *.ts filter=x\nfilter linguist-vendored\n",
        ] {
            assert!(!hides_content(harmless.as_bytes()), "{harmless}");
        }
        for hiding in [
            "*.psd filter=lfs diff=lfs merge=lfs -text\n",
            "*.ts ident\n",
            "*.txt text working-tree-encoding=UTF-16\n",
            "[attr]stripped filter=strip\n",
        ] {
            assert!(hides_content(hiding.as_bytes()), "{hiding}");
        }
    }
}
