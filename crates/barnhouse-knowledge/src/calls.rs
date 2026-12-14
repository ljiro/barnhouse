//! Call-graph resolution over stored call sites, at query time.
//!
//! A call site `receiver.name(…)` inside a caller is resolved, in order:
//! 1. plain `name(…)`: an imported name, a top-level definition in the same
//!    file, or a top-level definition reached through a wildcard import;
//! 2. `self.name` / `this.name` / `cls.name`: a method of the caller's class
//!    in the same file;
//! 3. `module.name` / `Class.name`: a definition in an imported module, or a
//!    member of an imported or same-file class;
//! 4. Go: `recv.name` inside a method of type `T`, where `T.name` is
//!    defined in the same package (the receiver variable is not tracked);
//! 5. otherwise, the only callable definition with that name in the
//!    repository — never for calls through an external package.
//!
//! Rules 1–3 are `derived` (syntax plus import resolution); rules 4 and 5
//! are `inferred` (name matches). Anything else is left unresolved.

use std::collections::BTreeMap;

use barnhouse_domain::SymbolKind;
use barnhouse_domain::search::{CallRow, SymbolHit};

/// A symbol by file and qualified name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SymbolKey {
    pub path: String,
    pub qualified: String,
}

/// What an imported local name refers to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Binding {
    /// A name defined in another file (`from x import A as B`, `import { A } from './x'`).
    Symbol { file: String, name: String },
    /// A whole module (`import x.y as m`, `import * as m from './x'`, `from . import m`).
    Module { file: String },
    /// A Go package of this repository: the files of its directory.
    Package { files: Vec<String> },
    /// A package outside the repository (Go standard library or a
    /// dependency): calls through it never resolve to repository code.
    External,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Strength {
    Derived,
    Inferred,
}

fn callable(kind: SymbolKind) -> bool {
    matches!(
        kind,
        SymbolKind::Function | SymbolKind::Method | SymbolKind::Constructor | SymbolKind::Class
    )
}

/// Call sites and definitions of one repository, indexed for resolution.
#[derive(Debug, Default)]
pub struct CallIndex {
    /// path → qualified names defined there
    defs: BTreeMap<String, BTreeMap<String, SymbolKind>>,
    /// last name segment → callable definitions with that name
    by_name: BTreeMap<String, Vec<SymbolKey>>,
    /// path → local name → binding
    bindings: BTreeMap<String, BTreeMap<String, Binding>>,
    /// path → files imported with a wildcard
    stars: BTreeMap<String, Vec<String>>,
    pub calls: Vec<CallRow>,
    by_callee: BTreeMap<String, Vec<usize>>,
    /// path → indices into `calls` of the calls made in that file, in order
    by_path: BTreeMap<String, Vec<usize>>,
}

impl CallIndex {
    pub fn new(
        symbols: &[SymbolHit],
        calls: Vec<CallRow>,
        bindings: BTreeMap<String, BTreeMap<String, Binding>>,
        stars: BTreeMap<String, Vec<String>>,
    ) -> Self {
        let mut defs: BTreeMap<String, BTreeMap<String, SymbolKind>> = BTreeMap::new();
        let mut by_name: BTreeMap<String, Vec<SymbolKey>> = BTreeMap::new();
        for s in symbols {
            defs.entry(s.path.clone())
                .or_default()
                .insert(s.qualified_name.clone(), s.kind);
            if callable(s.kind) {
                by_name.entry(s.name.clone()).or_default().push(SymbolKey {
                    path: s.path.clone(),
                    qualified: s.qualified_name.clone(),
                });
            }
        }
        let mut by_callee: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        let mut by_path: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (i, c) in calls.iter().enumerate() {
            by_callee.entry(c.callee.clone()).or_default().push(i);
            by_path.entry(c.path.clone()).or_default().push(i);
        }
        Self {
            defs,
            by_name,
            bindings,
            stars,
            calls,
            by_callee,
            by_path,
        }
    }

    /// Whether `qualified` is defined in `path`.
    pub fn defines(&self, path: &str, qualified: &str) -> bool {
        self.defs
            .get(path)
            .is_some_and(|d| d.contains_key(qualified))
    }

