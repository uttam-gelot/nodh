//! `nodh prune` driven through the real binary.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use common::{Harness, code, stderr, stdout};
use std::fs;
use std::path::PathBuf;

/// A harness with `src` and `dst` registered, a `nightly` flow between them, and one
/// file already backed up, verified, and removed from the source — i.e. `gone`.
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

    /// Backs up, verifies, then removes the source — leaving one `DeletedFromSource`
    /// row with a fresh `state_changed_at` (the delete-source transition re-stamps it,
    /// regardless of how old the `Verified` row it came from was).
    fn seed_gone(&self, rel: &str, body: &[u8]) {
        self.write(rel, body);
        assert_eq!(code(&self.h.run(&["backup", "nightly"])), 0);
        assert_eq!(code(&self.h.run(&["verify", "nightly"])), 0);
        // `--delete-source` requires a `delete_source_days` cutoff of its own; backdate
        // the just-verified row so a 1-day cutoff (the minimum the flag accepts) is
        // satisfied immediately, purely to get this fixture into a `gone` state.
        let conn = nodh_index::connection::open(&self.h.index.path().join("nodh.sqlite")).unwrap();
        conn.execute(
            "UPDATE files SET state_changed_at = '2000-01-01T00:00:00Z' WHERE state = 3",
            [],
        )
        .unwrap();
        let out = self.h.run(&[
            "backup",
            "nightly",
            "--delete-source",
            "permanent",
            "--older-than-days",
            "1",
            "--yes",
        ]);
        assert_eq!(code(&out), 0, "{}", stderr(&out));
    }

    /// Rewrites every `DeletedFromSource` row's `state_changed_at` to `age_days` in
    /// the past — direct catalog access, since there is no CLI or clock-injection
    /// path to backdate it otherwise.
    fn backdate_deleted_from_source(&self, age_days: i64) {
        let conn = nodh_index::connection::open(&self.h.index.path().join("nodh.sqlite")).unwrap();
        let then = nodh_core::time::format_rfc3339(
            nodh_core::time::now_secs().saturating_sub(u64::try_from(age_days).unwrap() * 86_400),
        );
        conn.execute(
            "UPDATE files SET state_changed_at = ?1 WHERE state = 5",
            [then],
        )
        .unwrap();
    }

    /// Whether `nodh ls` still tracks `rel` at all.
    fn is_listed(&self, rel: &str) -> bool {
        let out = self.h.run(&["ls", "nightly", "--format", "json"]);
        assert_eq!(code(&out), 0, "{}", stderr(&out));
        stdout(&out)
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).expect("not valid JSON"))
            .any(|v| v["path"] == rel)
    }
}

#[test]
fn no_prune_days_configured_is_exit_two() {
    let p = Paired::new("no-config");
    p.seed_gone("a.txt", b"alpha");

    let out = p.h.run(&["prune", "nightly"]);
    assert_eq!(code(&out), 2, "{}", stderr(&out));
    assert!(stderr(&out).contains("prune_days"), "{}", stderr(&out));
}

#[test]
fn nothing_eligible_says_so_and_exits_zero() {
    let p = Paired::new("nothing");
    // Backed up but never deleted from source — not DeletedFromSource, never a
    // candidate regardless of the cutoff.
    p.write("a.txt", b"alpha");
    assert_eq!(code(&p.h.run(&["backup", "nightly"])), 0);

    let out = p.h.run(&["prune", "nightly", "--older-than-days", "1"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(
        stdout(&out).contains("Nothing eligible"),
        "{}",
        stdout(&out)
    );
}

#[test]
fn a_row_not_yet_past_the_cutoff_is_left_alone() {
    let p = Paired::new("too-young");
    p.seed_gone("a.txt", b"alpha");
    // state_changed_at is fresh — a 1-day cutoff is not satisfied yet.

    let out = p.h.run(&["prune", "nightly", "--older-than-days", "1"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(
        stdout(&out).contains("Nothing eligible"),
        "{}",
        stdout(&out)
    );
    assert!(p.mirror("a.txt").exists());
}

#[test]
fn an_aged_row_is_pruned_after_confirming() {
    let p = Paired::new("aged");
    p.seed_gone("a.txt", b"alpha");
    p.backdate_deleted_from_source(10);

    let out =
        p.h.run(&["prune", "nightly", "--older-than-days", "1", "--confirm"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(stdout(&out).contains("a.txt"), "{}", stdout(&out));
    assert!(!p.mirror("a.txt").exists(), "destination copy remains");
    assert!(!p.is_listed("a.txt"), "the row must be dropped too");
}

#[test]
fn prune_days_setting_is_honoured_without_a_flag() {
    let p = Paired::new("via-setting");
    p.seed_gone("a.txt", b"alpha");
    p.backdate_deleted_from_source(10);

    let set = p.h.run(&["settings", "set", "--global", "prune_days", "1"]);
    assert_eq!(code(&set), 0, "{}", stderr(&set));

    let out = p.h.run(&["prune", "nightly", "--confirm"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(!p.mirror("a.txt").exists());
}

#[test]
fn dry_run_lists_but_removes_nothing() {
    let p = Paired::new("dry-run");
    p.seed_gone("a.txt", b"alpha");
    p.backdate_deleted_from_source(10);

    let out = p.h.run(&[
        "--dry-run",
        "prune",
        "nightly",
        "--older-than-days",
        "1",
        "--confirm",
    ]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(stdout(&out).contains("Dry run"), "{}", stdout(&out));
    assert!(p.mirror("a.txt").exists(), "dry run removed the file");
}

#[test]
fn declining_the_prompt_leaves_the_file_in_place() {
    let p = Paired::new("decline");
    p.seed_gone("a.txt", b"alpha");
    p.backdate_deleted_from_source(10);

    let out =
        p.h.run_with_stdin(&["prune", "nightly", "--older-than-days", "1"], b"n\n");
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(stdout(&out).contains("Aborted"), "{}", stdout(&out));
    assert!(p.mirror("a.txt").exists());
}

#[test]
fn an_unknown_flow_is_exit_five() {
    let h = Harness::new("noflow");
    let out = h.run(&["prune", "nope", "--older-than-days", "1"]);
    assert_eq!(code(&out), 5, "{}", stderr(&out));
}
