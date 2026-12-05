//! `nodh flow` driven through the real binary.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use common::{Harness, code, native, stderr, stdout};

#[test]
fn a_flow_pairs_two_locations_and_says_where_files_will_land() {
    let h = Harness::new("add");
    h.add_location("docs", "docs");
    h.add_location("hdd", "hdd");

    let out = h.add_flow("docs", "hdd", "nightly");
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    let text = stdout(&out);
    assert!(text.contains("nightly"), "{text}");
    assert!(text.contains("writes into"), "{text}");
    assert!(text.contains("nodh backup nightly"), "{text}");
}

#[test]
fn the_destination_gets_nodh_dir_and_the_source_does_not() {
    // The lazy-write rule, end to end: `.nodh/` appears when a location is first
    // named as a destination, and never in a folder that is only ever read.
    let h = Harness::new("prepare");
    let src = h.add_location("docs", "docs");
    let dst = h.add_location("hdd", "hdd");
    assert_eq!(code(&h.add_flow("docs", "hdd", "nightly")), 0);

    assert!(dst.join(".nodh/location.json").is_file(), "no manifest");
    assert!(dst.join(".nodh/tmp").is_dir(), "no staging area");
    assert!(dst.join("data").is_dir(), "no data tree");
    assert!(!src.join(".nodh").exists(), "the source was written to");
}

#[test]
fn the_manifest_records_the_destinations_own_identity() {
    let h = Harness::new("manifest");
    h.add_location("docs", "docs");
    let dst = h.add_location("hdd", "hdd");
    assert_eq!(code(&h.add_flow("docs", "hdd", "nightly")), 0);

    let manifest = Harness::manifest(&dst);
    assert!(
        manifest["location_uuid"]
            .as_str()
            .is_some_and(|s| !s.is_empty())
    );
    assert_eq!(manifest["format_version"], 1);
    assert_eq!(manifest["generation"], 0);
    let fs_type = <nodh_os::Current as nodh_os::Platform>::fs_type_name(&dst).unwrap();
    assert_eq!(manifest["caps"]["fs_type"], fs_type.as_str());
}