    /// Whether the symbol can be called (function, method, constructor, class).
    pub fn is_callable(&self, path: &str, qualified: &str) -> bool {
        self.defs
            .get(path)
            .and_then(|d| d.get(qualified))
            .is_some_and(|k| callable(*k))
    }

    fn key(&self, path: &str, qualified: &str) -> Option<SymbolKey> {
        self.defines(path, qualified).then(|| SymbolKey {
            path: path.to_owned(),
            qualified: qualified.to_owned(),
        })
    }

    /// Resolve one call site to the symbol it calls.
    pub fn resolve(&self, call: &CallRow) -> Option<(SymbolKey, Strength)> {
        let path = call.path.as_str();
        let name = call.callee.as_str();
        let binding = |local: &str| self.bindings.get(path).and_then(|b| b.get(local));
        let derived = match call.receiver.as_deref() {
            None => match binding(name) {
                Some(Binding::Symbol {
                    file,
                    name: imported,
                }) => self.key(file, imported),
                Some(Binding::Module { .. } | Binding::Package { .. } | Binding::External) => None,
                None => self.key(path, name).or_else(|| {
                    self.stars
                        .get(path)
                        .into_iter()
                        .flatten()
                        .find_map(|f| self.key(f, name))
                }),
            },
            Some("self" | "this" | "cls") => call
                .caller
                .as_deref()
                .and_then(|caller| caller.rsplit_once('.').map(|(class, _)| class))
                .and_then(|class| self.key(path, &format!("{class}.{name}"))),
            Some(receiver) if !receiver.contains(['.', '(', '[', ' ']) => match binding(receiver) {
                Some(Binding::Module { file }) => self.key(file, name),
                Some(Binding::Package { files }) => files.iter().find_map(|f| self.key(f, name)),
                Some(Binding::External) => return None,
                Some(Binding::Symbol { file, name: class }) => {
                    self.key(file, &format!("{class}.{name}"))
                }
                None => self.key(path, &format!("{receiver}.{name}")),
            },
            Some(_) => None,
        };
        if let Some(k) = derived {
            return Some((k, Strength::Derived));
        }
        // Go: `s.name()` inside a method of `T` calls `T.name` in the package.
        if path.ends_with(".go")
            && call
                .receiver
                .as_deref()
                .is_some_and(|r| !r.contains(['.', '(', '[', ' ']))
            && let Some((class, _)) = call.caller.as_deref().and_then(|c| c.rsplit_once('.'))
        {
            let wanted = format!("{class}.{name}");
            let found = std::iter::once(path)
                .chain(
                    self.stars
                        .get(path)
                        .into_iter()
                        .flatten()
                        .map(String::as_str),
                )
                .find_map(|f| self.key(f, &wanted));
            if let Some(k) = found {
                return Some((k, Strength::Inferred));
            }
        }
        match self.by_name.get(name).map(Vec::as_slice) {
            Some([only]) => Some((only.clone(), Strength::Inferred)),
            _ => None,
        }
    }

    /// The symbol making a call; `None` at module level.
    pub fn caller(&self, call: &CallRow) -> Option<SymbolKey> {
        call.caller.as_ref().map(|q| SymbolKey {
            path: call.path.clone(),
            qualified: q.clone(),
        })
    }

    /// Calls made by `from` (and, for a class, by its members), resolved.
    pub fn outgoing(&self, from: &SymbolKey) -> Vec<(usize, SymbolKey, Strength)> {
        let member = format!("{}.", from.qualified);
        self.by_path
            .get(&from.path)
            .into_iter()
            .flatten()
            .map(|&i| (i, &self.calls[i]))
            .filter(|(_, c)| {
                c.caller
                    .as_deref()
                    .is_some_and(|q| q == from.qualified || q.starts_with(&member))
            })
            .filter_map(|(i, c)| self.resolve(c).map(|(k, s)| (i, k, s)))
            .filter(|(_, k, _)| k != from)
            .collect()
    }

