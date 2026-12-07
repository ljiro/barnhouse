//! Path conventions shared by services.

/// Test sources: a `test`/`tests`/`__tests__`/`spec`/`e2e`/`testdata`
/// directory, or a `.test.` / `.spec.` / Go `_test.go` file name.
pub(crate) fn is_test_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.split('/').any(|s| {
        matches!(
            s,
            "test" | "tests" | "__tests__" | "spec" | "specs" | "e2e" | "test-d" | "testdata"
        )
    }) || lower.ends_with("_test.go")
        || lower.contains(".test.")
        || lower.contains(".spec.")
        || lower.contains(".test-d.")
}
