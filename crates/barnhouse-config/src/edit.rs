//! Format-preserving edits of `config.toml`.
//!
//! Registration changes are applied to the user's file with `toml_edit` so
//! comments, ordering and formatting survive. Every edit returns the new text
//! *after* re-parsing and validating it; callers write only validated text.

use std::path::Path;

use toml_edit::{Array, ArrayOfTables, DocumentMut, Item, Table, value};

use crate::model::RepositoryEntry;
use crate::{Config, ConfigError, Diagnostic, DiagnosticList};

fn invalid(origin: &Path, key: &str, message: impl Into<String>) -> ConfigError {
    ConfigError::Invalid {
        path: origin.to_owned(),
        diagnostics: DiagnosticList(vec![Diagnostic::new(key, message)]),
    }
}

fn document(text: &str, origin: &Path) -> Result<DocumentMut, ConfigError> {
    // Validate the current file first so edits never build on a broken config.
    crate::parse(text, origin)?;
    text.parse::<DocumentMut>()
        .map_err(|e| ConfigError::Syntax {
            path: origin.to_owned(),
            message: e.to_string(),
        })
}

fn repositories_mut<'a>(
    doc: &'a mut DocumentMut,
    origin: &Path,
) -> Result<&'a mut ArrayOfTables, ConfigError> {
    let needs_reset = match doc.get("repositories") {
        None => true,
        Some(Item::ArrayOfTables(_)) => false,
        Some(Item::Value(toml_edit::Value::Array(a))) if a.is_empty() => true,
        Some(_) => {
            return Err(invalid(
                origin,
                "repositories",
                "must use [[repositories]] tables to be edited by Barnhouse",
            ));
        }
    };
    if needs_reset {
        doc.insert("repositories", Item::ArrayOfTables(ArrayOfTables::new()));
    }
    match doc.get_mut("repositories") {
        Some(Item::ArrayOfTables(t)) => Ok(t),
        _ => Err(invalid(origin, "repositories", "unexpected structure")),
    }
}

/// Append a `[[repositories]]` entry. Returns the new text and parsed config.
pub fn add_repository(
    text: &str,
    origin: &Path,
    entry: &RepositoryEntry,
) -> Result<(String, Config), ConfigError> {
    let mut doc = document(text, origin)?;
    let repos = repositories_mut(&mut doc, origin)?;
    let mut table = Table::new();
    table["id"] = value(entry.id.as_str());
    table["path"] = value(entry.path.as_str());
    if let Some(role) = &entry.role {
        table["role"] = value(role.as_str());
    }
    if !entry.languages.is_empty() {
        let mut langs = Array::new();
        for l in &entry.languages {
            langs.push(l.as_str());
        }
        table["languages"] = value(langs);
    }
    repos.push(table);
    finish(doc, origin)
}

/// Remove the `[[repositories]]` entry with `id`. Returns `Ok(None)` if no
/// such entry exists.
pub fn remove_repository(
    text: &str,
    origin: &Path,
    id: &str,
) -> Result<Option<(String, Config)>, ConfigError> {
    let mut doc = document(text, origin)?;
    let Some(Item::ArrayOfTables(repos)) = doc.get_mut("repositories") else {
        return Ok(None);
    };
    let Some(index) = repos
        .iter()
        .position(|t| t.get("id").and_then(Item::as_str) == Some(id))
    else {
        return Ok(None);
    };
    repos.remove(index);
    if repos.is_empty() {
        doc.remove("repositories");
    }
    finish(doc, origin).map(Some)
}

fn finish(doc: DocumentMut, origin: &Path) -> Result<(String, Config), ConfigError> {
    let text = doc.to_string();
    let config = crate::parse(&text, origin)?;
    Ok((text, config))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str =
        "# my workspace\nversion = 1\n\n[workspace]\nid = \"w\" # inline comment\nname = \"W\"\n";

    fn entry(id: &str, path: &str) -> RepositoryEntry {
        RepositoryEntry {
            id: id.into(),
            path: path.into(),
            role: Some("api-service".into()),
            languages: vec!["typescript".into()],
        }
    }

    fn origin() -> &'static Path {
        Path::new("config.toml")
    }

    #[test]
    fn add_preserves_comments_and_validates() {
        let (text, cfg) = add_repository(BASE, origin(), &entry("backend", "./backend")).unwrap();
        assert!(text.starts_with("# my workspace\n"));
        assert!(text.contains("# inline comment"));
        assert!(text.contains("[[repositories]]"));
        assert_eq!(cfg.repositories.len(), 1);
        assert_eq!(cfg.repositories[0].languages, vec!["typescript"]);

        let (text, cfg) =
            add_repository(&text, origin(), &entry("frontend", "./frontend")).unwrap();
        assert_eq!(cfg.repositories.len(), 2);
        assert_eq!(crate::parse(&text, origin()).unwrap(), cfg);
    }

    #[test]
    fn add_rejects_duplicates_via_validation() {
        let (text, _) = add_repository(BASE, origin(), &entry("a", "./a")).unwrap();
        let err = add_repository(&text, origin(), &entry("a", "./b")).unwrap_err();
        assert_eq!(err.diagnostics()[0].key, "repositories[1].id");
    }

    #[test]
    fn add_refuses_to_build_on_invalid_config() {
        let broken = "version = 1\n[workspace]\nid = \"BAD\"\nname = \"W\"\n";
        assert!(add_repository(broken, origin(), &entry("a", "./a")).is_err());
    }

    #[test]
    fn add_replaces_empty_inline_array() {
        let text = format!("{BASE}repositories = []\n");
        // `repositories = []` after [workspace] belongs to that table and is rejected,
        // so place it at the root instead.
        let text = text.replace("repositories = []\n", "");
        let text = text.replacen("version = 1\n", "version = 1\nrepositories = []\n", 1);
        let (_, cfg) = add_repository(&text, origin(), &entry("a", "./a")).unwrap();
        assert_eq!(cfg.repositories.len(), 1);
    }

    #[test]
    fn remove_entry_and_drop_empty_array() {
        let (t1, _) = add_repository(BASE, origin(), &entry("a", "./a")).unwrap();
        let (t2, _) = add_repository(&t1, origin(), &entry("b", "./b")).unwrap();
        let (t3, cfg) = remove_repository(&t2, origin(), "a").unwrap().unwrap();
        assert_eq!(cfg.repositories.len(), 1);
        assert_eq!(cfg.repositories[0].id, "b");
        let (t4, cfg) = remove_repository(&t3, origin(), "b").unwrap().unwrap();
        assert!(cfg.repositories.is_empty());
        assert!(!t4.contains("repositories"));
        assert!(t4.contains("# inline comment"));
        assert!(remove_repository(&t4, origin(), "zzz").unwrap().is_none());
    }
}
