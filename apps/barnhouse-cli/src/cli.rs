use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

/// Barnhouse: local-first, multi-repository context infrastructure for coding agents.
#[derive(Debug, Parser)]
#[command(name = "barnhouse", version, about, propagate_version = true)]
pub struct Cli {
    #[command(flatten)]
    pub global: GlobalArgs,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Args)]
pub struct GlobalArgs {
    /// Workspace root. Defaults to the nearest workspace at or above the current directory.
    #[arg(
        long,
        short = 'w',
        global = true,
        env = "BARNHOUSE_WORKSPACE",
        value_name = "PATH"
    )]
    pub workspace: Option<PathBuf>,

    /// Emit machine-readable JSON on stdout.
    #[arg(long, global = true)]
    pub json: bool,

    /// Only print errors.
    #[arg(long, short = 'q', global = true, conflicts_with = "verbose")]
    pub quiet: bool,

    /// Increase log verbosity (-v info, -vv debug, -vvv trace). Logs go to stderr.
    #[arg(long, short = 'v', global = true, action = clap::ArgAction::Count)]
    pub verbose: u8,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Initialize a new workspace (never overwrites an existing one).
    Init(InitArgs),
    /// Workspace commands.
    #[command(subcommand)]
    Workspace(WorkspaceCommand),
    /// Repository registration and status.
    #[command(subcommand)]
    Repo(RepoCommand),
    /// Index repositories (incremental). `barnhouse index status` shows index state.
    Index(IndexArgs),
    /// Search symbols (default) or file paths across repositories.
    Search(SearchArgs),
    /// Look up a symbol by exact qualified name.
    Symbol {
        /// Qualified name, e.g. `UserService.find`.
        qualified_name: String,
        /// Restrict to one repository.
        #[arg(long)]
        repo: Option<String>,
    },
    /// Trace dependencies of a file or symbol.
    Trace(TraceArgs),
    /// Find what depends on files or symbols (reverse dependencies).
    Impact(ImpactArgs),
    /// Configuration commands.
    #[command(subcommand)]
    Config(ConfigCommand),
    /// Check workspace, configuration and database health (read-only).
    Doctor,
    /// Database backup and restore.
    #[command(subcommand)]
    Db(DbCommand),
}

#[derive(Debug, Args)]
pub struct InitArgs {
    /// Directory to initialize. Defaults to --workspace or the current directory.
    pub path: Option<PathBuf>,
    /// Workspace ID (lowercase letters, digits, '-', '_'). Defaults to the directory name.
    #[arg(long)]
    pub id: Option<String>,
    /// Display name. Defaults to the directory name.
    #[arg(long)]
    pub name: Option<String>,
}

#[derive(Debug, Subcommand)]
pub enum WorkspaceCommand {
    /// Show workspace identity, storage and schema status.
    Status,
}

#[derive(Debug, Subcommand)]
pub enum RepoCommand {
    /// Register a Git repository (its root is used if PATH is inside it).
    Add(RepoAddArgs),
    /// List registered repositories with live Git state.
    List,
    /// Show detailed status for one repository.
    Status {
        /// Repository ID.
        repo: String,
    },
    /// Unregister a repository. Never touches the repository's files.
    Remove {
        /// Repository ID.
        repo: String,
    },
}

#[derive(Debug, Args)]
pub struct RepoAddArgs {
    /// Path to the repository.
    pub path: PathBuf,
    /// Repository ID. Defaults to the repository directory name.
    #[arg(long)]
    pub id: Option<String>,
    /// Free-form role, e.g. "api-service".
    #[arg(long)]
    pub role: Option<String>,
    /// Expected language (repeatable), e.g. --language typescript.
    #[arg(long = "language", value_name = "LANGUAGE")]
    pub languages: Vec<String>,
}

#[derive(Debug, Args)]
pub struct SearchArgs {
    /// Search text (all words must match).
    #[arg(required = true, num_args = 1..)]
    pub query: Vec<String>,
    /// Search file paths instead of symbols.
    #[arg(long)]
    pub files: bool,
    /// Symbol kind filter (repeatable), e.g. --kind class.
    #[arg(long = "kind", value_name = "KIND")]
    pub kinds: Vec<String>,
    /// Repository filter (repeatable).
    #[arg(long = "repo", value_name = "REPO")]
    pub repos: Vec<String>,
    /// Language filter (repeatable), e.g. --language typescript.
    #[arg(long = "language", value_name = "LANGUAGE")]
    pub languages: Vec<String>,
    /// Repository-relative path prefix.
    #[arg(long, value_name = "PREFIX")]
    pub path: Option<String>,
    #[arg(long, default_value_t = 20)]
    pub limit: u32,
    /// Continuation cursor from a previous page.
    #[arg(long)]
    pub cursor: Option<String>,
}

/// Target syntax: `repo:path`, `repo:path#Symbol`, `repo#Symbol` or `Symbol`.
#[derive(Debug, Args)]
pub struct TraceArgs {
    /// File or symbol to start from.
    pub target: String,
    #[arg(long, value_enum, default_value_t = DirectionArg::Outgoing)]
    pub direction: DirectionArg,
    #[arg(long, default_value_t = 3)]
    pub depth: u8,
    #[arg(long, default_value_t = 50)]
    pub limit: u32,
}

#[derive(Debug, Args)]
pub struct ImpactArgs {
    /// Files or symbols that change (`repo:path`, `repo:path#Symbol`, `repo#Symbol`, `Symbol`).
    #[arg(required = true, num_args = 1..)]
    pub targets: Vec<String>,
    #[arg(long, default_value_t = 3)]
    pub depth: u8,
    #[arg(long, default_value_t = 50)]
    pub limit: u32,
}

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
pub enum DirectionArg {
    Outgoing,
    Incoming,
    Both,
}

#[derive(Debug, Args)]
#[command(args_conflicts_with_subcommands = true, subcommand_negates_reqs = true)]
pub struct IndexArgs {
    #[command(subcommand)]
    pub command: Option<IndexCommand>,
    /// Repository IDs to index. Defaults to all registered repositories.
    #[arg(value_name = "REPO")]
    pub repos: Vec<String>,
    /// Re-read and re-parse every file, ignoring previous snapshots.
    #[arg(long)]
    pub full: bool,
}

#[derive(Debug, Subcommand)]
pub enum IndexCommand {
    /// Show snapshot, coverage and freshness per repository (read-only).
    Status {
        /// Repository IDs. Defaults to all registered repositories.
        #[arg(value_name = "REPO")]
        repos: Vec<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum DbCommand {
    /// Write a consistent copy of the workspace database (never overwrites).
    Backup {
        /// Destination file (must not exist).
        destination: PathBuf,
    },
    /// Replace the workspace database with a backup of the same workspace.
    /// The current database is backed up first.
    Restore {
        /// Backup file to restore.
        source: PathBuf,
        /// Confirm replacing the current database.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum ConfigCommand {
    /// Print the effective configuration (defaults applied).
    Show,
    /// Print the JSON Schema for config.toml.
    Schema,
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn cli_definition_is_consistent() {
        Cli::command().debug_assert();
    }
}
