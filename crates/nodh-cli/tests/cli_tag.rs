//! `nodh tag` driven through the real binary.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use common::{Harness, code, stderr, stdout};
use std::fs;

/// One flow, backed up with a single tracked file, ready to be tagged.
struct OneFile {
    h: Harness,
}

impl OneFile {
    fn new(tag: &str) -> Self {
        let h = Harness::new(tag);
        let src = h.add_location("src", "src");
        h.add_location("dst", "dst");
        let out = h.add_flow("src", "dst", "nightly");
        assert_eq!(code(&out), 0, "flow add failed:\n{}", stderr(&out));

        write(&src, "a.txt", b"hello");
        let out = h.run(&["backup", "nightly"]);
        assert_eq!(code(&out), 0, "backup failed:\n{}", stderr(&out));

        Self { h }
    }
}

fn write(dir: &std::path::Path, rel: &str, body: &[u8]) {
    let path = dir.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(&path, body).unwrap();
}

#[test]
fn a_tag_added_is_listed() {
    let t = OneFile::new("tag-add-ls");
    let out = t.h.run(&["tag", "add", "nightly", "a.txt", "favorite"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    let out = t.h.run(&["tag", "ls", "nightly", "a.txt"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(stdout(&out).trim(), "favorite");
}

#[test]
fn adding_the_same_tag_twice_is_not_an_error() {
    let t = OneFile::new("tag-dup");
    assert_eq!(
        code(&t.h.run(&["tag", "add", "nightly", "a.txt", "favorite"])),
        0
    );
    let out = t.h.run(&["tag", "add", "nightly", "a.txt", "favorite"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    let out = t.h.run(&["tag", "ls", "nightly", "a.txt"]);
    assert_eq!(stdout(&out).lines().count(), 1);
}

#[test]
fn removing_a_tag_takes_it_off_the_list() {
    let t = OneFile::new("tag-rm");
    assert_eq!(
        code(&t.h.run(&["tag", "add", "nightly", "a.txt", "favorite"])),
        0
    );
    let out = t.h.run(&["tag", "rm", "nightly", "a.txt", "favorite"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    let out = t.h.run(&["tag", "ls", "nightly", "a.txt"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(stdout(&out).contains("No tags"), "{}", stdout(&out));
}

#[test]
fn removing_a_tag_the_entry_never_had_fails() {
    let t = OneFile::new("tag-rm-missing");
    let out = t.h.run(&["tag", "rm", "nightly", "a.txt", "nope"]);
    assert_ne!(code(&out), 0);
    assert!(stderr(&out).contains("nope"), "{}", stderr(&out));
}

#[test]
fn tagging_an_untracked_path_fails() {
    let t = OneFile::new("tag-untracked");
    let out =
        t.h.run(&["tag", "add", "nightly", "missing.txt", "favorite"]);
    assert_ne!(code(&out), 0);
    assert!(stderr(&out).contains("missing.txt"), "{}", stderr(&out));
}

#[test]
fn nodh_ls_shows_a_tags_column() {
    let t = OneFile::new("tag-ls-column");
    assert_eq!(
        code(&t.h.run(&["tag", "add", "nightly", "a.txt", "favorite"])),
        0
    );

    let out = t.h.run(&["ls", "nightly"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let listing = stdout(&out);
    assert!(listing.contains("TAGS"), "{listing}");
    assert!(listing.contains("favorite"), "{listing}");
}

#[test]
fn find_tag_filter_narrows_to_matching_entries() {
    let t = OneFile::new("tag-find");
    write(&t.h.work.subdir("src"), "b.txt", b"world");
    assert_eq!(code(&t.h.run(&["backup", "nightly"])), 0);
    assert_eq!(
        code(&t.h.run(&["tag", "add", "nightly", "a.txt", "favorite"])),
        0
    );

    let out = t.h.run(&["find", "--tag", "favorite"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let listing = stdout(&out);
    assert!(listing.contains("a.txt"), "{listing}");
    assert!(!listing.contains("b.txt"), "{listing}");
}

#[test]
fn find_bare_query_matches_a_tag_not_just_the_path() {
    let t = OneFile::new("tag-find-bare-query");
    write(&t.h.work.subdir("src"), "b.txt", b"world");
    assert_eq!(code(&t.h.run(&["backup", "nightly"])), 0);
    assert_eq!(
        code(&t.h.run(&["tag", "add", "nightly", "a.txt", "favorite"])),
        0
    );

    let out = t.h.run(&["find", "favorite"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let listing = stdout(&out);
    assert!(listing.contains("a.txt"), "{listing}");
    assert!(!listing.contains("b.txt"), "{listing}");
}
