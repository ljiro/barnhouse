//! Module specifier classification and relative-import resolution for
//! TypeScript/JavaScript, following Node/TypeScript conventions:
//! extension probing, `index` files, and `.js` specifiers that refer to
//! `.ts` sources (TypeScript ESM style).
//!
//! Resolution is lexical against the set of files in a snapshot; it never
//! reads the filesystem. Path aliases (`tsconfig` `paths`), package
//! `exports` maps and workspace packages are **not** resolved here.

use std::collections::BTreeSet;

/// What a module specifier refers to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpecifierKind {
    /// `./x`, `../y`, `.` or `..`.
    Relative,
    /// A bare package import; carries the package name (`react`, `@acme/ui`).
    Package(String),
    /// `node:fs` or another `scheme:` builtin/URL import.
    Builtin(String),
    /// Absolute paths, aliases such as `@/x` or `~/x`, and anything else.
    Other,
}

pub fn classify(specifier: &str) -> SpecifierKind {
    let s = specifier.trim();
    if s == "." || s == ".." || s.starts_with("./") || s.starts_with("../") {
        return SpecifierKind::Relative;
    }
    if s.is_empty()
        || s.starts_with('/')
        || s.starts_with("@/")
        || s.starts_with('~')
        || s.starts_with('#')
    {
        return SpecifierKind::Other;
    }
    if let Some((scheme, _)) = s.split_once(':') {
        if !scheme.is_empty()
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '+')
        {
            return SpecifierKind::Builtin(s.to_owned());
        }
        return SpecifierKind::Other;
    }
    let mut parts = s.split('/');
    let first = parts.next().unwrap_or_default();
    let name = if first.starts_with('@') {
        match parts.next() {
            Some(second) if !second.is_empty() && first.len() > 1 => format!("{first}/{second}"),
            _ => return SpecifierKind::Other,
        }
    } else {
        first.to_owned()
    };
    SpecifierKind::Package(name)
}

/// Extensions probed (in order) for an extensionless specifier.
const PROBE_EXTENSIONS: &[&str] = &[
    ".ts", ".tsx", ".d.ts", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs", ".json",
];

/// `.js`-family specifiers that may refer to TypeScript sources.
const JS_TO_TS: &[(&str, &[&str])] = &[
    (".js", &[".ts", ".tsx"]),
    (".jsx", &[".tsx"]),
    (".mjs", &[".mts"]),
    (".cjs", &[".cts"]),
];

/// Lexically join `base_dir` and `relative`; `None` if the result would
/// escape the repository root.
fn join_within_root(base_dir: &str, relative: &str) -> Option<String> {
    let mut parts: Vec<&str> = base_dir.split('/').filter(|p| !p.is_empty()).collect();
    for segment in relative.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    Some(parts.join("/"))
}

