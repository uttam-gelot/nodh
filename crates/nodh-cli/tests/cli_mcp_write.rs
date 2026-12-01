//! `nodh mcp` tools that run backups or change the index, driven through the real
//! binary.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use common::mcp::Session;
use common::{Harness, code, stderr};
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;

/// One flow, `nightly`, from `src` to `dst`.
struct Flow {
    h: Harness,
    src: PathBuf,
    dst: PathBuf,
}

impl Flow {
    fn new(tag: &str) -> Self {
        let h = Harness::new(tag);
        let src = h.add_location("src", "src");
        let dst = h.add_location("dst", "dst");
        let out = h.add_flow("src", "dst", "nightly");
        assert_eq!(code(&out), 0, "flow add failed:\n{}", stderr(&out));
        Self { h, src, dst }
    }

    fn write(&self, rel: &str, body: &[u8]) {
        let path = self.src.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    }
}

/// Finds the destination copy named `name`, wherever the flow's prefix put it.
fn find_copy(dir: &std::path::Path, name: &str) -> Option<PathBuf> {
    fs::read_dir(dir).unwrap().flatten().find_map(|e| {
        let p = e.path();
        if p.is_dir() {
            find_copy(&p, name)
        } else {
            p.file_name().is_some_and(|n| n == name).then_some(p)
        }
    })
}

#[test]
fn backup_copies_files_and_sends_progress() {
    let f = Flow::new("mcp-backup");
    f.write("a.txt", b"hello");
    f.write("docs/b.txt", b"world");
    let mut s = Session::start(&f.h);

    let result = s.call_with_progress("backup", &json!({ "flow": "nightly" }), "p1");
    assert_eq!(result["isError"], false, "{result}");
    let report = &result["structuredContent"];
    assert_eq!(report["files_copied"], 2, "{report}");
    assert_eq!(report["bytes_copied"], 10);
    assert_eq!(report["failed"], 0);
    assert_eq!(report["interrupted"], false);
    assert!(
        find_copy(&f.dst, "b.txt").is_some(),
        "b.txt not at destination"
    );

    let progress: Vec<&Value> = s
        .notifications
        .iter()
        .filter(|n| n["method"] == "notifications/progress")
        .collect();
    assert!(!progress.is_empty(), "no progress sent");
    assert_eq!(progress[0]["params"]["progressToken"], "p1");

    let again = s.call_ok("backup", &json!({ "flow": "nightly" }));
    assert_eq!(again["files_copied"], 0);
    assert_eq!(again["unchanged"], 3, "{again}");
}

#[test]
fn backup_of_an_unknown_flow_is_a_tool_error() {
    let h = Harness::new("mcp-backup-unknown");
    let mut s = Session::start(&h);
    let result = s.call("backup", &json!({ "flow": "nope" }));
    assert_eq!(result["isError"], true, "{result}");
}

#[test]
fn verify_finds_a_damaged_copy() {
    let f = Flow::new("mcp-verify");
    f.write("a.txt", b"hello");
    let mut s = Session::start(&f.h);
    s.call_ok("backup", &json!({ "flow": "nightly" }));

    let clean = s.call_ok("verify", &json!({ "flow": "nightly" }));
    assert_eq!(clean["verified"], 1, "{clean}");
    assert_eq!(clean["mismatched"], 0);

    let copy = find_copy(&f.dst, "a.txt").expect("a.txt copy");
    fs::write(copy, b"HELLO").unwrap();

    let report = s.call_ok("verify", &json!({ "flow": "nightly", "all": true }));
    assert_eq!(report["mismatched"], 1, "{report}");
    assert_eq!(report["problems"][0]["path"], "a.txt");
    assert_eq!(report["problems"][0]["problem"], "mismatched");
}

#[test]
fn tags_and_notes_round_trip() {
    let f = Flow::new("mcp-annotate-write");
    f.write("a.txt", b"a");
    let mut s = Session::start(&f.h);
    s.call_ok("backup", &json!({ "flow": "nightly" }));

    let tag = json!({ "flow": "nightly", "path": "a.txt", "tag": "keep" });
    assert_eq!(s.call_ok("add_tag", &tag), json!({ "tags": ["keep"] }));
    assert_eq!(s.call_ok("add_tag", &tag), json!({ "tags": ["keep"] }));
    assert_eq!(s.call_ok("remove_tag", &tag), json!({ "tags": [] }));

    let note = json!({ "flow": "nightly", "path": "a.txt", "note": "signed" });
    assert_eq!(s.call_ok("set_note", &note), json!({ "note": "signed" }));
    let entry = json!({ "flow": "nightly", "path": "a.txt" });
    assert_eq!(s.call_ok("remove_note", &entry), json!({ "note": null }));
}

#[test]
fn a_tag_on_an_untracked_path_is_a_tool_error() {
    let f = Flow::new("mcp-tag-untracked");
    let mut s = Session::start(&f.h);
    let result = s.call(
        "add_tag",
        &json!({ "flow": "nightly", "path": "nope.txt", "tag": "keep" }),
    );
    assert_eq!(result["isError"], true, "{result}");
}

#[test]
fn the_server_keeps_serving_after_a_cancelled_backup() {
    let f = Flow::new("mcp-cancel");
    for i in 0..200 {
        f.write(&format!("d/{i}.bin"), &[0u8; 4096]);
    }
    let mut s = Session::start(&f.h);

    let id = s.start_call("backup", &json!({ "flow": "nightly" }));
    s.cancel(id);
    // The reply to the cancelled call may come or not. Either way the next request
    // must get its own reply.
    assert_eq!(
        s.call_ok("list_flows", &json!({}))["flows"][0]["name"],
        "nightly"
    );

    // A later run finishes the copy, whatever the cancelled run reached.
    let report = s.call_ok("backup", &json!({ "flow": "nightly" }));
    assert_eq!(report["interrupted"], false, "{report}");
    assert_eq!(report["failed"], 0);
    assert!(find_copy(&f.dst, "199.bin").is_some());
}
