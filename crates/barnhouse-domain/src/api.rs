//! HTTP route patterns shared by endpoint and consumer extraction.

/// Normalize a route or URL path to a comparable pattern.
///
/// * Strips scheme/host, query string and fragment, and trailing slashes.
/// * Parameter segments (`:id`, `{id}`, `[id]`, `<id>`, `<int:id>`, `*`, `{}`)
///   become `{}`.
///
/// Returns `None` if the input does not look like a path.
pub fn normalize_route(raw: &str) -> Option<String> {
    let mut path = raw.trim();
    if let Some(rest) = path
        .strip_prefix("https://")
        .or_else(|| path.strip_prefix("http://"))
    {
        path = rest.find('/').map_or("/", |i| &rest[i..]);
    }
    let path = path.split(['?', '#']).next().unwrap_or("");
    if !path.starts_with('/') {
        return None;
    }
    let segments: Vec<&str> = path
        .split('/')
        .filter(|s| !s.is_empty())
        .map(|s| {
            let param = s.starts_with(':')
                || (s.starts_with('{') && s.ends_with('}'))
                || (s.starts_with('[') && s.ends_with(']'))
                || (s.starts_with('<') && s.ends_with('>'))
                || s == "*";
            if param { "{}" } else { s }
        })
        .collect();
    Some(format!("/{}", segments.join("/")))
}

/// Whether two normalized patterns can refer to the same route.
pub fn routes_match(a: &str, b: &str) -> bool {
    let sa: Vec<&str> = a.split('/').collect();
    let sb: Vec<&str> = b.split('/').collect();
    sa.len() == sb.len()
        && sa
            .iter()
            .zip(&sb)
            .all(|(x, y)| x == y || *x == "{}" || *y == "{}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_routes() {
        assert_eq!(normalize_route("/users/:id").as_deref(), Some("/users/{}"));
        assert_eq!(
            normalize_route("/users/{id}/").as_deref(),
            Some("/users/{}")
        );
        assert_eq!(normalize_route("/a/[slug]?x=1#h").as_deref(), Some("/a/{}"));
        assert_eq!(
            normalize_route("https://api.example.com/v1/users").as_deref(),
            Some("/v1/users")
        );
        assert_eq!(normalize_route("/").as_deref(), Some("/"));
        assert_eq!(
            normalize_route("/users/<int:user_id>").as_deref(),
            Some("/users/{}")
        );
        assert_eq!(normalize_route("users"), None);
    }

    #[test]
    fn matches_parameters_and_literals() {
        assert!(routes_match("/api/users/{}", "/api/users/{}"));
        assert!(routes_match("/api/users/{}", "/api/users/me"));
        assert!(!routes_match("/api/users", "/api/users/{}"));
        assert!(!routes_match("/api/users/{}", "/api/orders/{}"));
    }
}
