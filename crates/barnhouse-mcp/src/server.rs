//! MCP protocol handling: the legacy `initialize` handshake (2024-11-05 to
//! 2025-11-25) and per-request `_meta` versioning (2026-07-28), tool
//! and prompt listing, tool calls, and cancellation. Single-threaded request handling; a
//! reader thread only parses input and applies cancellations.

use std::collections::HashSet;
use std::io::{self, BufRead, Write};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use barnhouse_domain::memory::{Actor, ActorKind};
use barnhouse_domain::ports::{GitInspector, StoreProvider};
use barnhouse_shared::CancelToken;
use serde_json::{Map, Value, json};

use crate::jsonrpc::{self, Incoming, Line};
use crate::prompts;
use crate::tools::{self, Tools};

/// Per-request versions (no handshake).
pub const MODERN_VERSIONS: &[&str] = &["2026-07-28"];
/// Versions negotiated with `initialize`, newest first.
pub const LEGACY_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
/// First version with `structuredContent`.
const STRUCTURED_SINCE: &str = "2025-06-18";

const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const META_CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
const META_CLIENT: &str = "io.modelcontextprotocol/clientInfo";
const META_SERVER: &str = "io.modelcontextprotocol/serverInfo";

/// How long a client may cache `tools/list` and `server/discover`.
const TTL_MS: u64 = 3_600_000;
/// Queued messages before the reader blocks (back-pressure).
const QUEUE: usize = 64;
/// Remembered cancellations of requests not yet seen.
const MAX_PENDING_CANCELLATIONS: usize = 1024;

/// Read before tools are searched (Claude Code defers most tools): name the
/// entry points and what each is for.
pub const INSTRUCTIONS: &str = "Barnhouse indexes the Git repositories of one local workspace and keeps \
engineering memory that humans approved. Its index of symbols, imports and calls spans every registered \
repository, which text search does not.\n\
- Who calls or imports X, or what changes if X changes: barnhouse_trace (skips comments and strings; \
follows links across repositories).\n\
- Before editing a file: barnhouse_file_context lists the approved decisions and constraints citing it \
and what depends on it.\n\
- A new task or an unfamiliar area: barnhouse_context_compile returns ranked code, related files and \
memories within a token budget.\n\
- Where a symbol or path is defined: barnhouse_search (symbols, files, exact qualified names).\n\
- Progress is recorded with barnhouse_task_checkpoint; what was learned is proposed with \
barnhouse_memory_propose, and only a human can approve it.\n\
No Barnhouse tool modifies source files, Git state or configuration.";

#[derive(Debug, Clone, Default)]
pub struct ServerOptions {
    /// Agent identity recorded on proposals and feedback. Default: the
    /// client's reported name.
    pub agent: Option<String>,
    /// Process id of the client that started this server (its parent).
    /// Tool calls are attributed to the open session whose hooks recorded
    /// that process (ADR 0022).
    pub client_pid: Option<u32>,
}

/// Agent ids are labels, not credentials: keep them short and printable.
pub fn agent_id(raw: &str) -> String {
    let id: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .take(64)
        .collect();
    let id = id.trim_matches('-').to_owned();
    if id.is_empty() {
        "mcp-client".to_owned()
    } else {
        id
    }
}

#[derive(Debug)]
pub struct Server<P, G> {
    tools: Tools<P, G>,
    options: ServerOptions,
    /// Negotiated by `initialize`.
    legacy_version: Option<&'static str>,
    legacy_client: Option<String>,
    /// Set when there is no workspace: the server still completes the
    /// handshake and lists tools, and every call fails with this message.
    unavailable: Option<Unavailable>,
}

/// Why there is no workspace: the error kind every call answers with
/// (`not_a_workspace`, or `untrusted_workspace`, ADR 0075) and the text.
#[derive(Debug)]
struct Unavailable {
    kind: &'static str,
    message: String,
}

/// Which protocol rules apply to one request.
#[derive(Debug, Clone, Copy)]
struct Era {
    version: &'static str,
    modern: bool,
}

impl Era {
    fn structured(self) -> bool {
        self.version >= STRUCTURED_SINCE
    }

    /// 2026-07-28 results carry `resultType`.
    fn complete(self, mut result: Value) -> Value {
        if self.version >= MODERN_VERSIONS[0] {
            result["resultType"] = "complete".into();
        }
        result
    }
}

fn supported() -> Vec<&'static str> {
    MODERN_VERSIONS
        .iter()
        .chain(LEGACY_VERSIONS)
        .copied()
        .collect()
}

