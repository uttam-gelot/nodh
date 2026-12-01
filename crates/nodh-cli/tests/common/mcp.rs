//! A live `nodh mcp` child process, driven one JSON-RPC message at a time.

use super::Harness;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

/// A running `nodh mcp` with an MCP session already started.
///
/// Each request waits for its own reply before the next is sent. Closing stdin while
/// a call is in flight would make the test depend on shutdown timing.
pub struct Session {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
    /// Notifications the server sent while a request was in flight, oldest first.
    pub notifications: Vec<Value>,
}

impl Session {
    /// Starts `nodh mcp` with default flags.
    pub fn start(h: &Harness) -> Self {
        Self::start_with(h, &[], None)
    }

    /// Starts `nodh mcp` with extra flags, and with `NODH_VOLUMES_DIR` set when
    /// `volumes_dir` is given.
    pub fn start_with(h: &Harness, flags: &[&str], volumes_dir: Option<&Path>) -> Self {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_nodh"));
        cmd.env_remove("NODH_LOG_LEVEL")
            .env_remove("NODH_FLOW")
            .env("NODH_INDEX_DIR", h.index.path())
            .arg("mcp")
            .args(flags)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(dir) = volumes_dir {
            cmd.env("NODH_VOLUMES_DIR", dir);
        }
        let mut child = cmd.spawn().expect("failed to spawn the nodh binary");
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut session = Self {
            child,
            stdin,
            stdout,
            next_id: 1,
            notifications: Vec::new(),
        };

        let init = session.request(
            "initialize",
            &json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "cli_mcp", "version": "0" }
            }),
        );
        assert_eq!(init["result"]["serverInfo"]["name"], "nodh");
        session.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        session
    }

    fn send(&mut self, msg: &Value) {
        writeln!(self.stdin, "{msg}").unwrap();
        self.stdin.flush().unwrap();
    }

    /// Sends one request and returns its reply.
    ///
    /// Every line on stdout must parse as JSON. A log line there would break a real
    /// client, so the parse failure is the assertion. Notifications that arrive first
    /// are kept in [`Session::notifications`].
    pub fn request(&mut self, method: &str, params: &Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        loop {
            let mut line = String::new();
            let n = self.stdout.read_line(&mut line).unwrap();
            assert!(n > 0, "server closed stdout before replying to {method}");
            let msg: Value = serde_json::from_str(&line)
                .unwrap_or_else(|e| panic!("non-JSON line on stdout ({e}): {line}"));
            if msg["id"] == id {
                return msg;
            }
            self.notifications.push(msg);
        }
    }

    /// Sends a tool call without waiting for its reply. Returns the request id.
    pub fn start_call(&mut self, tool: &str, arguments: &Value) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": { "name": tool, "arguments": arguments }
        }));
        id
    }

    /// Tells the server to cancel request `id`, as a client does when the user stops
    /// a tool call.
    pub fn cancel(&mut self, id: u64) {
        self.send(&json!({
            "jsonrpc": "2.0",
            "method": "notifications/cancelled",
            "params": { "requestId": id, "reason": "test" }
        }));
    }

    /// Calls a tool and returns the `result` object.
    pub fn call(&mut self, tool: &str, arguments: &Value) -> Value {
        self.request(
            "tools/call",
            &json!({ "name": tool, "arguments": arguments }),
        )["result"]
            .clone()
    }

    /// Calls a tool with a progress token and returns the `result` object.
    pub fn call_with_progress(&mut self, tool: &str, arguments: &Value, token: &str) -> Value {
        self.request(
            "tools/call",
            &json!({
                "name": tool,
                "arguments": arguments,
                "_meta": { "progressToken": token }
            }),
        )["result"]
            .clone()
    }

    /// Calls a tool that must succeed, and returns its `structuredContent`.
    pub fn call_ok(&mut self, tool: &str, arguments: &Value) -> Value {
        let result = self.call(tool, arguments);
        assert_eq!(result["isError"], false, "{tool} failed: {result}");
        result["structuredContent"].clone()
    }

    /// Names of the tools the server lists.
    pub fn tool_names(&mut self) -> Vec<String> {
        self.request("tools/list", &json!({}))["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
    }
}
