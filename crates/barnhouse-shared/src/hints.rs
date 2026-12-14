//! Wording for errors that tell the caller what to do next.

const MAX_LISTED: usize = 20;

/// `repository `x` <problem>` followed by the registered ids (sorted, at most
/// 20) and, when one id contains the given text or the reverse, a suggestion.
#[must_use]
pub fn unknown_repository<'a>(
    given: &str,
    problem: &str,
    registered: impl IntoIterator<Item = &'a str>,
) -> String {
    let mut ids: Vec<&str> = registered.into_iter().collect();
    ids.sort_unstable();
    ids.dedup();
    let mut out = format!("repository `{given}` {problem}");
    if ids.is_empty() {
        out.push_str("; none registered");
        return out;
    }
    let shown: Vec<&str> = ids.iter().copied().take(MAX_LISTED).collect();
    out.push_str("; registered: ");
    out.push_str(&shown.join(", "));
    if ids.len() > MAX_LISTED {
        out.push('…');
    }
    let g = given.to_lowercase();
    if !g.is_empty()
        && let Some(close) = ids.iter().find(|id| {
            let i = id.to_lowercase();
            i.contains(&g) || g.contains(&i)
        })
    {
        out.push_str(&format!("; did you mean `{close}`?"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_sorted_and_suggests() {
        let m = unknown_repository("web", "is not registered", ["zeta", "web-app", "api"]);
        assert_eq!(
            m,
            "repository `web` is not registered; registered: api, web-app, zeta; did you mean `web-app`?"
        );
    }

    #[test]
    fn caps_the_list() {
        let ids: Vec<String> = (0..25).map(|i| format!("r{i:02}")).collect();
        let m = unknown_repository("x", "is not registered", ids.iter().map(String::as_str));
        assert!(m.contains("r19…"), "{m}");
        assert!(!m.contains("r20"), "{m}");
        assert!(!m.contains("did you mean"), "{m}");
    }

    #[test]
    fn none_registered() {
        assert_eq!(
            unknown_repository("x", "is not registered", []),
            "repository `x` is not registered; none registered"
        );
    }
}
