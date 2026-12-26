//! `nervedeck-app mcp`: NerveDeck as an MCP server for AI assistants (Claude, Cursor, …).
//!
//! The assistant's client starts this as a stdio MCP server (JSON-RPC 2.0, one message per line).
//! It opens no window and holds no state: each tool call connects to the running NerveDeck's control
//! API (`control_api.rs`) as an *assistant* client, so NerveDeck lists, opens and runs only the
//! profiles the user opened to assistants, and runs an item exactly as a press on it would
//! (the owning plugin does the work). Nothing here types keys or runs commands.

use std::io::{BufRead, BufReader, Write};

use nervedeck_protocol::control::{self as ctl, commands, ClientMsg, ServerMsg};
use serde_json::{json, Value};

/// MCP revisions this server speaks, newest first. Tools work the same in all of them.
const VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "NerveDeck is the user's deck of shortcuts, on their devices and in menus on the screen. Each item on a \
profile is something the user set up: mute a mic, switch an OBS scene, set a light, run a plugin action. \
Call list_profiles, then list_items, then run_item with an item's id. Items act on the user's computer \
and apps, so run only what the user asked for. Only profiles the user opened to AI assistants are listed.";

/// `nervedeck-app mcp`: serve MCP on stdio and return the exit code; `None` for any other launch.
pub fn run_from_args(version: &str) -> Option<i32> {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some("mcp") {
        return None;
    }
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        if let Some(reply) = handle_line(&line, version, &mut Socket) {
            if writeln!(out, "{reply}").and_then(|_| out.flush()).is_err() {
                break;
            }
        }
    }
    Some(0)
}

/// Sends one control command to NerveDeck. The real one is [`Socket`]; tests use a fake.
pub trait Control {
    fn call(&mut self, cmd: &str, params: Value) -> Result<Value, String>;
}

/// Answer one JSON-RPC line; `None` for a notification or a response.
pub fn handle_line(line: &str, version: &str, control: &mut dyn Control) -> Option<Value> {
    let msg: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => return Some(error(Value::Null, -32700, &format!("parse error: {e}"))),
    };
    let id = msg.get("id").cloned()?;
    let Some(method) = msg["method"].as_str() else {
        return None; // a response to something we never send
    };
    let params = &msg["params"];
    let result = match method {
        "initialize" => {
            let asked = params["protocolVersion"].as_str().unwrap_or_default();
            let protocol = VERSIONS.iter().find(|v| **v == asked).unwrap_or(&VERSIONS[0]);
            json!({
                "protocolVersion": protocol,
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": { "name": "nervedeck", "title": "NerveDeck", "version": version },
                "instructions": INSTRUCTIONS,
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools() }),
        "tools/call" => call_tool(params["name"].as_str().unwrap_or_default(), &params["arguments"], control),
        _ => return Some(error(id, -32601, &format!("method not found: {method}"))),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn error(id: Value, code: i32, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn tools() -> Value {
    let profile = json!({ "type": "string", "description": "A profile id from list_profiles" });
    let read_only = json!({ "readOnlyHint": true, "openWorldHint": false });
    json!([
        {
            "name": "list_profiles",
            "title": "List profiles",
            "description": "List the NerveDeck profiles the user opened to AI assistants.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": read_only,
        },
        {
            "name": "list_items",
            "title": "List a profile's items",
            "description": "List the items on a profile: id, label, kind (key, dial, multi, folder), the plugin that runs it, the folder it sits in, and a dial's min/max/unit. Folders only group items; run the items inside them.",
            "inputSchema": { "type": "object", "properties": { "profile_id": profile }, "required": ["profile_id"] },
            "annotations": read_only,
        },
        {
            "name": "run_item",
            "title": "Run an item",
            "description": "Run an item on a profile as if the user pressed it, or turn a dial by `value` ticks (signed). It acts on the user's computer and apps: run only what the user asked for.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "profile_id": profile,
                    "item_id": { "type": "string", "description": "An item id from list_items" },
                    "value": { "type": "number", "description": "Dials only: how many ticks to turn it (signed)" },
                },
                "required": ["profile_id", "item_id"],
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "openWorldHint": true },
        },
        {
            "name": "open_overlay",
            "title": "Open a menu",
            "description": "Show a profile of the radial menu on screen for the user (at most once every 3 seconds). Profiles of other devices can't be shown.",
            "inputSchema": { "type": "object", "properties": { "profile_id": profile }, "required": ["profile_id"] },
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false },
        },
        {
            "name": "close_overlay",
            "title": "Close the menu",
            "description": "Close the menu if one is open.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false },
        },
    ])
}

