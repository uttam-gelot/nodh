//! `nodh backup --delete-source` driven through the real binary.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use common::{Harness, code, stderr, stdout};
use std::fs;
use std::path::PathBuf;

/// A harness with `src` and `dst` registered, a `nightly` flow between them, and one
/// file already backed up and verified.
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

    fn verify(&self) -> std::process::Output {
        let out = self.h.run(&["verify", "nightly"]);
        assert_eq!(code(&out), 0, "verify failed:\n{}", stderr(&out));
        out
    }

    /// The `state` `nodh ls --format json` reports for `rel`.
    fn state_of(&self, rel: &str) -> String {
        let out = self.h.run(&["ls", "nightly", "--format", "json"]);
        assert_eq!(code(&out), 0, "{}", stderr(&out));
        stdout(&out)
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).expect("not valid JSON"))
            .find(|v| v["path"] == rel)
            .unwrap_or_else(|| panic!("{rel} not listed in:\n{}", stdout(&out)))["state"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// Rewrites every `Verified` row's `state_changed_at` to `age_days` in the past —
    /// direct catalog access, since there is no CLI or clock-injection path to
    /// backdate it otherwise.
    fn backdate_verified(&self, age_days: i64) {
        let conn = nodh_index::connection::open(&self.h.index.path().join("nodh.sqlite")).unwrap();
        let then = nodh_core::time::format_rfc3339(
            nodh_core::time::now_secs().saturating_sub(u64::try_from(age_days).unwrap() * 86_400),
        );
        conn.execute(
            "UPDATE files SET state_changed_at = ?1 WHERE state = 3",
            [then],
        )
        .unwrap();
    }
}

