//! `nodh mcp` read-only tools, driven through the real binary.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use common::mcp::Session;
use common::{Harness, code, native, stderr};
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;

const READ_ONLY_TOOLS: [&str; 10] = [
    "status",
    "list_flows",
    "list_locations",
    "devices",
    "ls",
    "find",
    "list_tags",
    "show_note",
    "diff",
    "prune_plan",
];

/// One flow, `nightly`, from `src` to `dst`.
struct Flow {
    h: Harness,
    src: PathBuf,
}

impl Flow {
    fn new(tag: &str) -> Self {
        let h = Harness::new(tag);
        let src = h.add_location("src", "src");
        h.add_location("dst", "dst");
        let out = h.add_flow("src", "dst", "nightly");
        assert_eq!(code(&out), 0, "flow add failed:\n{}", stderr(&out));
        Self { h, src }
    }

    fn write(&self, rel: &str, body: &[u8]) {
        let path = self.src.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    }

    fn backup(&self) {
        let out = self.h.run(&["backup", "nightly"]);
        assert_eq!(code(&out), 0, "backup failed:\n{}", stderr(&out));
    }
}

fn paths(entries: &Value) -> Vec<String> {
    entries
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["path"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn read_tools_are_listed_with_the_read_only_hint() {
    let h = Harness::new("mcp-list");
    let mut s = Session::start(&h);

    let tools = s.request("tools/list", &json!({}))["result"]["tools"].clone();
    for name in READ_ONLY_TOOLS {
        let tool = tools
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == name)
            .unwrap_or_else(|| panic!("{name} tool missing"));
        assert_eq!(tool["annotations"]["readOnlyHint"], true, "{name}");
        assert!(
            tool["outputSchema"].is_object(),
            "{name} has no outputSchema"
        );
    }
}

#[test]
fn destructive_tools_are_not_listed_by_default() {
    let h = Harness::new("mcp-no-destructive");
    let names = Session::start(&h).tool_names();
    assert!(!names.iter().any(|n| n == "prune"), "{names:?}");
    assert!(!names.iter().any(|n| n == "restore"), "{names:?}");
}

#[test]
fn status_with_no_flows_returns_an_empty_list() {
    let h = Harness::new("mcp-empty");
    let mut s = Session::start(&h);
    assert_eq!(s.call_ok("status", &json!({})), json!({ "flows": [] }));
}

#[test]
fn status_reports_a_flow_that_never_ran_as_stale() {
    let f = Flow::new("mcp-never-ran");
    let mut s = Session::start(&f.h);

    let report = s.call_ok("status", &json!({ "flow": "nightly" }));
    let flow = &report["flows"][0];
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

#[test]
fn an_argument_out_of_range_is_a_tool_error() {
    let f = Flow::new("mcp-invalid");
    let mut s = Session::start(&f.h);

    let result = s.call("ls", &json!({ "flow": "nightly", "limit": 0 }));
    assert_eq!(result["isError"], true, "{result}");
}

#[test]
fn list_flows_and_locations_name_both_ends() {
    let f = Flow::new("mcp-catalog");
    let mut s = Session::start(&f.h);

    let flows = s.call_ok("list_flows", &json!({}));
    assert_eq!(flows["flows"][0]["name"], "nightly");
    assert_eq!(flows["flows"][0]["source"], "src");
    assert_eq!(flows["flows"][0]["destination"], "dst");

    let locations = s.call_ok("list_locations", &json!({}));
    let names: Vec<&str> = locations["locations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["src", "dst"]);
    assert_eq!(locations["locations"][0]["kind"], "local");
}

#[test]
fn devices_reads_the_configured_volumes_root() {
    let h = Harness::new("mcp-devices");
    let volumes = h.work.subdir("volumes");
    fs::create_dir_all(volumes.join("Blank")).unwrap();
    let mut s = Session::start_with(&h, &[], Some(&volumes));

    let report = s.call_ok("devices", &json!({}));
    assert_eq!(report["volumes"][0]["state"], "unmarked", "{report}");
}

#[test]
fn ls_lists_backed_up_files_and_flags_truncation() {
    let f = Flow::new("mcp-ls");
    f.write("a.txt", b"a");
    f.write("b.txt", b"b");
    f.write("c.txt", b"c");
    f.backup();
    let mut s = Session::start(&f.h);

    let all = s.call_ok("ls", &json!({ "flow": "nightly" }));
    let listed = paths(&all["entries"]);
    assert!(listed.contains(&"a.txt".to_owned()), "{all}");
    assert_eq!(all["truncated"], false);
    let a = all["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["path"] == "a.txt")
        .unwrap();
    assert_eq!(a["kind"], "file");
    assert_eq!(a["size"], 1);
    assert_eq!(a["flow"], "nightly");

    let one = s.call_ok("ls", &json!({ "flow": "nightly", "limit": 1 }));
    assert_eq!(one["entries"].as_array().unwrap().len(), 1);
    assert_eq!(one["truncated"], true);
}

#[test]
fn find_filters_by_path_text() {
    let f = Flow::new("mcp-find");
    f.write("tax/2025.pdf", b"pdf");
    f.write("photos/cat.jpg", b"jpg");
    f.backup();
    let mut s = Session::start(&f.h);

    let hits = s.call_ok("find", &json!({ "query": "tax", "kinds": ["file"] }));
    assert_eq!(paths(&hits["entries"]), [native("tax/2025.pdf")]);
}

#[test]
fn tags_and_notes_set_by_the_cli_are_readable() {
    let f = Flow::new("mcp-annotate-read");
    f.write("a.txt", b"a");
    f.backup();
    assert_eq!(
        code(&f.h.run(&["tag", "add", "nightly", "a.txt", "keep"])),
        0
    );
    assert_eq!(
        code(&f.h.run(&["note", "set", "nightly", "a.txt", "signed copy"])),
        0
    );
    let mut s = Session::start(&f.h);

    let entry = json!({ "flow": "nightly", "path": "a.txt" });
    assert_eq!(s.call_ok("list_tags", &entry), json!({ "tags": ["keep"] }));
    assert_eq!(
        s.call_ok("show_note", &entry),
        json!({ "note": "signed copy" })
    );
}

#[test]
fn diff_lists_new_files_without_copying_them() {
    let f = Flow::new("mcp-diff");
    f.write("a.txt", b"a");
    f.backup();
    f.write("new.txt", b"new");
    let mut s = Session::start(&f.h);

    let report = s.call_ok("diff", &json!({ "flow": "nightly" }));
    let changes = report["changes"].as_array().unwrap();
    assert!(
        changes
            .iter()
            .any(|c| c["path"] == "new.txt" && c["change"] == "new"),
        "{report}"
    );
    let tracked = s.call_ok("ls", &json!({ "flow": "nightly" }));
    assert!(!paths(&tracked["entries"]).contains(&"new.txt".to_owned()));

    let after = s.call_ok("diff", &json!({ "flow": "nightly" }));
    assert_eq!(after["changes"], report["changes"], "diff wrote something");
}

#[test]
fn prune_plan_without_a_retention_window_is_a_tool_error() {
    let f = Flow::new("mcp-prune-plan-unset");
    let mut s = Session::start(&f.h);

    let result = s.call("prune_plan", &json!({ "flow": "nightly" }));
    assert_eq!(result["isError"], true, "{result}");
}

#[test]
fn prune_plan_with_nothing_gone_is_empty() {
    let f = Flow::new("mcp-prune-plan");
    f.write("a.txt", b"a");
    f.backup();
    let mut s = Session::start(&f.h);

    let plan = s.call_ok(
        "prune_plan",
        &json!({ "flow": "nightly", "older_than_days": 30 }),
    );
    assert_eq!(plan["files"], 0);
    assert_eq!(plan["cutoff_days"], 30);
}
