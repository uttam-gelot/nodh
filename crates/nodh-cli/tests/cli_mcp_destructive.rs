//! `nodh mcp --allow-destructive`: `prune` and `restore`, and the plans they need,
//! driven through the real binary.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use common::mcp::Session;
use common::{Harness, code, stderr};
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;

const ALLOW: &[&str] = &["--allow-destructive"];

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

    fn backup(&self) {
        let out = self.h.run(&["backup", "nightly"]);
        assert_eq!(code(&out), 0, "backup failed:\n{}", stderr(&out));
    }

    /// Where the destination copy of `rel` lands.
    fn mirror(&self, rel: &str) -> PathBuf {
        self.dst.join("data").join("nightly").join(rel)
    }

    /// `old.txt` backed up, removed from the source 40 days ago.
    fn with_gone_file(tag: &str) -> Self {
        let f = Self::new(tag);
        f.write("old.txt", b"old");
        f.h.seed_gone("nightly");
        f.h.backdate_gone(40);
        f
    }
}

fn prune_plan(s: &mut Session) -> Value {
    s.call_ok(
        "prune_plan",
        &json!({ "flow": "nightly", "older_than_days": 30 }),
    )
}

fn error_text(result: &Value) -> String {
    assert_eq!(result["isError"], true, "{result}");
    result["content"][0]["text"].as_str().unwrap().to_owned()
}

#[test]
fn destructive_tools_are_listed_with_the_destructive_hint() {
    let h = Harness::new("mcp-d-list");
    let mut s = Session::start_with(&h, ALLOW, None);
    let tools = s.request("tools/list", &json!({}))["result"]["tools"].clone();
    for name in ["prune", "restore"] {
        let tool = tools
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == name)
            .unwrap_or_else(|| panic!("{name} missing"));
        assert_eq!(tool["annotations"]["destructiveHint"], true, "{name}");
    }
}

#[test]
fn prune_plan_has_no_plan_id_without_the_flag() {
    let f = Flow::with_gone_file("mcp-d-noflag");
    let mut s = Session::start(&f.h);
    let plan = prune_plan(&mut s);
    assert_eq!(plan["files"], 1, "{plan}");
    assert_eq!(plan["plan_id"], Value::Null);
}

#[test]
fn prune_removes_the_planned_copies_once() {
    let f = Flow::with_gone_file("mcp-d-prune");
    assert!(f.mirror("old.txt").exists());
    let mut s = Session::start_with(&f.h, ALLOW, None);

    let plan = prune_plan(&mut s);
    assert_eq!(plan["paths"], json!(["old.txt"]), "{plan}");
    let id = plan["plan_id"].as_str().expect("plan_id").to_owned();

    let report = s.call_ok("prune", &json!({ "plan_id": id }));
    assert_eq!(report["pruned"], 1, "{report}");
    assert_eq!(report["bytes_freed"], 3);
    assert!(!f.mirror("old.txt").exists());

    let again = s.call("prune", &json!({ "plan_id": id }));
    assert!(error_text(&again).contains("not known"), "{again}");
}

#[test]
fn prune_with_an_unknown_plan_id_removes_nothing() {
    let f = Flow::with_gone_file("mcp-d-unknown");
    let mut s = Session::start_with(&f.h, ALLOW, None);
    let result = s.call("prune", &json!({ "plan_id": "0000000000000000" }));
    error_text(&result);
    assert!(f.mirror("old.txt").exists());
}

#[test]
fn restore_plan_previews_without_writing() {
    let f = Flow::new("mcp-d-restore-plan");
    f.write("a.txt", b"hello");
    f.backup();
    let into = f.h.work.join("out");
    let mut s = Session::start(&f.h);

    let plan = s.call_ok(
        "restore_plan",
        &json!({ "flow": "nightly", "into": into.display().to_string() }),
    );
    assert_eq!(plan["preview"], true, "{plan}");
    assert!(plan["restored"].as_u64().unwrap() >= 1);
    assert_eq!(plan["plan_id"], Value::Null);
    assert!(!into.join("a.txt").exists());
}

#[test]
fn restore_runs_the_planned_restore() {
    let f = Flow::new("mcp-d-restore");
    f.write("docs/a.txt", b"hello");
    f.write("b.txt", b"other");
    f.backup();
    let into = f.h.work.join("out");
    let mut s = Session::start_with(&f.h, ALLOW, None);

    let plan = s.call_ok(
        "restore_plan",
        &json!({
            "flow": "nightly",
            "into": into.display().to_string(),
            "paths": ["docs/**"]
        }),
    );
    assert_eq!(plan["on_conflict"], "skip");
    let id = plan["plan_id"].as_str().expect("plan_id").to_owned();

    let report = s.call_ok("restore", &json!({ "plan_id": id }));
    assert_eq!(report["preview"], false, "{report}");
    assert_eq!(fs::read(into.join("docs/a.txt")).unwrap(), b"hello");
    assert!(!into.join("b.txt").exists(), "restored outside the plan");
}

#[test]
fn a_restore_plan_id_is_refused_by_prune_and_kept() {
    let f = Flow::with_gone_file("mcp-d-kind");
    f.write("a.txt", b"hello");
    f.backup();
    let into = f.h.work.join("out");
    let mut s = Session::start_with(&f.h, ALLOW, None);

    let plan = s.call_ok(
        "restore_plan",
        &json!({ "flow": "nightly", "into": into.display().to_string() }),
    );
    let id = plan["plan_id"].as_str().expect("plan_id").to_owned();

    let wrong = s.call("prune", &json!({ "plan_id": id }));
    assert!(error_text(&wrong).contains("not a prune plan"), "{wrong}");
    assert!(f.mirror("old.txt").exists());
    s.call_ok("restore", &json!({ "plan_id": id }));
}

#[test]
fn restore_plan_into_a_relative_path_is_a_tool_error() {
    let f = Flow::new("mcp-d-relative");
    let mut s = Session::start_with(&f.h, ALLOW, None);
    let result = s.call("restore_plan", &json!({ "flow": "nightly", "into": "out" }));
    assert!(error_text(&result).contains("absolute"), "{result}");
}
