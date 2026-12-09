//! The part of a long symbol shown around the task's words
//! (`context.centred_snippets`, ADR 0043).

/// Leading lines always kept: the signature.
const SIGNATURE_LINES: usize = 3;

/// `shown` lines of a symbol: its first [`SIGNATURE_LINES`] and the window
/// holding the most distinct task words, with the left-out line ranges
/// named. `None` when the first `shown` lines already hold as many words,
/// so the caller shows them as before. `words` are lowercase; `range` is
/// the symbol's 1-based line range, and `text` starts at its first line.
pub(super) fn centred(
    text: &str,
    range: Option<(u32, u32)>,
    words: &[String],
    shown: usize,
) -> Option<String> {
    let lines: Vec<&str> = text.trim_end().lines().collect();
    let (start, end) = range?;
    if lines.len() <= shown || shown <= SIGNATURE_LINES {
        return None;
    }
    // Which words each line holds, one bit per word.
    let held: Vec<u64> = lines
        .iter()
        .map(|line| {
            let line = line.to_lowercase();
            words
                .iter()
                .take(64)
                .enumerate()
                .filter(|(_, w)| line.contains(w.as_str()))
                .fold(0, |mask, (i, _)| mask | 1 << i)
        })
        .collect();
    let union = |slice: &[u64]| slice.iter().fold(0u64, |a, b| a | b);
    let signature = union(&held[..SIGNATURE_LINES]);
    let width = shown - SIGNATURE_LINES;
    let last = lines.len() - width;
    let score = |at: usize| (signature | union(&held[at..at + width])).count_ones();
    // The earliest of the best windows.
    let mut best = SIGNATURE_LINES;
    for at in SIGNATURE_LINES + 1..=last {
        if score(at) > score(best) {
            best = at;
        }
    }
    let head = union(&held[..shown]);
    if score(best) <= head.count_ones() {
        return None;
    }
    // Put the words the first lines lack in the middle, unless that would
    // lose another.
    let new: Vec<usize> = (best..best + width)
        .filter(|&i| held[i] & !head != 0)
        .collect();
    if let (Some(&first), Some(&final_)) = (new.first(), new.last()) {
        let middle = (first + final_) / 2;
        let at = middle
            .saturating_sub(width / 2)
            .clamp(SIGNATURE_LINES, last);
        if score(at) == score(best) {
            best = at;
        }
    }
    let number = |index: usize| start + u32::try_from(index).unwrap_or(u32::MAX - start);
    let mut out: Vec<String> = lines[..SIGNATURE_LINES]
        .iter()
        .map(|l| (*l).to_owned())
        .collect();
    if best > SIGNATURE_LINES {
        out.push(format!(
            "… lines {}–{} not shown",
            number(SIGNATURE_LINES),
            number(best - 1)
        ));
    }
    out.extend(lines[best..best + width].iter().map(|l| (*l).to_owned()));
    if number(best + width) <= end {
        out.push(format!("… lines {}–{end} not shown", number(best + width)));
    }
    Some(out.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(lines: usize, at: &[(usize, &str)]) -> String {
        (0..lines)
            .map(|i| {
                at.iter()
                    .find(|(n, _)| *n == i)
                    .map_or_else(|| format!("line {i}"), |(_, text)| (*text).to_owned())
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn words(w: &[&str]) -> Vec<String> {
        w.iter().map(|w| (*w).to_owned()).collect()
    }

    #[test]
    fn centres_on_a_match_past_the_first_lines() {
        let text = body(100, &[(0, "class Client {"), (60, "  retryDelay() {")]);
        let got = centred(&text, Some((11, 110)), &words(&["client", "retry"]), 15).unwrap();
        let got: Vec<&str> = got.lines().collect();
        assert_eq!(got[0], "class Client {");
        assert_eq!(got[3], "… lines 14–64 not shown");
        // Line 60 of the symbol is in the middle of the 12-line window.
        assert_eq!(got[4], "line 54");
        assert_eq!(got[10], "  retryDelay() {");
        assert_eq!(got[16], "… lines 77–110 not shown");
        assert_eq!(got.len(), 17);
    }

    #[test]
    fn keeps_the_first_lines_without_a_better_window() {
        let text = body(100, &[(1, "retry"), (60, "retry")]);
        assert_eq!(centred(&text, Some((1, 100)), &words(&["retry"]), 15), None);
        assert_eq!(
            centred(&text, Some((1, 100)), &words(&["absent"]), 15),
            None
        );
        // Short enough to be shown whole.
        assert_eq!(centred("a\nb", Some((1, 2)), &words(&["b"]), 15), None);
    }

    #[test]
    fn a_match_at_the_end_has_no_trailing_marker() {
        let text = body(40, &[(39, "Retry")]);
        let got = centred(&text, Some((1, 40)), &words(&["retry"]), 15).unwrap();
        assert!(got.ends_with("\nRetry"), "{got}");
        assert!(got.contains("… lines 4–28 not shown"), "{got}");
    }
}