#[test]
fn no_verified_rows_says_so_and_exits_zero() {
    let p = Paired::new("nothing");
    let src_path = p.write("a.txt", b"alpha");
    p.backup();
    // Never verified — `Copied`, not `Verified`.

    let out = p.h.run(&[
        "backup",
        "nightly",
        "--delete-source",
        "permanent",
        "--older-than-days",
        "1",
        "--yes",
    ]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(
        stdout(&out).contains("Nothing verified to delete"),
        "{}",
        stdout(&out)
    );
    assert!(src_path.exists());
}

#[test]
fn a_verified_file_is_listed_and_removed_after_confirming_yes() {
    let p = Paired::new("confirm-yes");
    let src_path = p.write("a.txt", b"alpha");
    p.backup();
    p.verify();
    p.backdate_verified(10);

    let out = p.h.run_with_stdin(
        &[
            "backup",
            "nightly",
            "--delete-source",
            "permanent",
            "--older-than-days",
            "1",
        ],
        b"y\n",
    );
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(stdout(&out).contains("a.txt"), "{}", stdout(&out));
    assert!(!src_path.exists(), "source file was not removed");
    assert_eq!(p.state_of("a.txt"), "gone");
    // The destination copy is untouched — only the source is gated by `verified`.
    assert!(p.mirror("a.txt").exists());
}

#[test]
fn declining_the_prompt_leaves_the_file_in_place() {
    let p = Paired::new("confirm-no");
    let src_path = p.write("a.txt", b"alpha");
    p.backup();
    p.verify();
    p.backdate_verified(10);

    let out = p.h.run_with_stdin(
        &[
            "backup",
            "nightly",
            "--delete-source",
            "permanent",
            "--older-than-days",
            "1",
        ],
        b"n\n",
    );
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(stdout(&out).contains("Aborted"), "{}", stdout(&out));
    assert!(src_path.exists(), "source file was removed anyway");
    assert_eq!(p.state_of("a.txt"), "verified");
}

#[test]
fn yes_flag_skips_the_prompt() {
    let p = Paired::new("yes-flag");
    let src_path = p.write("a.txt", b"alpha");
    p.backup();
    p.verify();
    p.backdate_verified(10);

    let out = p.h.run(&[
        "backup",
        "nightly",
        "--delete-source",
        "permanent",
        "--older-than-days",
        "1",
        "--yes",
    ]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(!src_path.exists(), "source file was not removed");
}

#[test]
fn dry_run_lists_but_removes_nothing() {
    let p = Paired::new("dry-run");
    let src_path = p.write("a.txt", b"alpha");
    p.backup();
    p.verify();
    p.backdate_verified(10);

    let out = p.h.run(&[
        "--dry-run",
        "backup",
        "nightly",
        "--delete-source",
        "permanent",
        "--older-than-days",
        "1",
        "--yes",
    ]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(stdout(&out).contains("a.txt"), "{}", stdout(&out));
    assert!(stdout(&out).contains("Dry run"), "{}", stdout(&out));
    assert!(src_path.exists(), "dry run removed the source file");
    assert_eq!(p.state_of("a.txt"), "verified");
}

#[test]
fn trash_mode_also_removes_it_from_the_source_tree() {
    let p = Paired::new("trash-mode");
    let src_path = p.write("a.txt", b"alpha");
    p.backup();
    p.verify();
    p.backdate_verified(10);

    let out = p.h.run(&[
        "backup",
        "nightly",
        "--delete-source",
        "trash",
        "--older-than-days",
        "1",
        "--yes",
    ]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(!src_path.exists(), "source file was not removed");
    assert_eq!(p.state_of("a.txt"), "gone");
}

#[test]
fn backup_auto_and_delete_source_together_is_a_clap_usage_error() {
    let h = Harness::new("auto-delete-conflict");
    let out = h.run(&["backup", "--auto", "--delete-source", "trash"]);
    assert_eq!(code(&out), 2, "{}", stderr(&out));
    assert!(
        stderr(&out).contains("cannot be used with"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn an_unknown_flow_is_exit_five() {
    let h = Harness::new("noflow");
    let out = h.run(&["backup", "nope", "--delete-source", "trash", "--yes"]);
    assert_eq!(code(&out), 5, "{}", stderr(&out));
}

#[test]
fn no_delete_source_days_configured_is_exit_two() {
    let p = Paired::new("no-config");
    p.write("a.txt", b"alpha");
    p.backup();
    p.verify();
    p.backdate_verified(10);

    let out =
        p.h.run(&["backup", "nightly", "--delete-source", "permanent", "--yes"]);
    assert_eq!(code(&out), 2, "{}", stderr(&out));
    assert!(
        stderr(&out).contains("delete_source_days"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn a_file_not_yet_past_the_cutoff_is_left_alone() {
    let p = Paired::new("too-young");
    let src_path = p.write("a.txt", b"alpha");
    p.backup();
    p.verify();
    // state_changed_at is fresh — a 1-day cutoff is not satisfied yet.

    let out = p.h.run(&[
        "backup",
        "nightly",
        "--delete-source",
        "permanent",
        "--older-than-days",
        "1",
        "--yes",
    ]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(
        stdout(&out).contains("Nothing verified to delete"),
        "{}",
        stdout(&out)
    );
    assert!(src_path.exists());
}

#[test]
fn an_aged_file_is_deleted_after_the_cutoff() {
    let p = Paired::new("aged");
    let src_path = p.write("a.txt", b"alpha");
    p.backup();
    p.verify();
    p.backdate_verified(10);

    let out = p.h.run(&[
        "backup",
        "nightly",
        "--delete-source",
        "permanent",
        "--older-than-days",
        "1",
        "--yes",
    ]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(!src_path.exists(), "source file was not removed");
}

#[test]
fn deleting_the_only_file_in_a_subdir_removes_the_now_empty_subdir() {
    let p = Paired::new("empty-subdir");
    let src_path = p.write("sub/a.txt", b"alpha");
    p.backup();
    p.verify();
    p.backdate_verified(10);

    let out = p.h.run(&[
        "backup",
        "nightly",
        "--delete-source",
        "permanent",
        "--older-than-days",
        "1",
        "--yes",
    ]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(!src_path.exists(), "source file was not removed");
    assert!(!p.src.join("sub").exists(), "empty subdir was left behind");
    assert!(p.src.exists(), "source root must survive");
}

#[test]
fn delete_source_days_setting_is_honoured_without_a_flag() {
    let p = Paired::new("via-setting");
    let src_path = p.write("a.txt", b"alpha");
    p.backup();
    p.verify();
    p.backdate_verified(10);

    let set =
        p.h.run(&["settings", "set", "--global", "delete_source_days", "1"]);
    assert_eq!(code(&set), 0, "{}", stderr(&set));

    let out =
        p.h.run(&["backup", "nightly", "--delete-source", "permanent", "--yes"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(!src_path.exists(), "source file was not removed");
}
