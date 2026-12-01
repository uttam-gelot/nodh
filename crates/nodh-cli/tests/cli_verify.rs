//! `nodh verify` driven through the real binary.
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
    dst: PathBuf,
}

impl Paired {
    fn new(tag: &str) -> Self {
        let h = Harness::new(tag);
        let src = h.add_location("src", "src");
        let dst = h.add_location("dst", "dst");
        let out = h.add_flow("src", "dst", "nightly");
        assert_eq!(code(&out), 0, "flow add failed:\n{}", stderr(&out));
        Self { h, src, dst }
    }

    fn write(&self, rel: &str, body: &[u8]) -> PathBuf {
        let path = self.src.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, body).unwrap();
        path
    }

    /// Where the mirror lands: `<dst>/data/nightly/`.
    fn mirror(&self, rel: &str) -> PathBuf {
        self.dst.join("data").join("nightly").join(rel)
    }

    fn backup(&self) -> std::process::Output {
        let out = self.h.run(&["backup", "nightly"]);
        assert_eq!(code(&out), 0, "backup failed:\n{}", stderr(&out));
        out
    }

    fn verify(&self, extra: &[&str]) -> std::process::Output {
        let mut args = vec!["verify", "nightly"];
        args.extend_from_slice(extra);
        self.h.run(&args)
    }
}

#[test]
fn a_clean_tree_verifies_and_exits_zero() {
    let p = Paired::new("clean");
    p.write("a.txt", b"alpha");
    p.write("sub/b.txt", b"bravo");
    p.backup();

    let out = p.verify(&[]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let report = stdout(&out);
    assert!(report.contains("2 verified"), "{report}");
    assert!(report.contains("0 mismatched"), "{report}");
    assert!(report.contains("0 missing"), "{report}");
}

#[test]
fn a_tampered_destination_file_is_named_and_exits_six() {
    let p = Paired::new("tampered");
    p.write("a.txt", b"alpha");
    p.backup();

    fs::write(p.mirror("a.txt"), b"not alpha anymore").unwrap();

    let out = p.verify(&[]);
    assert_eq!(code(&out), 6, "{}", stderr(&out));
    assert!(stdout(&out).contains("1 mismatched"), "{}", stdout(&out));
    assert!(
        stderr(&out).contains("event=verify_mismatch"),
        "{}",
        stderr(&out)
    );
    assert!(stderr(&out).contains("a.txt"), "{}", stderr(&out));
}

#[test]
fn a_deleted_destination_file_is_named_and_exits_six() {
    let p = Paired::new("deleted");
    p.write("a.txt", b"alpha");
    p.backup();

    fs::remove_file(p.mirror("a.txt")).unwrap();

    let out = p.verify(&[]);
    assert_eq!(code(&out), 6, "{}", stderr(&out));
    assert!(stdout(&out).contains("1 missing"), "{}", stdout(&out));
    assert!(
        stderr(&out).contains("event=verify_missing"),
        "{}",
        stderr(&out)
    );
    assert!(stderr(&out).contains("a.txt"), "{}", stderr(&out));
}

#[test]
fn json_output_is_ndjson_with_a_final_summary_event() {
    let p = Paired::new("json");
    p.write("a.txt", b"alpha");
    p.backup();

    let out = p.h.run(&["--json", "verify", "nightly"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    let mut saw_end = false;
    for line in stdout(&out).lines() {
        let value: serde_json::Value = serde_json::from_str(line).expect("not valid JSON");
        assert_eq!(value["v"], 1, "{line}");
        if value["ev"] == "verify_end" {
            saw_end = true;
            assert_eq!(value["files_verified"], 1, "{line}");
            assert_eq!(value["mismatched"], 0, "{line}");
        }
    }
    assert!(saw_end, "no verify_end event in:\n{}", stdout(&out));
}

#[test]
fn plain_verify_skips_an_already_verified_row_but_all_rechecks_it() {
    let p = Paired::new("skip-verified");
    p.write("a.txt", b"alpha");
    p.backup();

    let first = p.verify(&[]);
    assert_eq!(code(&first), 0, "{}", stderr(&first));
    assert!(stdout(&first).contains("1 verified"), "{}", stdout(&first));

    // Tamper with the file only after it is already `Verified`.
    fs::write(p.mirror("a.txt"), b"tampered post-verify").unwrap();

    let second = p.verify(&[]);
    assert_eq!(code(&second), 0, "{}", stderr(&second));
    assert!(
        stdout(&second).contains("0 verified"),
        "a plain re-run touched an already-verified row: {}",
        stdout(&second)
    );

    let all = p.verify(&["--all"]);
    assert_eq!(code(&all), 6, "{}", stderr(&all));
    assert!(
        stdout(&all).contains("1 mismatched"),
        "--all did not re-check the verified row: {}",
        stdout(&all)
    );
}

#[test]
fn an_unknown_flow_is_exit_five() {
    let h = Harness::new("noflow");
    let out = h.run(&["verify", "nope"]);
    assert_eq!(code(&out), 5, "{}", stderr(&out));
}
