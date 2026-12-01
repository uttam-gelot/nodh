//! `nodh mcp` driven through the real binary, one JSON-RPC message at a time.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use common::Harness;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

/// A running `nodh mcp` with an MCP session already started.
///
/// Each request waits for its own reply before the next is sent. Closing stdin while
/// a call is in flight would make the test depend on shutdown timing.
struct Session {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

impl Session {
    fn start(h: &Harness) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_nodh"))
            .env_remove("NODH_LOG_LEVEL")
            .env_remove("NODH_FLOW")
            .env("NODH_INDEX_DIR", h.index.path())
            .arg("mcp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("failed to spawn the nodh binary");
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut session = Self {
            child,
            stdin,
            stdout,
            next_id: 1,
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
    /// client, so the parse failure is the assertion.
    fn request(&mut self, method: &str, params: &Value) -> Value {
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
        }
    }

    fn call(&mut self, tool: &str, arguments: &Value) -> Value {
        self.request(
            "tools/call",
            &json!({ "name": tool, "arguments": arguments }),
        )["result"]
            .clone()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

#[test]
fn status_is_listed_as_a_read_only_tool() {
    let h = Harness::new("mcp-list");
    let mut s = Session::start(&h);

    let tools = s.request("tools/list", &json!({}))["result"]["tools"].clone();
    let status = tools
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "status")
        .expect("status tool missing");
    assert_eq!(status["annotations"]["readOnlyHint"], true);
    assert_eq!(status["outputSchema"]["required"], json!(["flows"]));
}

#[test]
fn status_with_no_flows_returns_an_empty_list() {
    let h = Harness::new("mcp-empty");
    let mut s = Session::start(&h);

    let result = s.call("status", &json!({}));
    assert_eq!(result["isError"], false);
    assert_eq!(result["structuredContent"], json!({ "flows": [] }));
}

#[test]
fn status_reports_a_flow_that_never_ran_as_stale() {
    let h = Harness::new("mcp-never-ran");
    h.add_location("src", "src");
    h.add_location("dst", "dst");
    h.add_flow("src", "dst", "nightly");
    let mut s = Session::start(&h);

    let result = s.call("status", &json!({ "flow": "nightly" }));
    let flow = &result["structuredContent"]["flows"][0];
    assert_eq!(flow["flow"], "nightly");
    assert_eq!(flow["source"], "src");
    assert_eq!(flow["destination"], "dst");
    assert_eq!(flow["last_complete"], Value::Null);
    assert_eq!(flow["stale"], true);
}

#[test]
fn status_for_an_unknown_flow_is_a_tool_error() {
    let h = Harness::new("mcp-unknown");
    let mut s = Session::start(&h);

    let result = s.call("status", &json!({ "flow": "nope" }));
    assert_eq!(result["isError"], true);
    let text = result["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("nope"),
        "message does not name the flow: {text}"
    );
}
