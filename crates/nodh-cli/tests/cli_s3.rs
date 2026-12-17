//! Flows to and from an S3 bucket, driven through the real binary against an in-memory
//! server that speaks the S3 protocol (`common/fake_s3.rs`).
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use common::fake_s3::{BUCKET, FakeS3};
use common::{Harness, code, stderr, stdout};
use nodh_os::Platform as _;
use std::fs;
use std::path::PathBuf;
use std::process::Output;

const CREDENTIALS: &[(&str, &str)] = &[
    ("NODH_IT_ACCESS_KEY_ID", "test-key"),
    ("NODH_IT_SECRET_ACCESS_KEY", "test-secret"),
];

struct Fixture {
    h: Harness,
    s3: FakeS3,
    local: PathBuf,
}

impl Fixture {
    /// A `disk` folder and a `cloud` bucket, registered and not yet paired.
    fn new(tag: &str) -> Self {
        let h = Harness::new(tag);
        let s3 = FakeS3::start();
        let local = h.add_location("disk", "disk");
        let fixture = Self { h, s3, local };
        fixture.ok(&[
            "location",
            "add",
            BUCKET,
            "--name",
            "cloud",
            "--kind",
            "s3",
            "--bucket",
            BUCKET,
            "--endpoint",
            fixture.s3.endpoint(),
            "--region",
            "us-east-1",
            "--path-style",
            "--credential-env",
            "NODH_IT",
        ]);
        fixture
    }

    /// The same, with a flow `up` from the folder to the bucket folder `laptop/photos`.
    fn uploading(tag: &str) -> Self {
        let fixture = Self::new(tag);
        fixture.ok(&[
            "flow",
            "add",
            "--from",
            "disk",
            "--to",
            "cloud",
            "--name",
            "up",
            "--prefix",
            "laptop/photos",
        ]);
        fixture
    }

    fn run(&self, args: &[&str]) -> Output {
        self.h.run_with_env(CREDENTIALS, args)
    }

    fn ok(&self, args: &[&str]) -> Output {
        let out = self.run(args);
        assert_eq!(
            code(&out),
            0,
            "{args:?}\n{}\n{}",
            stdout(&out),
            stderr(&out)
        );
        out
    }

    fn write(&self, rel: &str, body: &[u8]) {
        let path = self.local.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    }

    /// Keys in the bucket, without the metadata sidecars and the run lock.
    fn files(&self) -> Vec<String> {
        self.s3
            .keys()
            .into_iter()
            .filter(|key| !key.ends_with(".nodhmeta") && !key.contains(".nodh/"))
            .collect()
    }

    /// How many index rows of `flow` are in `state`.
    fn rows_in(&self, flow: &str, state: &str) -> usize {
        let out = self.ok(&["ls", flow, "--format", "json"]);
        stdout(&out)
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .filter(|row| row["kind"] == "file" && row["state"] == state)
            .count()
    }
}

#[test]
fn a_backup_puts_the_files_under_the_prefix_in_the_bucket() {
    let fx = Fixture::uploading("s3up");
    fx.write("a.txt", b"alpha");
    fx.write("trip/day 1/b+c.txt", b"bravo");
    fx.write("empty.txt", b"");

    fx.ok(&["backup", "up"]);

    assert_eq!(
        fx.files(),
        [
            "laptop/photos/a.txt",
            "laptop/photos/empty.txt",
            "laptop/photos/trip/day 1/b+c.txt"
        ]
    );
    assert_eq!(
        fx.s3.object("laptop/photos/trip/day 1/b+c.txt").unwrap(),
        b"bravo"
    );
    assert!(
        !fx.s3.keys().iter().any(|key| key.contains(".nodh/")),
        "a lock was left behind: {:?}",
        fx.s3.keys()
    );
}

#[test]
fn a_second_backup_sends_only_what_changed() {
    let fx = Fixture::uploading("s3incr");
    fx.write("a.txt", b"alpha");
    fx.write("dir/b.txt", b"bravo");
    fx.ok(&["backup", "up"]);
    let before = fx.s3.requests().len();

    fx.write("a.txt", b"alpha, edited");
    fx.ok(&["backup", "up"]);

    let puts: Vec<String> = fx.s3.requests()[before..]
        .iter()
        .filter(|request| request.starts_with("PUT") && request.contains(".txt"))
        .cloned()
        .collect();
    assert_eq!(puts.len(), 1, "{puts:?}");
    assert_eq!(
        fx.s3.object("laptop/photos/a.txt").unwrap(),
        b"alpha, edited"
    );
}

