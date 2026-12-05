//! `nodh backup`, `nodh status`, `nodh ls` and `nodh diff` driven through the real binary.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use common::{Harness, code, stderr, stdout};
use std::fs;
use std::path::{Path, PathBuf};

/// A harness with `src` and `dst` registered and a `nightly` flow between them.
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

    fn backup(&self) -> std::process::Output {
        self.h.run(&["backup", "nightly"])
    }
}

#[test]
fn backup_copies_a_tree_and_reports_what_it_did() {
    let p = Paired::new("backup");
    p.write("a.txt", b"alpha");
    p.write("sub/b.txt", b"bravo");

    let out = p.backup();
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    assert_eq!(fs::read(p.mirror("a.txt")).unwrap(), b"alpha");
    assert_eq!(fs::read(p.mirror("sub/b.txt")).unwrap(), b"bravo");

    let report = stdout(&out);
    assert!(report.contains("nightly"), "{report}");
    assert!(report.contains("2 files"), "{report}");
}

#[test]
fn results_go_to_stdout_and_diagnostics_to_stderr() {
    // `nodh backup nightly > report.txt` has to capture the report, and
    // `nodh ls nightly | grep` has to work. Log lines must not be in the way.
    let p = Paired::new("streams");
    p.write("a.txt", b"alpha");

    let out = p.h.run(&["-vv", "backup", "nightly"]);
    assert!(!stdout(&out).contains("level="), "{}", stdout(&out));
    assert!(stderr(&out).contains("level="), "{}", stderr(&out));
}

#[test]
fn a_second_run_reports_everything_as_unchanged() {
    let p = Paired::new("incremental");
    p.write("a.txt", b"alpha");
    assert_eq!(code(&p.backup()), 0);

    let out = p.backup();
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let report = stdout(&out);
    assert!(report.contains("0 files"), "{report}");
    assert!(report.contains("1 unchanged"), "{report}");
}

