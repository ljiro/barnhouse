use std::path::PathBuf;

use barnhouse_application::Severity;
use barnhouse_application::setup::{Agent, Scope};
use barnhouse_domain::agent::TaskStatus;
use barnhouse_domain::context::FeedbackRating;
use barnhouse_domain::memory::{MemoryCategory, MemoryStatus, MemoryType};
use barnhouse_domain::{Language, SymbolKind};
use clap::builder::{PossibleValue, PossibleValuesParser, TypedValueParser};
use clap::{Args, Parser, Subcommand};

/// A value parser over a domain enum: the parser checks the words, `--help` and
/// the completions list them, and the field holds the domain value. The domain
/// crate stays free of clap; this only borrows its names and `parse`.
#[derive(Clone)]
pub struct DomainValue<T> {
    names: Vec<&'static str>,
    parse: fn(&str) -> Option<T>,
}

impl<T> DomainValue<T> {
    fn new(names: impl IntoIterator<Item = &'static str>, parse: fn(&str) -> Option<T>) -> Self {
        Self {
            names: names.into_iter().collect(),
            parse,
        }
    }
}

impl<T: Clone + Send + Sync + 'static> TypedValueParser for DomainValue<T> {
    type Value = T;

    fn parse_ref(
        &self,
        cmd: &clap::Command,
        arg: Option<&clap::Arg>,
        value: &std::ffi::OsStr,
    ) -> Result<T, clap::Error> {
        if let Some(v) = value.to_str().and_then(self.parse) {
            return Ok(v);
        }
        // Not accepted: let clap word the error ("invalid value ... [possible values: ...]").
        match PossibleValuesParser::new(self.names.clone()).parse_ref(cmd, arg, value) {
            Err(e) => Err(e),
            Ok(_) => Err(cmd.clone().error(
                clap::error::ErrorKind::InvalidValue,
                format!("invalid value {value:?}"),
            )),
        }
    }

    fn possible_values(&self) -> Option<Box<dyn Iterator<Item = PossibleValue> + '_>> {
        Some(Box::new(self.names.iter().map(|n| PossibleValue::new(*n))))
    }
}

fn agent_values() -> DomainValue<Agent> {
    // `claude` is accepted as an alias of `claude-code` but not listed.
    DomainValue::new(Agent::ALL.iter().map(|a| a.as_str()), Agent::parse)
}

fn setup_scope_values() -> DomainValue<Scope> {
    DomainValue::new(["project", "local", "user"], Scope::parse)
}

fn severity_values() -> DomainValue<Severity> {
    DomainValue::new(["high", "medium", "low"], Severity::parse)
}

fn rating_values() -> DomainValue<FeedbackRating> {
    DomainValue::new(
        FeedbackRating::ALL.iter().map(FeedbackRating::as_str),
        FeedbackRating::parse,
    )
}

fn task_status_values() -> DomainValue<TaskStatus> {
    DomainValue::new(
        TaskStatus::ALL.iter().map(TaskStatus::as_str),
        TaskStatus::parse,
    )
}

fn memory_type_values() -> DomainValue<MemoryType> {
    DomainValue::new(
        MemoryType::ALL.iter().map(MemoryType::as_str),
        MemoryType::parse,
    )
}

fn memory_status_values() -> DomainValue<MemoryStatus> {
    DomainValue::new(
        MemoryStatus::ALL.iter().map(MemoryStatus::as_str),
        MemoryStatus::parse,
    )
}

fn memory_category_values() -> DomainValue<MemoryCategory> {
    DomainValue::new(
        MemoryCategory::ALL.iter().map(MemoryCategory::as_str),
        MemoryCategory::parse,
    )
}

fn symbol_kind_values() -> DomainValue<SymbolKind> {
    DomainValue::new(
        SymbolKind::ALL.iter().map(SymbolKind::as_str),
        SymbolKind::parse,
    )
}

fn language_values() -> DomainValue<Language> {
    DomainValue::new(Language::ALL.iter().map(Language::as_str), Language::parse)
}

/// The kinds of memory scope (`memory propose --scope`, `memory search --scope`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum ScopeKind {
    Workspace,
    Repository,
    Package,
    Task,
    Session,
}

impl ScopeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Workspace => "workspace",
            Self::Repository => "repository",
            Self::Package => "package",
            Self::Task => "task",
            Self::Session => "session",
        }
    }
}

/// `eval --backends a,b`: a comma-separated priority order (spaces around names are
/// ignored; unknown and repeated names are rejected).
#[derive(Debug, Clone)]
pub struct BackendOrder(pub Vec<String>);

