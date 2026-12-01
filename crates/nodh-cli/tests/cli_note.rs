//! `nodh note` driven through the real binary.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use common::{Harness, code, stderr, stdout};
use std::fs;

/// One flow, backed up with a single tracked file, ready to be annotated.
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
fn a_note_set_is_shown() {
    let t = OneFile::new("note-set-show");
    let out =
        t.h.run(&["note", "set", "nightly", "a.txt", "blurry, reshoot"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    let out = t.h.run(&["note", "show", "nightly", "a.txt"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(stdout(&out).trim(), "blurry, reshoot");
}

#[test]
fn setting_a_note_twice_replaces_it() {
    let t = OneFile::new("note-replace");
    assert_eq!(
        code(&t.h.run(&["note", "set", "nightly", "a.txt", "first"])),
        0
    );
    assert_eq!(
        code(&t.h.run(&["note", "set", "nightly", "a.txt", "second"])),
        0
    );

    let out = t.h.run(&["note", "show", "nightly", "a.txt"]);
    assert_eq!(stdout(&out).trim(), "second");
}

#[test]
fn showing_an_unset_note_says_so() {
    let t = OneFile::new("note-unset-show");
    let out = t.h.run(&["note", "show", "nightly", "a.txt"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(stdout(&out).contains("No note"), "{}", stdout(&out));
}

#[test]
fn unsetting_a_note_removes_it() {
    let t = OneFile::new("note-unset");
    assert_eq!(
        code(&t.h.run(&["note", "set", "nightly", "a.txt", "temp"])),
        0
    );
    let out = t.h.run(&["note", "unset", "nightly", "a.txt"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    let out = t.h.run(&["note", "show", "nightly", "a.txt"]);
    assert!(stdout(&out).contains("No note"), "{}", stdout(&out));
}

#[test]
fn unsetting_a_note_that_was_never_set_fails() {
    let t = OneFile::new("note-unset-missing");
    let out = t.h.run(&["note", "unset", "nightly", "a.txt"]);
    assert_ne!(code(&out), 0);
}

#[test]
fn noting_an_untracked_path_fails() {
    let t = OneFile::new("note-untracked");
    let out = t.h.run(&["note", "set", "nightly", "missing.txt", "text"]);
    assert_ne!(code(&out), 0);
    assert!(stderr(&out).contains("missing.txt"), "{}", stderr(&out));
}

#[test]
fn find_note_contains_filter_narrows_to_matching_entries() {
    let t = OneFile::new("note-find");
    write(&t.h.work.subdir("src"), "b.txt", b"world");
    assert_eq!(code(&t.h.run(&["backup", "nightly"])), 0);
    assert_eq!(
        code(&t.h.run(&["note", "set", "nightly", "a.txt", "Blurry, reshoot"])),
        0
    );

    let out = t.h.run(&["find", "--note-contains", "blurry"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let listing = stdout(&out);
    assert!(listing.contains("a.txt"), "{listing}");
    assert!(!listing.contains("b.txt"), "{listing}");
}

#[test]
fn find_bare_query_matches_a_note_not_just_the_path() {
    let t = OneFile::new("note-find-bare-query");
    write(&t.h.work.subdir("src"), "b.txt", b"world");
    assert_eq!(code(&t.h.run(&["backup", "nightly"])), 0);
    assert_eq!(
        code(&t.h.run(&["note", "set", "nightly", "a.txt", "Blurry, reshoot"])),
        0
    );

    let out = t.h.run(&["find", "blurry"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let listing = stdout(&out);
    assert!(listing.contains("a.txt"), "{listing}");
    assert!(!listing.contains("b.txt"), "{listing}");
}
