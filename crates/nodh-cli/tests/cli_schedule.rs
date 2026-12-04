//! `nodh schedule` driven through the real binary.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use common::{Harness, code, stderr, stdout};
use std::fs;

/// Registers `src` (holding `a.txt`) and `dst`, pairs them as `nightly`, and returns the
/// destination path.
fn paired(h: &Harness) -> std::path::PathBuf {
    let src = h.add_location("src", "src");
    fs::write(src.join("a.txt"), b"hello").unwrap();
    let dst = h.add_location("dst", "dst");
    let out = h.add_flow("src", "dst", "nightly");
    assert_eq!(code(&out), 0, "flow add failed:\n{}", stderr(&out));
    dst
}

fn set_schedule(h: &Harness, scope: &[&str], value: &str) {
    let mut args = vec!["settings", "set", "backup_schedule", value];
    args.extend_from_slice(scope);
    let out = h.run(&args);
    assert_eq!(code(&out), 0, "settings set failed:\n{}", stderr(&out));
}

fn show_json(h: &Harness) -> serde_json::Value {
    let out = h.run(&["schedule", "show", "--format", "json"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    serde_json::from_str(stdout(&out).trim()).expect("not one JSON line")
}

#[test]
fn a_flow_without_a_schedule_is_not_backed_up() {
    let h = Harness::new("schedule-off");
    let dst = paired(&h);

    let out = h.run(&["schedule", "run-due"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(!dst.join("data/nightly/a.txt").exists());
    assert_eq!(show_json(&h)["schedule"], serde_json::Value::Null);
}

#[test]
fn a_due_flow_is_backed_up_once_and_then_waits_for_its_interval() {
    let h = Harness::new("schedule-due");
    let dst = paired(&h);
    set_schedule(&h, &["--flow", "nightly"], "every:24");
    assert_eq!(show_json(&h)["due"], true);

    let out = h.run(&["schedule", "run-due"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(fs::read(dst.join("data/nightly/a.txt")).unwrap(), b"hello");

    let shown = show_json(&h);
    assert_eq!(shown["due"], false);
    assert_eq!(shown["schedule"], "every:24");
    assert!(shown["last_attempt_at"].is_string(), "{shown}");

    // A second check within the interval leaves the new file alone.
    fs::write(h.work.join("src/b.txt"), b"later").unwrap();
    let out = h.run(&["schedule", "run-due"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(!dst.join("data/nightly/b.txt").exists());
}

#[test]
fn a_flow_whose_destination_is_gone_is_skipped_without_failing() {
    let h = Harness::new("schedule-absent");
    let dst = paired(&h);
    set_schedule(&h, &["--global"], "every:1");
    fs::remove_dir_all(&dst).unwrap();

    let out = h.run(&["-v", "schedule", "run-due"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(
        stderr(&out).contains("event=schedule_skip_absent"),
        "{}",
        stderr(&out)
    );
    assert_eq!(show_json(&h)["present"], false);
}

#[test]
fn a_bad_schedule_is_rejected_by_settings_set() {
    let h = Harness::new("schedule-bad");
    paired(&h);
    let out = h.run(&["settings", "set", "backup_schedule", "every:0", "--global"]);
    assert_eq!(code(&out), 2, "{}", stderr(&out));
}
