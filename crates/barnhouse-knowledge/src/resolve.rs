//! Module specifier classification and relative-import resolution for
//! TypeScript/JavaScript, following Node/TypeScript conventions:
//! extension probing, `index` files, and `.js` specifiers that refer to
//! `.ts` sources (TypeScript ESM style).
//!
//! Resolution is lexical against the set of files in a snapshot; it never
//! reads the filesystem. Path aliases (`tsconfig` `paths`), package
//! `exports` maps and workspace packages are **not** resolved here.

use std::collections::{BTreeMap, BTreeSet, HashMap};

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
    relative_candidates(importer, specifier).find(|p| files.contains(p))
}

/// The paths a relative `specifier` could mean, best first. Built one at a
/// time: resolving every import of a repository usually stops early.
pub(crate) fn relative_candidates(importer: &str, specifier: &str) -> impl Iterator<Item = String> {
    let base_dir = importer.rsplit_once('/').map_or("", |(dir, _)| dir);
    let target = (classify(specifier) == SpecifierKind::Relative)
        .then(|| join_within_root(base_dir, specifier))
        .flatten();
    target.into_iter().flat_map(|target| {
        let dir = target.trim_end_matches('/').to_owned();
        let exact = std::iter::once(target.clone());
        let js = target.clone();
        let typescript = JS_TO_TS.iter().flat_map(move |(ext, ts_list)| {
            let stem = js.strip_suffix(ext).map(str::to_owned);
            stem.into_iter()
                .flat_map(|stem| ts_list.iter().map(move |ts| format!("{stem}{ts}")))
        });
        let extended = PROBE_EXTENSIONS
            .iter()
            .map(move |ext| format!("{target}{ext}"));
        let index = PROBE_EXTENSIONS.iter().map(move |ext| {
            if dir.is_empty() {
                format!("index{ext}")
            } else {
                format!("{dir}/index{ext}")
            }
        });
        exact
            .chain(typescript)
            .chain(extended)
            .chain(index)
            .filter(|p| !p.is_empty())
    })
}

/// Go sources.
pub fn is_go(path: &str) -> bool {
    path.ends_with(".go")
}

/// Directory of a repository-relative path (`""` at the root).
pub fn dir_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(d, _)| d)
}

/// What a Go import path refers to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GoTarget {
    /// A package of this repository: its non-test files.
    Files(Vec<String>),
    /// Not in this repository (standard library or a dependency).
    External,
}

/// Resolve a Go import path against the repository's modules (`go.mod`
/// directory → module path) and package directories (directory → non-test
/// `.go` files). Imports under a module path map to the directory below
/// that module's `go.mod`. Without a matching module, the longest package
/// directory that the import path ends with is used.
pub fn resolve_go(
    specifier: &str,
    modules: &[(String, String)],
    packages: &BTreeMap<String, Vec<String>>,
) -> GoTarget {
    let lookup = |dir: String| packages.get(&dir).cloned();
    let mut best: Option<(usize, String)> = None;
    for (mod_dir, module) in modules {
        let rest = if specifier == module {
            Some("")
        } else {
            specifier
                .strip_prefix(module.as_str())
                .and_then(|r| r.strip_prefix('/'))
        };
        if let Some(rest) = rest {
            let dir = match (mod_dir.is_empty(), rest.is_empty()) {
                (true, _) => rest.to_owned(),
                (false, true) => mod_dir.clone(),
                (false, false) => format!("{mod_dir}/{rest}"),
            };
            // The longest (most specific) module wins (nested modules).
            if best.as_ref().is_none_or(|(len, _)| module.len() > *len) {
                best = Some((module.len(), dir));
            }
        }
    }
    if let Some((_, dir)) = best {
        return lookup(dir).map_or(GoTarget::External, GoTarget::Files);
    }
    if !modules.is_empty() {
        return GoTarget::External;
    }
    packages
        .iter()
        .filter(|(dir, _)| !dir.is_empty() && specifier.ends_with(&format!("/{dir}")))
        .max_by_key(|(dir, _)| dir.len())
        .map_or(GoTarget::External, |(_, files)| {
            GoTarget::Files(files.clone())
        })
}

/// Python sources (`.py`, `.pyi`).
pub fn is_python(path: &str) -> bool {
    path.ends_with(".py") || path.ends_with(".pyi")
}

/// Dotted module name of a Python file from the repository root:
/// `app/models.py` → `app.models`, `app/__init__.py` → `app`.
pub fn python_module(path: &str) -> Option<String> {
    let stem = path
        .strip_suffix(".py")
        .or_else(|| path.strip_suffix(".pyi"))?;
    let stem = stem.strip_suffix("/__init__").unwrap_or(stem);
    if stem == "__init__" || stem.is_empty() {
        return None;
    }
    Some(stem.replace('/', "."))
}

/// What a Python import refers to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PyTarget {
    /// A module file in the repository.
    File(String),
    /// Not in the repository (standard library or a package); carries the
    /// top-level module name.
    Package(String),
}

