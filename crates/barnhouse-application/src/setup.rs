//! Agent setup (ADR 0020): add or remove Barnhouse's MCP server (and, for
//! Claude Code, its hooks) in an agent's configuration files.
//!
//! [`plan`] only reads and computes the exact changes; [`apply`] writes them
//! after the caller has shown them and the user confirmed. Every file
//! written is first copied to `.barnhouse/backups/setup/`. Only Barnhouse's
//! own entries are added or removed; everything else in the file is kept
//! (JSON key order is preserved). Files that do not parse are refused;
//! OpenCode configs that are not strict JSON are never rewritten (the
//! equivalent `opencode mcp add` command is printed instead).
//!
//! With `instructions`, setup also writes a short "when to use Barnhouse"
//! block into the agent's rules file between marker comments
//! ([`setup_instructions`]); `remove` deletes only that block.

use std::fs;
use std::path::{Path, PathBuf};

use barnhouse_shared::Timestamp;
use barnhouse_workspace::{WorkspaceError, WorkspaceLayout};
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::error::{AppError, AppResult};

/// Name of Barnhouse's MCP server entry in every agent.
pub const SERVER_NAME: &str = "barnhouse";
/// Agent configuration files larger than this are not edited.
const MAX_CONFIG_BYTES: u64 = 4 * 1024 * 1024;

#[path = "setup_instructions.rs"]
mod setup_instructions;
pub use setup_instructions::{BEGIN_PREFIX as INSTRUCTIONS_BEGIN, END as INSTRUCTIONS_END};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Agent {
    ClaudeCode,
    Cursor,
    Codex,
    Gemini,
    OpenCode,
}

impl Agent {
    pub const ALL: [Agent; 5] = [
        Agent::ClaudeCode,
        Agent::Cursor,
        Agent::Codex,
        Agent::Gemini,
        Agent::OpenCode,
    ];

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "claude-code" | "claude" => Some(Self::ClaudeCode),
            "cursor" => Some(Self::Cursor),
            "codex" => Some(Self::Codex),
            "gemini" => Some(Self::Gemini),
            "opencode" => Some(Self::OpenCode),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Cursor => "cursor",
            Self::Codex => "codex",
            Self::Gemini => "gemini",
            Self::OpenCode => "opencode",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// Files in the workspace, meant to be shared (committed).
    Project,
    /// Files in the workspace, yours only (Claude Code).
    Local,
    /// Files in your home directory (all projects).
    User,
}

impl Scope {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "project" => Some(Self::Project),
            "local" => Some(Self::Local),
            "user" => Some(Self::User),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Local => "local",
            Self::User => "user",
        }
    }
}

#[derive(Debug, Clone)]
pub struct SetupRequest {
    pub agent: Agent,
    pub scope: Scope,
    /// Absolute path of the `barnhouse` executable to run.
    pub program: PathBuf,
    /// The user's home directory (user scope).
    pub home: PathBuf,
    /// Remove Barnhouse's entries instead of adding them.
    pub remove: bool,
    /// Claude Code: the `hooks` object to install (from the hooks adapter's
    /// settings generator).
    pub claude_hooks: Value,
    /// The text of the "when to use Barnhouse" block. With `Some`, setup
    /// adds it to (or, with `remove`, strips it from) the agent's rules file;
    /// with `None` it is left alone, except that `remove` still strips a
    /// block that is there.
    pub instructions: Option<String>,
    /// The skill template (`barnhouse_claude_code::SKILL`). With `Some`, setup
    /// writes `.claude/skills/barnhouse/SKILL.md` (Claude Code and OpenCode
    /// only); with `remove` it deletes that file. With `None` it is left
    /// alone, except that `remove` still deletes an unedited one of ours.
    pub skill: Option<String>,
    /// Overwrite or delete a `SKILL.md` that Barnhouse did not write or that
    /// was edited since (the previous contents are backed up).
    pub force: bool,
    /// Write the MCP entry (Gemini CLI) or print the command (OpenCode)
    /// without `--workspace`, so the server serves the project it starts in
    /// if that project has a trusted workspace (ADR 0075). Only Gemini CLI
    /// and OpenCode at user scope; anything else is an error.
    pub per_project: bool,
}

/// One file to change.
#[derive(Debug, Clone, Serialize)]
pub struct PlannedFile {
    pub path: PathBuf,
    /// What Barnhouse changes in it.
    pub purpose: String,
    pub exists: bool,
    #[serde(skip)]
    pub before: String,
    #[serde(skip)]
    pub after: String,
    /// The file is deleted instead of written (a rules file that held only
    /// Barnhouse's block).
    pub delete: bool,
    /// Unified-style line diff.
    pub diff: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SetupPlan {
    pub agent: Agent,
    pub scope: Scope,
    pub remove: bool,
    /// Files that would change (unchanged files are left out).
    pub files: Vec<PlannedFile>,
    /// Steps Barnhouse does not do itself (e.g. files it never edits).
    pub notes: Vec<String>,
    /// The workspace root to record as trusted once the plan is confirmed
    /// (`--per-project`). `plan` and `apply` never write the trust record
    /// themselves: the caller does, after the user confirms.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trust: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AppliedFile {
    pub path: PathBuf,
    /// Copy of the previous contents, if the file existed.
    pub backup: Option<PathBuf>,
}

/// Is this hook handler one of Barnhouse's?
fn is_barnhouse_handler(h: &Value) -> bool {
    let args_form = h.get("args").and_then(Value::as_array).is_some_and(|a| {
        a.iter()
            .take(3)
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            == ["hooks", "claude-code", "run"]
    });
    let string_form = h
        .get("command")
        .and_then(Value::as_str)
        .is_some_and(|c| c.contains(" hooks claude-code run"));
    args_form || string_form
}

/// Remove Barnhouse's hook handlers; drop groups and events left empty.
fn strip_hooks(settings: &mut Map<String, Value>) {
    let Some(Value::Object(hooks)) = settings.get_mut("hooks") else {
        return;
    };
    for groups in hooks.values_mut() {
        if let Value::Array(groups) = groups {
            for g in groups.iter_mut() {
                if let Some(Value::Array(handlers)) = g.get_mut("hooks") {
                    handlers.retain(|h| !is_barnhouse_handler(h));
                }
            }
            groups.retain(|g| {
                g.get("hooks")
                    .and_then(Value::as_array)
                    .is_none_or(|h| !h.is_empty())
            });
        }
    }
    hooks.retain(|_, v| v.as_array().is_none_or(|a| !a.is_empty()));
    if hooks.is_empty() {
        settings.remove("hooks");
    }
}

fn parse_json(path: &Path, text: &str) -> AppResult<Map<String, Value>> {
    if text.trim().is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(m)) => Ok(m),
        Ok(_) => Err(AppError::InvalidInput(format!(
            "{} is not a JSON object; edit it by hand",
            path.display()
        ))),
        Err(e) => Err(AppError::InvalidInput(format!(
            "{} is not valid JSON ({e}); it was left unchanged",
            path.display()
        ))),
    }
}