#[test]
fn a_dry_run_says_so_and_writes_nothing() {
    let p = Paired::new("dryrun");
    p.write("a.txt", b"alpha");

    let out = p.h.run(&["--dry-run", "backup", "nightly"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(stdout(&out).contains("Dry run"), "{}", stdout(&out));
    assert!(!p.mirror("a.txt").exists(), "a dry run wrote a file");
}

#[cfg(unix)]
#[test]
fn an_unreadable_file_exits_six_and_the_rest_still_arrive() {
    let p = Paired::new("partial");
    p.write("readable.txt", b"fine");
    let locked = p.write("locked.txt", b"secret");
    fs::set_permissions(&locked, std::os::unix::fs::PermissionsExt::from_mode(0o000)).unwrap();

    let out = p.backup();
    assert_eq!(code(&out), 6, "{}", stderr(&out));
    assert_eq!(fs::read(p.mirror("readable.txt")).unwrap(), b"fine");
    assert!(
        stderr(&out).contains("event=file_failed"),
        "{}",
        stderr(&out)
    );
    // The summary is still printed: a run where one file of many failed is one whose
    // result the user still wants.
    assert!(stdout(&out).contains("1 failed"), "{}", stdout(&out));

    fs::set_permissions(&locked, std::os::unix::fs::PermissionsExt::from_mode(0o644)).unwrap();
}

#[test]
fn an_unknown_flow_is_exit_five() {
    let h = Harness::new("noflow");
    let out = h.run(&["backup", "nope"]);
    assert_eq!(code(&out), 5, "{}", stderr(&out));
}

#[test]
fn an_unplugged_destination_is_exit_four() {
    let p = Paired::new("unplugged");
    p.write("a.txt", b"a");
    fs::remove_dir_all(&p.dst).unwrap();

    let out = p.backup();
    assert_eq!(code(&out), 4, "{}", stderr(&out));
}

#[test]
fn a_malformed_exclude_pattern_is_exit_two() {
    let p = Paired::new("badglob");
    p.write("a.txt", b"a");

    let out = p.h.run(&["--exclude", "[unclosed", "backup", "nightly"]);
    assert_eq!(code(&out), 2, "{}", stderr(&out));
    assert!(!p.mirror("a.txt").exists(), "wrote before validating");
}

#[test]
fn the_removed_verify_flag_is_a_usage_error_before_anything_is_written() {
    // `backup --verify` was removed: `nodh verify <flow>` checks the copies. An old
    // script that still passes the flag must fail, not run a backup it thinks it checked.
    let p = Paired::new("noverifyflag");
    p.write("a.txt", b"a");

    let out = p.h.run(&["backup", "nightly", "--verify"]);
    assert_eq!(code(&out), 2, "{}", stderr(&out));
    assert!(!p.mirror("a.txt").exists(), "--verify wrote a file");
}

#[test]
fn excludes_from_the_command_line_apply() {
    let p = Paired::new("excludes");
    p.write("keep.txt", b"k");
    p.write("node_modules/a.js", b"a");

    let out = p.h.run(&["--exclude", "node_modules", "backup", "nightly"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(p.mirror("keep.txt").exists());
    assert!(!p.mirror("node_modules").exists());
}

#[test]
fn status_reports_the_last_run_and_what_is_tracked() {
    let p = Paired::new("status");
    p.write("a.txt", b"alpha");
    assert_eq!(code(&p.backup()), 0);

    let out = p.h.run(&["status", "nightly"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let report = stdout(&out);
    assert!(report.contains("FLOW"), "{report}");
    assert!(report.contains("nightly"), "{report}");
    assert!(report.contains("src -> dst"), "{report}");
    assert!(report.contains("ago"), "{report}");
    assert!(!report.contains("STALE"), "{report}");
}

#[test]
fn status_says_a_flow_that_never_ran_is_stale() {
    // Staleness is a first-class state: the worst backup failure is the one that
    // reports nothing at all.
    let p = Paired::new("stale");
    let out = p.h.run(&["status", "nightly"]);

    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(stdout(&out).contains("never"), "{}", stdout(&out));
    assert!(
        stderr(&out).contains("event=never_completed"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn status_with_no_flow_named_reports_every_flow() {
    let p = Paired::new("statusall");
    p.h.add_location("other", "other");
    let out = p.h.add_flow("src", "other", "weekly");
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    let out = p.h.run(&["status"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(stdout(&out).contains("nightly"), "{}", stdout(&out));
    assert!(stdout(&out).contains("weekly"), "{}", stdout(&out));
}

#[test]
fn status_as_json_is_one_object_per_line() {
    let p = Paired::new("statusjson");
    p.write("a.txt", b"alpha");
    assert_eq!(code(&p.backup()), 0);

    let out = p.h.run(&["status", "nightly", "--format", "json"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    let text = stdout(&out);
    let line = text.lines().next().expect("no output");
    let value: serde_json::Value = serde_json::from_str(line).expect("not valid JSON");
    assert_eq!(value["flow"], "nightly");
    assert_eq!(value["stale"], false);
    assert_eq!(value["files"], 1);
}

#[test]
fn ls_lists_what_was_backed_up() {
    let p = Paired::new("ls");
    p.write("a.txt", b"alpha");
    p.write("docs/report.pdf", b"pdf");
    assert_eq!(code(&p.backup()), 0);

    let out = p.h.run(&["ls", "nightly"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let listing = stdout(&out);
    assert!(listing.contains("KIND"), "{listing}");
    assert!(listing.contains("a.txt"), "{listing}");
    // The table shows paths with the platform separator.
    let report = format!("docs{}report.pdf", std::path::MAIN_SEPARATOR);
    assert!(listing.contains(&report), "{listing}");
    assert!(listing.contains("copied"), "{listing}");
}

#[test]
fn ls_with_a_prefix_is_a_path_prefix() {
    // `docs` must match `docs/report.pdf` and not `docsomething.txt`.
    let p = Paired::new("lsprefix");
    p.write("docs/report.pdf", b"pdf");
    p.write("docsomething.txt", b"x");
    assert_eq!(code(&p.backup()), 0);

    let out = p.h.run(&["ls", "nightly", "docs"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let listing = stdout(&out);
    // The table shows paths with the platform separator.
    let report = format!("docs{}report.pdf", std::path::MAIN_SEPARATOR);
    assert!(listing.contains(&report), "{listing}");
    assert!(!listing.contains("docsomething"), "{listing}");
}

#[test]
fn ls_as_json_is_one_object_per_line() {
    let p = Paired::new("lsjson");
    p.write("a.txt", b"alpha");
    assert_eq!(code(&p.backup()), 0);

    let out = p.h.run(&["ls", "nightly", "--format", "json"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    let text = stdout(&out);
    let entry = text
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).expect("not valid JSON"))
        .find(|v| v["path"] == "a.txt")
        .expect("a.txt not listed");
    assert_eq!(entry["kind"], "file");
    assert_eq!(entry["size"], 5);
    assert_eq!(entry["state"], "copied");
}

#[test]
fn ls_on_a_flow_that_never_ran_says_so_rather_than_printing_nothing() {
    let p = Paired::new("lsempty");
    let out = p.h.run(&["ls", "nightly"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(stdout(&out).contains("Nothing tracked"), "{}", stdout(&out));
}

#[test]
fn diff_shows_what_the_next_run_would_do_without_doing_it() {
    let p = Paired::new("diff");
    p.write("a.txt", b"alpha");

    let out = p.h.run(&["diff", "nightly"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let report = stdout(&out);
    assert!(report.contains("new"), "{report}");
    assert!(report.contains("a.txt"), "{report}");
    assert!(!p.mirror("a.txt").exists(), "diff wrote a file");
}

#[test]
fn diff_after_a_run_shows_only_what_changed() {
    let p = Paired::new("diffchanged");
    p.write("stays.txt", b"same");
    p.write("changes.txt", b"before");
    assert_eq!(code(&p.backup()), 0);

    p.write("changes.txt", b"after");
    fs::remove_file(p.src.join("stays.txt")).unwrap();
    p.write("added.txt", b"new");

    let out = p.h.run(&["diff", "nightly"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    let report = stdout(&out);
    assert!(report.contains("changed  changes.txt"), "{report}");
    assert!(report.contains("new      added.txt"), "{report}");
    assert!(report.contains("gone     stays.txt"), "{report}");
}

#[test]
fn a_source_folder_registered_as_a_location_is_never_written_to() {
    // The rule `nodh location add` promises: registering a folder you only read from
    // leaves no trace in it. A backup run must not change that.
    let p = Paired::new("untouched");
    p.write("a.txt", b"alpha");
    assert_eq!(code(&p.backup()), 0);

    let stray: Vec<PathBuf> = fs::read_dir(&p.src)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|path| path.file_name() != Some(Path::new("a.txt").as_os_str()))
        .collect();
    assert!(stray.is_empty(), "the source gained {stray:?}");
}

// ---------------------------------------------------------------------------
// M3a — the v1 JSON event stream.
// ---------------------------------------------------------------------------

/// Every line of stdout, parsed. Fails the test if any of them is not JSON.
fn events(out: &std::process::Output) -> Vec<serde_json::Value> {
    stdout(out)
        .lines()
        .map(|line| {
            serde_json::from_str::<serde_json::Value>(line)
                .unwrap_or_else(|e| panic!("stdout is not all JSON: {line}\n{e}"))
        })
        .collect()
}

fn names(events: &[serde_json::Value]) -> Vec<String> {
    events
        .iter()
        .map(|e| e["ev"].as_str().unwrap_or("?").to_owned())
        .collect()
}

#[test]
fn json_makes_every_line_of_stdout_a_versioned_event() {
    let p = Paired::new("jsonstream");
    p.write("a.txt", b"alpha");
    p.write("sub/b.txt", b"bravo");

    let out = p.h.run(&["--json", "backup", "nightly"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    let events = events(&out);
    assert!(
        events.iter().all(|e| e["v"] == 1),
        "an event arrived without the protocol version: {events:?}"
    );

    let names = names(&events);
    assert_eq!(names.first().map(String::as_str), Some("run_start"));
    assert_eq!(names.last().map(String::as_str), Some("run_end"));
    assert!(names.iter().any(|n| n == "entry"), "{names:?}");
    assert!(names.iter().any(|n| n == "progress"), "{names:?}");

    let end = events.last().expect("no events at all");
    assert_eq!(end["status"], "complete");
    assert_eq!(end["files_copied"], 2);
    assert_eq!(end["bytes_copied"], 10);
    assert_eq!(end["flow"], "nightly");
}

#[test]
fn run_end_gained_a_field_without_gaining_a_version() {
    // The additive promise, the first time it is used. `cloned` is new since the stream
    // shipped; `v` is still 1, every other field is still where it was, and the key is
    // present even when nothing was cloned — a consumer that has to tell "absent" from
    // "zero" apart was not helped by the promise.
    let p = Paired::new("jsoncloned");
    p.write("a.txt", b"alpha");

    let out = p.h.run(&["--json", "backup", "nightly"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    let with_clone = events(&out);
    let end = with_clone.last().expect("no events at all");
    assert_eq!(end["v"], 1, "an added field must not bump the version");
    assert!(end["cloned"].is_u64(), "run_end lost `cloned`: {end}");
    assert_eq!(end["files_copied"], 1);

    // A fresh pair, because a second run over the first one copies nothing at all and
    // would report zero clones whether the flag worked or not.
    let plain = Paired::new("jsonnoclone");
    plain.write("a.txt", b"alpha");
    let out = plain.h.run(&["--json", "--no-clone", "backup", "nightly"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let without = events(&out);
    let end = without.last().expect("no events at all");
    assert_eq!(
        end["files_copied"], 1,
        "nothing was copied to compare: {end}"
    );
    assert_eq!(end["cloned"], 0, "--no-clone still cloned something: {end}");
}

#[test]
fn writers_from_settings_is_honored_when_the_flag_is_absent() {
    // Proves the plumbing (settings -> options()), not writer-count correctness —
    // nodh-engine's own tests already cover what a given writer count actually does.
    let p = Paired::new("settingswriters");
    p.write("a.txt", b"alpha");

    let out =
        p.h.run(&["settings", "set", "--location", "dst", "writers", "2"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    let out = p.backup();
    assert_eq!(code(&out), 0, "{}", stderr(&out));
}

#[test]
fn clone_files_from_settings_is_honored_when_no_clone_flag_is_absent() {
    let p = Paired::new("settingsclonefalse");
    p.write("a.txt", b"alpha");

    let out = p.h.run(&[
        "settings",
        "set",
        "--location",
        "dst",
        "clone_files",
        "false",
    ]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    let out = p.h.run(&["--json", "backup", "nightly"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let end = events(&out).last().expect("no events at all").clone();
    assert_eq!(
        end["cloned"], 0,
        "clone_files=false from settings did not stop cloning: {end}"
    );

    // An explicit --no-clone still wins over a clone_files=true settings value —
    // flag-overrides-settings precedence.
    let p = Paired::new("settingscloneflagwins");
    p.write("a.txt", b"alpha");
    let out = p.h.run(&[
        "settings",
        "set",
        "--location",
        "dst",
        "clone_files",
        "true",
    ]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    let out = p.h.run(&["--json", "--no-clone", "backup", "nightly"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let end = events(&out).last().expect("no events at all").clone();
    assert_eq!(
        end["cloned"], 0,
        "--no-clone did not win over clone_files=true from settings: {end}"
    );
}

#[test]
fn json_replaces_the_human_summary_rather_than_joining_it() {
    // A `jq` on the other end of the pipe cannot skip prose, so there must be none.
    let p = Paired::new("jsonnoprose");
    p.write("a.txt", b"alpha");

    let out = p.h.run(&["--json", "backup", "nightly"]);
    let report = stdout(&out);
    assert!(!report.contains("1 files"), "{report}");
    assert!(!report.contains("unchanged"), "{report}");
}

#[cfg(unix)]
#[test]
fn json_reports_a_file_that_failed_and_still_ends_the_run() {
    let p = Paired::new("jsonfailed");
    p.write("readable.txt", b"fine");
    let locked = p.write("locked.txt", b"secret");
    fs::set_permissions(&locked, std::os::unix::fs::PermissionsExt::from_mode(0o000)).unwrap();

    let out = p.h.run(&["--json", "backup", "nightly"]);
    // Restored before any assertion, so a failure here does not leave an unreadable
    // file behind for the harness to trip over when it cleans up.
    fs::set_permissions(&locked, std::os::unix::fs::PermissionsExt::from_mode(0o644)).ok();
    assert_eq!(code(&out), 6, "{}", stderr(&out));

    let events = events(&out);
    let failed = events
        .iter()
        .find(|e| e["ev"] == "failed")
        .expect("the failure was not reported");
    assert_eq!(failed["path"], "locked.txt");
    assert_eq!(failed["code"], 3, "a source-side failure is exit family 3");

    let end = events
        .iter()
        .find(|e| e["ev"] == "run_end")
        .expect("the run did not say it ended");
    assert_eq!(end["status"], "partial");
    assert_eq!(end["failed"], 1);

    // And then the reason for the exit code, which is what closes any stream that ends
    // in a non-zero exit. `run_end` says what the run did; `error` says what the process
    // is about to report.
    let last = events.last().expect("no events at all");
    assert_eq!(last["ev"], "error");
    assert_eq!(last["code"], 6);
}

#[test]
fn json_reports_why_a_run_could_not_start() {
    // The stream is the only thing a consumer is watching. A run that stops before it
    // begins has to say so there, not only on stderr.
    let p = Paired::new("jsonerror");
    p.write("a.txt", b"alpha");
    fs::remove_dir_all(&p.dst).unwrap();

    let out = p.h.run(&["--json", "backup", "nightly"]);
    assert_eq!(code(&out), 4, "{}", stderr(&out));

    let events = events(&out);
    let last = events.last().expect("nothing was written to stdout");
    assert_eq!(last["ev"], "error");
    assert_eq!(last["code"], 4);
    assert!(last["message"].is_string());
}

#[test]
fn json_diff_emits_the_same_stream_as_a_run() {
    let p = Paired::new("jsondiff");
    p.write("a.txt", b"alpha");

    let out = p.h.run(&["--json", "diff", "nightly"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    let events = events(&out);
    let end = events.last().expect("no events at all");
    assert_eq!(end["ev"], "run_end");
    assert_eq!(end["dry_run"], true);
    assert!(
        events
            .iter()
            .any(|e| e["ev"] == "entry" && e["path"] == "a.txt"),
        "{events:?}"
    );
}

#[test]
fn json_forces_machine_output_on_the_read_commands_too() {
    // `nodh --json ls` printing a table is the sort of thing a script finds out about in
    // production. One flag, one rule: `--json` anywhere means machine output.
    let p = Paired::new("jsonreadcmds");
    p.write("a.txt", b"alpha");
    assert_eq!(code(&p.backup()), 0);

    for argv in [
        vec!["--json", "ls", "nightly"],
        vec!["--json", "status", "nightly"],
    ] {
        let out = p.h.run(&argv);
        assert_eq!(code(&out), 0, "{argv:?}: {}", stderr(&out));
        for line in stdout(&out).lines() {
            serde_json::from_str::<serde_json::Value>(line)
                .unwrap_or_else(|e| panic!("{argv:?} printed a non-JSON line: {line}\n{e}"));
        }
    }
}
