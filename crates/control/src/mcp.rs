//! MCP: JSON-RPC 2.0 messages of the Model Context Protocol's HTTP transport, answered with JSON (no event stream):
//! `initialize`, `ping`, `tools/list`, `tools/call`; notifications are taken and ignored.
//! `docs/spec/toolkit/commands.md`, "MCP".

use crate::args::input_schema;
use crate::service::{CallError, Control};
use serde_json::{Map, Value, json};
use std::sync::Arc;

/// The protocol versions understood, newest first: `initialize` echoes the client's when it is one of them, and
/// answers the newest otherwise (the client then decides).
pub const PROTOCOL_VERSIONS: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];

/// JSON-RPC error codes.
mod code {
    pub const PARSE_ERROR: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const METHOD_NOT_FOUND: i64 = -32601;
    pub const INVALID_PARAMS: i64 = -32602;
}

/// The MCP server over [`Control`].
#[derive(Debug, Clone)]
pub struct Mcp {
    control: Arc<Control>,
    name: &'static str,
    version: &'static str,
}

impl Mcp {
    /// MCP over `control`, introducing itself as `name` `version`.
    #[must_use]
    pub const fn new(control: Arc<Control>, name: &'static str, version: &'static str) -> Self {
        Self { control, name, version }
    }

    /// The answer to one HTTP request body: `Some` JSON for a request, `None` for a notification (HTTP 202) or a
    /// response the client sent (ignored likewise).
    pub async fn handle(&self, body: &[u8]) -> Option<Value> {
        let message: Value = match serde_json::from_slice(body) {
            Ok(message) => message,
            Err(_) => return Some(error(Value::Null, code::PARSE_ERROR, "not JSON")),
        };
        let Value::Object(message) = message else {
            // Batches were taken out of the protocol (2025-06-18).
            return Some(error(
                Value::Null,
                code::INVALID_REQUEST,
                "one JSON-RPC object per request",
            ));
        };
        let id = message.get("id").cloned();
        if message.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return Some(error(
                id.unwrap_or(Value::Null),
                code::INVALID_REQUEST,
                "not JSON-RPC 2.0",
            ));
        }
        let method = match message.get("method") {
            Some(Value::String(method)) => method.as_str(),
            // A response from the client (an `id` and exactly one of `result` and `error`, no `method`): this server
            // asks nothing, so there is nothing to match.
            None if is_response(&message) => return None,
            // Neither a request, a notification nor a response.
            _ => {
                return Some(error(
                    id.unwrap_or(Value::Null),
                    code::INVALID_REQUEST,
                    "not a request, a notification or a response",
                ));
            }
        };
        let id = match id {
            // A notification (`notifications/initialized`, `notifications/cancelled`, ...): nothing to answer.
            None => return None,
            Some(id @ (Value::String(_) | Value::Number(_))) => id,
            Some(_) => {
                return Some(error(
                    Value::Null,
                    code::INVALID_REQUEST,
                    "the id is a string or a number",
                ));
            }
        };
        let params = message.get("params");
        let result = match method {
            "initialize" => Ok(self.initialize(params)),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(self.tools_list()),
            "tools/call" => self.tools_call(params).await,
            _ => Err((code::METHOD_NOT_FOUND, "no such method".into())),
        };
        Some(match result {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err((code, message)) => error(id, code, &message),
        })
    }

    fn initialize(&self, params: Option<&Value>) -> Value {
        let asked = params.and_then(|p| p.get("protocolVersion")).and_then(Value::as_str);
        let version = asked
            .and_then(|asked| PROTOCOL_VERSIONS.iter().find(|v| **v == asked))
            .unwrap_or(&PROTOCOL_VERSIONS[0]);
        json!({
            "protocolVersion": version,
            "capabilities": { "tools": { "listChanged": false } },
            "serverInfo": { "name": self.name, "version": self.version },
            "instructions": "Commands of a NosVibeEMU game server. Answers are JSON. docs/spec/toolkit/commands.md \
                             in the repository describes each.",
        })
    }

    fn tools_list(&self) -> Value {
        let tools: Vec<Value> = self
            .control
            .commands()
            .iter()
            .map(|c| {
                json!({
                    "name": c.tool_name(),
                    "title": c.name,
                    "description": c.summary,
                    "inputSchema": input_schema(c.params),
                    "annotations": { "readOnlyHint": !c.access.changes_state },
                })
            })
            .collect();
        json!({ "tools": tools })
    }

    async fn tools_call(&self, params: Option<&Value>) -> Result<Value, (i64, String)> {
        let invalid = |message: &str| (code::INVALID_PARAMS, message.to_owned());
        let params = params
            .and_then(Value::as_object)
            .ok_or_else(|| invalid("params is an object"))?;
        let tool = params
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("params.name is the tool's name"))?;
        let empty = Map::new();
        let arguments = match params.get("arguments") {
            None | Some(Value::Null) => &empty,
            Some(Value::Object(arguments)) => arguments,
            Some(_) => return Err(invalid("params.arguments is an object")),
        };
        // An unknown tool and arguments that do not fit its schema are the protocol's errors (`-32602`, with the
        // reason and the usage); anything the command itself refuses is a tool result with `isError`, so the agent
        // reads why.
        match self.control.call_json(tool, arguments).await {
            Err(CallError::Unknown) => Err(invalid("no such tool")),
            Err(error @ CallError::Args(..)) => Err((code::INVALID_PARAMS, error.to_string())),
            Ok(answer) => Ok(tool_result(answer, false)),
            Err(error) => Ok(tool_result(error.to_string(), true)),
        }
    }
}

fn tool_result(text: String, is_error: bool) -> Value {
    json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// Whether a message without a `method` is a JSON-RPC response: an `id` (a string, a number, or null for an error
/// about a request whose id could not be read) and exactly one of `result` and `error` (JSON-RPC 2.0, §5).
fn is_response(message: &Map<String, Value>) -> bool {
    let id = matches!(
        message.get("id"),
        Some(Value::String(_) | Value::Number(_) | Value::Null)
    );
    id && message.contains_key("result") != message.contains_key("error")
}
