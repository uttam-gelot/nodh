//! `nodh restore` driven through the real binary.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use common::{Harness, code, stderr, stdout};
use std::fs;
use std::path::PathBuf;

/// A harness with `src` and `dst` registered, a `nightly` flow between them, and one
/// file already backed up.
struct Paired {
    h: Harness,
    src: PathBuf,
}

impl Paired {
    fn new(tag: &str) -> Self {
        let h = Harness::new(tag);
        let src = h.add_location("src", "src");
        h.add_location("dst", "dst");
        let out = h.add_flow("src", "dst", "nightly");
        assert_eq!(code(&out), 0, "flow add failed:\n{}", stderr(&out));
        Self { h, src }
    }

    fn write(&self, rel: &str, body: &[u8]) -> PathBuf {
        let path = self.src.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, body).unwrap();
        path
    }

    fn backup(&self) -> std::process::Output {
        let out = self.h.run(&["backup", "nightly"]);
        assert_eq!(code(&out), 0, "backup failed:\n{}", stderr(&out));
        out
    }
}

#[test]
fn restore_recreates_the_flows_files_at_the_target() {
    let p = Paired::new("recreate");
    p.write("a.txt", b"alpha");
    p.write("sub/b.txt", b"bravo");
    p.backup();

    let target = p.h.work.subdir("out");
    let out =
        p.h.run(&["restore", "nightly", "--to", &target.display().to_string()]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    assert_eq!(fs::read(target.join("a.txt")).unwrap(), b"alpha");
    assert_eq!(fs::read(target.join("sub/b.txt")).unwrap(), b"bravo");
}

#[test]
fn dry_run_reports_the_plan_and_writes_nothing() {
    let p = Paired::new("dry-run");
    p.write("a.txt", b"alpha");
    p.backup();

    let target = p.h.work.join("out");
    let out = p.h.run(&[
        "--dry-run",
        "restore",
        "nightly",
        "--to",
        &target.display().to_string(),
    ]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(!target.exists(), "dry run created the target directory");
}

#[test]
fn a_path_glob_restores_only_the_matching_subtree() {
    let p = Paired::new("path-glob");
    p.write("keep/a.txt", b"alpha");
    p.write("skip/b.txt", b"bravo");
    p.backup();

    let target = p.h.work.subdir("out");
    let out = p.h.run(&[
        "restore",
        "nightly",
        "--to",
        &target.display().to_string(),
        "--path",
        "keep/**",
    ]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(target.join("keep/a.txt").exists());
    assert!(
        !target.join("skip/b.txt").exists(),
        "an unselected file was restored anyway"
    );
}

#[test]
fn an_unknown_flow_is_exit_five() {
    let h = Harness::new("noflow");
    let target = h.work.join("out");
    let out = h.run(&["restore", "nope", "--to", &target.display().to_string()]);
    assert_eq!(code(&out), 5, "{}", stderr(&out));
}

#[test]
fn json_output_emits_one_line_per_restored_entry() {
    let p = Paired::new("json");
    p.write("a.txt", b"alpha");
    p.backup();

    let target = p.h.work.join("out");
    let out = p.h.run(&[
        "--json",
        "restore",
        "nightly",
        "--to",
        &target.display().to_string(),
    ]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    let mut saw_restored = false;
    let mut saw_end = false;
    for line in stdout(&out).lines() {
        let value: serde_json::Value = serde_json::from_str(line).expect("not valid JSON");
        assert_eq!(value["v"], 1, "{line}");
        if value["ev"] == "restored" && value["path"] == "a.txt" {
            saw_restored = true;
        }
        if value["ev"] == "restore_end" {
            saw_end = true;
            assert_eq!(value["restored"], 1, "{line}");
        }
    }
    assert!(saw_restored, "no restored event in:\n{}", stdout(&out));
    assert!(saw_end, "no restore_end event in:\n{}", stdout(&out));
}

#[test]
fn existing_targets_are_skipped_by_default() {
    let p = Paired::new("skip-conflict");
    p.write("a.txt", b"alpha");
    p.backup();

    let target = p.h.work.subdir("out");
    fs::write(target.join("a.txt"), b"already here").unwrap();

    let out =
        p.h.run(&["restore", "nightly", "--to", &target.display().to_string()]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(fs::read(target.join("a.txt")).unwrap(), b"already here");
    assert!(
        stdout(&out).contains("1 skipped"),
        "summary should report skipped conflict:\n{}",
        stdout(&out)
    );
}

#[test]
fn overwrite_conflict_policy_replaces_existing_targets() {
    let p = Paired::new("overwrite-conflict");
    p.write("a.txt", b"alpha");
    p.backup();

    let target = p.h.work.subdir("out");
    fs::write(target.join("a.txt"), b"already here").unwrap();

    let out = p.h.run(&[
        "restore",
        "nightly",
        "--to",
        &target.display().to_string(),
        "--on-conflict",
        "overwrite",
    ]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(fs::read(target.join("a.txt")).unwrap(), b"alpha");
}
