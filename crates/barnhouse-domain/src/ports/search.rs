use crate::repository::RepositoryId;

use super::store::StoreError;

/// Lexical search over current snapshots (backs the native knowledge backend).
pub trait SearchStore {
    /// [`current_calls`](Self::current_calls) whose callee is in `names`.
    fn current_calls_named(
        &self,
        repository: &RepositoryId,
        names: &[String],
    ) -> Result<Vec<crate::search::CallRow>, StoreError>;

    /// [`current_symbols`](Self::current_symbols) named one of `names`.
    fn current_symbols_named(
        &self,
        repository: &RepositoryId,
        names: &[String],
    ) -> Result<Vec<crate::search::SymbolHit>, StoreError>;

    /// [`current_imports`](Self::current_imports) of the files `importers`,
    /// plus relative imports whose specifier contains one of `needles` or
    /// ends in `.` or `..` (it then names a directory only by position).
    fn current_imports_matching(
        &self,
        repository: &RepositoryId,
        importers: &[String],
        needles: &[String],
    ) -> Result<Vec<crate::search::ImportRow>, StoreError>;

    /// [`current_imports`](Self::current_imports) with a binding that
    /// imports, or is locally called, one of `names`.
    fn current_imports_binding(
        &self,
        repository: &RepositoryId,
        names: &[String],
    ) -> Result<Vec<crate::search::ImportRow>, StoreError>;

    /// Which of `paths` are files of the current snapshot.
    fn current_paths_among(
        &self,
        repository: &RepositoryId,
        paths: &[String],
    ) -> Result<Vec<String>, StoreError>;

    fn search_symbols(
        &self,
        query: &crate::search::StoreSearch,
    ) -> Result<Vec<crate::search::SymbolHit>, StoreError>;

    fn search_files(
        &self,
        query: &crate::search::StoreSearch,
    ) -> Result<Vec<crate::search::FileHit>, StoreError>;

    /// Exact (case-sensitive) qualified-name lookup.
    fn lookup_symbol(
        &self,
        qualified_name: &str,
        repository: Option<&RepositoryId>,
    ) -> Result<Vec<crate::search::SymbolHit>, StoreError>;

    /// Files of a repository's current snapshot with their status.
    fn current_files(
        &self,
        repository: &RepositoryId,
    ) -> Result<Vec<crate::search::FileHit>, StoreError>;

    /// One file of a repository's current snapshot, by path.
    fn current_file(
        &self,
        repository: &RepositoryId,
        path: &str,
    ) -> Result<Option<crate::search::FileHit>, StoreError>;

    /// Imports of every file in a repository's current snapshot.
    fn current_imports(
        &self,
        repository: &RepositoryId,
    ) -> Result<Vec<crate::search::ImportRow>, StoreError>;

    /// Files of current snapshots ranked by BM25 over their indexed terms
    /// (path, symbol names, identifier parts and comment words).
    fn search_content(
        &self,
        query: &crate::search::ContentQuery,
    ) -> Result<Vec<crate::search::ContentHit>, StoreError>;

    /// Call sites in a repository's current snapshot.
    fn current_calls(
        &self,
        repository: &RepositoryId,
    ) -> Result<Vec<crate::search::CallRow>, StoreError>;

    /// Every symbol in a repository's current snapshot.
    fn current_symbols(
        &self,
        repository: &RepositoryId,
    ) -> Result<Vec<crate::search::SymbolHit>, StoreError>;

    /// `(path, qualified name)` of the `go.mod` module symbols in a
    /// repository's current snapshot, in `current_symbols` order. The default
    /// filters [`current_symbols`](Self::current_symbols).
    fn current_go_modules(
        &self,
        repository: &RepositoryId,
    ) -> Result<Vec<(String, String)>, StoreError> {
        Ok(self
            .current_symbols(repository)?
            .into_iter()
            .filter(|s| {
                s.kind == crate::SymbolKind::Module
                    && (s.path == "go.mod" || s.path.ends_with("/go.mod"))
            })
            .map(|s| (s.path, s.qualified_name))
            .collect())
    }

    /// Route registrations (API endpoint symbols) in a repository's current snapshot.
    fn current_endpoints(
        &self,
        repository: &RepositoryId,
    ) -> Result<Vec<crate::search::EndpointRow>, StoreError>;

    /// Outgoing HTTP calls in a repository's current snapshot.
    fn current_api_calls(
        &self,
        repository: &RepositoryId,
    ) -> Result<Vec<crate::search::ApiCallRow>, StoreError>;
}
