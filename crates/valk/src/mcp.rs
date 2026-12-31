//! A Model Context Protocol server over stdin and stdout: one JSON-RPC message per line.
//!
//! Both ways of speaking it are answered: the one that starts with `initialize`, and the
//! stateless one of 2026-07-28, where every request says its version.

use crate::backend::Backend;
use serde_json::{Value as Json, json};
use std::collections::VecDeque;
use std::io::{BufRead, Read, Write};
use std::sync::mpsc::Receiver;
use valkyrie_control::{ENGINE_VERSION, Right, tools};

/// Versions that start with `initialize`, newest first.
const SESSION_VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
/// The version in which every request stands alone.
const STATELESS_VERSION: &str = "2026-07-28";
const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";

/// The longest message accepted.
const MOST_BYTES: u64 = 4 << 20;

const INSTRUCTIONS: &str = "Valkyrie Engine: a world of entities made of components, run in fixed ticks. \
Start with `summary`, then `query` and `get`. Change things with `edit` (all commands or none; `dry_run` \
shows errors first) and take them back with `undo`. Run time with `step`. State what must always hold with \
`rule_add`; `step` stops when it breaks. More tools are found with `tools` and run with `call`. Errors are \
data with a `code` and a `fix`.";

/// Reads messages from `input` on a thread of its own, so that a cancel can arrive while a
/// tool runs.
pub fn reader(input: impl Read + Send + 'static) -> Receiver<String> {
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut input = std::io::BufReader::new(input);
        loop {
            let mut line = Vec::new();
            match Read::take(&mut input, MOST_BYTES).read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => return,
                Ok(_) => {}
            }
            // A cut-off or non-UTF-8 message is passed on as one that cannot be parsed.
            let text = if line.ends_with(b"\n") || line.len() < MOST_BYTES as usize {
                String::from_utf8(line).unwrap_or_else(|_| "\u{0}".into())
            } else {
                return;
            };
            if send.send(text).is_err() {
                return;
            }
        }
    });
    receive
}

fn failure(id: &Json, code: i32, message: &str, data: Option<Json>) -> Json {
    let mut error = json!({"code": code, "message": message});
    if let Some(data) = data {
        error["data"] = data;
    }
    json!({"jsonrpc": "2.0", "id": id, "error": error})
}

/// Only the core tools are listed; `tools` and `call` reach the rest.
fn tool_list() -> Json {
    let list: Vec<Json> = tools()
        .into_iter()
        .filter(|t| t.core)
        .map(|t| {
            json!({
                "name": t.name,
                "description": t.purpose,
                "inputSchema": t.input,
                "annotations": {
                    "readOnlyHint": t.right == Right::Read && t.name != "call",
                    "openWorldHint": false,
                },
            })
        })
        .collect();
    json!({ "tools": list })
}

fn call_result(outcome: Result<Json, Vec<Json>>) -> Json {
    let (mut value, is_error) = match outcome {
        Ok(value) => (value, false),
        Err(errors) => (json!({ "errors": errors }), true),
    };
    // A picture goes as a picture, not as text.
    let picture = value.as_object_mut().and_then(|v| v.remove("png"));
    let mut content = vec![json!({"type": "text", "text": value.to_string()})];
    content.extend(picture.map(|data| json!({"type": "image", "data": data, "mimeType": "image/png"})));
    json!({
        "content": content,
        "structuredContent": value,
        "isError": is_error,
    })
}

struct Server<'a, W: Write> {
    backend: &'a mut dyn Backend,
    input: Receiver<String>,
    /// Messages that arrived while a tool ran.
    waiting: VecDeque<String>,
    output: W,
}