fn parse_backend_order(raw: &str) -> Result<BackendOrder, String> {
    barnhouse_application::parse_backend_order(raw)
        .map(BackendOrder)
        .map_err(|e| e.to_string())
}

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
    /// Keep the index current in the foreground: every interval, compare
    /// indexed files with the working tree and re-index what changed
    /// (polling, not file-system events). Stop with Ctrl-C.
    Watch {
        /// Repository IDs. Defaults to all registered repositories.
        #[arg(value_name = "REPO")]
        repos: Vec<String>,
        /// Milliseconds between checks (minimum 200).
        #[arg(long, default_value_t = 1000, value_name = "MS")]
        interval_ms: u64,
    },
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
    /// Show a file's or symbol's neighbourhood (what it uses and what uses it), or the
    /// repository graph without a target. Text, JSON or Graphviz DOT.
    Graph(GraphArgs),
    /// Report what a change touches: approved memories citing changed files and their consumers
    /// in other repositories. Report-only unless --fail-on is given.
    Check(CheckArgs),
    /// What changed between each repository's previous and current index: files and
    /// symbols (compared by definition hash), and optionally what depends on them.
    Changes(ChangesArgs),
    /// Add Barnhouse's MCP server (and Claude Code hooks) to an agent's configuration.
    /// Shows the exact change and writes only after you confirm; backups are kept.
    Setup(SetupArgs),
    /// Engineering memory: decisions, constraints, conventions, learnings.
    #[command(subcommand)]
    Memory(MemoryCommand),
    /// Compile, explain and expand task-specific context packets.
    #[command(subcommand)]
    Context(ContextCommand),
    /// Evaluate retrieval quality on a labeled dataset (versus a grep-style baseline).
    Eval {
        /// Dataset JSON: {"version":1,"cases":[{"id","task","relevant":["repo:path"],"repositories":[]}]}
        dataset: PathBuf,
        #[arg(long)]
        budget: Option<u32>,
        /// Backend priority order for this run, e.g. `codebase-memory,native`
        /// (default: `knowledge.backends`). Compare backends by running twice.
        #[arg(long, value_parser = parse_backend_order)]
        backends: Option<BackendOrder>,
    },
    /// List knowledge backends: health, version, capabilities and the
    /// repositories each has indexed.
    Backends,
    /// Repositories and the links between them (package imports, HTTP calls; inferred).
    Map,
    /// Agent activity: MCP tool calls, what agents read and edited, context they were given.
    Activity {
        /// Entries to show (newest; printed oldest first).
        #[arg(long, default_value_t = 50)]
        limit: u32,
        /// Keep printing new entries as they are recorded (Ctrl-C to stop).
        /// With --json, one JSON object per line.
        #[arg(long, short = 'f')]
        follow: bool,
    },
    /// Full-screen dashboard: overview, repository map, explorer, memory approvals, tasks, context,
    /// live agent activity, dependency graph.
    Ui,
    /// Interactive prompt with slash commands (/help); reads commands from stdin when piped.
    Shell,
    /// Model Context Protocol server for coding agents.
    #[command(subcommand)]
    Mcp(McpCommand),
    /// Tasks, checkpoints and recovery briefs for resuming agent work.
    #[command(subcommand)]
    Task(TaskCommand),
    /// Agent sessions reported by hooks or `events ingest`.
    #[command(subcommand)]
    Session(SessionCommand),
    /// Agent-agnostic event intake.
    #[command(subcommand)]
    Events(EventsCommand),
    /// Agent hook adapters (optional; independent of MCP).
    #[command(subcommand)]
    Hooks(HooksCommand),
    /// Configuration commands.
    #[command(subcommand)]
    Config(ConfigCommand),
    /// Check workspace, configuration and database health (read-only).
    Doctor,
    /// Print a shell completion script to stdout, e.g. `barnhouse completions zsh > _barnhouse`.
    Completions {
        /// bash, elvish, fish, powershell or zsh.
        #[arg(value_enum)]
        shell: clap_complete::Shell,
    },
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
    /// Trust a workspace on this computer. Hooks, MCP servers and commands run without
    /// --workspace use a workspace found from the current directory only if it is trusted
    /// and owned by you. Shows what the workspace's configuration runs, then asks.
    Trust {
        /// The workspace root. Defaults to --workspace or the workspace found from the
        /// current directory.
        path: Option<PathBuf>,
        /// Trust without asking (required when there is no terminal).
        #[arg(long)]
        yes: bool,
    },
    /// Stop trusting a workspace (it may no longer exist). Asks nothing: this only removes access.
    Untrust {
        /// The workspace root. Defaults to --workspace or the workspace found from the
        /// current directory.
        path: Option<PathBuf>,
    },
    /// List the workspaces this user trusts, and the file they are kept in.
    Trusted,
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