#[test]
fn a_file_larger_than_one_part_arrives_whole() {
    let fx = Fixture::uploading("s3big");
    let body: Vec<u8> = (0..20_000_000_u32).map(|n| (n % 251) as u8).collect();
    fx.write("big.bin", &body);

    fx.ok(&["backup", "up"]);

    assert!(fx.s3.object("laptop/photos/big.bin").unwrap() == body);
    assert_eq!(fx.s3.open_uploads(), 0);
    fx.ok(&["verify", "up"]);
}

#[test]
fn a_backup_does_not_write_into_a_local_folder_named_like_the_bucket() {
    let fx = Fixture::uploading("s3local");
    fx.write("a.txt", b"alpha");
    let cwd = fx.h.work.subdir("cwd");
    let decoy = fx.h.work.subdir(&format!("cwd/{BUCKET}"));

    let out = std::process::Command::new(env!("CARGO_BIN_EXE_nodh"))
        .env("NODH_INDEX_DIR", fx.h.index.path())
        .envs(CREDENTIALS.iter().copied())
        .current_dir(cwd)
        .args(["backup", "up"])
        .output()
        .unwrap();

    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(fs::read_dir(decoy).unwrap().count(), 0);
}

#[test]
fn a_bucket_that_stops_answering_ends_the_run_without_blaming_a_drive() {
    let fx = Fixture::uploading("s3gone");
    for n in 0..60 {
        fx.write(&format!("{n:02}.txt"), b"body");
    }
    fx.s3.revoke_after_files(5);

    let out = fx.run(&["backup", "up"]);

    assert_eq!(code(&out), 4, "{}\n{}", stdout(&out), stderr(&out));
    let said = format!("{}{}", stdout(&out), stderr(&out));
    assert!(said.contains("stopped answering"), "{said}");
    assert!(
        !said.contains("plug") && !said.contains("drive may"),
        "{said}"
    );

    fx.s3.refuse_all(false);
    fx.ok(&["backup", "up"]);
    assert_eq!(fx.files().len(), 60);
}

#[test]
fn verify_reports_a_missing_object_and_checks_the_rest() {
    let fx = Fixture::uploading("s3verify");
    fx.write("a.txt", b"alpha");
    fx.write("b.txt", b"bravo");
    fx.write("c.txt", b"charlie");
    fx.ok(&["backup", "up"]);
    fx.s3.delete("laptop/photos/a.txt");
    fx.s3.put("laptop/photos/b.txt", b"BRAVO");

    let out = fx.run(&["verify", "up"]);

    assert_eq!(code(&out), 6, "{}", stderr(&out));
    assert_eq!(fx.rows_in("up", "verified"), 1);
    assert_eq!(fx.rows_in("up", "failed"), 2);
}

#[test]
fn reindex_rebuilds_the_rows_of_a_bucket() {
    let fx = Fixture::uploading("s3reindex");
    for rel in ["a.txt", "dir/b.txt", "dir/c.txt", "dir/deep/d.txt", "e.txt"] {
        fx.write(rel, rel.as_bytes());
    }
    fx.ok(&["backup", "up"]);

    fx.ok(&["reindex", "up", "--yes"]);

    assert_eq!(fx.rows_in("up", "verified"), 5);
    let before = fx.s3.requests().len();
    fx.ok(&["backup", "up"]);
    assert!(
        !fx.s3.requests()[before..]
            .iter()
            .any(|request| request.starts_with("PUT") && request.contains(".txt")),
        "files were sent again after a reindex"
    );
}

#[test]
fn reindex_keeps_the_rows_when_the_bucket_cannot_be_listed_to_the_end() {
    let fx = Fixture::uploading("s3reindexcut");
    for n in 0..8 {
        fx.write(&format!("{n}.txt"), b"body");
    }
    fx.ok(&["backup", "up"]);

    for pages in [0, 1] {
        fx.s3.limit_listing(Some(pages));
        let out = fx.run(&["reindex", "up", "--yes"]);
        assert_eq!(code(&out), 4, "{}", stderr(&out));
        fx.s3.limit_listing(None);
        assert_eq!(fx.rows_in("up", "copied"), 8);
    }
}

#[test]
fn a_restore_from_a_bucket_brings_the_files_back() {
    let fx = Fixture::uploading("s3restore");
    fx.write("a.txt", b"alpha");
    fx.write("dir/b.txt", b"bravo");
    fx.ok(&["backup", "up"]);
    let to = fx.h.work.join("restored");

    fx.ok(&["restore", "up", "--to", &to.display().to_string()]);

    assert_eq!(fs::read(to.join("a.txt")).unwrap(), b"alpha");
    assert_eq!(fs::read(to.join("dir/b.txt")).unwrap(), b"bravo");
}

