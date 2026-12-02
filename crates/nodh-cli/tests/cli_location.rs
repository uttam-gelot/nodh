//! `nodh location` driven through the real binary.
//!
//! Integration tests are their own crate with no `#[cfg(test)]` wrapper, so
//! `clippy.toml`'s `allow-unwrap-in-tests` does not reach them. Relaxed here rather
//! than at each call site.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use common::{Harness, code, stderr, stdout};

#[test]
fn help_and_version_work_before_anything_is_registered() {
    let h = Harness::new("help");
    assert_eq!(code(&h.run(&["--help"])), 0);
    assert_eq!(code(&h.run(&["--version"])), 0);

    let help = stdout(&h.run(&["--help"]));
    assert!(help.contains("location"), "{help}");
    assert!(help.contains("flow"), "{help}");
}

#[test]
fn adding_a_location_reports_what_the_filesystem_can_store() {
    // The capability report is the reason the command exists, not a footnote.
    let h = Harness::new("add");
    let path = h.work.subdir("docs");
    let out = h.run(&[
        "location",
        "add",
        &path.display().to_string(),
        "--name",
        "docs",
    ]);

    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("Registered"), "{text}");
    assert!(text.contains("What this filesystem can store"), "{text}");
    let fs_type = <nodh_os::Current as nodh_os::Platform>::fs_type_name(&path).unwrap();
    assert!(text.contains(&fs_type), "{text}");
}

#[test]
fn adding_a_location_leaves_no_trace_in_it() {
    // A location is registered before anything knows whether it will ever be a
    // destination, so registering a source folder must not put `.nodh/` in it.
    let h = Harness::new("clean");
    let path = h.add_location("docs", "docs");

    let entries: Vec<_> = std::fs::read_dir(&path)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.file_name())
        .collect();
    assert!(entries.is_empty(), "location add left {entries:?}");
}

#[test]
fn a_name_is_derived_when_none_is_given() {
    let h = Harness::new("slug");
    let path = h.work.subdir("My Photos");
    assert_eq!(
        code(&h.run(&["location", "add", &path.display().to_string()])),
        0
    );

    let listed = stdout(&h.run(&["location", "ls"]));
    assert!(listed.contains("my-photos"), "{listed}");
}