fn to_json(m: &Map<String, Value>) -> String {
    let mut s = serde_json::to_string_pretty(m).unwrap_or_default();
    s.push('\n');
    s
}

/// The arguments of the MCP server entry. `Some(root)` pins `--workspace root`
/// (every scope and agent, ADR 0073). `None` is the per-project form, used
/// only for Gemini CLI's user-scope entry and OpenCode's user-scope command
/// with `--per-project`: the server finds a *trusted* workspace from its
/// working directory (ADR 0075).
fn server_args(workspace: Option<&str>) -> Vec<String> {
    let mut args: Vec<String> = ["mcp", "serve"].into_iter().map(str::to_owned).collect();
    if let Some(workspace) = workspace {
        args.push("--workspace".into());
        args.push(workspace.to_owned());
    }
    args
}

/// Add or remove `mcpServers.barnhouse` in a JSON settings object.
fn edit_mcp_json(
    m: &mut Map<String, Value>,
    program: &str,
    workspace: Option<&str>,
    remove: bool,
    extra: &[(&str, Value)],
) {
    let servers = m
        .entry("mcpServers")
        .or_insert_with(|| Value::Object(Map::new()));
    if let Value::Object(servers) = servers {
        if remove {
            servers.shift_remove(SERVER_NAME);
        } else {
            let mut entry = Map::new();
            entry.insert("command".into(), json!(program));
            entry.insert("args".into(), json!(server_args(workspace)));
            for (k, v) in extra {
                entry.insert((*k).to_owned(), v.clone());
            }
            servers.insert(SERVER_NAME.into(), Value::Object(entry));
        }
    }
    if m.get("mcpServers")
        .and_then(Value::as_object)
        .is_some_and(Map::is_empty)
        && remove
    {
        m.shift_remove("mcpServers");
    }
}

/// Add or remove `[mcp_servers.barnhouse]` in a Codex `config.toml`,
/// keeping comments and formatting.
fn edit_codex_toml(
    path: &Path,
    text: &str,
    program: &str,
    workspace: &str,
    remove: bool,
) -> AppResult<String> {
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e| {
        AppError::InvalidInput(format!(
            "{} is not valid TOML ({e}); it was left unchanged",
            path.display()
        ))
    })?;
    if remove {
        if let Some(t) = doc
            .get_mut("mcp_servers")
            .and_then(|i| i.as_table_like_mut())
        {
            t.remove(SERVER_NAME);
            if t.is_empty() {
                doc.remove("mcp_servers");
            }
        }
        return Ok(doc.to_string());
    }
    if doc.get("mcp_servers").is_none() {
        let mut t = toml_edit::Table::new();
        t.set_implicit(true);
        doc.insert("mcp_servers", toml_edit::Item::Table(t));
    }
    let servers = doc["mcp_servers"].as_table_mut().ok_or_else(|| {
        AppError::InvalidInput(format!(
            "`mcp_servers` in {} is not a table; edit it by hand",
            path.display()
        ))
    })?;
    let mut entry = toml_edit::Table::new();
    entry.insert("command", toml_edit::value(program));
    let mut args = toml_edit::Array::new();
    for a in server_args(Some(workspace)) {
        args.push(a);
    }
    entry.insert("args", toml_edit::value(args));
    servers.insert(SERVER_NAME, toml_edit::Item::Table(entry));
    Ok(doc.to_string())
}

/// Is `mcp` (OpenCode's `mcp` object) in the V2 shape, so that adding
/// `servers` cannot mix it with V1 `mcp.<name>` entries?
fn opencode_mcp_is_v2(mcp: &Value) -> bool {
    mcp.as_object().is_some_and(|m| {
        m.keys().all(|k| k == "servers" || k == "timeout")
            && m.get("servers").is_none_or(Value::is_object)
    })
}

