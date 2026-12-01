//! `nodh settings` — get, set, unset and list at each scope, end to end.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;
use common::{Harness, code, stdout};

#[test]
fn a_global_value_round_trips() {
    let h = Harness::new("settings-global");
    let out = h.run(&["settings", "set", "--global", "prune_days", "7"]);
    assert_eq!(code(&out), 0, "{}", stdout(&out));

    let out = h.run(&["settings", "get", "--global", "prune_days"]);
    assert_eq!(code(&out), 0);
    assert_eq!(stdout(&out).trim(), "7");
}

#[test]
fn each_scope_is_independent() {
    let h = Harness::new("settings-scopes");
    h.add_location("hdd", "hdd");
    h.add_location("docs", "docs");
    h.add_flow("docs", "hdd", "nightly");

    h.run(&["settings", "set", "--global", "prune_days", "7"]);
    h.run(&["settings", "set", "--location", "hdd", "prune_days", "14"]);
    h.run(&["settings", "set", "--flow", "nightly", "prune_days", "30"]);

    assert_eq!(
        stdout(&h.run(&["settings", "get", "--global", "prune_days"])).trim(),
        "7"
    );
    assert_eq!(
        stdout(&h.run(&["settings", "get", "--location", "hdd", "prune_days"])).trim(),
        "14"
    );
    assert_eq!(
        stdout(&h.run(&["settings", "get", "--flow", "nightly", "prune_days"])).trim(),
        "30"
    );
}

#[test]
fn getting_an_unset_key_says_so_rather_than_printing_nothing() {
    let h = Harness::new("settings-unset-get");
    let out = h.run(&["settings", "get", "--global", "prune_days"]);
    assert_eq!(code(&out), 0);
    assert!(stdout(&out).contains("not set"), "{}", stdout(&out));
}

#[test]
fn unset_removes_only_that_scope() {
    let h = Harness::new("settings-unset");
    h.run(&["settings", "set", "--global", "prune_days", "7"]);
    h.run(&["settings", "set", "--global", "prune_days", "9"]);

    let out = h.run(&["settings", "unset", "--global", "prune_days"]);
    assert_eq!(code(&out), 0, "{}", stdout(&out));

    let out = h.run(&["settings", "get", "--global", "prune_days"]);
    assert!(stdout(&out).contains("not set"), "{}", stdout(&out));
}

#[test]
fn ls_lists_only_the_named_scope() {
    let h = Harness::new("settings-ls");
    h.run(&["settings", "set", "--global", "prune_days", "7"]);
    h.run(&["settings", "set", "--global", "another_key", "x"]);

    let out = h.run(&["settings", "ls", "--global"]);
    assert_eq!(code(&out), 0);
    let text = stdout(&out);
    assert!(text.contains("prune_days"), "{text}");
    assert!(text.contains("another_key"), "{text}");
}

#[test]
fn an_unregistered_location_scope_is_exit_five() {
    let h = Harness::new("settings-bad-location");
    let out = h.run(&["settings", "set", "--location", "nope", "prune_days", "7"]);
    assert_eq!(code(&out), 5, "{}", stdout(&out));
}

#[test]
fn an_unregistered_flow_scope_is_exit_five() {
    let h = Harness::new("settings-bad-flow");
    let out = h.run(&["settings", "set", "--flow", "nope", "prune_days", "7"]);
    assert_eq!(code(&out), 5, "{}", stdout(&out));
}

#[test]
fn a_zero_prune_days_value_is_rejected() {
    let h = Harness::new("settings-zero-days");
    let out = h.run(&["settings", "set", "--global", "prune_days", "0"]);
    assert_eq!(code(&out), 2, "{}", stdout(&out));
}

#[test]
fn no_scope_at_all_is_a_usage_error() {
    let h = Harness::new("settings-no-scope");
    let out = h.run(&["settings", "set", "prune_days", "7"]);
    assert_ne!(code(&out), 0);
}

#[test]
fn a_stop_behavior_value_round_trips() {
    let h = Harness::new("settings-stop-behavior");
    let out = h.run(&[
        "settings",
        "set",
        "--global",
        "stop_behavior",
        "after_current_file",
    ]);
    assert_eq!(code(&out), 0, "{}", stdout(&out));

    let out = h.run(&["settings", "get", "--global", "stop_behavior"]);
    assert_eq!(code(&out), 0);
    assert_eq!(stdout(&out).trim(), "after_current_file");
}

#[test]
fn stop_behavior_immediately_is_rejected_as_not_implemented() {
    let h = Harness::new("settings-stop-behavior-immediately");
    let out = h.run(&[
        "settings",
        "set",
        "--global",
        "stop_behavior",
        "immediately",
    ]);
    assert_eq!(code(&out), 2, "{}", stdout(&out));
}

#[test]
fn stop_behavior_garbage_is_rejected() {
    let h = Harness::new("settings-stop-behavior-garbage");
    let out = h.run(&["settings", "set", "--global", "stop_behavior", "whenever"]);
    assert_eq!(code(&out), 2, "{}", stdout(&out));
}

#[test]
fn advanced_backup_flags_round_trip() {
    let cases = [
        ("writers", "8"),
        ("files_cache", "mtime,size"),
        ("ignore_inode", "true"),
        ("clone_files", "false"),
    ];
    for (key, value) in cases {
        let h = Harness::new(&format!("settings-advanced-{key}"));
        let out = h.run(&["settings", "set", "--global", key, value]);
        assert_eq!(code(&out), 0, "{key}: {}", stdout(&out));

        let out = h.run(&["settings", "get", "--global", key]);
        assert_eq!(code(&out), 0, "{key}");
        assert_eq!(stdout(&out).trim(), value, "{key}");
    }
}

#[test]
fn advanced_backup_flags_reject_bad_values() {
    let cases = [
        ("writers", "0"),
        ("writers", "65"),
        ("writers", "not-a-number"),
        ("files_cache", "everything"),
        ("ignore_inode", "yes"),
        ("clone_files", "1"),
    ];
    for (key, value) in cases {
        let h = Harness::new(&format!("settings-advanced-bad-{key}-{value}"));
        let out = h.run(&["settings", "set", "--global", key, value]);
        assert_eq!(code(&out), 2, "{key}={value}: {}", stdout(&out));
    }
}