/// For every dotted suffix of every Python file's module name (`a.b.c` →
/// `c`, `b.c`, `a.b.c`), the file an absolute import of that suffix resolves
/// to: the shortest path, ties by path. Built once per file set.
#[derive(Debug)]
pub struct PythonSuffixes<'a> {
    best: HashMap<String, &'a String>,
}

impl<'a> PythonSuffixes<'a> {
    pub fn new(files: &'a BTreeSet<String>) -> Self {
        let mut best: HashMap<String, &'a String> = HashMap::new();
        // `files` iterates in path order, so a strictly shorter path is the
        // only replacement needed to keep `(len, path)` minimal.
        for file in files {
            let Some(module) = python_module(file) else {
                continue;
            };
            let starts = std::iter::once(0).chain(module.match_indices('.').map(|(i, _)| i + 1));
            for start in starts {
                match best.entry(module[start..].to_owned()) {
                    std::collections::hash_map::Entry::Vacant(e) => {
                        e.insert(file);
                    }
                    std::collections::hash_map::Entry::Occupied(mut e) => {
                        if file.len() < e.get().len() {
                            e.insert(file);
                        }
                    }
                }
            }
        }
        Self { best }
    }
}

/// Resolve a Python import specifier (`.models`, `..`, `app.models`) from
/// file `from` against the repository's files. Relative imports climb from
/// the importing file's package; absolute imports match a module whose dotted
/// path from the repository root equals the specifier or ends with it (so
/// `src/` and nested project layouts work), preferring the shortest path.
pub fn resolve_python(
    from: &str,
    specifier: &str,
    files: &BTreeSet<String>,
    suffixes: &PythonSuffixes<'_>,
) -> Option<PyTarget> {
    let spec = specifier.trim();
    let dots = spec.chars().take_while(|c| *c == '.').count();
    let rest = &spec[dots..];
    let probe = |base: &str| -> Option<String> {
        ["", "i"].iter().find_map(|i| {
            let module = format!("{base}.py{i}");
            let package = format!("{base}/__init__.py{i}");
            [module, package]
                .into_iter()
                .find(|p| files.contains(p.trim_start_matches('/')))
                .map(|p| p.trim_start_matches('/').to_owned())
        })
    };
    if dots > 0 {
        let mut dir: Vec<&str> = from.split('/').collect();
        dir.pop(); // the file itself
        for _ in 1..dots {
            dir.pop()?;
        }
        let base = dir.join("/");
        let target = if rest.is_empty() {
            let init = if base.is_empty() {
                "__init__".to_owned()
            } else {
                format!("{base}/__init__")
            };
            probe(&init)
        } else {
            let sub = rest.replace('.', "/");
            let joined = if base.is_empty() {
                sub
            } else {
                format!("{base}/{sub}")
            };
            probe(&joined)
        };
        return target.map(PyTarget::File);
    }
    if rest.is_empty() {
        return None;
    }
    // Absolute: the specifier, then its parent module (`a.b.Name` → `a.b`).
    let parts: Vec<&str> = rest.split('.').collect();
    for take in (1..=parts.len()).rev().take(2) {
        let wanted = parts[..take].join(".");
        if let Some(best) = suffixes.best.get(&wanted) {
            return Some(PyTarget::File((*best).clone()));
        }
    }
    Some(PyTarget::Package(parts[0].to_owned()))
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

    /// The previous implementation: scan every file per lookup.
    fn resolve_python_scan(
        from: &str,
        specifier: &str,
        files: &BTreeSet<String>,
    ) -> Option<PyTarget> {
        let spec = specifier.trim();
        let dots = spec.chars().take_while(|c| *c == '.').count();
        let rest = &spec[dots..];
        if dots > 0 || rest.is_empty() {
            // Relative and empty cases are untouched by the suffix map.
            return resolve_python(from, specifier, files, &PythonSuffixes::new(files));
        }
        let parts: Vec<&str> = rest.split('.').collect();
        for take in (1..=parts.len()).rev().take(2) {
            let wanted = parts[..take].join(".");
            let suffix = format!(".{wanted}");
            let mut matches: Vec<&String> = files
                .iter()
                .filter(|f| python_module(f).is_some_and(|m| m == wanted || m.ends_with(&suffix)))
                .collect();
            matches.sort_by_key(|f| (f.len(), (*f).clone()));
            if let Some(best) = matches.first() {
                return Some(PyTarget::File((*best).clone()));
            }
        }
        Some(PyTarget::Package(parts[0].to_owned()))
    }

    #[test]
    fn suffix_map_matches_the_scan_on_fixtures_and_generated_inputs() {
        let f = files(&[
            "app/__init__.py",
            "app/api/routes.py",
            "app/models.py",
            "src/app/models.py",
            "src/billing/core.py",
            "billing/core.py",
            "stubs/thing.pyi",
            "a./__init__.py",
            "a//b.py",
            "x.y/z.py",
            "__init__.py",
            "readme.md",
        ]);
        let sfx = PythonSuffixes::new(&f);
        for spec in [
            "app",
            "app.models",
            "models",
            "app.models.User",
            "billing.core",
            "core",
            "thing",
            "stubs.thing",
            "os.path",
            "a.",
            "a..b",
            "b",
            "x.y.z",
            "y.z",
            "z",
            "y",
            "",
            ".",
            "..x",
            "readme",
            "__init__",
            "app.api",
            "api.routes.f",
        ] {
            for from in ["x.py", "app/api/routes.py"] {
                assert_eq!(
                    resolve_python(from, spec, &f, &sfx),
                    resolve_python_scan(from, spec, &f),
                    "{from} {spec:?}"
                );
            }
        }
        // Generated: small alphabet so suffixes collide often.
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        let seg = ["a", "b", "c", "ab", "", "__init__"];
        for _ in 0..300 {
            let mut set = BTreeSet::new();
            for _ in 0..next(12) {
                let depth = 1 + next(4);
                let mut path: Vec<&str> = (0..depth).map(|_| seg[next(6) as usize]).collect();
                path.push(["x", "__init__", "a"][next(3) as usize]);
                set.insert(format!(
                    "{}.{}",
                    path.join("/"),
                    ["py", "pyi", "txt"][next(3) as usize]
                ));
            }
            let sfx = PythonSuffixes::new(&set);
            for _ in 0..40 {
                let n = 1 + next(3);
                let spec: Vec<&str> = (0..n)
                    .map(|_| ["a", "b", "c", "ab", "x"][next(5) as usize])
                    .collect();
                let spec = spec.join(".");
                assert_eq!(
                    resolve_python("m.py", &spec, &set, &sfx),
                    resolve_python_scan("m.py", &spec, &set),
                    "{set:?} {spec}"
                );
            }
        }
    }

    #[test]
    fn resolves_python_imports() {
        let f = files(&[
            "app/__init__.py",
            "app/api/routes.py",
            "app/api/__init__.py",
            "app/models.py",
            "app/utils/__init__.py",
            "src/billing/core.py",
            "stubs/thing.pyi",
        ]);
        let sfx = PythonSuffixes::new(&f);
        let r = |from: &str, spec: &str| resolve_python(from, spec, &f, &sfx);
        assert_eq!(
            r("app/api/routes.py", ".."),
            Some(PyTarget::File("app/__init__.py".into()))
        );
        assert_eq!(
            r("app/api/routes.py", "..models"),
            Some(PyTarget::File("app/models.py".into()))
        );
        assert_eq!(
            r("app/api/routes.py", "..utils"),
            Some(PyTarget::File("app/utils/__init__.py".into()))
        );
        assert_eq!(
            r("app/api/routes.py", "."),
            Some(PyTarget::File("app/api/__init__.py".into()))
        );
        assert_eq!(
            r("app/api/routes.py", "...."),
            None,
            "above the repository root"
        );
        assert_eq!(
            r("app/api/routes.py", "app.models"),
            Some(PyTarget::File("app/models.py".into()))
        );
        assert_eq!(
            r("x.py", "billing.core"),
            Some(PyTarget::File("src/billing/core.py".into()))
        );
        assert_eq!(
            r("x.py", "app.models.User"),
            Some(PyTarget::File("app/models.py".into()))
        );
        assert_eq!(
            r("x.py", "stubs.thing"),
            Some(PyTarget::File("stubs/thing.pyi".into()))
        );
        assert_eq!(r("x.py", "os.path"), Some(PyTarget::Package("os".into())));
        assert_eq!(python_module("app/__init__.py").as_deref(), Some("app"));
        assert_eq!(python_module("a/b.py").as_deref(), Some("a.b"));
        assert!(is_python("a.pyi") && !is_python("a.ts"));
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

    #[test]
    fn resolves_go_import_paths() {
        let mut packages = BTreeMap::new();
        packages.insert("".to_owned(), vec!["main.go".to_owned()]);
        packages.insert("pkg/a".to_owned(), vec!["pkg/a/a.go".to_owned()]);
        packages.insert("tools/x".to_owned(), vec!["tools/x/x.go".to_owned()]);
        let modules = vec![
            (String::new(), "example.com/m".to_owned()),
            ("tools".to_owned(), "example.com/m/tools".to_owned()),
        ];
        let r = |spec: &str| resolve_go(spec, &modules, &packages);
        assert_eq!(r("example.com/m"), GoTarget::Files(vec!["main.go".into()]));
        assert_eq!(
            r("example.com/m/pkg/a"),
            GoTarget::Files(vec!["pkg/a/a.go".into()])
        );
        // The nested module owns its directory.
        assert_eq!(
            r("example.com/m/tools/x"),
            GoTarget::Files(vec!["tools/x/x.go".into()])
        );
        assert_eq!(r("example.com/m/missing"), GoTarget::External);
        assert_eq!(r("fmt"), GoTarget::External);
        // Without go.mod: the longest directory the path ends with.
        assert_eq!(
            resolve_go("github.com/o/r/pkg/a", &[], &packages),
            GoTarget::Files(vec!["pkg/a/a.go".into()])
        );
        assert_eq!(resolve_go("net/http", &[], &packages), GoTarget::External);
        assert_eq!(dir_of("a/b.go"), "a");
        assert!(is_go("x.go") && !is_go("go.mod"));
    }
}