#[derive(Debug, Subcommand)]
pub enum ContextCommand {
    /// Compile a context packet for a task (Markdown; --json for the full packet).
    Compile(Box<ContextCompileArgs>),
    /// Show scores, reasons, exclusions and feedback of a packet.
    Explain { id: String },
    /// Recompile a packet with more budget and show what was added.
    Expand {
        id: String,
        /// Extra tokens (default: the packet's budget again).
        #[arg(long)]
        tokens: Option<u32>,
    },
    /// Approved memories citing a file and what depends on it (importers,
    /// callers of changed symbols, HTTP clients of its routes).
    File {
        /// Absolute path, path relative to the current directory, or `repo:path`.
        path: String,
        /// Memories only; skip the dependency lookup.
        #[arg(long)]
        no_dependents: bool,
        /// Keep only the memories, then dependents, that fit this many tokens (estimated).
        #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..))]
        max_tokens: Option<u32>,
    },
    /// Record whether an item helped (useful, irrelevant) or what was missing (missing).
    Feedback {
        id: String,
        /// Item key from the packet (e.g. `symbol:repo:path#Name`), or what was missing.
        item: String,
        /// useful, irrelevant or missing.
        #[arg(value_parser = rating_values())]
        rating: FeedbackRating,
        #[arg(long)]
        note: Option<String>,
    },
}

#[derive(Debug, Args)]
pub struct ContextCompileArgs {
    /// Task description.
    #[arg(required = true, num_args = 1..)]
    pub task: Vec<String>,
    /// Restrict to repositories (repeatable).
    #[arg(long = "repo", value_name = "REPO")]
    pub repos: Vec<String>,
    /// Estimated-token budget (default: context.default_token_budget).
    #[arg(long)]
    pub budget: Option<u32>,
    /// Known starting point (repeatable): repo:path, repo:path#Symbol, repo#Symbol.
    #[arg(long = "seed", value_name = "TARGET")]
    pub seeds: Vec<String>,
    #[arg(long)]
    pub no_memories: bool,
    #[arg(long)]
    pub no_code: bool,
    /// Do not follow imports from the strongest code hits.
    #[arg(long)]
    pub no_dependencies: bool,
    /// External task identifier (task-scoped memories are included).
    #[arg(long = "task-ref", value_name = "ID")]
    pub task_ref: Option<String>,
    /// Agent session identifier (session-scoped memories are included).
    #[arg(long, value_name = "ID")]
    pub session: Option<String>,
    /// Recorded with the packet.
    #[arg(long)]
    pub role: Option<String>,
    /// Do not store the packet (it cannot be explained, expanded or rated
    /// afterwards).
    #[arg(long)]
    pub no_store: bool,
}

#[derive(Debug, Subcommand)]
pub enum MemoryCommand {
    /// Propose a new memory (as the local user). Use --approve to approve it immediately.
    Propose(Box<MemoryProposeArgs>),
    /// Propose a new version of a memory. The approved version stays until the new one is approved.
    Update(Box<MemoryUpdateArgs>),
    /// Approve a proposed version (supersedes the previously approved one).
    Approve {
        /// Memory id, short id (last 6+ characters) or lineage id.
        id: String,
        #[arg(long)]
        reason: Option<String>,
    },
    /// Reject a proposed version.
    Reject {
        id: String,
        #[arg(long, required = true)]
        reason: String,
    },
    /// Show a memory with its sources and version history.
    Show { id: String },
    /// Search memories (approved only unless --status or --all is given).
    Search(MemorySearchArgs),
    /// Re-check cited files and symbols against the current index.
    Verify,
    /// Report lint warnings, stale memories and similar pairs. Changes nothing.
    Audit {
        /// Exit with a failure when anything is reported.
        #[arg(long)]
        strict: bool,
    },
    /// Write approved memories as Markdown files (default: .barnhouse-context/memories).
    Export {
        /// Target directory, e.g. inside a repository to share memories with its code.
        #[arg(long, value_name = "DIR")]
        dir: Option<PathBuf>,
        /// Report differences without writing; exits 14 if the directory is out of date.
        #[arg(long)]
        check: bool,
        /// Remove files of memories that are no longer approved here.
        #[arg(long)]
        prune: bool,
    },
    /// Propose memories from existing guidance or review comments (you approve them).
    #[command(subcommand)]
    Capture(CaptureCommand),
    /// Read memory files as proposals (never approved automatically).
    Import {
        /// Source directory (default: .barnhouse-context/memories).
        #[arg(long, value_name = "DIR")]
        dir: Option<PathBuf>,
        /// Report what would be proposed without storing anything.
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Debug, Args)]
pub struct SetupArgs {
    /// claude-code, cursor, codex, gemini or opencode.
    #[arg(value_parser = agent_values())]
    pub agent: Agent,
    /// project (workspace files to share), local (workspace, yours only; Claude Code) or
    /// user (your home directory).
    #[arg(long, default_value = "project", value_parser = setup_scope_values())]
    pub scope: Scope,
    /// Show the change without writing anything.
    #[arg(long, conflicts_with = "yes")]
    pub dry_run: bool,
    /// Write without asking.
    #[arg(long)]
    pub yes: bool,
    /// Remove Barnhouse's entries instead (everything else is kept; also strips
    /// the instructions block when the rules file has one).
    #[arg(long)]
    pub remove: bool,
    /// Also write a short "when to use Barnhouse" block between marker comments
    /// into the agent's rules file (CLAUDE.md, AGENTS.md, GEMINI.md or
    /// .cursor/rules/barnhouse.mdc). With --remove, requires the block.
    #[arg(long)]
    pub instructions: bool,
    /// Also write a Barnhouse skill, `.claude/skills/barnhouse/SKILL.md` (project) or
    /// `~/.claude/skills/barnhouse/SKILL.md` (user), which Claude Code and OpenCode load on demand
    /// (claude-code and opencode only; its benefit is unmeasured). With --remove, deletes it.
    #[arg(long)]
    pub skill: bool,
    /// With --skill: overwrite or delete a SKILL.md that Barnhouse did not write or that was
    /// edited since (the previous contents are backed up).
    #[arg(long, requires = "skill")]
    pub force: bool,
    /// Barnhouse executable agents should run (default: this one).
    #[arg(long, value_name = "PATH")]
    pub program: Option<PathBuf>,
    /// gemini and opencode with --scope user only: write the server entry (printed command for
    /// opencode) without --workspace, so it serves the project it starts in when that project's
    /// workspace is trusted. Trusts this workspace once you confirm. Everything else stays pinned.
    #[arg(long, conflicts_with = "remove")]
    pub per_project: bool,
}