/// A flow `down` from the bucket to the folder, with `count` objects in the bucket.
fn downloading(tag: &str, count: usize) -> Fixture {
    let fx = Fixture::new(tag);
    for n in 0..count {
        fx.s3.put(&format!("dir/{n}.txt"), b"body");
    }
    fx.ok(&[
        "flow", "add", "--from", "cloud", "--to", "disk", "--name", "down",
    ]);
    fx
}

#[test]
fn a_bucket_can_be_backed_up_to_a_folder() {
    let fx = downloading("s3down", 5);

    fx.ok(&["backup", "down"]);

    assert_eq!(
        fs::read(fx.local.join("data/down/dir/4.txt")).unwrap(),
        b"body"
    );
    fx.s3.delete("dir/4.txt");
    let planned = fx.ok(&["backup", "down", "--dry-run", "--json"]);
    assert!(
        stdout(&planned).contains("\"deleted\":1"),
        "{}",
        stdout(&planned)
    );
    fx.ok(&["backup", "down"]);
    assert_eq!(fx.rows_in("down", "copied"), 4);
}

#[test]
fn a_download_that_is_cut_off_is_asked_for_again() {
    let fx = downloading("s3half", 1);

    fx.s3.cut_downloads(1);
    fx.ok(&["backup", "down"]);

    assert_eq!(
        fs::read(fx.local.join("data/down/dir/0.txt")).unwrap(),
        b"body"
    );
}

#[test]
fn a_download_that_is_always_cut_off_is_a_failure_and_not_a_short_file() {
    let fx = downloading("s3halves", 1);

    fx.s3.cut_downloads(usize::MAX);
    let out = fx.run(&["backup", "down"]);

    assert_ne!(code(&out), 0, "{}", stdout(&out));
    assert!(!fx.local.join("data/down/dir/0.txt").exists());
}

#[test]
fn a_bucket_listing_that_stops_early_marks_nothing_deleted() {
    let fx = downloading("s3cut", 8);
    fx.ok(&["backup", "down"]);

    // One page for the check before the run, one for the walk, then an error.
    fx.s3.limit_listing(Some(2));
    let out = fx.run(&["backup", "down"]);
    fx.s3.limit_listing(None);

    assert_eq!(code(&out), 6, "{}\n{}", stdout(&out), stderr(&out));
    assert_eq!(fx.rows_in("down", "copied"), 8);
}

#[test]
fn delete_source_refuses_a_bucket_before_the_backup_starts() {
    let fx = downloading("s3delsrc", 2);

    let out = fx.run(&[
        "backup",
        "down",
        "--delete-source",
        "permanent",
        "--older-than-days",
        "1",
        "--yes",
    ]);

    assert_eq!(code(&out), 2, "{}", stderr(&out));
    assert!(stderr(&out).contains("S3 bucket"), "{}", stderr(&out));
    assert!(!fx.local.join("data/down/dir").exists());
    assert_eq!(fx.s3.keys().len(), 2);
}

#[test]
fn a_bucket_cannot_be_backed_up_into_itself() {
    let fx = Fixture::new("s3self");
    fx.ok(&[
        "location",
        "add",
        "other-label",
        "--name",
        "cloud-again",
        "--kind",
        "s3",
        "--bucket",
        BUCKET,
        "--endpoint",
        fx.s3.endpoint(),
        "--path-style",
        "--credential-env",
        "NODH_IT",
    ]);

    let out = fx.run(&[
        "flow",
        "add",
        "--from",
        "cloud",
        "--to",
        "cloud-again",
        "--name",
        "loop",
    ]);

    assert_eq!(code(&out), 2, "{}", stderr(&out));
}

#[test]
fn a_run_without_the_variables_of_a_shell_reads_the_keys_from_the_file() {
    let fx = Fixture::uploading("s3keys");
    fx.write("a.txt", b"alpha");

    let out = fx.h.run_with_env(&[], &["backup", "up"]);
    assert_eq!(code(&out), 2, "{}", stderr(&out));
    assert!(
        stderr(&out).contains("nodh location keys"),
        "{}",
        stderr(&out)
    );

    let file = fx.h.index_dir().join("nodh_credentials");
    let lines: Vec<String> = CREDENTIALS
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    fs::write(&file, lines.join("\n")).unwrap();
    nodh_os::Current::set_mode(&file, 0o600).unwrap();

    let out = fx.h.run_with_env(&[], &["backup", "up"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(fx.files().len(), 1);
}