    /// Call sites that resolve to `to`.
    pub fn incoming(&self, to: &SymbolKey) -> Vec<(usize, Strength)> {
        let name = to.qualified.rsplit('.').next().unwrap_or(&to.qualified);
        self.by_callee
            .get(name)
            .into_iter()
            .flatten()
            .filter_map(|&i| match self.resolve(&self.calls[i]) {
                Some((k, s)) if k == *to => Some((i, s)),
                _ => None,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use barnhouse_domain::search::SnapshotRef;
    use barnhouse_domain::{ExtractionMethod, Language, RepositoryId};
    use barnhouse_shared::Uid;

    use super::*;

    fn sym(path: &str, qualified: &str, kind: SymbolKind) -> SymbolHit {
        SymbolHit {
            snapshot: SnapshotRef {
                repository_id: RepositoryId::new("r").unwrap(),
                snapshot_id: Uid::new(),
                commit_sha: None,
            },
            path: path.into(),
            language: Language::Python,
            name: qualified.rsplit('.').next().unwrap().into(),
            qualified_name: qualified.into(),
            kind,
            start_line: 1,
            end_line: 1,
            signature: None,
            method: ExtractionMethod::Syntactic,
            confidence: 1.0,
        }
    }

    fn call(path: &str, caller: Option<&str>, callee: &str, receiver: Option<&str>) -> CallRow {
        CallRow {
            path: path.into(),
            line: 1,
            caller: caller.map(Into::into),
            callee: callee.into(),
            receiver: receiver.map(Into::into),
        }
    }

    fn key(path: &str, q: &str) -> SymbolKey {
        SymbolKey {
            path: path.into(),
            qualified: q.into(),
        }
    }

    fn index() -> CallIndex {
        let symbols = vec![
            sym("svc.py", "UserService", SymbolKind::Class),
            sym("svc.py", "UserService.list", SymbolKind::Method),
            sym("svc.py", "UserService.to_user", SymbolKind::Method),
            sym("svc.py", "helper", SymbolKind::Function),
            sym("repo.py", "Repository", SymbolKind::Class),
            sym("repo.py", "Repository.find_page", SymbolKind::Method),
            sym("repo.py", "connect", SymbolKind::Function),
            sym("util.py", "slugify", SymbolKind::Function),
            sym("star.py", "starred", SymbolKind::Function),
            sym("a.py", "dup", SymbolKind::Function),
            sym("b.py", "dup", SymbolKind::Function),
        ];
        let calls = vec![
            call("svc.py", Some("UserService.list"), "to_user", Some("self")),
            call("svc.py", Some("UserService.list"), "helper", None),
            call("svc.py", Some("UserService.list"), "connect", None),
            call("svc.py", Some("UserService.list"), "slugify", Some("util")),
            call(
                "svc.py",
                Some("UserService.list"),
                "find_page",
                Some("self.repo"),
            ),
            call("svc.py", Some("helper"), "Repository", None),
            call("svc.py", Some("helper"), "starred", None),
            call("svc.py", Some("helper"), "dup", None),
            call("svc.py", Some("helper"), "print", None),
            call("svc.py", None, "helper", None),
        ];
        let mut bindings = BTreeMap::new();
        bindings.insert(
            "svc.py".to_owned(),
            BTreeMap::from([
                (
                    "connect".to_owned(),
                    Binding::Symbol {
                        file: "repo.py".into(),
                        name: "connect".into(),
                    },
                ),
                (
                    "Repository".to_owned(),
                    Binding::Symbol {
                        file: "repo.py".into(),
                        name: "Repository".into(),
                    },
                ),
                (
                    "util".to_owned(),
                    Binding::Module {
                        file: "util.py".into(),
                    },
                ),
            ]),
        );
        let stars = BTreeMap::from([("svc.py".to_owned(), vec!["star.py".to_owned()])]);
        CallIndex::new(&symbols, calls, bindings, stars)
    }

    #[test]
    fn resolves_by_scope_import_and_receiver() {
        let idx = index();
        let out: Vec<(String, Strength)> = idx
            .outgoing(&key("svc.py", "UserService.list"))
            .into_iter()
            .map(|(_, k, s)| (format!("{}#{}", k.path, k.qualified), s))
            .collect();
        assert_eq!(
            out,
            vec![
                ("svc.py#UserService.to_user".to_owned(), Strength::Derived),
                ("svc.py#helper".to_owned(), Strength::Derived),
                ("repo.py#connect".to_owned(), Strength::Derived),
                ("util.py#slugify".to_owned(), Strength::Derived),
                // `self.repo.find_page`: only definition with that name.
                (
                    "repo.py#Repository.find_page".to_owned(),
                    Strength::Inferred
                ),
            ]
        );
        let helper: Vec<String> = idx
            .outgoing(&key("svc.py", "helper"))
            .into_iter()
            .map(|(_, k, _)| format!("{}#{}", k.path, k.qualified))
            .collect();
        // `dup` is ambiguous and `print` undefined: neither resolves.
        assert_eq!(helper, vec!["repo.py#Repository", "star.py#starred"]);
    }

    #[test]
    fn incoming_and_class_members() {
        let idx = index();
        let into_helper = idx.incoming(&key("svc.py", "helper"));
        assert_eq!(into_helper.len(), 2, "a method and module level");
        let module_level = into_helper
            .iter()
            .find(|(i, _)| idx.calls[*i].caller.is_none());
        assert!(module_level.is_some());
        // A class's outgoing calls include its methods' calls.
        assert_eq!(idx.outgoing(&key("svc.py", "UserService")).len(), 5);
        assert!(idx.defines("repo.py", "Repository.find_page"));
    }

    /// The previous implementation: scan every call.
    fn outgoing_scan(idx: &CallIndex, from: &SymbolKey) -> Vec<(usize, SymbolKey, Strength)> {
        let member = format!("{}.", from.qualified);
        idx.calls
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                c.path == from.path
                    && c.caller
                        .as_deref()
                        .is_some_and(|q| q == from.qualified || q.starts_with(&member))
            })
            .filter_map(|(i, c)| idx.resolve(c).map(|(k, s)| (i, k, s)))
            .filter(|(_, k, _)| k != from)
            .collect()
    }

    #[test]
    fn by_path_outgoing_matches_the_scan() {
        let idx = index();
        let mut keys = vec![key("missing.py", "x"), key("svc.py", "Nope")];
        for (path, defs) in &idx.defs {
            for q in defs.keys() {
                keys.push(key(path, q));
            }
        }
        for k in &keys {
            let (new, old) = (idx.outgoing(k), outgoing_scan(&idx, k));
            assert_eq!(new.len(), old.len(), "{k:?}");
            for (a, b) in new.iter().zip(&old) {
                assert_eq!((a.0, &a.1, a.2), (b.0, &b.1, b.2), "{k:?}");
            }
        }
        // Generated: many calls across a few files, interleaved.
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        let paths = ["svc.py", "repo.py", "util.py"];
        let callers = [
            None,
            Some("UserService.list"),
            Some("helper"),
            Some("UserService"),
        ];
        let callees = ["helper", "connect", "slugify", "to_user", "dup", "print"];
        let calls: Vec<CallRow> = (0..200)
            .map(|_| {
                call(
                    paths[next(3) as usize],
                    callers[next(4) as usize],
                    callees[next(6) as usize],
                    [None, Some("self"), Some("util")][next(3) as usize],
                )
            })
            .collect();
        let big = CallIndex::new(
            &[
                sym("svc.py", "UserService", SymbolKind::Class),
                sym("svc.py", "UserService.list", SymbolKind::Method),
                sym("svc.py", "UserService.to_user", SymbolKind::Method),
                sym("svc.py", "helper", SymbolKind::Function),
                sym("repo.py", "connect", SymbolKind::Function),
                sym("util.py", "slugify", SymbolKind::Function),
                sym("a.py", "dup", SymbolKind::Function),
                sym("b.py", "dup", SymbolKind::Function),
            ],
            calls,
            BTreeMap::new(),
            BTreeMap::new(),
        );
        for p in paths {
            for q in [
                "UserService",
                "UserService.list",
                "helper",
                "connect",
                "slugify",
            ] {
                let k = key(p, q);
                let (new, old) = (big.outgoing(&k), outgoing_scan(&big, &k));
                assert_eq!(new.len(), old.len(), "{k:?}");
                for (a, b) in new.iter().zip(&old) {
                    assert_eq!((a.0, &a.1, a.2), (b.0, &b.1, b.2), "{k:?}");
                }
            }
        }
    }
}