#[derive(Debug, Args)]
pub struct CheckArgs {
    /// Compare with where the branch forked from this revision (e.g. main, origin/main);
    /// default: uncommitted changes against HEAD.
    #[arg(long, value_name = "REV")]
    pub base: Option<String>,
    /// Repository (repeatable; default: all registered).
    #[arg(long = "repo", value_name = "REPO")]
    pub repos: Vec<String>,
    /// Also read exported memory files from this directory as approved (repeatable).
    #[arg(long = "memories", value_name = "DIR")]
    pub memories: Vec<PathBuf>,
    /// Skip looking up consumers in other repositories.
    #[arg(long)]
    pub no_consumers: bool,
    /// Exit 15 if a finding is at least this severe: high, medium or low.
    #[arg(long, value_name = "SEVERITY", value_parser = severity_values())]
    pub fail_on: Option<Severity>,
    /// Print Markdown (e.g. for $GITHUB_STEP_SUMMARY) instead of text; ignored with --json.
    #[arg(long)]
    pub markdown: bool,
}

#[derive(Debug, Args)]
pub struct ChangesArgs {
    /// Repository (repeatable; default: all registered).
    #[arg(long = "repo", value_name = "REPO")]
    pub repos: Vec<String>,
    /// Also list code (in any repository) that imports a changed file or calls a
    /// changed symbol.
    #[arg(long)]
    pub dependents: bool,
}

