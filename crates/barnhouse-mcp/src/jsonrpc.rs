//! JSON-RPC 2.0 over newline-delimited stdio: bounded reads, message
//! classification and response encoding.

use std::io::{self, BufRead, Write};

use serde_json::{Value, json};

/// Largest accepted message. Longer lines are discarded and answered with a
/// parse error.
pub const MAX_MESSAGE_BYTES: usize = 1024 * 1024;

pub const PARSE_ERROR: i64 = -32700;
pub const INVALID_REQUEST: i64 = -32600;
pub const METHOD_NOT_FOUND: i64 = -32601;
pub const INVALID_PARAMS: i64 = -32602;
pub const INTERNAL_ERROR: i64 = -32603;
/// MCP 2026-07-28 `UnsupportedProtocolVersionError`.
pub const UNSUPPORTED_PROTOCOL_VERSION: i64 = -32022;

#[derive(Debug, PartialEq)]
pub enum Line {
    Eof,
    Message(Vec<u8>),
    TooLong,
}

/// Read one newline-terminated line of at most `max` bytes. An over-long
/// line is consumed up to its newline and reported as [`Line::TooLong`].
pub fn read_line(r: &mut impl BufRead, max: usize) -> io::Result<Line> {
    let mut buf = Vec::new();
    let mut too_long = false;
    loop {
        let chunk = match r.fill_buf() {
            Ok(c) => c,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if chunk.is_empty() {
            return Ok(match (too_long, buf.is_empty()) {
                (true, _) => Line::TooLong,
                (false, true) => Line::Eof,
                (false, false) => Line::Message(buf),
            });
        }
        let (take, done) = match chunk.iter().position(|&b| b == b'\n') {
            Some(i) => (i + 1, true),
            None => (chunk.len(), false),
        };
        if !too_long {
            if buf.len() + take > max + 1 {
                too_long = true;
                buf = Vec::new();
            } else {
                buf.extend_from_slice(&chunk[..take]);
            }
        }
        r.consume(take);
        if done {
            if too_long {
                return Ok(Line::TooLong);
            }
            while matches!(buf.last(), Some(b'\n' | b'\r')) {
                buf.pop();
            }
            return Ok(Line::Message(buf));
        }
    }
}

/// An incoming message, classified.
#[derive(Debug)]
pub enum Incoming {
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
        params: Value,
    },
    /// A response to a request we sent (we send none) — ignored.
    Response,
    /// Not a valid JSON-RPC message; answer with this error.
    Invalid {
        id: Value,
        code: i64,
        message: String,
    },
}

pub fn classify(bytes: &[u8]) -> Incoming {
    let value: Value = match serde_json::from_slice(bytes) {
        Ok(v) => v,
        Err(e) => {
            return Incoming::Invalid {
                id: Value::Null,
                code: PARSE_ERROR,
                message: format!("parse error: {e}"),
            };
        }
    };
    classify_value(value)
}

fn classify_value(value: Value) -> Incoming {
    let invalid = |id: Value, message: &str| Incoming::Invalid {
        id,
        code: INVALID_REQUEST,
        message: message.to_owned(),
    };
    let Value::Object(mut obj) = value else {
        return invalid(
            Value::Null,
            if value.is_array() {
                "batches are not supported; send one message per line"
            } else {
                "a message must be a JSON object"
            },
        );
    };
    let id = obj.remove("id");
    let valid_id = matches!(&id, Some(Value::String(_) | Value::Number(_)));
    if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return invalid(
            id.filter(|_| valid_id).unwrap_or(Value::Null),
            "jsonrpc must be \"2.0\"",
        );
    }
    let params = obj.remove("params").unwrap_or(Value::Null);
    if !(params.is_null() || params.is_object()) {
        return invalid(
            id.filter(|_| valid_id).unwrap_or(Value::Null),
            "params must be an object",
        );
    }
    match (obj.remove("method"), id) {
        (Some(Value::String(method)), None) => Incoming::Notification { method, params },
        (Some(Value::String(method)), Some(id)) if valid_id => {
            Incoming::Request { id, method, params }
        }
        (Some(Value::String(_)), Some(_)) => {
            invalid(Value::Null, "id must be a string or an integer")
        }
        (Some(_), id) => invalid(
            id.filter(|_| valid_id).unwrap_or(Value::Null),
            "method must be a string",
        ),
        (None, _) if obj.contains_key("result") || obj.contains_key("error") => Incoming::Response,
        (None, id) => invalid(
            id.filter(|_| valid_id).unwrap_or(Value::Null),
            "missing method",
        ),
    }
}

pub fn result(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

pub fn error(id: &Value, code: i64, message: &str, data: Option<Value>) -> Value {
    let mut err = json!({ "code": code, "message": message });
    if let Some(d) = data {
        err["data"] = d;
    }
    json!({ "jsonrpc": "2.0", "id": id, "error": err })
}

/// Write one message as a single line (JSON string escaping guarantees no
/// embedded newlines) and flush.
pub fn write(w: &mut impl Write, message: &Value) -> io::Result<()> {
    let mut line = serde_json::to_vec(message).map_err(io::Error::other)?;
    line.push(b'\n');
    w.write_all(&line)?;
    w.flush()
}

/// A stable key for a request id (`"7"` and `7` are different ids).
pub fn id_key(id: &Value) -> String {
    id.to_string()
}