fn call_tool(name: &str, args: &Value, control: &mut dyn Control) -> Value {
    let s = |k: &str| args[k].as_str().map(str::to_owned);
    let out = match name {
        "list_profiles" => control.call(commands::LIST_PROFILES, json!({})),
        "list_items" => match s("profile_id") {
            Some(p) => control.call(commands::LIST_ITEMS, json!({ "profile_id": p })).map(|items| {
                // Folders only group: the items inside carry the folder's path.
                Value::Array(items.as_array().into_iter().flatten().filter(|i| i["kind"] != "folder").cloned().collect())
            }),
            None => Err("profile_id is required".into()),
        },
        "run_item" => match (s("profile_id"), s("item_id")) {
            (Some(p), Some(i)) => {
                let mut params = json!({ "profile_id": p, "item_id": i });
                if let Some(v) = args["value"].as_f64() {
                    params["value"] = json!(v);
                }
                control.call(commands::RUN_ITEM, params).map(|_| json!("done"))
            }
            _ => Err("profile_id and item_id are required".into()),
        },
        "open_overlay" => match s("profile_id") {
            Some(p) => control.call(commands::OPEN_OVERLAY, json!({ "profile_id": p })),
            None => Err("profile_id is required".into()),
        },
        "close_overlay" => control.call(commands::CLOSE_OVERLAY, json!({})).map(|_| json!("done")),
        other => Err(format!("unknown tool {other}")),
    };
    match out {
        Ok(v) => {
            let text = if v.is_string() { v.as_str().unwrap().to_owned() } else { serde_json::to_string_pretty(&v).unwrap() };
            let mut r = json!({ "content": [{ "type": "text", "text": text }], "isError": false });
            if v.is_array() {
                r["structuredContent"] = json!({ "result": v });
            }
            r
        }
        Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
    }
}

// ── The control API client ──────────────────────────────────────────────────

/// One connection per call: NerveDeck may restart (new token) between calls.
pub struct Socket;

const NOT_RUNNING: &str = "NerveDeck isn't running, or its control API is off. Open NerveDeck > Settings > Automation and turn on \"Local control API\".";

impl Control for Socket {
    fn call(&mut self, cmd: &str, params: Value) -> Result<Value, String> {
        let token = nervedeck_core::config::config_dir()
            .ok()
            .and_then(|d| std::fs::read_to_string(d.join(ctl::TOKEN_FILE)).ok())
            .ok_or(NOT_RUNNING)?;
        let (reader, mut writer) = connect().map_err(|_| NOT_RUNNING.to_string())?;
        let mut reader = BufReader::new(reader);
        let mut send = |m: &ClientMsg| -> Result<(), String> {
            let mut line = serde_json::to_string(m).unwrap();
            line.push('\n');
            writer.write_all(line.as_bytes()).and_then(|_| writer.flush()).map_err(|e| format!("NerveDeck closed the connection ({e})"))
        };
        send(&ClientMsg::Hello { protocol: ctl::CONTROL_PROTOCOL, token: token.trim().to_owned(), client: Some("nervedeck-mcp".into()), assistant: true })?;
        match read(&mut reader)? {
            ServerMsg::Ready { commands: offered, .. } if offered.iter().any(|c| c == cmd) => {}
            ServerMsg::Ready { .. } => return Err("this NerveDeck is too old for AI assistants: update it".into()),
            ServerMsg::Refused { reason } if reason == "wrong token" => return Err(NOT_RUNNING.into()),
            ServerMsg::Refused { reason } => return Err(reason),
            other => return Err(format!("unexpected answer from NerveDeck: {other:?}")),
        }
        send(&ClientMsg::Request { id: "1".into(), cmd: cmd.into(), params })?;
        loop {
            match read(&mut reader)? {
                ServerMsg::Response { ok: true, result, .. } => return Ok(result.unwrap_or(Value::Null)),
                ServerMsg::Response { error, .. } => return Err(error.unwrap_or_else(|| "failed".into())),
                _ => {} // events: none subscribed
            }
        }
    }
}