#[derive(Debug, Subcommand)]
pub enum CaptureCommand {
    /// Sections of CLAUDE.md, AGENTS.md and CONTRIBUTING.md, and ADR decisions (read-only).
    Docs {
        /// Repository (repeatable; default: all registered).
        #[arg(long = "repo", value_name = "REPO")]
        repos: Vec<String>,
        /// Report what would be proposed without storing anything.
        #[arg(long)]
        dry_run: bool,
    },
    /// Recent pull-request review comments, read with your `gh` login (network).
    Reviews {
        #[arg(long, value_name = "REPO")]
        repo: String,
        /// Most new proposals to create.
        #[arg(long, default_value_t = 10, value_parser = clap::value_parser!(u32).range(1..=100))]
        limit: u32,
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Debug, Args)]
pub struct MemoryContentArgs {
    /// Memory text.
    #[arg(long, conflicts_with = "content_file")]
    pub content: Option<String>,
    /// Read the memory text from a file.
    #[arg(long, value_name = "PATH")]
    pub content_file: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct MemoryProposeArgs {
    /// architecture_decision, technical_constraint, repository_convention, package_convention,
    /// api_contract, implementation_learning, known_bug, task_outcome, operational_knowledge.
    #[arg(long = "type", value_name = "TYPE", value_parser = memory_type_values())]
    pub memory_type: MemoryType,
    #[arg(long)]
    pub title: String,
    #[command(flatten)]
    pub content: MemoryContentArgs,
    /// observed (must cite indexed sources), derived, or learned.
    #[arg(long, default_value = "learned", value_parser = memory_category_values())]
    pub category: MemoryCategory,
    /// workspace, repository, package, task or session (inferred from the other flags).
    #[arg(long, value_enum)]
    pub scope: Option<ScopeKind>,
    #[arg(long)]
    pub repo: Option<String>,
    /// Directory or file the memory applies to; `*` and `**` make it a glob.
    #[arg(long, value_name = "PATH")]
    pub package_path: Option<String>,
    #[arg(long)]
    pub task: Option<String>,
    #[arg(long)]
    pub session: Option<String>,
    /// Evidence (repeatable): repo:path[:start[-end]], repo:path#Symbol, repo@commit, https://…, memory:<id>.
    #[arg(long = "source", value_name = "SOURCE")]
    pub sources: Vec<String>,
    /// Free-text note added as a source.
    #[arg(long)]
    pub note: Option<String>,
    #[arg(long)]
    pub confidence: Option<f64>,
    /// Memory (id or lineage) this one replaces once approved.
    #[arg(long, value_name = "ID")]
    pub supersedes: Option<String>,
    /// Name recorded as the author (default: local-user).
    #[arg(long, default_value = "local-user")]
    pub author: String,
    /// Approve immediately (you are the deciding human).
    #[arg(long)]
    pub approve: bool,
}

#[derive(Debug, Args)]
pub struct MemoryUpdateArgs {
    pub id: String,
    #[arg(long)]
    pub title: Option<String>,
    #[command(flatten)]
    pub content: MemoryContentArgs,
    #[arg(long, value_parser = memory_category_values())]
    pub category: Option<MemoryCategory>,
    #[arg(long, conflicts_with = "clear_confidence")]
    pub confidence: Option<f64>,
    #[arg(long)]
    pub clear_confidence: bool,
    /// Replace all sources (repeatable).
    #[arg(long = "source", value_name = "SOURCE")]
    pub sources: Vec<String>,
    #[arg(long, default_value = "local-user")]
    pub author: String,
}

#[derive(Debug, Args)]
pub struct MemorySearchArgs {
    /// Words to match in title and content (stemmed); empty lists everything.
    pub query: Vec<String>,
    #[arg(long = "type", value_name = "TYPE", value_parser = memory_type_values())]
    pub types: Vec<MemoryType>,
    /// proposed, approved, rejected, superseded (repeatable).
    #[arg(long = "status", value_name = "STATUS", value_parser = memory_status_values())]
    pub statuses: Vec<MemoryStatus>,
    /// All statuses.
    #[arg(long, conflicts_with = "statuses")]
    pub all: bool,
    #[arg(long = "category", value_name = "CATEGORY", value_parser = memory_category_values())]
    pub categories: Vec<MemoryCategory>,
    #[arg(long = "scope", value_name = "SCOPE", value_enum)]
    pub scopes: Vec<ScopeKind>,
    #[arg(long = "repo", value_name = "REPO")]
    pub repos: Vec<String>,
    #[arg(long, default_value_t = 20)]
    pub limit: u32,
    #[arg(long)]
    pub cursor: Option<String>,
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
    #[arg(long = "kind", value_name = "KIND", value_parser = symbol_kind_values())]
    pub kinds: Vec<SymbolKind>,
    /// Repository filter (repeatable).
    #[arg(long = "repo", value_name = "REPO")]
    pub repos: Vec<String>,
    /// Language filter (repeatable), e.g. --language typescript.
    #[arg(long = "language", value_name = "LANGUAGE", value_parser = language_values())]
    pub languages: Vec<Language>,
    /// Repository-relative path prefix.
    #[arg(long, value_name = "PREFIX")]
    pub path: Option<String>,
    #[arg(long, default_value_t = 20)]
    pub limit: u32,
    /// Continuation cursor from a previous page.
    #[arg(long)]
    pub cursor: Option<String>,
    /// Keep only the leading results that fit this many tokens (estimated).
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..))]
    pub max_tokens: Option<u32>,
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
    /// Keep only the leading (nearest) steps that fit this many tokens (estimated).
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..))]
    pub max_tokens: Option<u32>,
}

#[derive(Debug, Args)]
pub struct ImpactArgs {
    /// Files or symbols that change (`repo:path`, `repo:path#Symbol`, `repo#Symbol`, `Symbol`);
    /// with `--tests`, repository ids (default: all).
    #[arg(required_unless_present = "tests", num_args = 1..)]
    pub targets: Vec<String>,
    /// List the tests affected by the working tree's changes, or say to run everything.
    #[arg(long, conflicts_with_all = ["depth", "limit", "max_tokens"])]
    pub tests: bool,
    /// With `--tests`: compare with where the branch forked from this revision, not HEAD.
    #[arg(long, value_name = "REV", requires = "tests")]
    pub since: Option<String>,
    #[arg(long, default_value_t = 3)]
    pub depth: u8,
    #[arg(long, default_value_t = 50)]
    pub limit: u32,
    /// Keep only the leading (nearest) steps that fit this many tokens (estimated).
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..))]
    pub max_tokens: Option<u32>,
}