fn known(version: &str) -> Option<&'static str> {
    supported().into_iter().find(|v| *v == version)
}

fn client_name(info: Option<&Value>) -> Option<String> {
    info.and_then(|i| i.get("name"))
        .and_then(Value::as_str)
        .map(str::to_owned)
}

fn server_info() -> Value {
    json!({ "name": "barnhouse", "title": "Barnhouse", "version": env!("CARGO_PKG_VERSION") })
}

impl<P, G> Server<P, G>
where
    P: StoreProvider<Store: barnhouse_domain::ports::AllStores> + Clone,
    G: GitInspector + Clone,
{
    pub fn new(tools: Tools<P, G>, options: ServerOptions) -> Self {
        Self {
            tools,
            options,
            legacy_version: None,
            legacy_client: None,
            unavailable: None,
        }
    }

    /// A server for a directory that has no usable Barnhouse workspace (none,
    /// or one that is not trusted). `tools` must not be used: `message` (with
    /// the fix) is the answer to every call, under the error `kind`, so the
    /// agent sees why instead of "failed to connect".
    pub fn without_workspace(
        tools: Tools<P, G>,
        options: ServerOptions,
        kind: &'static str,
        message: impl Into<String>,
    ) -> Self {
        let mut server = Self::new(tools, options);
        server.unavailable = Some(Unavailable {
            kind,
            message: message.into(),
        });
        server
    }

    fn instructions(&self) -> String {
        match &self.unavailable {
            Some(u) => format!(
                "Barnhouse is not usable here: {} Every tool call will fail until this is \
                 fixed; restart the MCP server afterwards.",
                u.message
            ),
            None => INSTRUCTIONS.to_owned(),
        }
    }

    /// The calling agent, and the session it runs in when its client's
    /// hooks recorded one.
    fn agent(&self, client: Option<&str>) -> (Actor, Option<barnhouse_shared::Uid>) {
        let raw = self
            .options
            .agent
            .as_deref()
            .or(client)
            .unwrap_or("mcp-client");
        let session = self
            .options
            .client_pid
            .and_then(|pid| self.tools.session_for_process(pid));
        (
            Actor {
                kind: ActorKind::Agent,
                id: agent_id(raw),
                session: session.as_ref().map(|s| s.external_id.clone()),
            },
            session.map(|s| s.id),
        )
    }

    /// Handle one request and return its response.
    pub fn handle(
        &mut self,
        id: &Value,
        method: &str,
        params: &Value,
        cancel: &CancelToken,
    ) -> Value {
        if method == "initialize" {
            return self.initialize(id, params);
        }
        let meta = params.get("_meta");
        if let Some(requested) = meta.and_then(|m| m.get(META_VERSION)) {
            let Some(version) = requested.as_str().and_then(known) else {
                return jsonrpc::error(
                    id,
                    jsonrpc::UNSUPPORTED_PROTOCOL_VERSION,
                    "Unsupported protocol version",
                    Some(json!({ "supported": supported(), "requested": requested })),
                );
            };
            if !meta
                .and_then(|m| m.get(META_CAPABILITIES))
                .is_some_and(Value::is_object)
            {
                return jsonrpc::error(
                    id,
                    jsonrpc::INVALID_PARAMS,
                    &format!("_meta must include `{META_CAPABILITIES}`"),
                    None,
                );
            }
            let era = Era {
                version,
                modern: true,
            };
            let client = client_name(meta.and_then(|m| m.get(META_CLIENT)));
            return match method {
                "server/discover" => jsonrpc::result(
                    id,
                    era.complete(json!({
                        "supportedVersions": supported(),
                        "capabilities": { "tools": {}, "prompts": {} },
                        "instructions": self.instructions(),
                        "ttlMs": TTL_MS,
                        "cacheScope": "private",
                        "_meta": { META_SERVER: server_info() },
                    })),
                ),
                _ => self.common(id, method, params, era, client.as_deref(), cancel),
            };
        }
        match (method, self.legacy_version) {
            ("ping", _) => jsonrpc::result(id, json!({})),
            ("server/discover", _) => jsonrpc::error(
                id,
                jsonrpc::INVALID_PARAMS,
                &format!("server/discover requires `_meta` with `{META_VERSION}`"),
                None,
            ),
            ("tools/list" | "tools/call" | "prompts/list" | "prompts/get", None) => jsonrpc::error(
                id,
                jsonrpc::INVALID_REQUEST,
                "not initialized: send `initialize` first, or per-request `_meta` (protocol 2026-07-28)",
                None,
            ),
            (_, Some(version)) => {
                let era = Era {
                    version,
                    modern: false,
                };
                let client = self.legacy_client.clone();
                self.common(id, method, params, era, client.as_deref(), cancel)
            }
            (_, None) => method_not_found(id, method),
        }
    }

    fn initialize(&mut self, id: &Value, params: &Value) -> Value {
        let Some(requested) = params.get("protocolVersion").and_then(Value::as_str) else {
            return jsonrpc::error(
                id,
                jsonrpc::INVALID_PARAMS,
                "initialize requires `protocolVersion`",
                None,
            );
        };
        // `initialize` selects handshake semantics: answer with the requested
        // version if it is a handshake version, else the newest one.
        let version = LEGACY_VERSIONS
            .iter()
            .copied()
            .find(|v| *v == requested)
            .unwrap_or(LEGACY_VERSIONS[0]);
        self.legacy_version = Some(version);
        self.legacy_client = client_name(params.get("clientInfo"));
        tracing::info!(
            version,
            client = self.legacy_client.as_deref().unwrap_or("-"),
            "mcp client initialized"
        );
        jsonrpc::result(
            id,
            json!({
                "protocolVersion": version,
                "capabilities": { "tools": { "listChanged": false }, "prompts": { "listChanged": false } },
                "serverInfo": server_info(),
                "instructions": self.instructions(),
            }),
        )
    }

    /// Methods shared by both eras.
    fn common(
        &self,
        id: &Value,
        method: &str,
        params: &Value,
        era: Era,
        client: Option<&str>,
        cancel: &CancelToken,
    ) -> Value {
        match method {
            "tools/list" => {
                let list: Vec<Value> = tools::TOOLS.iter().map(tools::ToolDef::to_json).collect();
                let mut result = json!({ "tools": list });
                if era.modern {
                    result["ttlMs"] = TTL_MS.into();
                    result["cacheScope"] = "private".into();
                }
                jsonrpc::result(id, era.complete(result))
            }
            "tools/call" => self.call(id, params, era, client, cancel),
            "prompts/list" => {
                let mut result = prompts::list();
                if era.modern {
                    result["ttlMs"] = TTL_MS.into();
                    result["cacheScope"] = "private".into();
                }
                jsonrpc::result(id, era.complete(result))
            }
            "prompts/get" => {
                let Some(name) = params.get("name").and_then(Value::as_str) else {
                    return jsonrpc::error(
                        id,
                        jsonrpc::INVALID_PARAMS,
                        "prompts/get requires `name`",
                        None,
                    );
                };
                match prompts::get(name, params.get("arguments")) {
                    Ok(result) => jsonrpc::result(id, era.complete(result)),
                    Err(message) => jsonrpc::error(id, jsonrpc::INVALID_PARAMS, &message, None),
                }
            }
            _ => method_not_found(id, method),
        }
    }

    fn call(
        &self,
        id: &Value,
        params: &Value,
        era: Era,
        client: Option<&str>,
        cancel: &CancelToken,
    ) -> Value {
        let Some(name) = params.get("name").and_then(Value::as_str) else {
            return jsonrpc::error(
                id,
                jsonrpc::INVALID_PARAMS,
                "tools/call requires `name`",
                None,
            );
        };
        let Some(tool) = tools::find(name) else {
            return jsonrpc::error(
                id,
                jsonrpc::INVALID_PARAMS,
                &format!("unknown tool `{name}`"),
                None,
            );
        };
        if let Some(unavailable) = &self.unavailable {
            let out = tools::Output::failure(unavailable.kind, &unavailable.message);
            let result = json!({
                "content": [{ "type": "text", "text": out.text }],
                "isError": true,
            });
            let mut result = result;
            if era.structured() {
                result["structuredContent"] = out.structured;
            }
            return jsonrpc::result(id, era.complete(result));
        }
        let arguments = match params.get("arguments") {
            None | Some(Value::Null) => Value::Object(Map::new()),
            Some(v @ Value::Object(_)) => v.clone(),
            Some(_) => {
                return jsonrpc::error(
                    id,
                    jsonrpc::INVALID_PARAMS,
                    "`arguments` must be an object",
                    None,
                );
            }
        };
        let started = Instant::now();
        let (agent, session) = self.agent(client);
        let out = self
            .tools
            .call(tool, arguments.clone(), era.structured(), &agent, cancel);
        let ms = started.elapsed().as_millis() as u64;
        self.tools
            .record_call(tool, &arguments, &out, &agent, session, ms);
        // Identifiers and timings only: never arguments or results.
        tracing::info!(
            tool = tool.name,
            is_error = out.is_error,
            ms,
            "mcp tool call"
        );
        // With `structuredContent`, the text block may be terse: the JSON is
        // already there (ADR 0029).
        let structured = era.structured() && out.structured.is_object();
        let text = match (structured, out.terse) {
            (true, Some(terse)) => terse.into_string(),
            _ => out.text,
        };
        let mut result = json!({
            "content": [{ "type": "text", "text": text }],
            "isError": out.is_error,
        });
        if structured {
            result["structuredContent"] = out.structured;
        }
        jsonrpc::result(id, era.complete(result))
    }
}