#[test]
fn a_flow_name_is_derived_from_the_two_locations() {
    let h = Harness::new("derived");
    h.add_location("docs", "docs");
    h.add_location("hdd", "hdd");

    let out = h.run(&["flow", "add", "--from", "docs", "--to", "hdd"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(stdout(&out).contains("docs-to-hdd"), "{}", stdout(&out));
}

#[test]
fn one_location_can_be_the_source_of_one_flow_and_the_destination_of_another() {
    // The property the whole model exists for.
    let h = Harness::new("both");
    h.add_location("laptop", "laptop");
    h.add_location("hdd", "hdd");
    h.add_location("archive", "archive");

    assert_eq!(code(&h.add_flow("laptop", "hdd", "daily")), 0);
    let second = h.add_flow("hdd", "archive", "offsite");
    assert_eq!(code(&second), 0, "{}", stderr(&second));

    let listed = stdout(&h.run(&["flow", "ls"]));
    assert!(listed.contains("daily"), "{listed}");
    assert!(listed.contains("offsite"), "{listed}");
}

#[test]
fn two_flows_onto_one_drive_get_separate_trees() {
    let h = Harness::new("prefix");
    h.add_location("docs", "docs");
    let dst = h.add_location("hdd", "hdd");
    assert_eq!(code(&h.add_flow("docs", "hdd", "photos")), 0);
    assert_eq!(code(&h.add_flow("docs", "hdd", "videos")), 0);

    let listed = stdout(&h.run(&["flow", "ls"]));
    assert!(listed.contains(&native("data/photos")), "{listed}");
    assert!(listed.contains(&native("data/videos")), "{listed}");
    assert!(dst.join(".nodh/location.json").is_file());
}

#[test]
fn a_flow_from_a_location_to_itself_is_refused() {
    let h = Harness::new("selfie");
    h.add_location("docs", "docs");

    let out = h.add_flow("docs", "docs", "bad");
    assert_eq!(code(&out), 2);
    assert!(stderr(&out).contains("same place"), "{}", stderr(&out));
}

#[test]
fn a_flow_into_a_subdirectory_of_the_source_is_refused() {
    // Nothing in the schema catches this: they are two distinct locations whose paths
    // happen to overlap, and the backup would copy its own output forever.
    let h = Harness::new("nested");
    let outer = h.add_location("tree", "outer");
    h.add_location("tree/backups", "inner");

    let out = h.add_flow("outer", "inner", "bad");
    assert_eq!(code(&out), 2, "{}", stdout(&out));
    assert!(stderr(&out).contains("its own output"), "{}", stderr(&out));
    assert!(
        !outer.join("backups/.nodh").exists(),
        "a refused flow prepared the destination anyway"
    );
}

#[test]
fn a_source_inside_the_destination_is_refused() {
    // The dangerous direction: nothing fails at backup time, and a later prune reads
    // the originals as stale copies.
    let h = Harness::new("inverted");
    h.add_location("tree", "outer");
    h.add_location("tree/live", "inner");

    let out = h.add_flow("inner", "outer", "bad");
    assert_eq!(code(&out), 2);
    assert!(stderr(&out).contains("delete them"), "{}", stderr(&out));
}

#[test]
fn a_flow_naming_an_unregistered_location_is_exit_code_five() {
    let h = Harness::new("unknown");
    h.add_location("docs", "docs");

    let out = h.add_flow("docs", "nope", "x");
    assert_eq!(code(&out), 5);
    assert!(stderr(&out).contains("nope"), "{}", stderr(&out));
}

#[test]
fn a_location_in_use_cannot_be_removed_and_the_message_says_how() {
    let h = Harness::new("inuse");
    h.add_location("docs", "docs");
    h.add_location("hdd", "hdd");
    assert_eq!(code(&h.add_flow("docs", "hdd", "nightly")), 0);

    let out = h.run(&["location", "rm", "docs"]);
    assert_eq!(code(&out), 2);
    let msg = stderr(&out);
    assert!(msg.contains("nightly"), "{msg}");
    assert!(msg.contains("nodh flow rm nightly"), "{msg}");

    // And removing the flow unblocks it.
    assert_eq!(code(&h.run(&["flow", "rm", "nightly"])), 0);
    assert_eq!(code(&h.run(&["location", "rm", "docs"])), 0);
}

#[test]
fn removing_a_flow_leaves_the_backed_up_files_in_place() {
    let h = Harness::new("rmflow");
    h.add_location("docs", "docs");
    let dst = h.add_location("hdd", "hdd");
    assert_eq!(code(&h.add_flow("docs", "hdd", "nightly")), 0);

    let tree = dst.join("data/nightly");
    std::fs::create_dir_all(&tree).unwrap();
    std::fs::write(tree.join("a.txt"), b"x").unwrap();

    let out = h.run(&["flow", "rm", "nightly"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(stdout(&out).contains("left in place"), "{}", stdout(&out));
    assert!(tree.join("a.txt").is_file(), "rm deleted the backup");
}

#[test]
fn show_reports_the_pairing_and_the_destination_capabilities() {
    let h = Harness::new("show");
    h.add_location("docs", "docs");
    h.add_location("hdd", "hdd");
    assert_eq!(code(&h.add_flow("docs", "hdd", "nightly")), 0);

    let text = stdout(&h.run(&["flow", "show", "nightly"]));
    assert!(text.contains("from"), "{text}");
    assert!(text.contains("to"), "{text}");
    assert!(text.contains("excludes    none"), "{text}");
    assert!(text.contains("What this filesystem can store"), "{text}");
}

#[test]
fn excludes_are_remembered_with_the_flow() {
    let h = Harness::new("excludes");
    h.add_location("docs", "docs");
    h.add_location("hdd", "hdd");

    let out = h.run(&[
        "flow",
        "add",
        "--from",
        "docs",
        "--to",
        "hdd",
        "--name",
        "nightly",
        "--exclude",
        "*.tmp",
        "--exclude",
        "cache/**",
    ]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    let text = stdout(&h.run(&["flow", "show", "nightly"]));
    assert!(text.contains("*.tmp"), "{text}");
    assert!(text.contains("cache/**"), "{text}");
}

#[test]
fn json_flow_listing_is_parseable() {
    let h = Harness::new("json");
    h.add_location("docs", "docs");
    h.add_location("hdd", "hdd");
    assert_eq!(code(&h.add_flow("docs", "hdd", "nightly")), 0);

    let text = stdout(&h.run(&["flow", "ls", "--format", "json"]));
    let value: serde_json::Value =
        serde_json::from_str(text.trim()).unwrap_or_else(|e| panic!("{text}: {e}"));
    assert_eq!(value["name"], "nightly");
    assert_eq!(value["from"], "docs");
    assert_eq!(value["to"], "hdd");
    assert!(
        value["writes_into"]
            .as_str()
            .unwrap()
            .ends_with(&native("data/nightly"))
    );
}

#[test]
fn an_empty_flow_listing_says_what_to_do_next() {
    let h = Harness::new("emptyls");
    let text = stdout(&h.run(&["flow", "ls"]));
    assert!(text.contains("No flows yet"), "{text}");
    assert!(text.contains("nodh flow add"), "{text}");
}

#[test]
fn dry_run_plans_without_creating_the_flow_or_touching_the_destination() {
    let h = Harness::new("dryrun");
    h.add_location("docs", "docs");
    let dst = h.add_location("hdd", "hdd");

    let out = h.run(&[
        "flow",
        "add",
        "--from",
        "docs",
        "--to",
        "hdd",
        "--name",
        "nightly",
        "--dry-run",
    ]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(stdout(&out).contains("Would create"), "{}", stdout(&out));

    assert!(!dst.join(".nodh").exists(), "dry run prepared the drive");
    assert!(stdout(&h.run(&["flow", "ls"])).contains("No flows yet"));
}

#[test]
fn a_flow_can_be_renamed_and_keeps_its_destination_folder() {
    let h = Harness::new("rename");
    h.add_location("docs", "docs");
    h.add_location("hdd", "hdd");
    assert_eq!(code(&h.add_flow("docs", "hdd", "nightly")), 0);

    let out = h.run(&["flow", "edit", "nightly", "--name", "Nightly docs"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("nightly -> Nightly docs"), "{text}");
    assert!(text.contains("nodh backup Nightly docs"), "{text}");

    let shown = stdout(&h.run(&["flow", "show", "Nightly docs"]));
    assert!(shown.contains(&native("data/nightly")), "{shown}");
    assert_eq!(code(&h.run(&["flow", "show", "nightly"])), 5);
}

#[test]
fn exclude_flags_edit_the_stored_list() {
    let h = Harness::new("edit-excludes");
    h.add_location("docs", "docs");
    h.add_location("hdd", "hdd");
    let out = h.run(&[
        "flow",
        "add",
        "--from",
        "docs",
        "--to",
        "hdd",
        "--name",
        "nightly",
        "--exclude",
        "*.tmp",
    ]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    let out = h.run(&[
        "flow",
        "edit",
        "nightly",
        "--exclude-rm",
        "*.tmp",
        "--exclude-add",
        "cache/**",
        "--json",
    ]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let json: serde_json::Value = serde_json::from_str(stdout(&out).trim()).unwrap();
    assert_eq!(json["excludes"], serde_json::json!(["cache/**"]));
}

#[test]
fn editing_with_nothing_to_change_or_a_missing_pattern_is_exit_two() {
    let h = Harness::new("edit-bad");
    h.add_location("docs", "docs");
    h.add_location("hdd", "hdd");
    assert_eq!(code(&h.add_flow("docs", "hdd", "nightly")), 0);

    let out = h.run(&["flow", "edit", "nightly"]);
    assert_eq!(code(&out), 2);
    assert!(
        stderr(&out).contains("Nothing to change"),
        "{}",
        stderr(&out)
    );

    let out = h.run(&["flow", "edit", "nightly", "--exclude-rm", "*.nope"]);
    assert_eq!(code(&out), 2);
    assert!(
        stderr(&out).contains("has no exclude pattern"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn a_flow_cannot_take_a_name_that_differs_only_in_case() {
    let h = Harness::new("edit-case");
    h.add_location("docs", "docs");
    h.add_location("hdd", "hdd");
    assert_eq!(code(&h.add_flow("docs", "hdd", "Nightly")), 0);
    assert_eq!(code(&h.add_flow("hdd", "docs", "weekly")), 0);

    let out = h.run(&["flow", "edit", "weekly", "--name", "nightly"]);
    assert_eq!(code(&out), 2, "{}", stderr(&out));
    assert!(stderr(&out).contains("\"Nightly\""), "{}", stderr(&out));
}