#[derive(Debug, Args)]
pub struct GraphArgs {
    /// File or symbol (`repo:path`, `repo:path#Symbol`, `repo#Symbol`); omit for repositories.
    pub target: Option<String>,
    /// Steps in each direction (1-3).
    #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u8).range(1..=3))]
    pub depth: u8,
    /// Print Graphviz DOT (e.g. `| dot -Tsvg > graph.svg`).
    #[arg(long)]
    pub dot: bool,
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
    /// Re-index only the given files (no directory walk), plus any paths
    /// already queued. Deleted, ignored or secret-like paths are removed.
    Refresh {
        /// Files: paths inside registered repositories, or `repo:relative/path`.
        #[arg(value_name = "PATH")]
        paths: Vec<String>,
        /// Only drain these repositories' queues (default: every repository
        /// with queued paths).
        #[arg(long = "repo", value_name = "REPO")]
        repos: Vec<String>,
        /// Stop starting new work after this many milliseconds; the rest
        /// stays queued.
        #[arg(long, value_name = "MS")]
        budget_ms: Option<u64>,
    },
}

#[derive(Debug, Subcommand)]
pub enum DbCommand {
    /// Remove index data nothing refers to (old file versions, abandoned snapshots) and
    /// compact the database. Memories, tasks, packets and activity are kept.
    #[command(override_usage = "barnhouse db maintain [--dry-run] [--prune-backups[=N]] [OPTIONS]")]
    Maintain {
        /// Report what would be removed without changing anything.
        #[arg(long)]
        dry_run: bool,
        /// Also delete Barnhouse's automatic backups (pre-migration, pre-restore, setup,
        /// config) beyond the newest N of each kind; N defaults to 2 and the newest of a
        /// kind is always kept (0 acts as 1). Only names shaped like Barnhouse's own automatic backups are considered; other files, including `db backup` copies, are left alone.
        #[arg(
            long,
            value_name = "N",
            num_args = 0..=1,
            default_missing_value = "2",
            require_equals = true
        )]
        prune_backups: Option<usize>,
    },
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
pub enum TaskCommand {
    /// Create a task. --start also marks it in progress and focuses it.
    Create {
        /// Title.
        #[arg(required = true, num_args = 1..)]
        title: Vec<String>,
        #[arg(long)]
        description: Option<String>,
        /// Repositories the task concerns (repeatable; default: all).
        #[arg(long = "repo", value_name = "REPO")]
        repos: Vec<String>,
        #[arg(long)]
        start: bool,
    },
    /// Open, in-progress and blocked tasks (or --status / --all).
    List {
        /// open, in_progress, blocked, done, cancelled (repeatable).
        #[arg(long = "status", value_name = "STATUS", value_parser = task_status_values())]
        statuses: Vec<TaskStatus>,
        #[arg(long, conflicts_with = "statuses")]
        all: bool,
        #[arg(long, default_value_t = 50)]
        limit: u32,
    },
    /// A task with its checkpoints, sessions and changed files (default: the focused task).
    Show { id: Option<String> },
    /// Mark a task in progress and focus it: agent work reported by hooks is attributed to it.
    Start { id: String },
    /// Change title, description, status or outcome. Closing the focused task clears the focus.
    Update {
        id: String,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        description: Option<String>,
        /// open, in_progress, blocked, done, cancelled.
        #[arg(long, value_parser = task_status_values())]
        status: Option<TaskStatus>,
        #[arg(long)]
        outcome: Option<String>,
    },
    /// Record progress and next steps with the current Git state (default: the focused task).
    Checkpoint {
        id: Option<String>,
        #[arg(long)]
        summary: String,
        /// Next step (repeatable).
        #[arg(long = "next", value_name = "STEP")]
        next: Vec<String>,
    },
    /// What to resume: latest checkpoint, files changed since, Git drift, task memories.
    Recover { id: Option<String> },
}

#[derive(Debug, Subcommand)]
pub enum SessionCommand {
    /// Recently seen agent sessions.
    List {
        #[arg(long)]
        active: bool,
        #[arg(long, default_value_t = 20)]
        limit: u32,
    },
}

#[derive(Debug, Subcommand)]
pub enum EventsCommand {
    /// Read one agent event (JSON, schema_version 1) from stdin and record it.
    Ingest,
}

#[derive(Debug, Subcommand)]
pub enum HooksCommand {
    /// Claude Code hooks.
    #[command(subcommand)]
    ClaudeCode(ClaudeCodeCommand),
}

