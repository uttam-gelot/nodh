//! `nodh backup --auto` driven through the real binary.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use common::{Harness, TempDir, code, stderr, stdout};
use nodh_os::{Current, Platform as _};
use std::fs::{self, OpenOptions};

/// Registers `src` and a destination under `volumes` named `hdd`, pairs them as
/// `nightly`, and returns the destination path.
fn paired_under(h: &Harness, volumes: &TempDir) -> std::path::PathBuf {
    let src = h.add_location("src", "src");
    fs::write(src.join("a.txt"), b"hello").unwrap();

    let dst = volumes.subdir("MyHDD");
    let out = h.run(&[
        "location",
        "add",
        &dst.display().to_string(),
        "--name",
        "hdd",
    ]);
    assert_eq!(code(&out), 0, "location add failed:\n{}", stderr(&out));
    let out = h.add_flow("src", "hdd", "nightly");
    assert_eq!(code(&out), 0, "flow add failed:\n{}", stderr(&out));
    dst
}

/// The uuid `nodh flow add` assigned to a flow, read back through `nodh flow ls`.
fn flow_uuid(h: &Harness, name: &str) -> String {
    let out = h.run(&["flow", "ls", "--format", "json"]);
    for line in stdout(&out).lines() {
        let json: serde_json::Value = serde_json::from_str(line).expect("not valid JSON");
        if json["name"] == name {
            return json["uuid"]
                .as_str()
                .expect("uuid is not a string")
                .to_owned();
        }
    }
    panic!("flow {name} not found in `nodh flow ls` output");
}

#[test]
fn nothing_mounted_says_so_and_exits_zero() {
    let h = Harness::new("auto-empty");
    let volumes = TempDir::new("auto-empty-vol");

    let out = h.run_with_volumes(volumes.path(), &["backup", "--auto"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(
        stdout(&out).contains("Nothing to back up"),
        "{}",
        stdout(&out)
    );
}

#[test]
fn auto_resolves_and_runs_a_flow_under_the_fake_volumes_dir() {
    let h = Harness::new("auto-run");
    let volumes = TempDir::new("auto-run-vol");
    let dst = paired_under(&h, &volumes);

    let out = h.run_with_volumes(volumes.path(), &["backup", "--auto"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    let copied = dst.join("data").join("nightly").join("a.txt");
    assert!(
        copied.exists(),
        "{copied:?} not written; stdout:\n{}",
        stdout(&out)
    );
    assert_eq!(fs::read(copied).unwrap(), b"hello");

    // Same sugar-over-the-existing-path proof as a named run: unchanged on a rerun.
    let out = h.run_with_volumes(volumes.path(), &["backup", "--auto"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(stdout(&out).contains("unchanged"), "{}", stdout(&out));
}

#[test]
fn backup_nightly_and_auto_together_is_a_clap_usage_error() {
    let h = Harness::new("auto-conflict");
    let out = h.run(&["backup", "nightly", "--auto"]);
    assert_ne!(code(&out), 0);
    assert!(
        stderr(&out).contains("cannot be used with"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn bare_backup_with_neither_flow_nor_auto_is_a_validation_error() {
    let h = Harness::new("auto-neither");
    let out = h.run(&["backup"]);
    assert_eq!(code(&out), 2, "{}", stderr(&out));
    assert!(stderr(&out).contains("--auto"), "{}", stderr(&out));
}

#[test]
fn a_busy_flow_is_skipped_without_failing_the_batch() {
    let h = Harness::new("auto-busy");
    let volumes = TempDir::new("auto-busy-vol");
    let dst = paired_under(&h, &volumes);

    let uuid = flow_uuid(&h, "nightly");
    let locks_dir = nodh_index::location_file::locks_path(&dst);
    fs::create_dir_all(&locks_dir).unwrap();
    let lock_path = locks_dir.join(format!("{uuid}.lock"));
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .unwrap();
    assert!(
        Current::try_lock_exclusive(&file, &lock_path).unwrap(),
        "test could not take its own lock"
    );

    let out = h.run_with_volumes(volumes.path(), &["backup", "--auto"]);
    assert_eq!(
        code(&out),
        0,
        "a busy flow must not fail the batch:\n{}",
        stderr(&out)
    );

    let copied = dst.join("data").join("nightly").join("a.txt");
    assert!(!copied.exists(), "the busy flow must not have run");

    drop(file);
}

#[test]
fn an_orphaned_marker_is_not_run() {
    let h = Harness::new("auto-orphan");
    let volumes = TempDir::new("auto-orphan-vol");
    let dst = paired_under(&h, &volumes);

    // Same technique as `cli_devices.rs`'s orphan case: edit a real marker's
    // `location_uuid` to one the catalog does not recognise.
    let manifest_path = dst.join(".nodh").join("location.json");
    let mut manifest: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
    manifest["location_uuid"] = serde_json::Value::String("nobody-knows".to_owned());
    fs::write(&manifest_path, serde_json::to_string(&manifest).unwrap()).unwrap();

    let out = h.run_with_volumes(volumes.path(), &["backup", "--auto"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(
        stdout(&out).contains("Nothing to back up"),
        "{}",
        stdout(&out)
    );

    let copied = dst.join("data").join("nightly").join("a.txt");
    assert!(
        !copied.exists(),
        "an orphaned marker must not resolve to a target"
    );
}