fn read(reader: &mut impl BufRead) -> Result<ServerMsg, String> {
    let mut line = String::new();
    match reader.read_line(&mut line) {
        Ok(0) => Err("NerveDeck closed the connection".into()),
        Ok(_) => serde_json::from_str(&line).map_err(|e| format!("bad line from NerveDeck: {e}")),
        Err(e) => Err(format!("NerveDeck closed the connection ({e})")),
    }
}

#[cfg(unix)]
fn connect() -> std::io::Result<(std::os::unix::net::UnixStream, std::os::unix::net::UnixStream)> {
    let s = std::os::unix::net::UnixStream::connect(crate::control_api::socket_path())?;
    s.set_read_timeout(Some(std::time::Duration::from_secs(15)))?;
    Ok((s.try_clone()?, s))
}

#[cfg(windows)]
fn connect() -> std::io::Result<(std::fs::File, std::fs::File)> {
    let f = std::fs::OpenOptions::new().read(true).write(true).open(crate::control_api::pipe_name())?;
    Ok((f.try_clone()?, f))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake(Vec<(String, Value)>);

    impl Control for Fake {
        fn call(&mut self, cmd: &str, params: Value) -> Result<Value, String> {
            self.0.push((cmd.into(), params.clone()));
            match cmd {
                "list_items" => Ok(json!([
                    { "id": "f", "label": "Scenes", "kind": "folder" },
                    { "id": "live", "label": "Live", "kind": "button", "plugin": "obs", "folder": "Scenes" }
                ])),
                "run_item" if params["item_id"] == "nope" => Err("item 'nope' not found".into()),
                _ => Ok(Value::Null),
            }
        }
    }

    fn rpc(control: &mut Fake, method: &str, params: Value) -> Value {
        handle_line(&json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params }).to_string(), "1.0.0", control).unwrap()
    }

    #[test]
    fn initialize_answers_the_asked_version_or_the_newest() {
        let mut f = Fake::default();
        let r = rpc(&mut f, "initialize", json!({ "protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } }));
        assert_eq!(r["id"], 7);
        assert_eq!(r["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(r["result"]["serverInfo"]["name"], "nervedeck");
        let r = rpc(&mut f, "initialize", json!({ "protocolVersion": "1999-01-01" }));
        assert_eq!(r["result"]["protocolVersion"], VERSIONS[0]);
    }

    #[test]
    fn notifications_get_no_answer_and_unknown_methods_an_error() {
        let mut f = Fake::default();
        assert!(handle_line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#, "1.0.0", &mut f).is_none());
        assert_eq!(rpc(&mut f, "resources/list", json!({}))["error"]["code"], -32601);
        assert_eq!(handle_line("{oops", "1.0.0", &mut f).unwrap()["error"]["code"], -32700);
    }

    #[test]
    fn tools_map_to_control_commands() {
        let mut f = Fake::default();
        let names: Vec<Value> = rpc(&mut f, "tools/list", json!({}))["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].clone()).collect();
        assert_eq!(names, ["list_profiles", "list_items", "run_item", "open_overlay", "close_overlay"]);

        let r = rpc(&mut f, "tools/call", json!({ "name": "list_items", "arguments": { "profile_id": "stream" } }));
        assert_eq!(r["result"]["isError"], false);
        assert_eq!(r["result"]["structuredContent"]["result"], json!([{ "id": "live", "label": "Live", "kind": "button", "plugin": "obs", "folder": "Scenes" }]), "folders dropped");

        let r = rpc(&mut f, "tools/call", json!({ "name": "run_item", "arguments": { "profile_id": "stream", "item_id": "vol", "value": 30 } }));
        assert_eq!(r["result"]["content"][0]["text"], "done");
        let r = rpc(&mut f, "tools/call", json!({ "name": "run_item", "arguments": { "profile_id": "stream", "item_id": "nope" } }));
        assert_eq!(r["result"]["isError"], true);
        assert_eq!(r["result"]["content"][0]["text"], "item 'nope' not found");
        let r = rpc(&mut f, "tools/call", json!({ "name": "run_item", "arguments": { "profile_id": "stream" } }));
        assert_eq!(r["result"]["isError"], true);

        assert_eq!(f.0[1], ("run_item".to_string(), json!({ "profile_id": "stream", "item_id": "vol", "value": 30.0 })));
    }

    #[test]
    fn not_an_mcp_launch() {
        assert!(run_from_args("1.0.0").is_none(), "the test binary has no `mcp` argument");
    }
}
