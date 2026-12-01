//! `nodh reindex` driven through the real binary.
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

    fn backup(&self) -> std::process::Output {
        let out = self.h.run(&["backup", "nightly"]);
        assert_eq!(code(&out), 0, "backup failed:\n{}", stderr(&out));
        out
    }
}

#[test]
fn no_yes_flag_prompts_for_confirmation() {
    let p = Paired::new("prompt");
    p.write("a.txt", b"alpha");
    p.backup();

    let out = p.h.run_with_stdin(&["reindex", "nightly"], b"n\n");
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(stdout(&out).contains("Proceed?"), "{}", stdout(&out));
    assert!(stdout(&out).contains("Aborted"), "{}", stdout(&out));
}

#[test]
fn yes_flag_skips_the_prompt() {
    let p = Paired::new("yes-flag");
    p.write("a.txt", b"alpha");
    p.backup();

    let out = p.h.run(&["reindex", "nightly", "--yes"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(!stdout(&out).contains("Proceed?"), "{}", stdout(&out));
}

#[test]
fn a_reindexed_flow_then_backed_up_again_copies_nothing() {
    let p = Paired::new("zero-byte");
    p.write("a.txt", b"alpha");
    p.write("sub/b.txt", b"bravo");
    p.backup();

    let out = p.h.run(&["reindex", "nightly", "--yes"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    let out = p.h.run(&["backup", "nightly"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(
        stdout(&out).contains("0 files (0 B)"),
        "reindexed catalog caused a re-copy: {}",
        stdout(&out)
    );
    assert!(stdout(&out).contains("3 unchanged"), "{}", stdout(&out));
}

#[test]
fn reindex_of_an_unregistered_flow_is_exit_five() {
    let h = Harness::new("noflow");
    let out = h.run(&["reindex", "nope", "--yes"]);
    assert_eq!(code(&out), 5, "{}", stderr(&out));
}

#[test]
fn source_unreachable_without_the_flag_is_a_partial_run() {
    let p = Paired::new("unreachable");
    p.write("a.txt", b"alpha");
    p.backup(); // writes destination snapshot covering a.txt

    // A file dropped straight onto the destination, bypassing nodh — the snapshot doesn't
    // know about it, so reindex must reconstruct it from scratch.
    let mirror_dir = p.dst.join("data").join("nightly");
    fs::write(mirror_dir.join("stray.txt"), b"stray").unwrap();

    // The source location is gone, so the stray row can't be re-stat'd against it.
    fs::remove_dir_all(&p.src).unwrap();

    let out = p.h.run(&["reindex", "nightly", "--yes"]);
    assert_eq!(code(&out), 6, "{}", stderr(&out));
}
