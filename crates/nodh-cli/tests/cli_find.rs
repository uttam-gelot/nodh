//! `nodh find` driven through the real binary.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use common::{Harness, code, stderr, stdout};
use std::fs;
use std::path::PathBuf;

/// Two independent flows, `nightly` and `weekly`, each with its own source/dest pair.
struct TwoFlows {
    h: Harness,
    nightly_src: PathBuf,
    weekly_src: PathBuf,
}

impl TwoFlows {
    fn new(tag: &str) -> Self {
        let h = Harness::new(tag);
        let nightly_src = h.add_location("nightly_src", "nightly_src");
        let nightly_dst = h.add_location("nightly_dst", "nightly_dst");
        let out = h.add_flow("nightly_src", "nightly_dst", "nightly");
        assert_eq!(code(&out), 0, "flow add failed:\n{}", stderr(&out));

        let weekly_src = h.add_location("weekly_src", "weekly_src");
        let weekly_dst = h.add_location("weekly_dst", "weekly_dst");
        let out = h.add_flow("weekly_src", "weekly_dst", "weekly");
        assert_eq!(code(&out), 0, "flow add failed:\n{}", stderr(&out));
        let _ = (nightly_dst, weekly_dst);

        Self {
            h,
            nightly_src,
            weekly_src,
        }
    }

    fn write_nightly(&self, rel: &str, body: &[u8]) {
        let path = self.nightly_src.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, body).unwrap();
    }

    fn write_weekly(&self, rel: &str, body: &[u8]) {
        let path = self.weekly_src.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, body).unwrap();
    }

    fn backup_both(&self) {
        assert_eq!(code(&self.h.run(&["backup", "nightly"])), 0);
        assert_eq!(code(&self.h.run(&["backup", "weekly"])), 0);
    }
}

#[test]
fn find_with_no_args_returns_everything_across_both_flows() {
    let t = TwoFlows::new("find-all");
    t.write_nightly("report.txt", b"hello");
    t.write_weekly("notes.md", b"notes");
    t.backup_both();

    let out = t.h.run(&["find"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let listing = stdout(&out);
    assert!(listing.contains("report.txt"), "{listing}");
    assert!(listing.contains("notes.md"), "{listing}");
    assert!(listing.contains("nightly"), "{listing}");
    assert!(listing.contains("weekly"), "{listing}");
}

#[test]
fn find_scopes_to_one_flow_with_flag() {
    let t = TwoFlows::new("find-scope");
    t.write_nightly("report.txt", b"hello");
    t.write_weekly("notes.md", b"notes");
    t.backup_both();

    let out = t.h.run(&["find", "--flow", "weekly"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let listing = stdout(&out);
    assert!(listing.contains("notes.md"), "{listing}");
    assert!(!listing.contains("report.txt"), "{listing}");
}

#[test]
fn find_filters_by_type() {
    let t = TwoFlows::new("find-type");
    t.write_nightly("a.txt", b"a");
    t.write_nightly("adir/b.txt", b"b");
    t.backup_both();

    let out = t.h.run(&["find", "--type", "dir"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let listing = stdout(&out);
    assert!(listing.contains("adir"), "{listing}");
    assert!(!listing.contains("a.txt"), "{listing}");
}

#[test]
fn find_filters_by_size_range() {
    let t = TwoFlows::new("find-size");
    t.write_nightly("small.txt", b"hi");
    t.write_nightly("big.txt", &vec![b'x'; 10_000]);
    t.backup_both();

    let out = t.h.run(&["find", "--min-size", "1000"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let listing = stdout(&out);
    assert!(listing.contains("big.txt"), "{listing}");
    assert!(!listing.contains("small.txt"), "{listing}");
}

#[test]
fn find_sorts_by_size_descending() {
    let t = TwoFlows::new("find-sort");
    t.write_nightly("a.txt", &[b'x'; 100]);
    t.write_nightly("b.txt", &[b'x'; 300]);
    t.write_nightly("c.txt", &[b'x'; 200]);
    t.backup_both();

    let out = t.h.run(&["find", "--sort", "size", "--desc"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let listing = stdout(&out);
    let pos = |needle: &str| {
        listing
            .find(needle)
            .unwrap_or_else(|| panic!("{needle} not in {listing}"))
    };
    assert!(pos("b.txt") < pos("c.txt"));
    assert!(pos("c.txt") < pos("a.txt"));
}

#[test]
fn find_query_matches_case_insensitively() {
    let t = TwoFlows::new("find-query");
    t.write_nightly("Report.TXT", b"hello");
    t.write_nightly("other.txt", b"x");
    t.backup_both();

    let out = t.h.run(&["find", "report"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let listing = stdout(&out);
    assert!(listing.contains("Report.TXT"), "{listing}");
    assert!(!listing.contains("other.txt"), "{listing}");
}

#[test]
fn find_as_json_carries_the_flow_field() {
    let t = TwoFlows::new("find-json");
    t.write_weekly("notes.md", b"notes");
    t.backup_both();

    let out = t.h.run(&["find", "--format", "json"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let text = stdout(&out);
    let entry = text
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).expect("not valid JSON"))
        .find(|v| v["path"] == "notes.md")
        .expect("notes.md not listed");
    assert_eq!(entry["flow"], "weekly");
    assert_eq!(entry["kind"], "file");
    assert_eq!(entry["state"], "copied");
}

#[test]
fn find_with_no_matches_says_so() {
    let t = TwoFlows::new("find-empty");
    t.write_nightly("a.txt", b"a");
    t.backup_both();

    let out = t.h.run(&["find", "nonexistent-name"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(stdout(&out).contains("Nothing matched"), "{}", stdout(&out));
}

#[test]
fn find_on_an_unknown_flow_fails() {
    let t = TwoFlows::new("find-badflow");
    let out = t.h.run(&["find", "--flow", "nope"]);
    assert_ne!(code(&out), 0);
    assert!(stderr(&out).contains("nope"), "{}", stderr(&out));
}
