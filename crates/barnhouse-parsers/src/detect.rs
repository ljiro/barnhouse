use barnhouse_domain::Language;

/// Detect a file's language from its (repository-relative) path.
pub fn detect_language(path: &str) -> Language {
    let name = path.rsplit('/').next().unwrap_or(path);
    let lower = name.to_ascii_lowercase();
    match lower.as_str() {
        "dockerfile" | "makefile" => return Language::Other,
        // The module path resolves imports of the repository's own packages.
        "go.mod" => return Language::Go,
        _ => {}
    }
    let ext = match lower.rsplit_once('.') {
        Some((_, ext)) => ext,
        None => return Language::Other,
    };
    match ext {
        "ts" | "tsx" | "mts" | "cts" => Language::TypeScript,
        "js" | "jsx" | "mjs" | "cjs" => Language::JavaScript,
        "py" | "pyi" => Language::Python,
        "go" => Language::Go,
        "rs" => Language::Rust,
        "java" => Language::Java,
        "cs" => Language::CSharp,
        "php" => Language::Php,
        "c" | "h" => Language::C,
        "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" => Language::Cpp,
        "json" | "jsonc" => Language::Json,
        "yaml" | "yml" => Language::Yaml,
        "toml" => Language::Toml,
        "md" | "mdx" | "markdown" => Language::Markdown,
        "html" | "htm" => Language::Html,
        "css" | "scss" | "sass" | "less" => Language::Css,
        "sh" | "bash" | "zsh" => Language::Shell,
        "sql" => Language::Sql,
        _ => Language::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_common_languages() {
        let cases = [
            ("src/a.ts", Language::TypeScript),
            ("src/App.TSX", Language::TypeScript),
            ("types/index.d.ts", Language::TypeScript),
            ("lib/x.mjs", Language::JavaScript),
            ("a.jsx", Language::JavaScript),
            ("main.py", Language::Python),
            ("cmd/main.go", Language::Go),
            ("go.mod", Language::Go),
            ("go.sum", Language::Other),
            ("src/lib.rs", Language::Rust),
            ("A.java", Language::Java),
            ("B.cs", Language::CSharp),
            ("x.php", Language::Php),
            ("x.h", Language::C),
            ("x.hpp", Language::Cpp),
            ("package.json", Language::Json),
            ("README.md", Language::Markdown),
            ("Dockerfile", Language::Other),
            ("LICENSE", Language::Other),
            (".eslintrc", Language::Other),
        ];
        for (path, lang) in cases {
            assert_eq!(detect_language(path), lang, "{path}");
        }
    }
}