impl<W: Write> Server<'_, W> {
    fn send(&mut self, message: &Json) -> std::io::Result<()> {
        writeln!(self.output, "{message}")?;
        self.output.flush()
    }

    fn next(&mut self) -> Option<String> {
        self.waiting.pop_front().or_else(|| self.input.recv().ok())
    }

    fn call(&mut self, id: &Json, params: &Json) -> Option<Json> {
        let Some(name) = params["name"].as_str() else {
            return Some(failure(id, -32602, "tools/call needs a name", None));
        };
        if !tools().iter().any(|t| t.name == name) {
            return Some(failure(id, -32602, &format!("unknown tool: {name}"), None));
        }
        let arguments = match &params["arguments"] {
            Json::Null => json!({}),
            other => other.clone(),
        };
        let token = params["_meta"]["progressToken"].clone();
        let mut cancelled = false;
        let (input, waiting, output, backend) = (&self.input, &mut self.waiting, &mut self.output, &mut self.backend);
        let mut progress = |done: u64, total: u64| {
            while let Ok(line) = input.try_recv() {
                let message: Json = serde_json::from_str(&line).unwrap_or_default();
                if message["method"] == "notifications/cancelled" && message["params"]["requestId"] == *id {
                    cancelled = true;
                } else {
                    waiting.push_back(line);
                }
            }
            if !token.is_null() && done.is_multiple_of((total / 20).max(1)) {
                let note = json!({"jsonrpc": "2.0", "method": "notifications/progress",
                    "params": {"progressToken": token, "progress": done, "total": total}});
                // A client that is gone ends the run.
                if writeln!(output, "{note}").and_then(|()| output.flush()).is_err() {
                    cancelled = true;
                }
            }
            !cancelled
        };
        let outcome = backend.call(name, &arguments, &mut progress);
        // A cancelled request gets no answer.
        (!cancelled).then(|| json!({"jsonrpc": "2.0", "id": id, "result": call_result(outcome)}))
    }

    /// The answer to one message, or none for a notification.
    fn handle(&mut self, message: &Json) -> Option<Json> {
        let method = message["method"].as_str();
        let id = message.get("id");
        if method.is_none() {
            // A response to something we never asked, or not a request at all.
            let response = message.get("result").is_some() || message.get("error").is_some();
            return (!response).then(|| failure(&Json::Null, -32600, "not a request", None));
        }
        let method = method.unwrap_or_default();
        let id = id?.clone();
        if !(id.is_string() || id.is_number()) || message["jsonrpc"] != "2.0" {
            return Some(failure(&Json::Null, -32600, "a request needs jsonrpc 2.0 and an id", None));
        }
        let params = &message["params"];
        let version = params["_meta"][META_VERSION].as_str();
        let stateless = version.is_some();
        if let Some(version) = version
            && version != STATELESS_VERSION
        {
            let mut supported = vec![STATELESS_VERSION];
            supported.extend(SESSION_VERSIONS);
            let data = json!({"supported": supported, "requested": version});
            return Some(failure(&id, -32022, "unsupported protocol version", Some(data)));
        }
        let server = json!({"name": "valkyrie", "version": ENGINE_VERSION});
        let result = match method {
            "initialize" => {
                let asked = params["protocolVersion"].as_str().unwrap_or_default();
                let version = SESSION_VERSIONS.iter().find(|v| **v == asked).unwrap_or(&SESSION_VERSIONS[0]);
                json!({"protocolVersion": version, "capabilities": {"tools": {}}, "serverInfo": server,
                    "instructions": INSTRUCTIONS})
            }
            "server/discover" => {
                let mut supported = vec![STATELESS_VERSION];
                supported.extend(SESSION_VERSIONS);
                json!({"supportedVersions": supported, "capabilities": {"tools": {}}, "instructions": INSTRUCTIONS})
            }
            "ping" => json!({}),
            "tools/list" => tool_list(),
            "tools/call" => {
                let mut answer = self.call(&id, params)?;
                if stateless && let Some(result) = answer.get_mut("result") {
                    result["resultType"] = json!("complete");
                    result["_meta"] = json!({"io.modelcontextprotocol/serverInfo": server});
                }
                return Some(answer);
            }
            _ => return Some(failure(&id, -32601, &format!("unknown method: {method}"), None)),
        };
        let mut result = result;
        if stateless || method == "server/discover" {
            result["resultType"] = json!("complete");
            result["_meta"] = json!({"io.modelcontextprotocol/serverInfo": server});
            if method != "ping" {
                result["ttlMs"] = json!(3_600_000);
                result["cacheScope"] = json!("public");
            }
        }
        Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
    }
}

/// Serves until the client closes the input.
pub fn serve(backend: &mut dyn Backend, input: Receiver<String>, output: impl Write) -> std::io::Result<()> {
    let mut server = Server { backend, input, waiting: VecDeque::new(), output };
    while let Some(line) = server.next() {
        if line.trim().is_empty() {
            continue;
        }
        let Ok(message) = serde_json::from_str::<Json>(&line) else {
            server.send(&failure(&Json::Null, -32700, "not valid JSON", None))?;
            continue;
        };
        // Batches exist only in 2025-03-26.
        let answer = match message.as_array() {
            Some(batch) if batch.is_empty() => Some(failure(&Json::Null, -32600, "an empty batch", None)),
            Some(batch) => {
                let answers: Vec<Json> = batch.iter().filter_map(|m| server.handle(m)).collect();
                (!answers.is_empty()).then_some(Json::Array(answers))
            }
            None => server.handle(&message),
        };
        if let Some(answer) = answer {
            server.send(&answer)?;
        }
    }
    Ok(())
}
