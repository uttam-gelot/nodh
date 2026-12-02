//! `nodh devices` driven through the real binary.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use common::{Harness, TempDir, code, stderr, stdout};
use std::fs;

#[test]
fn devices_with_nothing_mounted_says_so() {
    let h = Harness::new("devices-empty");
    let volumes = TempDir::new("devices-empty-vol");

    let out = h.run_with_volumes(volumes.path(), &["devices"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(
        stdout(&out).contains("No volumes mounted"),
        "{}",
        stdout(&out)
    );
}

#[test]
fn devices_lists_an_unmarked_directory_as_unmarked() {
    let h = Harness::new("devices-unmarked");
    let volumes = TempDir::new("devices-unmarked-vol");
    volumes.subdir("PlainUSBStick");

    let out = h.run_with_volumes(volumes.path(), &["devices"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("PlainUSBStick"), "{text}");
    assert!(text.contains("unmarked"), "{text}");
}

#[test]
fn devices_shows_a_registered_location_by_name() {
    let h = Harness::new("devices-registered");
    let volumes = TempDir::new("devices-registered-vol");

    // The destination has to sit under the fake volumes root for the scan to find it.
    h.add_location("src", "src");
    let dst = volumes.subdir("MyHDD");
    let out = h.run(&[
        "location",
        "add",
        &dst.display().to_string(),
        "--name",
        "hdd",
    ]);
    assert_eq!(code(&out), 0, "location add failed:\n{}", stderr(&out));

    // `.nodh/location.json` is written when a location is first named as a flow's
    // destination — no backup run needed for `nodh devices` to see it.
    let out = h.add_flow("src", "hdd", "nightly");
    assert_eq!(code(&out), 0, "flow add failed:\n{}", stderr(&out));

    let out = h.run_with_volumes(volumes.path(), &["devices", "--format", "json"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let text = stdout(&out);
    let line = text.lines().next().expect("no output line");
    let json: serde_json::Value = serde_json::from_str(line).expect("not valid JSON");

    assert_eq!(json["state"], "registered");
    assert_eq!(json["location_name"], "hdd");
    assert_eq!(json["generation"], 0);
}

#[test]
fn devices_shows_an_orphaned_marker() {
    let h = Harness::new("devices-orphan");
    let volumes = TempDir::new("devices-orphan-vol");

    // Build a real marker the normal way, then edit its `location_uuid` to one the
    // catalog does not recognise — the state a drive backed up by a since-forgotten
    // (or since-reindexed) catalog would actually be in.
    h.add_location("src", "src");
    let stray = volumes.subdir("Stray");
    let out = h.run(&[
        "location",
        "add",
        &stray.display().to_string(),
        "--name",
        "stray",
    ]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let out = h.add_flow("src", "stray", "nightly");
    assert_eq!(code(&out), 0, "flow add failed:\n{}", stderr(&out));

    let manifest_path = stray.join(".nodh").join("location.json");
    let mut manifest: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
    manifest["location_uuid"] = serde_json::Value::String("nobody-knows".to_owned());
    fs::write(&manifest_path, serde_json::to_string(&manifest).unwrap()).unwrap();

    let out = h.run_with_volumes(volumes.path(), &["devices"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("Stray"), "{text}");
    assert!(text.contains("orphaned"), "{text}");
}

#[test]
fn devices_json_output_is_one_object_per_line() {
    let h = Harness::new("devices-json");
    let volumes = TempDir::new("devices-json-vol");
    volumes.subdir("One");
    volumes.subdir("Two");

    let out = h.run_with_volumes(volumes.path(), &["devices", "--format", "json"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let text = stdout(&out);
    let mut lines = 0;
    for line in text.lines() {
        serde_json::from_str::<serde_json::Value>(line).expect("not valid JSON");
        lines += 1;
    }
    assert_eq!(lines, 2, "{text}");
}

#[test]
#[cfg(target_os = "macos")]
fn devices_volume_id_status_reflects_the_platform_probe() {
    // A temp directory resolves to a real mount point (`mount_point` walks up to it —
    // see `mount_point` in the macOS adapter of `nodh-os`), so `diskutil` can answer for it, and
    // `nodh location add`'s probe and `nodh devices`' later probe agree: both are asking
    // about the same real, currently-mounted volume. `match` is therefore the correct,
    // deterministic answer here — not `unknown`, which is a fixture directory
    // definitely could not answer that would never happen in this integration harness.
    // `unknown` and `mismatch` are covered instead at the `nodh-engine` unit-test level
    // against hand-built `DeviceReport`s, where the two sides can be controlled directly.
    let h = Harness::new("devices-volid");
    let volumes = TempDir::new("devices-volid-vol");
    h.add_location("src", "src");
    let dst = volumes.subdir("MyHDD");
    let out = h.run(&[
        "location",
        "add",
        &dst.display().to_string(),
        "--name",
        "hdd",
    ]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let out = h.add_flow("src", "hdd", "nightly");
    assert_eq!(code(&out), 0, "flow add failed:\n{}", stderr(&out));

    let out = h.run_with_volumes(volumes.path(), &["devices", "--format", "json"]);
    let text = stdout(&out);
    let line = text.lines().next().expect("no output line");
    let json: serde_json::Value = serde_json::from_str(line).unwrap();
    assert_eq!(json["volume_id_status"], "match");
}