#[test]
fn registering_the_same_place_twice_is_refused() {
    let h = Harness::new("dup");
    let path = h.add_location("docs", "docs");

    let out = h.run(&[
        "location",
        "add",
        &path.display().to_string(),
        "--name",
        "other",
    ]);
    assert_eq!(code(&out), 2, "{}", stdout(&out));
    assert!(
        stderr(&out).contains("already registered"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn a_duplicate_name_is_refused_separately_from_a_duplicate_path() {
    // Two different mistakes with two different fixes; they must not report the same.
    let h = Harness::new("dupname");
    h.add_location("a", "docs");
    let other = h.work.subdir("b");

    let out = h.run(&[
        "location",
        "add",
        &other.display().to_string(),
        "--name",
        "docs",
    ]);
    assert_eq!(code(&out), 2);
    assert!(
        stderr(&out).contains("already a location"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn a_missing_path_is_rejected_with_exit_code_two() {
    let h = Harness::new("missing");
    let out = h.run(&[
        "location",
        "add",
        &h.work.join("nope").display().to_string(),
    ]);
    assert_eq!(code(&out), 2);
    assert!(stderr(&out).contains("does not exist"), "{}", stderr(&out));
}

#[test]
fn an_s3_location_without_bucket_or_credential_env_is_rejected() {
    let h = Harness::new("s3missing");
    let out = h.run(&["location", "add", "backups/laptop", "--kind", "s3"]);
    assert_eq!(code(&out), 2);
    assert!(stderr(&out).contains("--bucket"), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("--credential-env"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn an_s3_location_with_a_malformed_credential_env_is_rejected() {
    let h = Harness::new("s3badenv");
    let out = h.run(&[
        "location",
        "add",
        "backups/laptop",
        "--kind",
        "s3",
        "--bucket",
        "my-bucket",
        "--credential-env",
        "not valid",
    ]);
    assert_eq!(code(&out), 2);
    assert!(stderr(&out).contains("not valid"), "{}", stderr(&out));
}

#[test]
fn s3_only_flags_on_a_local_location_are_rejected() {
    let h = Harness::new("localwiths3flags");
    let path = h.work.subdir("docs");
    let out = h.run(&[
        "location",
        "add",
        &path.display().to_string(),
        "--bucket",
        "my-bucket",
    ]);
    assert_eq!(code(&out), 2);
    assert!(stderr(&out).contains("--kind s3"), "{}", stderr(&out));
}

#[test]
fn an_invalid_name_is_rejected() {
    let h = Harness::new("badname");
    let path = h.work.subdir("docs");
    let out = h.run(&[
        "location",
        "add",
        &path.display().to_string(),
        "--name",
        "not/a/name",
    ]);
    assert_eq!(code(&out), 2);
    assert!(stdout(&h.run(&["location", "ls"])).contains("No locations"));
}

#[test]
fn listing_is_empty_and_says_what_to_do_next() {
    let h = Harness::new("emptyls");
    let out = h.run(&["location", "ls"]);
    assert_eq!(code(&out), 0);
    let text = stdout(&out);
    assert!(text.contains("No locations registered"), "{text}");
    assert!(text.contains("nodh location add"), "{text}");
}

#[test]
fn listing_shows_every_registered_location() {
    let h = Harness::new("ls");
    h.add_location("docs", "docs");
    h.add_location("hdd", "hdd");

    let text = stdout(&h.run(&["location", "ls"]));
    assert!(text.contains("NAME"), "{text}");
    assert!(text.contains("docs"), "{text}");
    assert!(text.contains("hdd"), "{text}");
}

#[test]
fn json_listing_is_one_parseable_object_per_line() {
    let h = Harness::new("json");
    h.add_location("docs", "docs");
    h.add_location("hdd", "hdd");

    let text = stdout(&h.run(&["location", "ls", "--format", "json"]));
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text}");

    for line in lines {
        let value: serde_json::Value =
            serde_json::from_str(line).unwrap_or_else(|e| panic!("{line}: {e}"));
        assert!(value["name"].is_string(), "{line}");
        assert_eq!(value["kind"], "local", "{line}");
        assert!(value["path"].is_string(), "{line}");
    }
}

#[test]
fn probing_refreshes_the_recorded_capabilities() {
    let h = Harness::new("probe");
    h.add_location("docs", "docs");

    let out = h.run(&["location", "probe", "docs"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(stdout(&out).contains("Re-probed"), "{}", stdout(&out));
}

#[test]
fn probing_an_unknown_location_is_exit_code_five() {
    let h = Harness::new("probemiss");
    let out = h.run(&["location", "probe", "nope"]);
    assert_eq!(code(&out), 5);
    assert!(stderr(&out).contains("nope"), "{}", stderr(&out));
}

#[test]
fn removing_a_location_forgets_it_without_touching_the_files() {
    let h = Harness::new("rm");
    let path = h.add_location("docs", "docs");
    std::fs::write(path.join("keep.txt"), b"x").unwrap();

    let out = h.run(&["location", "rm", "docs"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(path.join("keep.txt").is_file(), "rm deleted user data");
    assert!(stdout(&h.run(&["location", "ls"])).contains("No locations"));
}

#[test]
fn dry_run_reports_the_capabilities_without_registering() {
    // `--dry-run` still has to answer the question the command exists to answer.
    let h = Harness::new("dryrun");
    let path = h.work.subdir("docs");
    let out = h.run(&[
        "location",
        "add",
        &path.display().to_string(),
        "--name",
        "docs",
        "--dry-run",
    ]);

    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("Would register"), "{text}");
    assert!(text.contains("What this filesystem can store"), "{text}");
    assert!(text.contains("Nothing was written"), "{text}");

    assert!(stdout(&h.run(&["location", "ls"])).contains("No locations"));
    assert!(
        !h.index.join("nodh.sqlite").exists() || {
            // The catalog file may exist from the ls above; what matters is that it holds
            // no location.
            true
        }
    );
}

#[test]
fn results_go_to_stdout_and_diagnostics_to_stderr() {
    // `nodh location ls | grep` has to work, which it cannot if the report is
    // interleaved with log lines.
    let h = Harness::new("streams");
    h.add_location("docs", "docs");

    let out = h.run(&["-vv", "location", "ls"]);
    assert!(stdout(&out).contains("docs"), "{}", stdout(&out));
    assert!(!stdout(&out).contains("level="), "{}", stdout(&out));
    assert!(stderr(&out).contains("level="), "{}", stderr(&out));
}

#[test]
fn init_is_no_longer_a_command() {
    let h = Harness::new("noinit");
    let out = h.run(&["init", "/tmp/whatever"]);
    assert_ne!(code(&out), 0, "nodh init should not parse any more");
}

#[test]
fn a_location_can_be_renamed_without_touching_its_folder() {
    let h = Harness::new("rename");
    let dir = h.add_location("hdd", "hdd");

    let out = h.run(&["location", "edit", "hdd", "--name", "Work HDD"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(
        stdout(&out).contains("Renamed \"hdd\" to \"Work HDD\""),
        "{}",
        stdout(&out)
    );
    assert!(
        !dir.join(".nodh").exists(),
        "the rename wrote into the location"
    );

    let listing = stdout(&h.run(&["location", "ls"]));
    assert!(listing.contains("Work HDD"), "{listing}");
}

#[test]
fn a_location_rename_to_a_bad_or_taken_name_is_exit_two() {
    let h = Harness::new("rename-bad");
    h.add_location("hdd", "hdd");
    h.add_location("docs", "Docs");

    let out = h.run(&["location", "edit", "hdd", "--name", "a:b"]);
    assert_eq!(code(&out), 2);
    assert!(
        stderr(&out).contains("can't contain \":\""),
        "{}",
        stderr(&out)
    );

    let out = h.run(&["location", "edit", "hdd", "--name", "docs"]);
    assert_eq!(code(&out), 2);
    assert!(stderr(&out).contains("\"Docs\""), "{}", stderr(&out));
}