#[derive(Debug, Subcommand)]
pub enum ClaudeCodeCommand {
    /// Hook entry point: reads hook input on stdin. Never blocks Claude Code:
    /// problems are reported on stderr and the exit code is always 0.
    Run,
    /// Print hook settings to merge into a Claude Code settings file (nothing is written).
    Settings {
        /// Barnhouse executable to call (default: this one).
        #[arg(long, value_name = "PATH")]
        program: Option<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
pub enum McpCommand {
    /// Serve MCP over stdin/stdout for one workspace (no network listener).
    /// Callers are recorded as agents: they can propose memories, never approve them.
    Serve {
        /// Agent name recorded on proposals and feedback (default: the client's reported name).
        #[arg(long, value_name = "NAME")]
        agent: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum ConfigCommand {
    /// Print the effective configuration (defaults applied).
    Show,
    /// Print the JSON Schema for config.toml: of --config-version, else of the version
    /// the workspace's file has, else of the current version (2).
    Schema {
        /// Configuration version (1 or 2).
        #[arg(long = "config-version", value_name = "N")]
        config_version: Option<u32>,
        /// Write the current version's schema to .barnhouse/config.schema.json and print the
        /// `#:schema` line to add to config.toml by hand. Never edits config.toml.
        #[arg(long, conflicts_with = "config_version")]
        install: bool,
    },
    /// Print the absolute path of the workspace's config.toml.
    Path,
    /// Check config.toml (or FILE) without opening the database. Exit 0 when valid, 3 with
    /// every diagnostic when not.
    Validate {
        /// A config file to check instead of the workspace's.
        #[arg(value_name = "FILE")]
        file: Option<PathBuf>,
    },
    /// Rewrite a version 1 config.toml as version 2: drops the keys that were
    /// parsed and ignored (ADR 0065), keeps everything else, shows the change
    /// and writes only after you confirm; the old file is backed up. Never runs
    /// by itself.
    Migrate {
        /// Show the change without writing anything.
        #[arg(long, conflicts_with = "yes")]
        dry_run: bool,
        /// Write without asking.
        #[arg(long)]
        yes: bool,
    },
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn cli_definition_is_consistent() {
        Cli::command().debug_assert();
    }

    fn parse(args: &[&str]) -> Command {
        let mut full = vec!["barnhouse"];
        full.extend_from_slice(args);
        Cli::try_parse_from(full).unwrap().command
    }

    fn rejects(args: &[&str]) -> String {
        let mut full = vec!["barnhouse"];
        full.extend_from_slice(args);
        let e = Cli::try_parse_from(full).unwrap_err();
        assert!(
            matches!(
                e.kind(),
                clap::error::ErrorKind::InvalidValue | clap::error::ErrorKind::ValueValidation
            ),
            "{args:?}: {:?}",
            e.kind()
        );
        e.to_string()
    }

    /// Every spelling that parsed by hand before still parses to the same value.
    #[test]
    fn every_accepted_spelling_parses_to_the_same_value() {
        for (word, agent) in [
            ("claude-code", Agent::ClaudeCode),
            ("claude", Agent::ClaudeCode),
            ("cursor", Agent::Cursor),
            ("codex", Agent::Codex),
            ("gemini", Agent::Gemini),
            ("opencode", Agent::OpenCode),
        ] {
            let Command::Setup(a) = parse(&["setup", word]) else {
                panic!()
            };
            assert_eq!((a.agent, a.scope), (agent, Scope::Project), "{word}");
        }
        for (word, scope) in [
            ("project", Scope::Project),
            ("local", Scope::Local),
            ("user", Scope::User),
        ] {
            let Command::Setup(a) = parse(&["setup", "cursor", "--scope", word]) else {
                panic!()
            };
            assert_eq!(a.scope, scope, "{word}");
        }
        for t in MemoryType::ALL {
            for c in MemoryCategory::ALL {
                let Command::Memory(MemoryCommand::Propose(a)) = parse(&[
                    "memory",
                    "propose",
                    "--type",
                    t.as_str(),
                    "--category",
                    c.as_str(),
                    "--title",
                    "x",
                ]) else {
                    panic!()
                };
                assert_eq!((a.memory_type, a.category), (*t, *c));
            }
        }
        let Command::Memory(MemoryCommand::Propose(a)) =
            parse(&["memory", "propose", "--type", "known_bug", "--title", "x"])
        else {
            panic!()
        };
        assert_eq!(a.category, MemoryCategory::Learned, "default category");
        for (word, scope) in [
            ("workspace", ScopeKind::Workspace),
            ("repository", ScopeKind::Repository),
            ("package", ScopeKind::Package),
            ("task", ScopeKind::Task),
            ("session", ScopeKind::Session),
        ] {
            let Command::Memory(MemoryCommand::Propose(a)) = parse(&[
                "memory",
                "propose",
                "--type",
                "known_bug",
                "--title",
                "x",
                "--scope",
                word,
            ]) else {
                panic!()
            };
            assert_eq!(a.scope, Some(scope), "{word}");
            let Command::Memory(MemoryCommand::Search(a)) =
                parse(&["memory", "search", "--scope", word])
            else {
                panic!()
            };
            assert_eq!(a.scopes, [scope], "{word}");
        }
        for c in MemoryCategory::ALL {
            let Command::Memory(MemoryCommand::Update(a)) =
                parse(&["memory", "update", "id", "--category", c.as_str()])
            else {
                panic!()
            };
            assert_eq!(a.category, Some(*c));
        }
        for s in MemoryStatus::ALL {
            let Command::Memory(MemoryCommand::Search(a)) =
                parse(&["memory", "search", "--status", s.as_str()])
            else {
                panic!()
            };
            assert_eq!(a.statuses, [*s]);
        }
        for (word, rating) in [
            ("useful", FeedbackRating::Useful),
            ("irrelevant", FeedbackRating::Irrelevant),
            ("missing", FeedbackRating::Missing),
        ] {
            let Command::Context(ContextCommand::Feedback { rating: r, .. }) =
                parse(&["context", "feedback", "id", "item", word])
            else {
                panic!()
            };
            assert_eq!(r, rating, "{word}");
        }
        for (word, sev) in [
            ("high", Severity::High),
            ("medium", Severity::Medium),
            ("low", Severity::Low),
        ] {
            let Command::Check(a) = parse(&["check", "--fail-on", word]) else {
                panic!()
            };
            assert_eq!(a.fail_on, Some(sev), "{word}");
        }
        for s in TaskStatus::ALL {
            let Command::Task(TaskCommand::List { statuses, .. }) =
                parse(&["task", "list", "--status", s.as_str()])
            else {
                panic!()
            };
            assert_eq!(statuses, [*s]);
            let Command::Task(TaskCommand::Update { status, .. }) =
                parse(&["task", "update", "id", "--status", s.as_str()])
            else {
                panic!()
            };
            assert_eq!(status, Some(*s));
        }
        for k in SymbolKind::ALL {
            for l in Language::ALL {
                let Command::Search(a) = parse(&[
                    "search",
                    "x",
                    "--kind",
                    k.as_str(),
                    "--language",
                    l.as_str(),
                ]) else {
                    panic!()
                };
                assert_eq!((a.kinds, a.languages), (vec![*k], vec![*l]));
            }
        }
        let Command::Eval { backends, .. } = parse(&["eval", "d.json", "--backends", "native"])
        else {
            panic!()
        };
        assert_eq!(backends.unwrap().0, ["native"]);
        let Command::Eval { backends, .. } =
            parse(&["eval", "d.json", "--backends", " codebase-memory , native "])
        else {
            panic!()
        };
        assert_eq!(backends.unwrap().0, ["codebase-memory", "native"]);
    }

    #[test]
    fn invalid_values_are_rejected_with_the_possible_values() {
        for (args, expected) in [
            (&["setup", "vim"][..], "claude-code"),
            (&["setup", "cursor", "--scope", "world"], "project"),
            (
                &["memory", "propose", "--type", "nope", "--title", "x"],
                "known_bug",
            ),
            (
                &[
                    "memory",
                    "propose",
                    "--type",
                    "known_bug",
                    "--title",
                    "x",
                    "--category",
                    "nope",
                ],
                "observed",
            ),
            (
                &[
                    "memory",
                    "propose",
                    "--type",
                    "known_bug",
                    "--title",
                    "x",
                    "--scope",
                    "nope",
                ],
                "workspace",
            ),
            (
                &["memory", "update", "id", "--category", "nope"],
                "observed",
            ),
            (&["memory", "search", "--type", "nope"], "known_bug"),
            (&["memory", "search", "--status", "nope"], "proposed"),
            (&["memory", "search", "--category", "nope"], "observed"),
            (&["memory", "search", "--scope", "nope"], "workspace"),
            (&["context", "feedback", "id", "item", "nope"], "useful"),
            (&["check", "--fail-on", "nope"], "medium"),
            (&["task", "list", "--status", "nope"], "in_progress"),
            (&["task", "update", "id", "--status", "nope"], "cancelled"),
            (&["search", "x", "--kind", "nope"], "class"),
            (&["search", "x", "--language", "nope"], "typescript"),
            (&["eval", "d.json", "--backends", "nope"], "unknown backend"),
            (
                &["eval", "d.json", "--backends", "native,native"],
                "duplicate",
            ),
        ] {
            let message = rejects(args);
            assert!(message.contains(expected), "{args:?}: {message}");
        }
        // Case is not folded, as before.
        rejects(&["setup", "Cursor"]);
    }
}