fn method_not_found(id: &Value, method: &str) -> Value {
    jsonrpc::error(
        id,
        jsonrpc::METHOD_NOT_FOUND,
        &format!("method `{method}` is not supported"),
        None,
    )
}

/// Cancellation state shared with the reader thread.
#[derive(Debug, Default)]
pub(crate) struct Cancellations {
    /// The request being handled.
    pub(crate) current: Option<(String, CancelToken)>,
    /// Cancelled ids not yet handled.
    pub(crate) pending: HashSet<String>,
}

fn lock(m: &Mutex<Cancellations>) -> MutexGuard<'_, Cancellations> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(crate) fn cancel(state: &Mutex<Cancellations>, params: &Value) {
    let Some(id) = params
        .get("requestId")
        .filter(|v| v.is_string() || v.is_number())
    else {
        return;
    };
    let key = jsonrpc::id_key(id);
    let mut s = lock(state);
    match &s.current {
        Some((current, token)) if *current == key => token.cancel(),
        _ => {
            if s.pending.len() >= MAX_PENDING_CANCELLATIONS {
                s.pending.clear();
            }
            s.pending.insert(key);
        }
    }
}

/// Serve MCP over a newline-delimited stream until `input` ends and every
/// queued request is answered. Responses to cancelled requests are not sent.
pub fn serve<P, G, R, W>(server: &mut Server<P, G>, input: R, mut output: W) -> io::Result<()>
where
    P: StoreProvider<Store: barnhouse_domain::ports::AllStores> + Clone,
    G: GitInspector + Clone,
    R: BufRead + Send + 'static,
    W: Write,
{
    let state = Arc::new(Mutex::new(Cancellations::default()));
    let (tx, rx) = mpsc::sync_channel::<Incoming>(QUEUE);
    let reader_state = Arc::clone(&state);
    // Detached: a blocked stdin read must not keep the process alive once
    // the main loop has stopped.
    std::thread::spawn(move || {
        let mut input = input;
        loop {
            let incoming = match jsonrpc::read_line(&mut input, jsonrpc::MAX_MESSAGE_BYTES) {
                Ok(Line::Message(bytes)) if bytes.iter().all(u8::is_ascii_whitespace) => continue,
                Ok(Line::Message(bytes)) => jsonrpc::classify(&bytes),
                Ok(Line::TooLong) => Incoming::Invalid {
                    id: Value::Null,
                    code: jsonrpc::PARSE_ERROR,
                    message: format!("message exceeds {} bytes", jsonrpc::MAX_MESSAGE_BYTES),
                },
                Ok(Line::Eof) | Err(_) => break,
            };
            if let Incoming::Notification { method, params } = &incoming
                && method == "notifications/cancelled"
            {
                cancel(&reader_state, params);
                continue;
            }
            if tx.send(incoming).is_err() {
                break;
            }
        }
        // Input closed: queued requests are still answered, then the main
        // loop ends.
    });

    for incoming in rx {
        match incoming {
            Incoming::Request { id, method, params } => {
                let key = jsonrpc::id_key(&id);
                let token = CancelToken::new();
                {
                    let mut s = lock(&state);
                    if s.pending.remove(&key) {
                        continue;
                    }
                    s.current = Some((key.clone(), token.clone()));
                }
                let response = server.handle(&id, &method, &params, &token);
                let cancelled = {
                    let mut s = lock(&state);
                    s.current = None;
                    s.pending.remove(&key) || token.is_cancelled()
                };
                if !cancelled {
                    jsonrpc::write(&mut output, &response)?;
                }
            }
            Incoming::Invalid { id, code, message } => {
                jsonrpc::write(&mut output, &jsonrpc::error(&id, code, &message, None))?;
            }
            // `notifications/initialized` and other notifications need no
            // action; responses are not expected (this server sends no requests).
            Incoming::Notification { .. } | Incoming::Response => {}
        }
    }
    Ok(())
}