/// Add or remove `mcp.servers.barnhouse` in an OpenCode `opencode.json`
/// (V2 shape). The caller has checked the shape with [`opencode_mcp_is_v2`].
fn edit_opencode_json(
    m: &mut Map<String, Value>,
    program: &str,
    workspace: Option<&str>,
    remove: bool,
) {
    if remove {
        let mut now_empty = false;
        if let Some(Value::Object(mcp)) = m.get_mut("mcp") {
            let mut removed = false;
            if let Some(Value::Object(servers)) = mcp.get_mut("servers")
                && servers.shift_remove(SERVER_NAME).is_some()
            {
                removed = true;
                if servers.is_empty() {
                    mcp.shift_remove("servers");
                }
            }
            now_empty = removed && mcp.is_empty();
        }
        if now_empty {
            m.shift_remove("mcp");
        }
        return;
    }
    let mcp = m.entry("mcp").or_insert_with(|| Value::Object(Map::new()));
    let Value::Object(mcp) = mcp else { return };
    let servers = mcp
        .entry("servers")
        .or_insert_with(|| Value::Object(Map::new()));
    let Value::Object(servers) = servers else {
        return;
    };
    let mut command = vec![program.to_owned()];
    command.extend(server_args(workspace));
    // Keep what the user added to an existing entry (`cwd`, `codemode`,
    // `disabled`, ...); only `type` and `command` are Barnhouse's.
    let mut entry = match servers.get(SERVER_NAME) {
        Some(Value::Object(old)) => old.clone(),
        _ => Map::new(),
    };
    entry.insert("type".into(), json!("local"));
    entry.insert("command".into(), json!(command));
    servers.insert(SERVER_NAME.into(), Value::Object(entry));
}

/// Quote `s` for a POSIX shell when it needs it (single quotes, `'` as `'\''`).
fn shell_quote(s: &str) -> String {
    // A leading `=`, `%`, `-` or `~` is special to some shells or to the
    // program, so only a letter, digit or `/` may start an unquoted word.
    let plain = s
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric() || c == '/')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c));
    if plain {
        s.to_owned()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

/// Flatten and cap text read from an untrusted config file before it is shown.
fn shown(s: &str) -> String {
    barnhouse_shared::text::truncate_chars(&barnhouse_shared::text::one_line(s), 200).into_owned()
}

/// Why Barnhouse must not write OpenCode's project config, or `None` when
/// it can round-trip `opencode.json`. Never rewrites what it cannot
/// round-trip: JSONC, a `.opencode/` config (which wins over the root
/// file), or a V1-shaped `mcp` object.
fn opencode_project_blocker(root: &Path) -> Option<String> {
    for rel in [
        "opencode.jsonc",
        ".opencode/opencode.json",
        ".opencode/opencode.jsonc",
    ] {
        if root.join(rel).exists() {
            return Some(format!("{rel} exists and OpenCode reads it"));
        }
    }
    let path = root.join("opencode.json");
    let text = match read_existing(&path) {
        Ok(None) => return None,
        Ok(Some(t)) => t,
        Err(e) => return Some(e.to_string()),
    };
    if text.trim().is_empty() {
        return None;
    }
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(m)) => match m.get("mcp") {
            Some(mcp) if !opencode_mcp_is_v2(mcp) => Some(
                "opencode.json has an `mcp` section that is not in the V2 `mcp.servers` shape"
                    .into(),
            ),
            _ => None,
        },
        Ok(_) => Some("opencode.json is not a JSON object".into()),
        Err(_) => Some("opencode.json is not strict JSON (comments or trailing commas?)".into()),
    }
}

/// Lines of a minimal diff between `a` and `b` (`-`, `+`, ` ` prefixes),
/// with up to two lines of context around changes.
pub fn line_diff(a: &str, b: &str) -> String {
    let a: Vec<&str> = a.lines().collect();
    let b: Vec<&str> = b.lines().collect();
    let (n, m) = (a.len(), b.len());
    if n * m > 4_000_000 {
        return format!("(file too large to diff: {n} → {m} lines)\n");
    }
    // Longest common subsequence table, filled from the end.
    let mut lcs = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[i][j] = if a[i] == b[j] {
                lcs[i + 1][j + 1] + 1
            } else {
                lcs[i + 1][j].max(lcs[i][j + 1])
            };
        }
    }
    let mut ops: Vec<(char, &str)> = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        if i < n && j < m && a[i] == b[j] {
            ops.push((' ', a[i]));
            i += 1;
            j += 1;
        } else if i < n && (j == m || lcs[i + 1][j] >= lcs[i][j + 1]) {
            ops.push(('-', a[i]));
            i += 1;
        } else {
            ops.push(('+', b[j]));
            j += 1;
        }
    }
    let near_change = |k: usize| {
        ops[k.saturating_sub(2)..(k + 3).min(ops.len())]
            .iter()
            .any(|(c, _)| *c != ' ')
    };
    let mut out = String::new();
    let mut skipped = false;
    for (k, (c, line)) in ops.iter().enumerate() {
        if *c == ' ' && !near_change(k) {
            if !skipped {
                out.push_str("  …\n");
                skipped = true;
            }
            continue;
        }
        skipped = false;
        out.push_str(&format!("{c} {line}\n"));
    }
    out
}

fn read_existing(path: &Path) -> AppResult<Option<String>> {
    match fs::metadata(path) {
        Ok(m) if !m.is_file() => Err(AppError::InvalidInput(format!(
            "{} is not a regular file",
            path.display()
        ))),
        Ok(m) if m.len() > MAX_CONFIG_BYTES => Err(AppError::InvalidInput(format!(
            "{} is larger than {} MiB; edit it by hand",
            path.display(),
            MAX_CONFIG_BYTES / 1024 / 1024
        ))),
        Ok(_) => match fs::read_to_string(path) {
            Ok(t) => Ok(Some(t)),
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                Err(AppError::InvalidInput(format!(
                    "{} is not valid UTF-8 text; move it aside and run setup again",
                    path.display()
                )))
            }
            Err(e) => Err(io_error(path, e)),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io_error(path, e)),
    }
}

fn io_error(path: &Path, source: std::io::Error) -> AppError {
    AppError::Workspace(WorkspaceError::io(path, source))
}