/// Resolve a relative `specifier` imported from `importer` (both
/// repository-relative, `/`-separated) against the snapshot's `files`.
pub fn resolve_relative(
    importer: &str,
    specifier: &str,
    files: &BTreeSet<String>,
) -> Option<String> {
    if classify(specifier) != SpecifierKind::Relative {
        return None;
    }
    let base_dir = importer.rsplit_once('/').map_or("", |(dir, _)| dir);
    let target = join_within_root(base_dir, specifier)?;
    let exists = |p: &str| (!p.is_empty() && files.contains(p)).then(|| p.to_owned());

    if let Some(hit) = exists(&target) {
        return Some(hit);
    }
    for (js, ts_list) in JS_TO_TS {
        if let Some(stem) = target.strip_suffix(js) {
            for ts in *ts_list {
                if let Some(hit) = exists(&format!("{stem}{ts}")) {
                    return Some(hit);
                }
            }
        }
    }
    for ext in PROBE_EXTENSIONS {
        if let Some(hit) = exists(&format!("{target}{ext}")) {
            return Some(hit);
        }
    }
    let dir = target.trim_end_matches('/');
    for ext in PROBE_EXTENSIONS {
        let index = if dir.is_empty() {
            format!("index{ext}")
        } else {
            format!("{dir}/index{ext}")
        };
        if let Some(hit) = exists(&index) {
            return Some(hit);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(paths: &[&str]) -> BTreeSet<String> {
        paths.iter().map(|p| (*p).to_owned()).collect()
    }

    #[test]
    fn classifies_specifiers() {
        assert_eq!(classify("./a"), SpecifierKind::Relative);
        assert_eq!(classify("../a/b"), SpecifierKind::Relative);
        assert_eq!(classify(".."), SpecifierKind::Relative);
        assert_eq!(classify("react"), SpecifierKind::Package("react".into()));
        assert_eq!(
            classify("lodash/fp"),
            SpecifierKind::Package("lodash".into())
        );
        assert_eq!(
            classify("@acme/shared"),
            SpecifierKind::Package("@acme/shared".into())
        );
        assert_eq!(
            classify("@acme/shared/x/y"),
            SpecifierKind::Package("@acme/shared".into())
        );
        assert_eq!(
            classify("node:fs"),
            SpecifierKind::Builtin("node:fs".into())
        );
        assert_eq!(
            classify("https://cdn.example/x.js"),
            SpecifierKind::Builtin("https://cdn.example/x.js".into())
        );
        for other in [
            "@/components/x",
            "~/x",
            "/abs/x",
            "#internal",
            "@",
            "@scope",
            "",
        ] {
            assert_eq!(classify(other), SpecifierKind::Other, "{other}");
        }
    }

    #[test]
    fn resolves_with_extension_probing_and_index_files() {
        let f = files(&[
            "src/api/users.ts",
            "src/api/index.ts",
            "src/ui/Button.tsx",
            "src/types.d.ts",
            "src/lib/util.js",
            "src/data.json",
            "src/widgets/index.jsx",
            "index.ts",
        ]);
        let r = |from: &str, spec: &str| resolve_relative(from, spec, &f);
        assert_eq!(
            r("src/app.ts", "./api/users").as_deref(),
            Some("src/api/users.ts")
        );
        assert_eq!(
            r("src/app.ts", "./api").as_deref(),
            Some("src/api/index.ts")
        );
        assert_eq!(
            r("src/app.ts", "./api/").as_deref(),
            Some("src/api/index.ts")
        );
        assert_eq!(
            r("src/app.ts", "./ui/Button").as_deref(),
            Some("src/ui/Button.tsx")
        );
        assert_eq!(
            r("src/app.ts", "./types").as_deref(),
            Some("src/types.d.ts")
        );
        assert_eq!(
            r("src/app.ts", "./lib/util.js").as_deref(),
            Some("src/lib/util.js")
        );
        assert_eq!(
            r("src/app.ts", "./data.json").as_deref(),
            Some("src/data.json")
        );
        assert_eq!(
            r("src/app.ts", "./widgets").as_deref(),
            Some("src/widgets/index.jsx")
        );
        assert_eq!(
            r("src/api/users.ts", "..").as_deref(),
            None,
            "src has no index file"
        );
        assert_eq!(
            r("src/api/users.ts", "../../index").as_deref(),
            Some("index.ts")
        );
        assert_eq!(r("src/api/users.ts", "./missing"), None);
    }

    #[test]
    fn maps_js_specifiers_to_typescript_sources() {
        let f = files(&["src/a.ts", "src/b.tsx", "src/c.mts", "src/d.cts"]);
        let r = |spec: &str| resolve_relative("src/main.ts", spec, &f);
        assert_eq!(r("./a.js").as_deref(), Some("src/a.ts"));
        assert_eq!(r("./b.jsx").as_deref(), Some("src/b.tsx"));
        assert_eq!(r("./c.mjs").as_deref(), Some("src/c.mts"));
        assert_eq!(r("./d.cjs").as_deref(), Some("src/d.cts"));
    }

    #[test]
    fn never_escapes_the_repository_root_or_resolves_non_relative() {
        let f = files(&["a.ts", "pkg/index.ts"]);
        assert_eq!(resolve_relative("a.ts", "../outside", &f), None);
        assert_eq!(resolve_relative("src/x.ts", "../../a", &f), None);
        assert_eq!(
            resolve_relative("a.ts", "pkg", &f),
            None,
            "bare specifier is a package"
        );
        assert_eq!(resolve_relative("a.ts", "/a", &f), None);
        assert_eq!(
            resolve_relative("a.ts", "./pkg", &f).as_deref(),
            Some("pkg/index.ts")
        );
    }
}