/// Where a file of `scope` lives. Workspace files must stay inside the
/// workspace (a symlinked directory pointing elsewhere is refused); a
/// symlinked file in the home directory is written at its target.
fn resolve_target(layout: &WorkspaceLayout, scope: Scope, path: PathBuf) -> AppResult<PathBuf> {
    // The deepest existing ancestor decides where the path really goes.
    let mut existing = path.as_path();
    let mut rest = Vec::new();
    while !existing.exists() {
        let (Some(parent), Some(name)) = (existing.parent(), existing.file_name()) else {
            break;
        };
        rest.push(name.to_owned());
        existing = parent;
    }
    let mut real = fs::canonicalize(existing).map_err(|e| io_error(existing, e))?;
    for name in rest.into_iter().rev() {
        real.push(name);
    }
    if scope != Scope::User && !real.starts_with(layout.root()) {
        return Err(AppError::InvalidInput(format!(
            "{} resolves outside the workspace ({}); refusing to write it",
            path.display(),
            real.display()
        )));
    }
    Ok(real)
}

struct Target {
    path: PathBuf,
    purpose: String,
    kind: TargetKind,
}

enum TargetKind {
    McpJson(Vec<(&'static str, Value)>),
    ClaudeHooks,
    CodexToml,
    OpenCodeJson,
    /// The instructions block; `front` is written first into a new file.
    Instructions {
        front: Option<&'static str>,
    },
    /// `.claude/skills/barnhouse/SKILL.md`, rendered for this program and workspace.
    Skill,
}

/// Prefix of the line that marks a `SKILL.md` as written by Barnhouse.
const SKILL_MARKER: &str = "<!-- barnhouse:skill";
/// Placeholder in the skill template for the pinned command.
const SKILL_CLI: &str = "{{cli}}";

/// The text of `SKILL.md` for `program` and the workspace: the template with
/// `{{cli}}` replaced by the quoted program and `--workspace <root>` (user-scope
/// skills are pinned like every other command setup writes, ADR 0073), and the
/// marker line carrying a hash of everything else.
pub fn render_skill(template: &str, program: &Path, workspace: &str) -> String {
    let cli = format!(
        "{} --workspace {}",
        shell_quote(&program.display().to_string()),
        shell_quote(workspace)
    );
    let body = template.replace(SKILL_CLI, &cli);
    let mut marked = String::with_capacity(body.len() + 160);
    let mut placed = false;
    let mut offset = 0;
    for line in body.split_inclusive('\n') {
        if !placed && line.trim() == "<!-- barnhouse:skill -->" {
            let rest = format!("{}{}", &body[..offset], &body[offset + line.len()..]);
            let hash = blake3::hash(rest.as_bytes()).to_hex();
            let nl = if line.ends_with("\r\n") { "\r\n" } else { "\n" };
            marked.push_str(&format!(
                "{SKILL_MARKER} blake3={hash} (written by `barnhouse setup --skill`; if you edit this file setup stops overwriting it unless --force) -->{nl}"
            ));
            placed = true;
        } else {
            marked.push_str(line);
        }
        offset += line.len();
    }
    marked
}

/// Who wrote a `SKILL.md`.
#[derive(Debug, PartialEq, Eq)]
enum SkillOwner {
    /// No Barnhouse marker (or more than one).
    Foreign,
    /// Barnhouse wrote it and nothing changed since.
    Ours,
    /// Barnhouse wrote it; someone edited it.
    Edited,
}

/// Known limits (documented in the threat model): a `SKILL.md` that is itself a
/// symlink is read and written at its target (as for other files in the home
/// directory), including by `--remove`; and the CLI lines quote paths for a
/// POSIX shell, so a Windows `cmd` user sees single quotes.
fn skill_owner(text: &str) -> SkillOwner {
    let mut marker = None;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let t = line.trim();
        if t.starts_with(SKILL_MARKER) && t.ends_with("-->") {
            if marker.is_some() {
                return SkillOwner::Foreign;
            }
            marker = Some((offset, line));
        }
        offset += line.len();
    }
    let Some((at, line)) = marker else {
        return SkillOwner::Foreign;
    };
    let Some(recorded) = line
        .split_whitespace()
        .find_map(|w| w.strip_prefix("blake3="))
    else {
        return SkillOwner::Edited;
    };
    let rest = format!("{}{}", &text[..at], &text[at + line.len()..]);
    if blake3::hash(rest.as_bytes()).to_hex().as_str() == recorded {
        SkillOwner::Ours
    } else {
        SkillOwner::Edited
    }
}

fn skill_refusal(path: &Path, owner: Option<SkillOwner>, verb: &str) -> AppError {
    let why = if owner == Some(SkillOwner::Edited) {
        "was edited after Barnhouse wrote it"
    } else {
        "was not written by Barnhouse"
    };
    AppError::InvalidInput(format!(
        "{} {why}; not going to {verb} it. Pass --force to {verb} it (the previous contents are backed up)",
        path.display()
    ))
}

/// Where the skill file lives, or why this agent and scope have none.
fn skill_path(request: &SetupRequest, root: &Path, home: &Path) -> AppResult<PathBuf> {
    if !matches!(request.agent, Agent::ClaudeCode | Agent::OpenCode) {
        return Err(AppError::InvalidInput(format!(
            "--skill is for claude-code and opencode, which read .claude/skills; {} has no skills (use --instructions for its rules file)",
            request.agent.as_str()
        )));
    }
    let base = match request.scope {
        Scope::Project => root,
        Scope::User => home,
        Scope::Local => {
            return Err(AppError::InvalidInput(
                "a skill has no local scope; use --scope project or --scope user".into(),
            ));
        }
    };
    Ok(base.join(".claude/skills/barnhouse/SKILL.md"))
}

/// The rules file the instructions block goes into, and the front matter
/// a new file starts with.
fn instructions_file(
    request: &SetupRequest,
    root: &Path,
    home: &Path,
) -> AppResult<(PathBuf, Option<&'static str>)> {
    let user = request.scope == Scope::User;
    Ok(match request.agent {
        Agent::ClaudeCode => (
            match request.scope {
                Scope::Project => root.join("CLAUDE.md"),
                Scope::Local => root.join("CLAUDE.local.md"),
                Scope::User => home.join(".claude/CLAUDE.md"),
            },
            None,
        ),
        Agent::Codex if user => (home.join(".codex/AGENTS.md"), None),
        Agent::Codex => (root.join("AGENTS.md"), None),
        Agent::OpenCode if user => (home.join(".config/opencode/AGENTS.md"), None),
        Agent::OpenCode => (root.join("AGENTS.md"), None),
        Agent::Gemini if user => (home.join(".gemini/GEMINI.md"), None),
        Agent::Gemini => (root.join("GEMINI.md"), None),
        Agent::Cursor if user => {
            return Err(AppError::InvalidInput(
                "cursor keeps user rules in its settings, not in a file; use --scope project"
                    .into(),
            ));
        }
        Agent::Cursor => (
            root.join(".cursor/rules/barnhouse.mdc"),
            Some(setup_instructions::CURSOR_FRONT_MATTER),
        ),
    })
}

/// Compute the changes for `request` without writing anything.
pub fn plan(layout: &WorkspaceLayout, request: &SetupRequest) -> AppResult<SetupPlan> {
    let root = layout.root();
    let home = &request.home;
    let ws = layout.root_str().to_owned();
    if request.program.to_str().is_none() || root.to_str().is_none() {
        return Err(AppError::InvalidInput(
            "the barnhouse program path and the workspace path must be valid UTF-8".into(),
        ));
    }
    let program = request.program.display().to_string();
    // The paths go into printed shell commands and notes: refuse control
    // characters (newlines, escape sequences) outright.
    for (what, v) in [("program", &program), ("workspace", &ws)] {
        if v.chars().any(|c| {
            c.is_control()
                || matches!(c, '\u{2028}' | '\u{2029}' | '\u{feff}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        }) {
            return Err(AppError::InvalidInput(format!(
                "the {what} path contains a control or bidirectional-formatting character; refusing to print or write it"
            )));
        }
    }
    if request.skill.is_some() {
        // The paths are written into inline-code spans of the skill text: a
        // backtick would close the span and let the rest read as prose.
        for (what, v) in [("program", &program), ("workspace", &ws)] {
            if v.contains('`') {
                return Err(AppError::InvalidInput(format!(
                    "the {what} path contains a backtick, which --skill cannot write safely into the skill text; use a path without one"
                )));
            }
        }
    }
    if request.per_project
        && !(matches!(request.agent, Agent::Gemini | Agent::OpenCode)
            && request.scope == Scope::User)
    {
        return Err(AppError::InvalidInput(format!(
            "--per-project is only for gemini and opencode with --scope user, not {} with --scope {}: every other integration stays pinned to its workspace because it is not known to start its server in the project (ADR 0073, ADR 0075)",
            request.agent.as_str(),
            request.scope.as_str()
        )));
    }
    // `None`: the per-project form, without `--workspace`.
    let pin: Option<&str> = (!request.per_project).then_some(ws.as_str());
    let mut notes = Vec::new();
    let mut targets: Vec<Target> = Vec::new();
    let unsupported = |what: &str| {
        AppError::InvalidInput(format!(
            "{} has no {} scope; use --scope project or --scope user",
            request.agent.as_str(),
            what
        ))
    };
    let mcp_command = format!(
        "{} mcp serve{}",
        shell_quote(&program),
        pin.map(|w| format!(" --workspace {}", shell_quote(w)))
            .unwrap_or_default()
    );
    match (request.agent, request.scope) {
        (Agent::ClaudeCode, scope) => {
            let settings = match scope {
                Scope::Project => root.join(".claude/settings.json"),
                Scope::Local => root.join(".claude/settings.local.json"),
                Scope::User => home.join(".claude/settings.json"),
            };
            targets.push(Target {
                path: settings,
                purpose: "hooks".into(),
                kind: TargetKind::ClaudeHooks,
            });
            if scope == Scope::Project {
                targets.push(Target {
                    path: root.join(".mcp.json"),
                    purpose: "MCP server".into(),
                    kind: TargetKind::McpJson(vec![]),
                });
                if !request.remove {
                    notes.push(
                        "Claude Code asks once before using a project's .mcp.json server; approve `barnhouse` when prompted.".into(),
                    );
                }
            } else {
                // Local and user MCP servers live in ~/.claude.json, which
                // Claude Code owns; Barnhouse does not edit it.
                let flag = scope.as_str();
                notes.push(if request.remove {
                    format!("Remove the MCP server with: claude mcp remove --scope {flag} {SERVER_NAME}")
                } else {
                    format!("Add the MCP server with: claude mcp add --scope {flag} {SERVER_NAME} -- {mcp_command}")
                });
            }
        }
        (Agent::Cursor, Scope::Local)
        | (Agent::Gemini, Scope::Local)
        | (Agent::OpenCode, Scope::Local)
        | (Agent::Codex, Scope::Local) => {
            return Err(unsupported("local"));
        }
        (Agent::Cursor, scope) => targets.push(Target {
            path: match scope {
                Scope::User => home.join(".cursor/mcp.json"),
                _ => root.join(".cursor/mcp.json"),
            },
            purpose: "MCP server".into(),
            kind: TargetKind::McpJson(vec![]),
        }),
        (Agent::Gemini, scope) => targets.push(Target {
            path: match scope {
                Scope::User => home.join(".gemini/settings.json"),
                _ => root.join(".gemini/settings.json"),
            },
            purpose: "MCP server".into(),
            kind: TargetKind::McpJson(vec![]),
        }),
        (Agent::OpenCode, scope) => {
            let blocker = if scope == Scope::User {
                Some("Barnhouse never writes your global OpenCode config".to_owned())
            } else {
                opencode_project_blocker(root)
            };
            match blocker {
                None => targets.push(Target {
                    path: root.join("opencode.json"),
                    purpose: "MCP server".into(),
                    kind: TargetKind::OpenCodeJson,
                }),
                Some(why) => {
                    let global = if scope == Scope::User {
                        " --global"
                    } else {
                        ""
                    };
                    let config = if scope == Scope::User {
                        "~/.config/opencode/opencode.json(c)"
                    } else {
                        "the project's opencode.json(c)"
                    };
                    notes.push(if request.remove {
                        format!("{why}; to remove, delete `mcp.servers.{SERVER_NAME}` from {config} by hand.")
                    } else {
                        format!("{why}; add the MCP server with: opencode mcp add {SERVER_NAME}{global} -- {mcp_command}")
                    });
                }
            }
        }
        (Agent::Codex, scope) => {
            targets.push(Target {
                path: match scope {
                    Scope::User => home.join(".codex/config.toml"),
                    _ => root.join(".codex/config.toml"),
                },
                purpose: "MCP server".into(),
                kind: TargetKind::CodexToml,
            });
            if scope == Scope::Project && !request.remove {
                notes.push(
                    "Codex reads a project's .codex/config.toml only when the project is trusted."
                        .into(),
                );
            }
        }
    }
    if request.instructions.is_some() || request.remove {
        match instructions_file(request, root, home) {
            Ok((path, front)) if request.instructions.is_some() || path.is_file() => {
                targets.push(Target {
                    path,
                    purpose: "instructions".into(),
                    kind: TargetKind::Instructions { front },
                });
            }
            Err(e) if request.instructions.is_some() => return Err(e),
            _ => {}
        }
    }
    if request.skill.is_some() {
        // Explicit: an unsupported agent or scope is an error.
        let path = skill_path(request, root, home)?;
        targets.push(Target {
            path,
            purpose: "skill".into(),
            kind: TargetKind::Skill,
        });
        if !request.remove {
            notes.push(
                "The skill's benefit for agents is unmeasured. If it does not show up, start a new session (Claude Code: /reload-skills).".into(),
            );
        }
    } else if request.remove
        && let Ok(path) = skill_path(request, root, home)
        && path.is_file()
    {
        targets.push(Target {
            path,
            purpose: "skill".into(),
            kind: TargetKind::Skill,
        });
    }
    if request.scope != Scope::User && !request.remove {
        notes.push(format!(
            "Start {} from {} so it finds these files.",
            request.agent.as_str(),
            layout.root().display()
        ));
    }
    // The per-project form serves a project's workspace only once the user has
    // trusted it, and this one is trusted when the plan is confirmed (the
    // caller records it; nothing here writes the trust record).
    let trust = (request.per_project && !request.remove).then(|| root.to_path_buf());
    if trust.is_some() {
        // The root is a user's directory name: invisible characters written out.
        notes.push(format!(
            "trust: {}",
            barnhouse_shared::text::untrusted_line(&ws)
        ));
        if request.agent == Agent::OpenCode {
            notes.push(
                "The workspace is trusted when you confirm, even if you never run the printed command."
                    .into(),
            );
        }
        notes.push(
            "Projects without a trusted Barnhouse workspace get a server that explains how to trust one."
                .into(),
        );
    }

    let mut files = Vec::new();
    for t in targets {
        let explicit = match t.kind {
            TargetKind::Instructions { .. } => request.instructions.is_some(),
            TargetKind::Skill => request.skill.is_some(),
            _ => true,
        };
        let optional =
            matches!(t.kind, TargetKind::Instructions { .. } | TargetKind::Skill) && !explicit;
        let path = match resolve_target(layout, request.scope, t.path) {
            Ok(p) => p,
            Err(_) if optional => continue,
            Err(e) => return Err(e),
        };
        let existing = match read_existing(&path) {
            Ok(e) => e,
            // `--remove` without `--instructions` only cleans up a block it
            // can read; it never fails on a rules file.
            Err(_) if optional => continue,
            Err(e) => return Err(e),
        };
        let mut delete = false;
        let before = existing.clone().unwrap_or_default();
        let after = match &t.kind {
            TargetKind::McpJson(extra) => {
                let mut m = parse_json(&path, &before)?;
                edit_mcp_json(&mut m, &program, pin, request.remove, extra);
                to_json(&m)
            }
            TargetKind::ClaudeHooks => {
                let mut m = parse_json(&path, &before)?;
                strip_hooks(&mut m);
                if !request.remove {
                    let hooks = m
                        .entry("hooks")
                        .or_insert_with(|| Value::Object(Map::new()));
                    if let (Value::Object(hooks), Value::Object(new)) =
                        (hooks, &request.claude_hooks)
                    {
                        for (event, groups) in new {
                            let slot = hooks
                                .entry(event.clone())
                                .or_insert_with(|| Value::Array(vec![]));
                            if let (Value::Array(slot), Value::Array(groups)) = (slot, groups) {
                                slot.extend(groups.iter().cloned());
                            }
                        }
                    }
                }
                to_json(&m)
            }
            TargetKind::OpenCodeJson => {
                let mut m = parse_json(&path, &before)?;
                let present = m
                    .get("mcp")
                    .and_then(|v| v.get("servers"))
                    .and_then(|v| v.get(SERVER_NAME))
                    .is_some();
                if request.remove && !present {
                    // Nothing of ours to remove: keep the file byte for byte.
                    before.clone()
                } else {
                    edit_opencode_json(&mut m, &program, pin, request.remove);
                    to_json(&m)
                }
            }
            TargetKind::CodexToml => {
                edit_codex_toml(&path, &before, &program, &ws, request.remove)?
            }
            TargetKind::Skill => {
                let owner = existing.as_deref().map(skill_owner);
                let writable = (request.force && explicit) || owner == Some(SkillOwner::Ours);
                if request.remove {
                    match &existing {
                        None => {
                            notes.push(format!("no Barnhouse skill at {}", path.display()));
                            continue;
                        }
                        Some(_) if writable => {
                            delete = true;
                            String::new()
                        }
                        Some(_) if optional => continue,
                        Some(_) => return Err(skill_refusal(&path, owner, "delete")),
                    }
                } else {
                    let want = render_skill(
                        request.skill.as_deref().unwrap_or_default(),
                        &request.program,
                        &ws,
                    );
                    match &existing {
                        None => want,
                        Some(t) if *t == want => {
                            notes.push(format!("skill already up to date at {}", path.display()));
                            want
                        }
                        Some(_) if writable => want,
                        Some(_) => return Err(skill_refusal(&path, owner, "overwrite")),
                    }
                }
            }
            TargetKind::Instructions { front } => {
                let body = if request.remove {
                    None
                } else {
                    request.instructions.as_deref()
                };
                let edited = match setup_instructions::edit(&path, &before, body, *front) {
                    Ok(e) => e,
                    Err(_) if optional => continue,
                    Err(e) => return Err(e),
                };
                delete = edited.delete;
                if explicit && edited.after == before {
                    notes.push(if request.remove {
                        format!("no Barnhouse instructions block in {}", path.display())
                    } else {
                        format!("instructions already present in {}", path.display())
                    });
                }
                if !request.remove
                    && existing.is_none()
                    && request.agent == Agent::ClaudeCode
                    && path.parent().is_some_and(|d| d.join("AGENTS.md").is_file())
                {
                    notes.push(format!(
                        "Claude Code reads AGENTS.md only when no CLAUDE.md exists above the working directory; creating {} stops it reading {}. Add `@AGENTS.md` to it to keep both.",
                        path.display(),
                        path.with_file_name("AGENTS.md").display()
                    ));
                }
                if !request.remove
                    && existing.is_none()
                    && request.agent == Agent::OpenCode
                    && path.parent().is_some_and(|d| d.join("CLAUDE.md").is_file())
                {
                    notes.push(format!(
                        "OpenCode reads CLAUDE.md only when a directory has no AGENTS.md; creating {} stops it reading {}. Add its content or a pointer to it in AGENTS.md to keep both.",
                        path.display(),
                        path.with_file_name("CLAUDE.md").display()
                    ));
                }
                if !request.remove
                    && request.agent == Agent::Codex
                    && path
                        .parent()
                        .is_some_and(|d| d.join("AGENTS.override.md").is_file())
                {
                    notes.push(format!(
                        "{} has an AGENTS.override.md, which Codex reads instead of AGENTS.md.",
                        path.parent().unwrap_or(Path::new(".")).display()
                    ));
                }
                edited.after
            }
        };
        // Removing from a file that does not exist changes nothing.
        if after == before || (existing.is_none() && request.remove) {
            continue;
        }
        files.push(PlannedFile {
            diff: line_diff(&before, &after),
            path,
            purpose: t.purpose,
            exists: existing.is_some(),
            before,
            after,
            delete,
        });
    }
    Ok(SetupPlan {
        agent: request.agent,
        scope: request.scope,
        remove: request.remove,
        files,
        notes,
        trust,
    })
}

/// Write a confirmed plan. Each file must still hold what the plan read
/// (otherwise nothing more is written); previous contents are copied to
/// `.barnhouse/backups/setup/<time>/` first.
pub fn apply(layout: &WorkspaceLayout, plan: &SetupPlan) -> AppResult<Vec<AppliedFile>> {
    for f in &plan.files {
        let now = read_existing(&f.path)?.unwrap_or_default();
        if now != f.before {
            return Err(AppError::InvalidInput(format!(
                "{} changed since the plan was made; run setup again",
                f.path.display()
            )));
        }
    }
    let stamp = Timestamp::now().to_rfc3339().replace([':', '.'], "-");
    let backups = layout.state_dir().join("backups/setup").join(stamp);
    let mut applied = Vec::new();
    for (i, f) in plan.files.iter().enumerate() {
        let backup = if f.exists {
            fs::create_dir_all(&backups).map_err(|e| io_error(&backups, e))?;
            let name = format!(
                "{i}-{}",
                f.path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("file")
            );
            let b = backups.join(name);
            fs::write(&b, &f.before).map_err(|e| io_error(&b, e))?;
            fs::write(
                backups.join(format!("{i}-ORIGINAL_PATH")),
                format!("{}\n", f.path.display()),
            )
            .map_err(|e| io_error(&backups, e))?;
            Some(b)
        } else {
            None
        };
        if f.delete {
            fs::remove_file(&f.path).map_err(|e| io_error(&f.path, e))?;
            if f.purpose == "skill" {
                // Only an empty directory goes; anything else in it stays.
                if let Some(dir) = f.path.parent() {
                    let _ = fs::remove_dir(dir);
                }
            }
            applied.push(AppliedFile {
                path: f.path.clone(),
                backup,
            });
            continue;
        }
        let dir = f.path.parent().unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(dir).map_err(|e| io_error(dir, e))?;
        barnhouse_workspace::write_atomic(&f.path, f.after.as_bytes())
            .map_err(|e| io_error(&f.path, e))?;
        applied.push(AppliedFile {
            path: f.path.clone(),
            backup,
        });
    }
    Ok(applied)
}

/// What an agent configuration currently says about Barnhouse, for
/// `doctor`: (file, problem) pairs for entries that point at a missing
/// program or another workspace, Claude Code hooks that are out of date, or a
/// Barnhouse skill that differs from `expected_skill`.
pub fn integration_problems(
    layout: &WorkspaceLayout,
    home: &Path,
    expected_hooks: &Value,
    expected_skill: &str,
) -> Vec<(PathBuf, String)> {
    let root = layout.root();
    let ws = layout.root_str();
    let mut out = Vec::new();
    let mut check_server = |path: PathBuf, entry: Option<(String, Vec<String>)>| {
        let Some((command, args)) = entry else {
            return;
        };
        // Bare names are looked up on the agent's PATH; not checked here.
        if Path::new(&command).is_absolute() && !Path::new(&command).is_file() {
            out.push((
                path.clone(),
                format!("program {} does not exist", shown(&command)),
            ));
        }
        // An entry without `--workspace` is the per-project form (`setup
        // --per-project`, ADR 0075): current, not a problem.
        let pinned = args
            .windows(2)
            .find(|w| w[0] == "--workspace")
            .map(|w| w[1].clone());
        if let Some(p) = pinned
            && p != ws
            && path.starts_with(root)
        {
            out.push((
                path,
                format!("serves workspace {}, not {}", shown(&p), shown(ws)),
            ));
        }
    };
    let json_entry = |path: &Path| -> Option<(String, Vec<String>)> {
        let text = fs::read_to_string(path).ok()?;
        let v: Value = serde_json::from_str(&text).ok()?;
        let e = v.get("mcpServers")?.get(SERVER_NAME)?;
        Some((
            e.get("command")?.as_str()?.to_owned(),
            e.get("args")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
        ))
    };
    for p in [
        root.join(".mcp.json"),
        root.join(".cursor/mcp.json"),
        root.join(".gemini/settings.json"),
        home.join(".cursor/mcp.json"),
        home.join(".gemini/settings.json"),
    ] {
        let entry = json_entry(&p);
        check_server(p, entry);
    }
    for p in [
        root.join(".codex/config.toml"),
        home.join(".codex/config.toml"),
    ] {
        let entry = fs::read_to_string(&p)
            .ok()
            .and_then(|t| t.parse::<toml::Table>().ok())
            .and_then(|t| {
                let e = t.get("mcp_servers")?.get(SERVER_NAME)?.clone();
                Some((
                    e.get("command")?.as_str()?.to_owned(),
                    e.get("args")
                        .and_then(|a| a.as_array())
                        .map(|a| {
                            a.iter()
                                .filter_map(|v| v.as_str())
                                .map(str::to_owned)
                                .collect()
                        })
                        .unwrap_or_default(),
                ))
            });
        check_server(p, entry);
    }
    // OpenCode: `mcp.servers.barnhouse.command` is one array.
    let opencode_entry = root.join("opencode.json");
    let entry = fs::read_to_string(&opencode_entry)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| {
            let c = v
                .get("mcp")?
                .get("servers")?
                .get(SERVER_NAME)?
                .get("command")?
                .as_array()?
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect::<Vec<_>>();
            let (first, rest) = c.split_first()?;
            Some((first.clone(), rest.to_vec()))
        });
    check_server(opencode_entry, entry);
    // Claude Code hooks: present handlers must match what setup would write.
    for p in [
        root.join(".claude/settings.json"),
        root.join(".claude/settings.local.json"),
        home.join(".claude/settings.json"),
    ] {
        let Ok(text) = fs::read_to_string(&p) else {
            continue;
        };
        let Ok(Value::Object(m)) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        let Some(Value::Object(hooks)) = m.get("hooks") else {
            continue;
        };
        let ours = |groups: &Value| -> Vec<Value> {
            groups
                .as_array()
                .into_iter()
                .flatten()
                .filter(|g| {
                    g.get("hooks")
                        .and_then(Value::as_array)
                        .is_some_and(|h| h.iter().any(is_barnhouse_handler))
                })
                .cloned()
                .collect()
        };
        let installed: Vec<(&String, Vec<Value>)> = hooks
            .iter()
            .map(|(e, g)| (e, ours(g)))
            .filter(|(_, g)| !g.is_empty())
            .collect();
        if installed.is_empty() {
            continue;
        }
        let Value::Object(want) = expected_hooks else {
            continue;
        };
        let up_to_date = installed.len() == want.len()
            && installed
                .iter()
                .all(|(e, g)| want.get(*e).and_then(Value::as_array) == Some(g));
        if !up_to_date {
            out.push((
                p.clone(),
                "Barnhouse hooks are out of date; run `barnhouse setup claude-code` again".into(),
            ));
        }
    }
    // The skill: a file Barnhouse wrote that differs from what setup would
    // write now (a newer text, another program or workspace, or an edit).
    for base in [root, home] {
        let p = base.join(".claude/skills/barnhouse/SKILL.md");
        // The file is repository-controlled: a bounded regular-file read
        // (a FIFO, a device or a huge file is skipped, never opened to the end).
        let Ok(Some(text)) = read_existing(&p) else {
            continue;
        };
        let owner = skill_owner(&text);
        if owner != SkillOwner::Foreign && text != expected_skill {
            let hint = if owner == SkillOwner::Edited {
                "; edited files need --force"
            } else {
                ""
            };
            out.push((
                p,
                format!(
                    "skill outdated: run `barnhouse setup claude-code --skill` (or `opencode`){hint}"
                ),
            ));
        }
    }
    out
}

#[cfg(test)]
#[path = "setup_tests.rs"]
mod tests;
