//! End-to-end tests for a whole run: walk, diff, copy, index.
//!
//! These drive `nodh_engine::backup::run` against real temp directories rather than
//! mocks, because most of what M1 has to get right is the interaction between the
//! walk, the filesystem and the index — which a mock would define away.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use nodh_core::Cancel;
use nodh_core::meta::FileState;
use nodh_engine::backup::{self, Options, Silent};
use nodh_engine::{flows, locations};
use nodh_index::Connection;
use nodh_index::store::files;
// Only the macOS-only tests below set BSD flags.
#[cfg(target_os = "macos")]
use nodh_os::{Current, Platform as _};
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// A catalog, a source directory and a destination directory, all disposable.
struct Fixture {
    root: PathBuf,
    conn: Connection,
}

impl Fixture {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "nodh-run-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::remove_dir_all(&root).ok();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(root.join("dst")).unwrap();

        let mut conn = nodh_index::open(&root.join("nodh.sqlite")).unwrap();
        nodh_index::migrate(&mut conn).unwrap();

        let fx = Self { root, conn };
        locations::add(
            &fx.conn,
            &locations::AddRequest {
                path: fx.src(),
                name: Some("src".to_owned()),
                kind: nodh_core::LocationKind::Local,
                s3: None,
            },
        )
        .unwrap();
        locations::add(
            &fx.conn,
            &locations::AddRequest {
                path: fx.dst(),
                name: Some("dst".to_owned()),
                kind: nodh_core::LocationKind::Local,
                s3: None,
            },
        )
        .unwrap();
        flows::add(
            &fx.conn,
            &flows::AddRequest {
                from: "src".to_owned(),
                to: "dst".to_owned(),
                name: Some("nightly".to_owned()),
                prefix: None,
                excludes: Vec::new(),
            },
        )
        .unwrap();
        fx
    }

    fn src(&self) -> PathBuf {
        self.root.join("src")
    }

    fn dst(&self) -> PathBuf {
        self.root.join("dst")
    }

    /// Where the mirror tree lands: `<dst>/data/nightly/`.
    fn mirror(&self, rel: &str) -> PathBuf {
        self.dst().join("data").join("nightly").join(rel)
    }

    fn write(&self, rel: &str, body: &[u8]) -> PathBuf {
        let path = self.src().join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, body).unwrap();
        path
    }

    fn run(&self) -> nodh_core::Result<backup::Summary> {
        self.run_with(&Options::default())
    }

    fn run_with(&self, opts: &Options) -> nodh_core::Result<backup::Summary> {
        backup::run(&self.conn, "nightly", opts, &Cancel::new(), &mut Silent)
    }

    /// A run that has already been asked to stop.
    fn run_cancelled(&self, cancel: &Cancel) -> nodh_core::Result<backup::Summary> {
        backup::run(
            &self.conn,
            "nightly",
            &Options::default(),
            cancel,
            &mut Silent,
        )
    }

    fn row(&self, rel: &str) -> nodh_index::FileRow {
        let flow = flows::get(&self.conn, "nightly").unwrap();
        files::get_by_rel_path(&self.conn, flow.id, Path::new(rel))
            .unwrap()
            .unwrap_or_else(|| panic!("{rel} is not in the index"))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).ok();
    }
}

#[test]
fn a_tree_arrives_at_the_destination_with_its_contents() {
    let fx = Fixture::new("basic");
    fx.write("a.txt", b"alpha");
    fx.write("sub/b.txt", b"bravo");
    fx.write("sub/deep/c.txt", b"charlie");

    let summary = fx.run().unwrap();

    assert_eq!(fs::read(fx.mirror("a.txt")).unwrap(), b"alpha");
    assert_eq!(fs::read(fx.mirror("sub/b.txt")).unwrap(), b"bravo");
    assert_eq!(fs::read(fx.mirror("sub/deep/c.txt")).unwrap(), b"charlie");
    assert_eq!(summary.files_copied, 3);
    assert_eq!(summary.bytes_copied, 5 + 5 + 7);
    assert_eq!(summary.failed, 0);
    assert_eq!(fx.row("a.txt").state, FileState::Copied);
}

#[test]
fn a_second_run_with_nothing_changed_copies_nothing() {
    // The regression test for the whole point of an incremental backup. It is also
    // what catches a change-detection bug that compares against the destination's
    // timestamps rather than the index's.
    let fx = Fixture::new("incremental");
    fx.write("a.txt", b"alpha");
    fx.write("sub/b.txt", b"bravo");
    fx.run().unwrap();

    let second = fx.run().unwrap();
    assert_eq!(second.files_copied, 0, "re-copied unchanged files");
    assert_eq!(second.bytes_copied, 0);
    // Two files and the `sub` directory. A directory is refreshed on every run whether
    // or not anything about it changed, but it is counted by what the diff said, so an
    // incremental run does not read as though it did work.
    assert_eq!(second.skipped, 3);
    assert_eq!(second.dirs, 0);
}

#[cfg(unix)]
#[test]
fn a_file_whose_mtime_was_faked_back_is_still_copied() {
    // PLAN.md's acceptance test 4b, and the reason the cache key is ctime rather than
    // mtime. Change the contents, then restore the original mtime with `touch -t` -
    // exactly what unzip, installers, rsync and malware all do. An mtime-keyed tool
    // skips this file forever and reports the backup as complete.
    let fx = Fixture::new("mtimelie");
    let path = fx.write("a.txt", b"original");
    fx.run().unwrap();

    let before = fs::symlink_metadata(&path).unwrap();
    let original_mtime = filetime::FileTime::from_last_modification_time(&before);

    fs::write(&path, b"tampered").unwrap();
    filetime::set_file_mtime(&path, original_mtime).unwrap();

    let after = fs::symlink_metadata(&path).unwrap();
    assert_eq!(
        after.mtime(),
        before.mtime(),
        "the fixture failed to restore the mtime, so this proves nothing"
    );

    let summary = fx.run().unwrap();
    assert_eq!(summary.files_copied, 1, "the mtime lie was believed");
    assert_eq!(fs::read(fx.mirror("a.txt")).unwrap(), b"tampered");
}

#[cfg(unix)]
#[test]
fn a_directory_keeps_its_own_timestamp_after_its_children_are_written() {
    // The regression test for the deepest-first pass. Writing a file into a directory
    // updates that directory's mtime, so a run that applies directory metadata when
    // the directory is created leaves every non-empty directory stamped with the time
    // of the backup instead of the time of the source.
    let fx = Fixture::new("dirtimes");
    fx.write("sub/a.txt", b"alpha");
    fx.write("sub/deep/b.txt", b"bravo");

    let old = filetime::FileTime::from_unix_time(1_600_000_000, 0);
    for dir in ["sub", "sub/deep"] {
        filetime::set_file_mtime(fx.src().join(dir), old).unwrap();
    }

    fx.run().unwrap();

    for dir in ["sub", "sub/deep"] {
        let mirrored = fs::symlink_metadata(fx.mirror(dir)).unwrap();
        assert_eq!(
            mirrored.mtime(),
            1_600_000_000,
            "{dir} was stamped with the backup time, not the source's"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_directorys_permissions_are_mirrored_not_inherited_from_the_umask() {
    let fx = Fixture::new("dirmode");
    fx.write("private/secret.txt", b"s");
    fs::set_permissions(fx.src().join("private"), fs::Permissions::from_mode(0o700)).unwrap();

    fx.run().unwrap();

    let mode = fs::symlink_metadata(fx.mirror("private")).unwrap().mode();
    assert_eq!(mode & 0o777, 0o700, "got {:o}", mode & 0o777);
}

#[cfg(unix)]
#[test]
fn a_symlink_is_mirrored_as_a_link_with_its_target_intact() {
    let fx = Fixture::new("symlink");
    fx.write("target.txt", b"t");
    std::os::unix::fs::symlink("target.txt", fx.src().join("link")).unwrap();

    let summary = fx.run().unwrap();

    assert_eq!(summary.symlinks, 1);
    let mirrored = fx.mirror("link");
    assert!(fs::symlink_metadata(&mirrored).unwrap().is_symlink());
    assert_eq!(fs::read_link(&mirrored).unwrap(), Path::new("target.txt"));
    assert_eq!(
        fx.row("link").link_target.as_deref(),
        Some(Path::new("target.txt")),
        "the target must be in the index too, for a restore onto a lossier filesystem"
    );
}

#[cfg(unix)]
#[test]
fn a_hardlink_cluster_becomes_one_inode_at_the_destination() {
    // Two paths that shared an inode at the source must share one at the destination,
    // or editing the restored file through one path leaves the other stale.
    let fx = Fixture::new("hardlink");
    let first = fx.write("a.txt", b"shared");
    fs::hard_link(&first, fx.src().join("b.txt")).unwrap();

    let summary = fx.run().unwrap();

    assert_eq!(summary.files_copied, 1, "the bytes were copied twice");
    assert_eq!(summary.hardlinks, 1);
    let a = fs::symlink_metadata(fx.mirror("a.txt")).unwrap();
    let b = fs::symlink_metadata(fx.mirror("b.txt")).unwrap();
    assert_eq!(a.ino(), b.ino());
}

#[cfg(unix)]
#[test]
fn a_permission_change_reapplies_metadata_without_re_reading_the_bytes() {
    let fx = Fixture::new("metaonly");
    let path = fx.write("a.txt", b"alpha");
    fx.run().unwrap();

    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    let summary = fx.run().unwrap();

    assert_eq!(summary.files_copied, 0, "the bytes were re-read");
    assert_eq!(summary.meta_only, 1);
    let mode = fs::symlink_metadata(fx.mirror("a.txt")).unwrap().mode();
    assert_eq!(mode & 0o777, 0o600, "got {:o}", mode & 0o777);
}

#[test]
fn a_deleted_source_file_is_marked_but_not_removed_from_the_destination() {
    // Deleting from the destination is `nodh prune`, opt-in and gated in M4. A backup
    // tool that removes files on its own because a directory was not there that
    // morning is not a backup tool.
    let fx = Fixture::new("deleted");
    fx.write("keep.txt", b"k");
    fx.write("gone.txt", b"g");
    fx.run().unwrap();

    fs::remove_file(fx.src().join("gone.txt")).unwrap();
    let summary = fx.run().unwrap();

    assert_eq!(summary.deleted, 1);
    assert_eq!(fx.row("gone.txt").state, FileState::DeletedFromSource);
    assert!(
        fx.mirror("gone.txt").exists(),
        "the destination copy was deleted"
    );
    assert_eq!(fx.row("keep.txt").state, FileState::Copied);
}

#[test]
fn a_file_that_comes_back_after_deletion_is_copied_again() {
    let fx = Fixture::new("resurrect");
    fx.write("a.txt", b"first");
    fx.run().unwrap();
    fs::remove_file(fx.src().join("a.txt")).unwrap();
    fx.run().unwrap();
    assert_eq!(fx.row("a.txt").state, FileState::DeletedFromSource);

    fx.write("a.txt", b"second");
    let summary = fx.run().unwrap();

    assert_eq!(summary.files_copied, 1);
    assert_eq!(fs::read(fx.mirror("a.txt")).unwrap(), b"second");
    assert_eq!(fx.row("a.txt").state, FileState::Copied);
}

#[cfg(unix)]
#[test]
fn one_unreadable_file_costs_one_file_and_exits_six() {
    // The property that makes a real home directory backable: one file with awkward
    // permissions must not cost the other four hundred thousand.
    let fx = Fixture::new("partial");
    fx.write("readable.txt", b"fine");
    let locked = fx.write("locked.txt", b"secret");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();

    // The engine returns the summary rather than raising: a partial run is a result,
    // not a failure to produce one, and the caller needs the counts either way. nodh-cli
    // is what turns this into exit 6.
    let summary = fx.run().unwrap();
    assert_eq!(summary.failed, 1);
    assert_eq!(summary.partial_failure().unwrap().exit_code(), 6);

    assert_eq!(fs::read(fx.mirror("readable.txt")).unwrap(), b"fine");
    assert_eq!(fx.row("locked.txt").state, FileState::Failed);
    assert!(fx.row("locked.txt").error.is_some());

    // Run history reads the count from here to say why the run failed.
    let run =
        nodh_index::store::runs::latest(&fx.conn, flows::get(&fx.conn, "nightly").unwrap().id)
            .unwrap()
            .unwrap();
    assert_eq!(run.status, "failed");
    assert_eq!(run.summary_json.as_deref(), Some(r#"{"failed":1}"#));

    fs::set_permissions(&locked, fs::Permissions::from_mode(0o644)).unwrap();
}

#[cfg(unix)]
#[test]
fn a_failed_file_is_retried_on_the_next_run() {
    let fx = Fixture::new("retry");
    let locked = fx.write("locked.txt", b"secret");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    assert_eq!(fx.run().unwrap().failed, 1);

    fs::set_permissions(&locked, fs::Permissions::from_mode(0o644)).unwrap();
    let summary = fx.run().unwrap();

    assert_eq!(summary.files_copied, 1);
    assert_eq!(fs::read(fx.mirror("locked.txt")).unwrap(), b"secret");
}

#[test]
fn excluded_paths_never_reach_the_destination() {
    let fx = Fixture::new("excludes");
    fx.write("keep.txt", b"k");
    fx.write("node_modules/pkg/a.js", b"a");
    fx.write("src/node_modules/b.js", b"b");
    fx.write("debug.log", b"l");

    let opts = Options {
        excludes: vec!["node_modules".to_owned(), "*.log".to_owned()],
        ..Options::default()
    };
    fx.run_with(&opts).unwrap();

    assert!(fx.mirror("keep.txt").exists());
    assert!(!fx.mirror("node_modules").exists());
    assert!(!fx.mirror("src/node_modules").exists());
    assert!(!fx.mirror("debug.log").exists());
}

#[test]
fn global_excludes_apply_to_every_run() {
    let fx = Fixture::new("global-excludes");
    fx.write("keep.txt", b"k");
    fx.write("cache/blob.bin", b"c");
    nodh_index::store::settings::set(
        &fx.conn,
        None,
        None,
        nodh_core::settings::KEY_EXCLUDES,
        "cache\n*.tmp",
    )
    .unwrap();

    fx.run_with(&Options::default()).unwrap();

    assert!(fx.mirror("keep.txt").exists());
    assert!(!fx.mirror("cache").exists());
}

#[test]
fn a_flow_or_its_source_can_skip_a_global_exclude() {
    let fx = Fixture::new("skip-global-excludes");
    fx.write("cache/blob.bin", b"c");
    fx.write("build/out.o", b"o");
    fx.write("logs/run.log", b"l");
    let set = |location_id, flow_id, key, value| {
        nodh_index::store::settings::set(&fx.conn, location_id, flow_id, key, value).unwrap();
    };
    set(
        None,
        None,
        nodh_core::settings::KEY_EXCLUDES,
        "cache\nbuild\nlogs",
    );
    let flow = flows::get(&fx.conn, "nightly").unwrap();
    let skip = nodh_core::settings::KEY_SKIP_GLOBAL_EXCLUDES;
    set(None, Some(flow.id), skip, "cache");
    set(Some(flow.flow.src_id), None, skip, "build");

    fx.run_with(&Options::default()).unwrap();

    assert!(fx.mirror("cache/blob.bin").exists());
    assert!(fx.mirror("build/out.o").exists());
    assert!(!fx.mirror("logs").exists());
}

#[test]
fn a_malformed_exclude_pattern_fails_before_anything_is_written() {
    let fx = Fixture::new("badglob");
    fx.write("a.txt", b"a");

    let opts = Options {
        excludes: vec!["[unclosed".to_owned()],
        ..Options::default()
    };
    let err = fx.run_with(&opts).unwrap_err();

    assert_eq!(err.exit_code(), 2, "{err}");
    assert!(!fx.mirror("a.txt").exists(), "wrote before validating");
}

#[test]
fn a_dry_run_writes_nothing_and_still_reports_the_plan() {
    let fx = Fixture::new("dryrun");
    fx.write("a.txt", b"alpha");
    fx.write("sub/b.txt", b"bravo");

    let opts = Options {
        dry_run: true,
        ..Options::default()
    };
    let summary = fx.run_with(&opts).unwrap();

    assert_eq!(summary.files_copied, 2, "the plan under-counted");
    assert!(summary.run_id.is_none(), "a dry run opened a run row");
    assert!(!fx.mirror("a.txt").exists());
    assert!(
        files::get_by_rel_path(
            &fx.conn,
            flows::get(&fx.conn, "nightly").unwrap().id,
            Path::new("a.txt")
        )
        .unwrap()
        .is_none(),
        "a dry run wrote to the index"
    );
}

#[test]
fn a_dry_run_reports_what_the_sweep_would_mark() {
    let fx = Fixture::new("dryrun-deleted");
    fx.write("gone.txt", b"g");
    fx.run().unwrap();
    fs::remove_file(fx.src().join("gone.txt")).unwrap();

    let opts = Options {
        dry_run: true,
        ..Options::default()
    };
    let summary = fx.run_with(&opts).unwrap();

    assert_eq!(summary.deleted, 1);
    assert_eq!(
        fx.row("gone.txt").state,
        FileState::Copied,
        "a dry run changed the index"
    );
}

#[test]
fn a_run_records_itself_and_its_totals() {
    let fx = Fixture::new("runrow");
    fx.write("a.txt", b"alpha");
    let summary = fx.run().unwrap();

    let status = nodh_engine::status::of(&fx.conn, "nightly").unwrap();
    let run = status.last_run.clone().expect("no run row");
    assert_eq!(run.id, summary.run_id.unwrap());
    assert_eq!(run.status, "complete");
    assert_eq!(run.files_copied, 1);
    assert_eq!(run.bytes_copied, 5);
    assert!(!status.is_stale(), "a run that just finished is not stale");
    assert!(!status.was_interrupted());
}

#[test]
fn a_flow_that_has_never_run_is_stale() {
    // Staleness is a first-class state: the worst backup failure is the one that
    // reports nothing at all.
    let fx = Fixture::new("neverran");
    let status = nodh_engine::status::of(&fx.conn, "nightly").unwrap();
    assert!(status.is_stale());
    assert!(status.last_run.is_none());
    assert_eq!(status.counts.total(), 0);
}

#[test]
fn a_run_left_open_by_a_dead_process_is_closed_by_the_next_one() {
    let fx = Fixture::new("stale-run");
    let flow = flows::get(&fx.conn, "nightly").unwrap();
    let orphan =
        nodh_index::store::runs::start(&fx.conn, flow.id, "laptop", "2026-01-01T00:00:00Z")
            .unwrap();

    fx.write("a.txt", b"a");
    fx.run().unwrap();

    let closed = nodh_index::store::runs::unfinished(&fx.conn, flow.id).unwrap();
    assert!(
        closed.is_empty(),
        "the orphaned run is still marked running"
    );
    assert_ne!(orphan, fx.row("a.txt").last_run_id.unwrap());
}

#[test]
fn an_unplugged_destination_is_reported_before_anything_is_read() {
    let fx = Fixture::new("unplugged");
    fx.write("a.txt", b"a");
    fs::remove_dir_all(fx.dst()).unwrap();

    let err = fx.run().unwrap_err();
    assert_eq!(err.exit_code(), 4, "{err}");
}

#[test]
fn a_missing_source_is_reported_rather_than_counted_as_a_failed_file() {
    let fx = Fixture::new("nosource");
    fs::remove_dir_all(fx.src()).unwrap();

    let err = fx.run().unwrap_err();
    assert_eq!(err.exit_code(), 3, "{err}");
}

#[test]
fn backup_rebuilds_a_destination_layout_that_was_wiped() {
    // A drive reformatted or replaced since `nodh flow add` has no .nodh/ on it. A run
    // that refused to rebuild it would strand the flow.
    let fx = Fixture::new("rebuild");
    fx.write("a.txt", b"a");
    fs::remove_dir_all(fx.dst().join(".nodh")).unwrap();

    fx.run().unwrap();

    assert!(fx.dst().join(".nodh/location.json").exists());
    assert_eq!(fs::read(fx.mirror("a.txt")).unwrap(), b"a");
}

#[test]
fn a_source_file_named_like_the_sidecar_fails_only_itself() {
    let fx = Fixture::new("nodhmeta");
    fx.write("keep.txt", b"k");
    fx.write(".nodhmeta", b"not really metadata");

    let summary = fx.run().unwrap();
    assert_eq!(summary.failed, 1);
    assert_eq!(summary.partial_failure().unwrap().exit_code(), 6);
    assert_eq!(fs::read(fx.mirror("keep.txt")).unwrap(), b"k");
    assert_eq!(fx.row(".nodhmeta").state, FileState::Failed);
}

#[test]
#[cfg(target_os = "macos")]
fn nothing_is_offloaded_and_no_sidecar_appears_on_a_lossless_destination() {
    // The claim `nodh location add` makes about APFS. A .nodhmeta turning up in a mirror
    // on a filesystem that can hold every field is noise in someone's Finder window.
    let fx = Fixture::new("nosidecar");
    fx.write("a.txt", b"alpha");
    fx.write("sub/b.txt", b"bravo");
    fx.run().unwrap();

    assert!(!fx.mirror(".nodhmeta").exists());
    assert!(!fx.mirror("sub/.nodhmeta").exists());
    assert!(!fx.row("a.txt").meta_offloaded);
}

#[test]
#[cfg(target_os = "macos")]
fn a_symlink_does_not_offload_on_a_lossless_destination() {
    // Found by running against a real tree. macOS cannot store an ACL on a symlink at
    // all - acl_set_link_np answers ENOTSUP even for the empty ACL that clears one -
    // so attempting it reported every symlink as offloaded and put a .nodhmeta sidecar
    // into an APFS mirror listing links that had lost nothing.
    let fx = Fixture::new("symlink-offload");
    fx.write("target.txt", b"t");
    std::os::unix::fs::symlink("target.txt", fx.src().join("link")).unwrap();

    fx.run().unwrap();

    assert!(
        !fx.row("link").meta_offloaded,
        "the symlink reported metadata it never had as lost"
    );
    assert!(
        !fx.mirror(".nodhmeta").exists(),
        "a sidecar appeared on a lossless destination"
    );
}

#[test]
fn a_content_hash_is_recorded_for_every_copied_file() {
    let fx = Fixture::new("hash");
    fx.write("a.txt", b"alpha");
    fx.run().unwrap();

    let row = fx.row("a.txt");
    assert_eq!(
        row.content_hash.as_deref(),
        Some(&blake3::hash(b"alpha").as_bytes()[..]),
        "the hash is of the source bytes"
    );
}

/// Options that force the copy loop, for comparing it against the clone path.
#[cfg(target_os = "macos")]
fn copying_opts() -> Options {
    Options {
        clone_files: false,
        ..Options::default()
    }
}

#[test]
#[cfg(target_os = "macos")]
fn a_cloned_run_and_a_copied_run_produce_the_same_tree_and_the_same_hashes() {
    // The property the whole fast path turns on. A clone that produced different bytes,
    // or a hash that described something other than what landed, would be worse than no
    // fast path at all, because nothing downstream would ever notice.
    let cloned = Fixture::new("clonesame");
    let copied = Fixture::new("copysame");
    for fx in [&cloned, &copied] {
        fx.write("a.txt", b"alpha");
        fx.write("sub/big.bin", &vec![9u8; 300_000]);
        fx.write("sub/empty.bin", b"");
    }

    let with_clone = cloned.run().unwrap();
    let without = copied.run_with(&copying_opts()).unwrap();

    assert!(
        with_clone.cloned > 0,
        "the fixture puts both trees in one temp dir, so the clone path should fire"
    );
    assert_eq!(without.cloned, 0, "--no-clone still cloned something");

    // Same counts, because a cloned file is still a file this run published.
    assert_eq!(with_clone.files_copied, without.files_copied);
    assert_eq!(with_clone.bytes_copied, without.bytes_copied);

    for rel in ["a.txt", "sub/big.bin", "sub/empty.bin"] {
        assert_eq!(
            fs::read(cloned.mirror(rel)).unwrap(),
            fs::read(copied.mirror(rel)).unwrap(),
            "{rel} differs between the clone path and the copy path"
        );
        assert_eq!(
            cloned.row(rel).content_hash,
            copied.row(rel).content_hash,
            "{rel} was hashed differently by the two paths"
        );
        assert!(
            cloned.row(rel).content_hash.is_some(),
            "{rel} was cloned without a hash, so nodh verify could never check it"
        );
    }
}

#[test]
#[cfg(target_os = "macos")]
fn a_cloned_file_keeps_the_metadata_the_copy_path_would_have_given_it() {
    // The clone reproduces the whole file object, then `commit` applies the entry's own
    // metadata over the top. If that order were wrong, a cloned file would silently keep
    // the source's raw mode rather than the one the engine decided on — and the case that
    // catches it is the immutable file, whose flag would otherwise block the rename.
    const UF_IMMUTABLE: u32 = 0x0000_0002;

    let fx = Fixture::new("clonemeta");
    let path = fx.write("locked.txt", b"locked");
    fs::set_permissions(&path, PermissionsExt::from_mode(0o640)).unwrap();
    Current::set_flags(&path, UF_IMMUTABLE).unwrap();

    let summary = fx.run();
    Current::set_flags(&path, 0).ok();
    let summary = summary.unwrap();

    assert_eq!(
        summary.cloned, 1,
        "the immutable file did not take the clone path"
    );

    let landed = fx.mirror("locked.txt");
    assert_eq!(fs::read(&landed).unwrap(), b"locked");
    assert_eq!(
        fs::symlink_metadata(&landed).unwrap().mode() & 0o777,
        0o640,
        "the mode the engine applied did not survive the clone"
    );

    // Clear it before the fixture's own cleanup, which cannot remove an immutable file.
    Current::set_flags(&landed, 0).ok();
}

#[cfg(unix)]
#[test]
fn a_hardlink_cluster_is_still_linked_rather_than_cloned() {
    // Two paths on one inode must share an inode at the destination, and the clone path
    // must not get in front of that: three clones would restore as three independent
    // files, and editing one would leave the others stale.
    let fx = Fixture::new("clonelinks");
    let first = fx.write("one.txt", b"shared");
    fs::hard_link(&first, fx.src().join("two.txt")).unwrap();

    let summary = fx.run().unwrap();

    assert_eq!(summary.hardlinks, 1, "the second path was not linked");
    assert_eq!(summary.files_copied, 1);
    assert_eq!(
        fs::symlink_metadata(fx.mirror("one.txt")).unwrap().ino(),
        fs::symlink_metadata(fx.mirror("two.txt")).unwrap().ino(),
        "the two paths do not share an inode at the destination"
    );
}

#[test]
#[cfg(target_os = "macos")]
fn a_clone_leaves_nothing_staged_behind() {
    // A staged clone that outlived its run would look exactly like a partial the next run
    // should resume, and there is no partial: the file was published in one step.
    let fx = Fixture::new("cloneclean");
    fx.write("a.txt", b"alpha");
    fx.write("b.bin", &vec![4u8; 100_000]);

    assert!(fx.run().unwrap().cloned > 0);
    assert!(staging(&fx).is_empty(), "left {:?} behind", staging(&fx));
}

#[test]
fn a_path_that_changed_from_a_file_into_a_directory_is_replaced() {
    let fx = Fixture::new("kindchange");
    fx.write("notes", b"was a file");
    fx.run().unwrap();

    fs::remove_file(fx.src().join("notes")).unwrap();
    fs::create_dir(fx.src().join("notes")).unwrap();
    fx.write("notes/inner.txt", b"now a directory");

    fx.run().unwrap();

    assert!(fs::symlink_metadata(fx.mirror("notes")).unwrap().is_dir());
    assert_eq!(
        fs::read(fx.mirror("notes/inner.txt")).unwrap(),
        b"now a directory"
    );
}

#[test]
#[cfg(target_os = "macos")]
fn a_file_with_an_acl_denying_delete_is_still_publishable() {
    // Found by running against a real tree. Applying the ACL to the staged file made
    // the rename that publishes it fail with EPERM: the rename unlinks the file from
    // the staging directory, which is exactly what `deny delete` forbids. Any file a
    // user had protected this way was unbackable.
    let fx = Fixture::new("acl");
    let path = fx.write("protected.txt", b"alpha");

    let applied = std::process::Command::new("chmod")
        .arg("+a")
        .arg("everyone deny delete")
        .arg(&path)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    assert!(applied, "chmod +a failed, so this proves nothing");

    let summary = fx.run().unwrap();
    assert_eq!(summary.failed, 0, "the ACL blocked the publish");
    assert_eq!(fs::read(fx.mirror("protected.txt")).unwrap(), b"alpha");

    // And it arrived, not just the bytes.
    let listed = std::process::Command::new("ls")
        .arg("-le")
        .arg(fx.mirror("protected.txt"))
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&listed.stdout);
    assert!(text.contains("deny"), "the ACL was not mirrored: {text}");

    // A second run has to be able to reapply over the ACL it just wrote.
    assert_eq!(
        fx.run().unwrap().failed,
        0,
        "the second run could not proceed"
    );
}

#[test]
#[cfg(target_os = "macos")]
fn a_directory_with_an_acl_does_not_lock_out_its_own_children() {
    // The same bug one level up. A directory ACL applied when the directory is created
    // stops the run writing the files it was created to hold, so directories only get
    // the fields that cannot lock them until the deepest-first pass at the end.
    let fx = Fixture::new("aclDir");
    fx.write("guarded/inner.txt", b"alpha");

    let applied = std::process::Command::new("chmod")
        .arg("+a")
        .arg("everyone deny delete")
        .arg(fx.src().join("guarded"))
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    assert!(applied, "chmod +a failed, so this proves nothing");

    let summary = fx.run().unwrap();
    assert_eq!(summary.failed, 0);
    assert_eq!(fs::read(fx.mirror("guarded/inner.txt")).unwrap(), b"alpha");
}

#[test]
#[cfg(target_os = "macos")]
fn an_immutable_file_is_copied_and_can_be_replaced_next_run() {
    // UF_IMMUTABLE blocks every write after it, including the rename that publishes a
    // staged file and the unlink that replaces a published one.
    const UF_IMMUTABLE: u32 = 0x0000_0002;

    let fx = Fixture::new("immutable");
    let path = fx.write("locked.txt", b"first");
    Current::set_flags(&path, UF_IMMUTABLE).unwrap();

    let summary = fx.run().unwrap();
    assert_eq!(summary.failed, 0, "the flag blocked the publish");
    assert_eq!(fs::read(fx.mirror("locked.txt")).unwrap(), b"first");

    let mirrored = nodh_fs_local::read_meta(&fx.mirror("locked.txt")).unwrap();
    assert_eq!(mirrored.flags & UF_IMMUTABLE, UF_IMMUTABLE);

    // Change the source and re-run: the destination copy is immutable and has to be
    // cleared before it can be replaced.
    Current::set_flags(&path, 0).unwrap();
    fs::write(&path, b"second").unwrap();
    Current::set_flags(&path, UF_IMMUTABLE).unwrap();

    let second = fx.run().unwrap();
    assert_eq!(second.failed, 0, "the immutable copy could not be replaced");
    assert_eq!(fs::read(fx.mirror("locked.txt")).unwrap(), b"second");

    // Leave nothing the temp-dir cleanup cannot remove.
    Current::set_flags(&path, 0).ok();
    Current::set_flags(&fx.mirror("locked.txt"), 0).ok();
}

#[cfg(unix)]
#[test]
fn extended_attributes_reach_the_destination() {
    let fx = Fixture::new("xattr");
    let path = fx.write("a.txt", b"alpha");
    xattr::set(&path, "user.note", b"kept").unwrap();

    fx.run().unwrap();

    let got = xattr::get(fx.mirror("a.txt"), "user.note").unwrap();
    assert_eq!(got.as_deref(), Some(&b"kept"[..]));
}

// Unix only: Windows cannot store a newline in a filename.
#[test]
#[cfg(unix)]
fn an_awkward_but_legal_filename_survives_the_whole_pipeline() {
    let fx = Fixture::new("awkward");
    for name in ["\u{1f4b8} money.txt", " leading.txt", "new\nline.txt"] {
        fx.write(name, b"x");
    }

    fx.run().unwrap();

    for name in ["\u{1f4b8} money.txt", " leading.txt", "new\nline.txt"] {
        assert!(fx.mirror(name).exists(), "lost {name:?}");
        assert_eq!(fx.row(name).state, FileState::Copied);
    }
}

#[test]
fn a_second_run_of_the_same_flow_is_refused_while_the_first_holds_the_lock() {
    // Two `nodh backup nightly` would interleave two runs' decisions about the same
    // files, in the same tree, through the same staging directory.
    let fx = Fixture::new("busy");
    fx.write("a.txt", b"alpha");
    fx.run().unwrap();

    let flow = flows::get(&fx.conn, "nightly").unwrap();
    let held = nodh_engine::runlock::acquire(&fx.conn, &flow.dst, &flow.flow, "laptop").unwrap();

    let err = fx.run().unwrap_err();
    assert_eq!(err.exit_code(), 2, "{err}");
    assert!(err.to_string().contains("nightly"), "{err}");

    drop(held);
    assert!(fx.run().is_ok(), "the lock outlived its holder");
}

#[test]
fn a_dry_run_takes_no_lock_and_writes_nothing_to_the_destination() {
    // `nodh diff` has to work against a drive someone else is backing up to, and against
    // one that is read-only.
    let fx = Fixture::new("drylock");
    fx.write("a.txt", b"alpha");

    let flow = flows::get(&fx.conn, "nightly").unwrap();
    let held = nodh_engine::runlock::acquire(&fx.conn, &flow.dst, &flow.flow, "laptop").unwrap();

    let summary = fx
        .run_with(&Options {
            dry_run: true,
            ..Options::default()
        })
        .unwrap();
    assert_eq!(summary.files_copied, 1);
    assert!(!fx.mirror("a.txt").exists());

    drop(held);
}

#[test]
fn a_dry_run_can_preview_when_the_destination_is_unavailable() {
    let fx = Fixture::new("dryrun-missing-dst");
    fx.write("a.txt", b"alpha");
    fs::remove_dir_all(fx.dst()).unwrap();

    let summary = fx
        .run_with(&Options {
            dry_run: true,
            ..Options::default()
        })
        .unwrap();

    assert_eq!(summary.files_copied, 1);
    assert_eq!(summary.bytes_copied, 5);
    assert!(summary.run_id.is_none(), "a dry run opened a run row");
}

#[test]
fn a_run_clears_the_staged_files_an_earlier_one_abandoned() {
    // A killed run leaves its partial copy in `.nodh/tmp`. Nothing else ever deletes
    // it, so without this the staging area grows by one file per crash, forever.
    let fx = Fixture::new("orphan");
    fx.write("a.txt", b"alpha");
    fx.run().unwrap();

    let flow = flows::get(&fx.conn, "nightly").unwrap();
    let tmp = fx.dst().join(".nodh").join("tmp");
    let orphan = tmp.join(format!("{}-99999-0", flow.flow.uuid));
    let other_flow = tmp.join("uuid-someone-else-99999-0");
    fs::write(&orphan, b"half a file").unwrap();
    fs::write(&other_flow, b"another flow's live write").unwrap();

    fx.run().unwrap();

    assert!(!orphan.exists(), "the abandoned staged file was kept");
    assert!(
        other_flow.exists(),
        "another flow's in-flight write was deleted"
    );
}

#[test]
fn an_interrupted_run_does_not_mark_untouched_files_as_gone() {
    // The bug this exists to prevent. The deleted sweep marks every row the run did not
    // walk as gone from the source — correct after a full walk, catastrophic after a
    // partial one. A run stopped after ten of a million files would mark the other
    // 999,990 deleted, and the next diff would re-copy the whole drive.
    let fx = Fixture::new("nosweep");
    for i in 0..20 {
        fx.write(&format!("f{i}.txt"), b"body");
    }
    fx.run().unwrap();

    let cancel = Cancel::new();
    cancel.request();
    let summary = fx.run_cancelled(&cancel).unwrap();

    assert!(summary.interrupted);
    assert_eq!(summary.deleted, 0, "an interrupted run swept deletions");
    for i in 0..20 {
        assert_eq!(
            fx.row(&format!("f{i}.txt")).state,
            FileState::Copied,
            "f{i}.txt was marked gone by a run that never looked at it"
        );
    }
}

#[test]
fn a_run_cancelled_before_it_starts_writes_nothing_and_closes_its_row() {
    let fx = Fixture::new("cancelled");
    fx.write("a.txt", b"alpha");

    let cancel = Cancel::new();
    cancel.request();
    let summary = fx.run_cancelled(&cancel).unwrap();

    assert!(summary.interrupted);
    assert_eq!(summary.files_copied, 0);
    assert!(!fx.mirror("a.txt").exists());

    // No row left saying `running`, which the next run would report as a crash.
    let flow = flows::get(&fx.conn, "nightly").unwrap();
    assert!(
        nodh_index::store::runs::unfinished(&fx.conn, flow.id)
            .unwrap()
            .is_empty()
    );
    let last = nodh_index::store::runs::latest(&fx.conn, flow.id)
        .unwrap()
        .unwrap();
    assert_eq!(last.status, nodh_index::store::runs::STATUS_INTERRUPTED);
}

#[test]
fn an_interruption_is_reported_rather_than_a_partial_failure() {
    // Both can be true at once. "You stopped it" is the more useful of the two, and the
    // files that failed are in the summary either way.
    let fx = Fixture::new("interruptwins");
    let summary = backup::Summary {
        interrupted: true,
        failed: 3,
        files_copied: 7,
        ..backup::Summary::default()
    };

    let err = summary
        .interruption()
        .or_else(|| summary.partial_failure())
        .unwrap();
    assert_eq!(err.exit_code(), 8, "{err}");
    drop(fx);
}

#[test]
fn an_interrupted_run_keeps_what_it_already_copied() {
    // A stop is not a rollback. Whatever reached the destination stays there, and the
    // next run must see it as done rather than copying it again.
    let fx = Fixture::new("keepwork");
    fx.write("a.txt", b"alpha");
    fx.run().unwrap();

    let cancel = Cancel::new();
    cancel.request();
    fx.run_cancelled(&cancel).unwrap();

    assert_eq!(fs::read(fx.mirror("a.txt")).unwrap(), b"alpha");
    assert_eq!(fx.row("a.txt").state, FileState::Copied);

    let after = fx.run().unwrap();
    assert_eq!(
        after.files_copied, 0,
        "re-copied a file that was already there"
    );
    assert_eq!(after.deleted, 0);
}

/// An observer that presses Ctrl-C once, after the run has done a little work.
///
/// The realistic shape of an interruption: the signal lands while the walk is in
/// progress, not before it starts.
struct StopAfter {
    seen: usize,
    after: usize,
    cancel: std::sync::Arc<Cancel>,
}

impl backup::Observer for StopAfter {
    fn on(&mut self, event: &backup::Event<'_>) {
        if !matches!(event, backup::Event::Entry { .. }) {
            return;
        }
        self.seen += 1;
        if self.seen >= self.after {
            self.cancel.request();
        }
    }
}

#[cfg(unix)]
#[test]
fn a_run_stopped_mid_walk_keeps_its_work_and_still_finishes_its_directories() {
    // The realistic shape: the stop arrives while the walk is going. What was copied
    // stays copied, the directories that were created get their timestamps, and nothing
    // the walk never reached is touched in the index.
    let fx = Fixture::new("midwalk");
    for i in 0..30 {
        fx.write(&format!("dir/f{i:02}.txt"), b"body");
    }

    let cancel = std::sync::Arc::new(Cancel::new());
    let mut observer = StopAfter {
        seen: 0,
        after: 5,
        cancel: std::sync::Arc::clone(&cancel),
    };
    let summary = backup::run(
        &fx.conn,
        "nightly",
        &Options::default(),
        &cancel,
        &mut observer,
    )
    .unwrap();

    assert!(summary.interrupted, "the stop was not noticed");
    assert!(summary.files_copied > 0, "it stopped before doing anything");
    assert!(
        summary.files_copied < 30,
        "it copied everything, so the stop did nothing"
    );
    assert_eq!(summary.deleted, 0);

    // The directory it created got its source's mtime from the deepest-first pass,
    // which runs on the interrupted path too.
    let src_dir = fs::metadata(fx.src().join("dir")).unwrap();
    let dst_dir = fs::metadata(fx.mirror("dir")).unwrap();
    assert_eq!(dst_dir.mtime(), src_dir.mtime());

    // What it did copy is on the destination and recorded, and the run that follows
    // finishes the rest rather than starting over.
    let finished = fx.run().unwrap();
    assert_eq!(
        finished.files_copied + summary.files_copied,
        30,
        "the second run re-copied files the first had already published"
    );
    assert_eq!(finished.deleted, 0);
}

// --- the destination snapshot -------------------------------------------------------

/// Opens the snapshot a run left on the destination.
fn snapshot_of(fx: &Fixture) -> Connection {
    nodh_index::snapshot::open(&nodh_index::location_file::snapshot_path(&fx.dst())).unwrap()
}

/// The generation recorded in the destination's own marker file.
fn drive_generation(fx: &Fixture) -> u64 {
    nodh_index::location_file::read(&fx.dst())
        .unwrap()
        .generation
}

#[test]
fn a_run_leaves_a_copy_of_the_index_on_the_destination() {
    let fx = Fixture::new("snapshot");
    fx.write("a.txt", b"alpha");
    fx.write("sub/b.txt", b"bravo");
    fx.run().unwrap();

    let snap = snapshot_of(&fx);
    let files: i64 = snap
        .query_row("SELECT count(*) FROM files", [], |r| r.get(0))
        .unwrap();
    assert_eq!(files, 3, "two files and the directory");

    let flow: String = snap
        .query_row("SELECT name FROM flows", [], |r| r.get(0))
        .unwrap();
    assert_eq!(flow, "nightly");

    // The run that produced it is in there too, closed, so a reader can tell whether
    // the drive was left mid-backup.
    let status: String = snap
        .query_row(
            "SELECT status FROM runs ORDER BY id DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(status, "complete");
}

#[test]
fn a_second_flow_onto_the_same_drive_does_not_erase_the_firsts_snapshot() {
    // There is one snapshot per destination, and two flows can share a drive. A
    // per-flow export would have each run replace the other's, leaving the drive
    // describing whichever ran last and nothing else.
    let fx = Fixture::new("twoflows");
    fx.write("a.txt", b"alpha");
    fx.run().unwrap();

    fs::create_dir_all(fx.root.join("src2")).unwrap();
    fs::write(fx.root.join("src2").join("x.txt"), b"other").unwrap();
    locations::add(
        &fx.conn,
        &locations::AddRequest {
            path: fx.root.join("src2"),
            name: Some("src2".to_owned()),
            kind: nodh_core::LocationKind::Local,
            s3: None,
        },
    )
    .unwrap();
    flows::add(
        &fx.conn,
        &flows::AddRequest {
            from: "src2".to_owned(),
            to: "dst".to_owned(),
            name: Some("other".to_owned()),
            prefix: None,
            excludes: Vec::new(),
        },
    )
    .unwrap();
    backup::run(
        &fx.conn,
        "other",
        &Options::default(),
        &Cancel::new(),
        &mut Silent,
    )
    .unwrap();

    let snap = snapshot_of(&fx);
    let names: String = snap
        .query_row(
            "SELECT group_concat(name, ',') FROM (SELECT name FROM flows ORDER BY name)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(names, "nightly,other", "the drive lost a flow");

    let files: i64 = snap
        .query_row("SELECT count(*) FROM files", [], |r| r.get(0))
        .unwrap();
    assert_eq!(files, 2, "nightly's file was dropped from the drive");
}

#[test]
fn the_generation_advances_on_both_sides_together() {
    let fx = Fixture::new("generation");
    fx.write("a.txt", b"alpha");
    fx.run().unwrap();
    assert_eq!(drive_generation(&fx), 1);

    fx.write("b.txt", b"bravo");
    fx.run().unwrap();
    assert_eq!(drive_generation(&fx), 2);

    // The local half, which is the thing the drive's counter will be compared against.
    let dst = nodh_index::store::locations::require_by_name(&fx.conn, "dst").unwrap();
    assert_eq!(
        nodh_index::store::locations::generation(&fx.conn, dst.id).unwrap(),
        2
    );
}

#[cfg(unix)]
#[test]
fn a_run_that_changed_nothing_does_not_rewrite_the_snapshot() {
    // The index for a million files is a few hundred megabytes. A nightly run that finds
    // nothing changed must not spend that on a spinning disk to say so.
    let fx = Fixture::new("nochange");
    fx.write("a.txt", b"alpha");
    fx.run().unwrap();

    let path = nodh_index::location_file::snapshot_path(&fx.dst());
    let before = fs::metadata(&path).unwrap().mtime_nsec();
    let before_gen = drive_generation(&fx);

    let second = fx.run().unwrap();
    assert_eq!(second.files_copied, 0, "the fixture did not stay unchanged");

    assert_eq!(fs::metadata(&path).unwrap().mtime_nsec(), before);
    assert_eq!(drive_generation(&fx), before_gen);
    assert!(
        !nodh_index::location_file::snapshot_backup_path(&fx.dst()).exists(),
        "a run that wrote nothing still rotated the snapshot"
    );
}

#[test]
fn the_previous_snapshot_is_kept_one_deep() {
    let fx = Fixture::new("rotate");
    fx.write("a.txt", b"alpha");
    fx.run().unwrap();
    fx.write("b.txt", b"bravo");
    fx.run().unwrap();
    fx.write("c.txt", b"charlie");
    fx.run().unwrap();

    let backup_path = nodh_index::location_file::snapshot_backup_path(&fx.dst());
    assert!(backup_path.is_file());

    // The one before last, and no third level.
    let previous = nodh_index::snapshot::open(&backup_path).unwrap();
    let files: i64 = previous
        .query_row("SELECT count(*) FROM files", [], |r| r.get(0))
        .unwrap();
    assert_eq!(files, 2);

    let nodh_dir = fx.dst().join(".nodh");
    let mut names: Vec<_> = fs::read_dir(&nodh_dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("index.sqlite"))
        .collect();
    names.sort();
    assert_eq!(names, ["index.sqlite", "index.sqlite.bak"], "{names:?}");
}

#[test]
fn an_interrupted_run_still_leaves_a_snapshot() {
    // Its index is exactly as consistent as a complete run's — every batch that
    // committed is committed — and the drive being a run behind is the thing the
    // counter exists to prevent.
    let fx = Fixture::new("snapinterrupt");
    for i in 0..30 {
        fx.write(&format!("dir/f{i:02}.txt"), b"body");
    }

    let cancel = std::sync::Arc::new(Cancel::new());
    let mut observer = StopAfter {
        seen: 0,
        after: 5,
        cancel: std::sync::Arc::clone(&cancel),
    };
    let summary = backup::run(
        &fx.conn,
        "nightly",
        &Options::default(),
        &cancel,
        &mut observer,
    )
    .unwrap();
    assert!(summary.interrupted);

    let snap = snapshot_of(&fx);
    let status: String = snap
        .query_row(
            "SELECT status FROM runs ORDER BY id DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(status, "interrupted");
    assert_eq!(drive_generation(&fx), 1);
}

#[test]
fn a_snapshot_that_cannot_be_written_does_not_fail_the_run() {
    // The files are copied and the local index is right. A drive that filled up on the
    // last write has undone none of that, and failing here would send someone looking
    // for files that are not lost.
    let fx = Fixture::new("snapfail");
    fx.write("a.txt", b"alpha");
    fx.run().unwrap();
    assert_eq!(drive_generation(&fx), 1);

    // A non-empty directory where the previous snapshot has to be rotated to. The export
    // itself works; the rename over it does not.
    let backup_path = nodh_index::location_file::snapshot_backup_path(&fx.dst());
    fs::create_dir_all(backup_path.join("in-the-way")).unwrap();

    fx.write("b.txt", b"bravo");
    let summary = fx.run().unwrap();
    assert_eq!(summary.files_copied, 1);
    assert_eq!(summary.failed, 0);
    assert_eq!(fs::read(fx.mirror("b.txt")).unwrap(), b"bravo");

    // The counter did not advance over a write that never landed, and the export that
    // was already on disk when the rotation failed was cleared rather than left as
    // permanent debris under a name nothing else knows.
    assert_eq!(drive_generation(&fx), 1);
    assert!(!fx.dst().join(".nodh").join("index.sqlite.new").exists());
}

#[test]
fn a_dry_run_leaves_no_snapshot() {
    let fx = Fixture::new("snapdry");
    fx.write("a.txt", b"alpha");

    fx.run_with(&Options {
        dry_run: true,
        ..Options::default()
    })
    .unwrap();

    assert!(!nodh_index::location_file::snapshot_path(&fx.dst()).exists());
    assert!(!fx.dst().join(".nodh").join("locks").exists());
}

/// Every line of this flow's journal on the destination.
fn journal_lines(fx: &Fixture) -> Vec<String> {
    let flow = flows::get(&fx.conn, "nightly").unwrap();
    let path = nodh_index::location_file::journal_path(&fx.dst(), &flow.flow.uuid);
    match fs::read_to_string(path) {
        Ok(body) => body.lines().map(ToOwned::to_owned).collect(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => panic!("{e}"),
    }
}

#[test]
fn a_completed_run_leaves_its_journal_empty() {
    // The journal is the delta between snapshots. A run that finished writing one has
    // no delta left to describe, so it clears it rather than letting the file grow
    // without bound across every run of the drive's life.
    let fx = Fixture::new("journal-clear");
    fx.write("a.txt", b"alpha");
    fx.write("sub/b.txt", b"bravo");
    fx.run().unwrap();

    let flow = flows::get(&fx.conn, "nightly").unwrap();
    let path = nodh_index::location_file::journal_path(&fx.dst(), &flow.flow.uuid);
    assert!(
        path.is_file(),
        "the file stays, so the next run appends to it"
    );
    assert_eq!(journal_lines(&fx), Vec::<String>::new());
}

#[test]
fn a_run_that_changed_nothing_writes_no_journal_lines() {
    // A nightly no-op must not touch the drive. Not a snapshot, and not a journal line
    // either — there is no row to describe.
    let fx = Fixture::new("journal-noop");
    fx.write("a.txt", b"alpha");
    // With a subdirectory, because a directory is re-created and re-upserted on every
    // run whatever the diff said. That rewrite must not become a line on the drive.
    fx.write("sub/b.txt", b"bravo");
    fx.run().unwrap();

    let flow = flows::get(&fx.conn, "nightly").unwrap();
    let path = nodh_index::location_file::journal_path(&fx.dst(), &flow.flow.uuid);
    let before = fs::metadata(&path).unwrap().modified().unwrap();

    fx.run().unwrap();

    assert_eq!(journal_lines(&fx), Vec::<String>::new());
    assert_eq!(
        fs::metadata(&path).unwrap().modified().unwrap(),
        before,
        "an unchanged run rewrote the journal"
    );
}

#[test]
fn an_interrupted_run_leaves_its_work_in_the_journal() {
    // The case the journal exists for. Take the snapshot away first, so the run's own
    // end-of-run snapshot cannot clear what it wrote — which is what a crash before the
    // snapshot looks like from the drive's side.
    let fx = Fixture::new("journal-interrupted");
    for i in 0..5 {
        fx.write(&format!("f{i}.txt"), b"body");
    }

    let cancel = Cancel::new();
    cancel.request();
    fx.run_cancelled(&cancel).unwrap();

    // Nothing was walked before the stop, so nothing is in the journal yet.
    assert_eq!(journal_lines(&fx).len(), 0);

    // Now a real run, then suppress the *next* snapshot by putting a non-empty directory
    // where the rotation wants to move the published file. That is what a crash before
    // the snapshot looks like from the drive's side.
    fx.run().unwrap();
    let backup_path = nodh_index::location_file::snapshot_backup_path(&fx.dst());
    fs::remove_file(&backup_path).ok();
    fs::create_dir_all(backup_path.join("in-the-way")).unwrap();

    fx.write("late.txt", b"late");
    fx.run().unwrap();

    let lines = journal_lines(&fx);
    assert_eq!(
        lines.len(),
        1,
        "the row the snapshot could not carry must survive in the journal"
    );
    assert!(lines[0].contains("\"v\":1"), "{lines:?}");
}

#[test]
fn the_journal_carries_enough_to_reproduce_a_row() {
    // Replaying onto an empty catalog has to give back rows the diff calls Skip. If it
    // does not, the journal is a file written for nothing.
    let fx = Fixture::new("journal-replay");
    fx.write("a.txt", b"alpha");
    fx.write("sub/b.txt", b"bravo");
    fx.run().unwrap();

    // Suppress the next snapshot so the journal keeps what the next run writes.
    let backup_path = nodh_index::location_file::snapshot_backup_path(&fx.dst());
    fs::remove_file(&backup_path).ok();
    fs::create_dir_all(backup_path.join("in-the-way")).unwrap();
    fx.write("c.txt", b"charlie");
    fx.run().unwrap();

    let flow = flows::get(&fx.conn, "nightly").unwrap();
    let path = nodh_index::location_file::journal_path(&fx.dst(), &flow.flow.uuid);
    let before = fx.row("c.txt");

    // Wipe the row and put it back from the drive alone.
    fx.conn
        .execute("DELETE FROM files WHERE flow_id = ?1", [flow.id])
        .unwrap();
    let replayed = nodh_index::journal::replay(&fx.conn, flow.id, &path).unwrap();
    assert_eq!(replayed, 1);

    let after = fx.row("c.txt");
    assert_eq!(
        after.meta, before.meta,
        "metadata did not survive the drive"
    );
    assert_eq!(after.kind, before.kind);
    assert_eq!(after.state, before.state);
    assert_eq!(after.content_hash, before.content_hash);
}

/// The generation and snapshot id the catalog has recorded for the destination.
fn catalog_snapshot(fx: &Fixture) -> (u64, Option<String>) {
    let dst = locations::get(&fx.conn, "dst").unwrap();
    (dst.generation, dst.snapshot_id)
}

#[test]
fn a_second_run_against_an_agreeing_drive_takes_the_fast_path() {
    // The normal case, and the one that must cost nothing. Generations match and so do
    // the ids, so the catalog is left exactly as it was.
    let fx = Fixture::new("reconcile-insync");
    fx.write("a.txt", b"alpha");
    fx.run().unwrap();

    let before = catalog_snapshot(&fx);
    let rows_before = fx.row("a.txt").id;

    let second = fx.run().unwrap();
    assert_eq!(second.files_copied, 0);
    assert_eq!(catalog_snapshot(&fx), before);
    assert_eq!(
        fx.row("a.txt").id,
        rows_before,
        "the fast path rewrote rows it had no reason to"
    );
}

#[test]
fn a_drive_that_is_ahead_is_adopted_and_its_work_is_not_repeated() {
    // What a catalog restored from an older backup looks like, and the branch the whole
    // generation counter exists for. The drive still has every file; the catalog has
    // forgotten them. Re-copying 400 GB to rediscover what the drive already records is
    // exactly what the snapshot was written to avoid.
    let fx = Fixture::new("reconcile-adopt");
    fx.write("a.txt", b"alpha");
    fx.write("sub/b.txt", b"bravo");
    fx.run().unwrap();

    let flow = flows::get(&fx.conn, "nightly").unwrap();
    let dst = locations::get(&fx.conn, "dst").unwrap();
    fx.conn
        .execute("DELETE FROM files WHERE flow_id = ?1", [flow.id])
        .unwrap();
    nodh_index::store::locations::set_snapshot(&fx.conn, dst.id, 0, None).unwrap();

    let second = fx.run().unwrap();

    assert_eq!(
        second.files_copied, 0,
        "the drive's own record of these files was not believed"
    );
    assert_eq!(second.skipped, 3, "two files and the directory");
    assert_eq!(fx.row("a.txt").state, FileState::Copied);

    // Adopted the drive's numbers, not invented new ones.
    let (generation, id) = catalog_snapshot(&fx);
    assert_eq!(generation, drive_generation(&fx));
    assert!(id.is_some());
}

#[test]
fn a_drive_that_is_behind_is_left_alone_and_levelled_by_this_run() {
    // A run that died before it snapshotted. The local index is a superset of the
    // drive's picture, so there is nothing to adopt — the end-of-run snapshot is the
    // whole answer.
    let fx = Fixture::new("reconcile-behind");
    fx.write("a.txt", b"alpha");
    fx.run().unwrap();

    // Rewind the drive, keep the catalog.
    let mut manifest = nodh_index::location_file::read(&fx.dst()).unwrap();
    manifest.generation = 0;
    nodh_index::location_file::write(&fx.dst(), &manifest).unwrap();

    fx.write("b.txt", b"bravo");
    let second = fx.run().unwrap();

    assert_eq!(second.files_copied, 1);
    assert!(
        fx.row("a.txt").state == FileState::Copied,
        "the catalog's own rows were discarded over a drive that was behind"
    );
    // The run's snapshot bumped the drive from where it was, so the two agree again.
    assert_eq!(drive_generation(&fx), 1);
    assert_eq!(catalog_snapshot(&fx).0, 1);
}

#[test]
fn two_histories_at_the_same_generation_stop_the_run() {
    // Two machines backing up to one drive both reach generation 1 over content that has
    // nothing to do with each other. There is no rule that picks a winner without
    // throwing one side away, so nodh refuses instead of guessing.
    let fx = Fixture::new("reconcile-forked");
    fx.write("a.txt", b"alpha");
    fx.run().unwrap();

    let dst = locations::get(&fx.conn, "dst").unwrap();
    nodh_index::store::locations::set_snapshot(
        &fx.conn,
        dst.id,
        drive_generation(&fx),
        Some("written-somewhere-else"),
    )
    .unwrap();

    fx.write("b.txt", b"bravo");
    let err = fx.run().unwrap_err();

    assert_eq!(err.exit_code(), 2, "{err}");
    assert!(err.user_message().contains("nodh reindex"), "{err}");
    // Refused before anything was written, not part-way through.
    assert!(!fx.mirror("b.txt").exists());
}

#[test]
fn a_catalog_from_before_the_snapshot_id_is_not_treated_as_a_fork() {
    // Migration 0003 leaves `snapshot_id` NULL on every existing row. Refusing a run
    // over a schema upgrade would be a worse failure than the one the check guards
    // against, so an absent id on either side reads as "cannot compare".
    let fx = Fixture::new("reconcile-preid");
    fx.write("a.txt", b"alpha");
    fx.run().unwrap();

    let dst = locations::get(&fx.conn, "dst").unwrap();
    fx.conn
        .execute(
            "UPDATE locations SET snapshot_id = NULL WHERE id = ?1",
            [dst.id],
        )
        .unwrap();

    fx.write("b.txt", b"bravo");
    let summary = fx.run().unwrap();
    assert_eq!(summary.files_copied, 1);
}

#[test]
fn a_destination_with_no_snapshot_yet_has_nothing_to_reconcile() {
    let fx = Fixture::new("reconcile-fresh");
    fx.write("a.txt", b"alpha");

    let summary = fx.run().unwrap();

    assert_eq!(summary.files_copied, 1);
    assert_eq!(catalog_snapshot(&fx).0, 1, "the first run wrote the first");
}

#[test]
fn adopting_a_drive_replays_the_journal_on_top_of_the_snapshot() {
    // The two halves together. The snapshot is the drive's picture as of the last run
    // that finished; the journal is what the run after that got through before it died.
    // Adopting has to take both, or the catalog comes back one run stale.
    let fx = Fixture::new("reconcile-replay");
    fx.write("a.txt", b"alpha");
    fx.run().unwrap();

    // Suppress the next snapshot, so the second run's work exists only in the journal.
    let backup_path = nodh_index::location_file::snapshot_backup_path(&fx.dst());
    fs::remove_file(&backup_path).ok();
    fs::create_dir_all(backup_path.join("in-the-way")).unwrap();
    fx.write("later.txt", b"later");
    fx.run().unwrap();
    assert_eq!(journal_lines(&fx).len(), 1);

    // Unblock the rotation, then rewind the catalog behind the drive.
    fs::remove_dir_all(&backup_path).unwrap();
    let flow = flows::get(&fx.conn, "nightly").unwrap();
    let dst = locations::get(&fx.conn, "dst").unwrap();
    fx.conn
        .execute("DELETE FROM files WHERE flow_id = ?1", [flow.id])
        .unwrap();
    nodh_index::store::locations::set_snapshot(&fx.conn, dst.id, 0, None).unwrap();

    let third = fx.run().unwrap();

    assert_eq!(
        third.files_copied, 0,
        "the file that lived only in the journal was re-copied"
    );
    assert_eq!(fx.row("later.txt").state, FileState::Copied);
}

// ---------------------------------------------------------------------------
// M2d — mid-file resume, and what happens when the drive goes away.
// ---------------------------------------------------------------------------

/// A copy interval small enough to reach in a test, and larger than one read buffer so
/// the loop takes more than one pass at the file.
const TEST_CHECKPOINT: u64 = 1024 * 1024;

fn resumable_opts() -> Options {
    Options {
        checkpoint_bytes: Some(TEST_CHECKPOINT),
        // Mid-file resume is a property of the *copy* path, and the fixture puts source
        // and destination in one temp directory — so without this every one of these
        // tests clones instead, finishes instantly, and asserts about checkpoints a clone
        // never takes. That is correct behaviour and not what these tests are for.
        clone_files: false,
        ..Options::default()
    }
}

/// The files sitting in the destination's staging directory, inside its subfolders
/// or directly in it.
fn staging(fx: &Fixture) -> Vec<PathBuf> {
    staged_files(&fx.dst().join(".nodh").join("tmp"))
}

fn staged_files(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .map(|d| {
            d.flatten()
                .flat_map(|e| {
                    if e.path().is_dir() {
                        staged_files(&e.path())
                    } else {
                        vec![e.path()]
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Asks the run to stop the moment a copy in flight records its first checkpoint.
///
/// The deterministic stand-in for a Ctrl-C timed to land mid-file. Timing it by the clock
/// would make the test flaky on exactly the machines it matters on.
struct StopAtFirstCheckpoint<'a> {
    cancel: &'a Cancel,
    at: Vec<u64>,
}

impl backup::Observer for StopAtFirstCheckpoint<'_> {
    fn on(&mut self, event: &backup::Event<'_>) {
        if let backup::Event::Checkpoint { bytes_done, .. } = event {
            self.at.push(*bytes_done);
            // Twice: the first press finishes the file in flight, and finishing it is the
            // thing this test needs not to happen.
            self.cancel.request();
            self.cancel.request();
        }
    }
}

/// Replaces the destination root with a regular file as soon as the walk starts.
///
/// A deleted directory is not enough — `nodh` recreates `.nodh/tmp` on demand, which is
/// what makes it survive a destination someone tidied up. A file where the directory
/// belongs is a path that will not resolve however many times it is retried, which is
/// what an unmounted volume looks like from inside a run.
struct UnplugAtFirstEntry {
    dst: PathBuf,
    done: bool,
}

impl backup::Observer for UnplugAtFirstEntry {
    fn on(&mut self, event: &backup::Event<'_>) {
        if self.done || !matches!(event, backup::Event::Entry { .. }) {
            return;
        }
        self.done = true;
        fs::remove_dir_all(&self.dst).unwrap();
        fs::write(&self.dst, b"not a directory any more").unwrap();
    }
}

/// A body big enough to cross several checkpoints, and not compressible into a pattern
/// that would hide an off-by-one in the resume offset.
fn large_body(len: usize) -> Vec<u8> {
    (0..len)
        .map(|i| u8::try_from((i * 7 + i / 251) % 251).unwrap_or(0))
        .collect()
}

#[test]
fn a_run_stopped_mid_file_leaves_a_checkpoint_the_next_one_carries_on_from() {
    // The whole of M2d in one test. Stop a large copy at its first checkpoint, and the
    // next run must finish the file rather than start it again — with the same bytes an
    // uninterrupted run would have produced.
    let fx = Fixture::new("resume");
    let body = large_body(3 * 1024 * 1024 + 17);
    fx.write("big.bin", &body);

    let cancel = Cancel::new();
    let mut observer = StopAtFirstCheckpoint {
        cancel: &cancel,
        at: Vec::new(),
    };
    let stopped = backup::run(
        &fx.conn,
        "nightly",
        &resumable_opts(),
        &cancel,
        &mut observer,
    )
    .unwrap();

    assert!(stopped.interrupted);
    assert_eq!(stopped.files_copied, 0, "the file was never published");
    assert!(
        !fx.mirror("big.bin").exists(),
        "a half-copied file must not appear at the destination path"
    );

    // The row is the resume instruction: how far, and where the bytes are.
    let row = fx.row("big.bin");
    assert_eq!(row.state, FileState::Copying);
    assert_eq!(row.bytes_done, TEST_CHECKPOINT);
    let slot = row.staged_name.clone().expect("no staging slot recorded");

    let left = staging(&fx);
    assert_eq!(left.len(), 1, "the partial was thrown away: {left:?}");
    assert!(slot.ends_with(left[0].file_name().unwrap().to_str().unwrap()));
    assert_eq!(fs::metadata(&left[0]).unwrap().len(), row.bytes_done);

    let finished = fx.run_with(&resumable_opts()).unwrap();

    assert_eq!(finished.resumed, 1, "the file was copied from the start");
    assert_eq!(finished.files_copied, 1);
    assert_eq!(fs::read(fx.mirror("big.bin")).unwrap(), body);

    let done = fx.row("big.bin");
    assert_eq!(done.state, FileState::Copied);
    assert_eq!(done.bytes_done, 0, "the finished row still names a partial");
    assert_eq!(done.staged_name, None);
    assert_eq!(
        done.content_hash.as_deref(),
        Some(&blake3::hash(&body).as_bytes()[..]),
        "the prefix was not rehashed, so the recorded hash describes nothing"
    );
    assert!(staging(&fx).is_empty(), "staging was not cleaned up");

    // And the run after that has nothing left to do with it.
    assert_eq!(fx.run().unwrap().skipped, 1);
}

#[test]
fn a_source_that_changed_under_a_partial_is_copied_from_the_beginning() {
    // The failure this guards against is silent: appending today's bytes to a prefix
    // read from yesterday's file produces something that never existed, with a hash that
    // matches it and no error anywhere.
    let fx = Fixture::new("resume-moved");
    fx.write("big.bin", &large_body(3 * 1024 * 1024));

    let cancel = Cancel::new();
    let mut observer = StopAtFirstCheckpoint {
        cancel: &cancel,
        at: Vec::new(),
    };
    backup::run(
        &fx.conn,
        "nightly",
        &resumable_opts(),
        &cancel,
        &mut observer,
    )
    .unwrap();
    assert_eq!(fx.row("big.bin").bytes_done, TEST_CHECKPOINT);

    let replaced = large_body(2 * 1024 * 1024 + 5);
    fx.write("big.bin", &replaced);

    let summary = fx.run_with(&resumable_opts()).unwrap();

    assert_eq!(summary.resumed, 0, "a stale prefix was appended to");
    assert_eq!(fs::read(fx.mirror("big.bin")).unwrap(), replaced);
    assert_eq!(
        fx.row("big.bin").content_hash.as_deref(),
        Some(&blake3::hash(&replaced).as_bytes()[..])
    );
    assert!(
        staging(&fx).is_empty(),
        "the abandoned partial was left behind"
    );
}

#[test]
fn pruning_takes_the_orphans_and_leaves_the_partial() {
    // Both kinds of leftover in one staging directory. They are indistinguishable there;
    // only the index says which one a run is coming back for.
    let fx = Fixture::new("resume-prune");
    fx.write("big.bin", &large_body(3 * 1024 * 1024));

    let cancel = Cancel::new();
    let mut observer = StopAtFirstCheckpoint {
        cancel: &cancel,
        at: Vec::new(),
    };
    backup::run(
        &fx.conn,
        "nightly",
        &resumable_opts(),
        &cancel,
        &mut observer,
    )
    .unwrap();

    // Debris from a run that died before it ever checkpointed: same flow tag, no row.
    let flow = flows::get(&fx.conn, "nightly").unwrap();
    let orphan = fx
        .dst()
        .join(".nodh")
        .join("tmp")
        .join(format!("{}-99999-0", flow.flow.uuid));
    fs::write(&orphan, b"debris").unwrap();
    assert_eq!(staging(&fx).len(), 2);

    let summary = fx.run_with(&resumable_opts()).unwrap();

    assert!(!orphan.exists(), "the orphan survived the prune");
    assert_eq!(summary.resumed, 1, "the partial was pruned along with it");
}

#[test]
fn an_unplugged_drive_stops_the_run_and_keeps_what_it_copied() {
    // PLAN.md's acceptance test 3. The dangerous half is not the failed copy — it is the
    // end-of-run sweep, which would otherwise mark every entry the walk never reached as
    // gone from the source, on the strength of a drive that was not there to be walked.
    let fx = Fixture::new("unplug");
    fx.write("a.txt", b"alpha");
    fx.write("sub/b.txt", b"bravo");
    fx.run().unwrap();

    fx.write("c.txt", b"charlie");
    let mut observer = UnplugAtFirstEntry {
        dst: fx.dst(),
        done: false,
    };
    let summary = backup::run(
        &fx.conn,
        "nightly",
        &Options::default(),
        &Cancel::new(),
        &mut observer,
    )
    .unwrap();

    assert!(summary.destination_gone);
    assert!(summary.interrupted, "the sweep would have run");
    assert_eq!(summary.deleted, 0);

    let reported = summary.interruption().expect("the run reported no reason");
    assert_eq!(reported.exit_code(), 4, "{reported}");
    // The last two components only: Windows hands out the temp folder in its 8.3 short
    // form (`RUNNER~1`), and the message names the long form.
    let dst = fx.dst();
    let tail = Path::new(dst.parent().unwrap().file_name().unwrap()).join(dst.file_name().unwrap());
    assert!(
        reported.to_string().contains(&tail.display().to_string()),
        "the message does not name the drive: {reported}"
    );

    // What the earlier run copied is still recorded as copied. This is the assertion the
    // whole test exists for.
    assert_eq!(fx.row("a.txt").state, FileState::Copied);
    assert_eq!(fx.row("sub/b.txt").state, FileState::Copied);
}

/// Keeps the shape of the event stream: what arrived, in what order, and the numbers.
///
/// Names rather than the events themselves because `Event` borrows — holding one past the
/// call would need every field copied out, and what these tests are about is the sequence.
#[derive(Default)]
struct Recorder {
    names: Vec<&'static str>,
    progress: Vec<backup::Progress>,
    ended: Option<backup::Summary>,
}

impl backup::Observer for Recorder {
    fn on(&mut self, event: &backup::Event<'_>) {
        self.names.push(match event {
            backup::Event::RunStart { .. } => "run_start",
            backup::Event::Entry { .. } => "entry",
            backup::Event::Progress(p) => {
                self.progress.push(**p);
                "progress"
            }
            backup::Event::Checkpoint { .. } => "checkpoint",
            backup::Event::Failed { .. } => "failed",
            backup::Event::Deleted { .. } => "deleted",
            backup::Event::Stopping => "stopping",
            backup::Event::Snapshot { .. } => "snapshot",
            backup::Event::Reconciled(_) => "reconciled",
            backup::Event::Warn(_) => "warn",
            backup::Event::RunEnd { summary } => {
                self.ended = Some((*summary).clone());
                "run_end"
            }
            _ => "unknown",
        });
    }
}

#[test]
fn a_run_brackets_itself_with_a_start_and_an_end() {
    let fx = Fixture::new("bracket");
    fx.write("a.txt", b"alpha");
    fx.write("sub/b.txt", b"bravo");

    let mut rec = Recorder::default();
    let summary = backup::run(
        &fx.conn,
        "nightly",
        &Options::default(),
        &Cancel::new(),
        &mut rec,
    )
    .unwrap();

    assert_eq!(rec.names.first(), Some(&"run_start"));
    assert_eq!(rec.names.last(), Some(&"run_end"));
    assert_eq!(
        rec.names.iter().filter(|n| **n == "run_end").count(),
        1,
        "the end is said once: {:?}",
        rec.names
    );

    // The summary the caller gets and the one the stream carries are the same run.
    let ended = rec.ended.expect("no run_end carried a summary");
    assert_eq!(ended.files_copied, summary.files_copied);
    assert_eq!(ended.bytes_copied, summary.bytes_copied);
}

#[test]
fn a_run_that_fails_still_says_it_ended() {
    // The reason `run_end` is emitted from both arms. A consumer told only about the
    // error is told nothing about the files that were copied before it.
    let fx = Fixture::new("endonfail");
    fx.write("a.txt", b"alpha");
    let flow = flows::get(&fx.conn, "nightly").unwrap();
    let _held = nodh_engine::runlock::acquire(&fx.conn, &flow.dst, &flow.flow, "laptop").unwrap();

    let mut rec = Recorder::default();
    let err = backup::run(
        &fx.conn,
        "nightly",
        &Options::default(),
        &Cancel::new(),
        &mut rec,
    )
    .unwrap_err();

    assert_eq!(err.exit_code(), 2, "{err}");
    assert_eq!(rec.names.first(), Some(&"run_start"));
    assert_eq!(rec.names.last(), Some(&"run_end"));
}

#[test]
fn only_the_last_progress_of_a_run_claims_to_know_the_total() {
    let fx = Fixture::new("progress");
    fx.write("a.txt", b"alpha");
    fx.write("sub/b.txt", b"bravo");

    let mut rec = Recorder::default();
    let summary = backup::run(
        &fx.conn,
        "nightly",
        &Options::default(),
        &Cancel::new(),
        &mut rec,
    )
    .unwrap();

    let (last, rest) = rec.progress.split_last().expect("no progress was reported");
    assert!(
        rest.iter().all(|p| !p.total_known),
        "a walk in progress cannot know its own total: {rest:?}"
    );
    assert!(last.total_known, "the final line never said so");

    assert_eq!(last.files_done, summary.considered());
    assert_eq!(last.files_known, last.files_done);
    assert_eq!(last.bytes_done, summary.bytes_copied);
    assert_eq!(last.bytes_known, summary.bytes_copied);

    // Monotonic. A bar that goes backwards is worse than no bar.
    for pair in rec.progress.windows(2) {
        assert!(
            pair[1].files_done >= pair[0].files_done && pair[1].bytes_done >= pair[0].bytes_done,
            "progress went backwards: {:?} then {:?}",
            pair[0],
            pair[1]
        );
    }
}

#[test]
fn a_run_that_copies_nothing_reports_no_bytes_to_copy() {
    // `bytes_known` is what the run has to write, not the size of the source. The second
    // run of an unchanged tree has to write nothing, and a bar over it must not fill.
    let fx = Fixture::new("nothingtodo");
    fx.write("a.txt", b"alpha");
    fx.run().unwrap();

    let mut rec = Recorder::default();
    backup::run(
        &fx.conn,
        "nightly",
        &Options::default(),
        &Cancel::new(),
        &mut rec,
    )
    .unwrap();

    let last = rec.progress.last().expect("no progress was reported");
    assert_eq!(last.bytes_known, 0);
    assert_eq!(last.bytes_done, 0);
    assert!(last.files_done > 0, "the entries were still walked");
}

#[test]
fn a_large_file_reports_progress_before_it_finishes() {
    // The case the whole `Tally` exists for: one 40 GB file is one entry, and without a
    // mid-file signal a bar sits still for the length of it.
    // Bigger than one read buffer, so the copy loop takes several passes and can report
    // between them. A file that fits in one buffer reaches its only checkpoint at the
    // last byte, which is not mid-file progress however small the interval is set.
    let fx = Fixture::new("midfileprogress");
    let body = large_body(usize::try_from(TEST_CHECKPOINT).unwrap() * 3);
    fx.write("big.bin", &body);

    let mut rec = Recorder::default();
    backup::run(
        &fx.conn,
        "nightly",
        &resumable_opts(),
        &Cancel::new(),
        &mut rec,
    )
    .unwrap();

    let during: Vec<u64> = rec
        .progress
        .iter()
        .map(|p| p.bytes_done)
        .filter(|b| *b > 0 && *b < body.len() as u64)
        .collect();
    assert!(
        !during.is_empty(),
        "no progress arrived between the first byte and the last: {:?}",
        rec.progress
    );
}

// ---------------------------------------------------------------------------
// M3c — the copier pool.
// ---------------------------------------------------------------------------

#[test]
fn writers_1_and_writers_8_produce_the_same_tree_and_the_same_hashes() {
    // The property the pool turns on: how many threads moved the bytes must not be
    // visible in what landed. Same shape as the clone-vs-copy comparison this mirrors.
    let single = Fixture::new("writers1");
    let many = Fixture::new("writers8");
    for fx in [&single, &many] {
        for i in 0..12 {
            fx.write(&format!("f{i:02}.bin"), &large_body(50_000 + i * 37));
        }
        fx.write("sub/nested.txt", b"nested");
    }

    let one = single
        .run_with(&Options {
            clone_files: false,
            writers: Some(1),
            ..Options::default()
        })
        .unwrap();
    let eight = many
        .run_with(&Options {
            clone_files: false,
            writers: Some(8),
            ..Options::default()
        })
        .unwrap();

    assert_eq!(one.files_copied, eight.files_copied);
    assert_eq!(one.bytes_copied, eight.bytes_copied);
    assert_eq!(one.failed, 0);
    assert_eq!(eight.failed, 0);

    for i in 0..12 {
        let rel = format!("f{i:02}.bin");
        assert_eq!(
            fs::read(single.mirror(&rel)).unwrap(),
            fs::read(many.mirror(&rel)).unwrap(),
            "{rel} differs between writers=1 and writers=8"
        );
        assert_eq!(
            single.row(&rel).content_hash,
            many.row(&rel).content_hash,
            "{rel} was hashed differently under different pool sizes"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_hardlink_cluster_still_links_when_other_files_are_racing_it_through_the_pool() {
    // The reason hardlink-cluster members are never dispatched to the pool (see
    // `process_file`'s doc): a primary whose row is still being written by a worker must
    // not lose the race against its own second path, which this gives every chance to
    // happen by surrounding the pair with plenty of ordinary files for the pool to be
    // busy with at the same moment.
    let fx = Fixture::new("hardlinkrace");
    for i in 0..20 {
        fx.write(&format!("busy{i:02}.bin"), &large_body(80_000 + i * 91));
    }
    let first = fx.write("shared/a.bin", &large_body(120_000));
    fs::hard_link(&first, fx.src().join("shared/b.bin")).unwrap();

    let summary = fx
        .run_with(&Options {
            clone_files: false,
            writers: Some(8),
            ..Options::default()
        })
        .unwrap();

    assert_eq!(summary.hardlinks, 1, "the second path was not linked");
    assert_eq!(
        fs::symlink_metadata(fx.mirror("shared/a.bin"))
            .unwrap()
            .ino(),
        fs::symlink_metadata(fx.mirror("shared/b.bin"))
            .unwrap()
            .ino(),
        "the two paths do not share an inode at the destination"
    );
}

#[test]
fn several_writers_cancelled_mid_run_leave_no_torn_files() {
    // The plan's own worry about the pool: several large files in flight across workers
    // when an operator's second Ctrl-C lands. Every one must either finish clean or leave
    // a resumable checkpoint whose staged bytes match what its row claims — never a
    // destination file at its final path, and never a staged one shorter than recorded.
    let fx = Fixture::new("poolcancel");
    let body = large_body(3 * 1024 * 1024 + 17);
    for i in 0..6 {
        fx.write(&format!("f{i}.bin"), &body);
    }

    let cancel = Cancel::new();
    let mut observer = StopAtFirstCheckpoint {
        cancel: &cancel,
        at: Vec::new(),
    };
    let opts = Options {
        writers: Some(4),
        ..resumable_opts()
    };
    let stopped = backup::run(&fx.conn, "nightly", &opts, &cancel, &mut observer).unwrap();

    assert!(stopped.interrupted);

    let flow = flows::get(&fx.conn, "nightly").unwrap();
    for i in 0..6 {
        let rel = format!("f{i}.bin");
        assert!(
            !fx.mirror(&rel).exists(),
            "{rel}: a half-copied file must not appear at the destination path"
        );
        // Three legitimate outcomes for a pooled file caught by a shared, global
        // cancel token: it finished before the signal reached it (not tested here,
        // `resumable_opts` and a same-temp-dir fixture make that vanishingly rare, but
        // not impossible); it reached a checkpoint and was recorded `Copying`; or it
        // was interrupted before its first checkpoint, which leaves no row at all — see
        // `step`'s `Interrupted` arm: "it is not a failure to record, it is work that
        // was never finished."
        let Some(row) = files::get_by_rel_path(&fx.conn, flow.id, Path::new(&rel)).unwrap() else {
            continue;
        };
        if row.state == FileState::Copying {
            let slot = row.staged_name.clone().expect("no staging slot recorded");
            let staged = staging(&fx)
                .into_iter()
                .find(|p| slot.ends_with(p.file_name().unwrap().to_str().unwrap()))
                .unwrap_or_else(|| panic!("{rel}: staged slot {slot} not found on disk"));
            assert_eq!(
                fs::metadata(&staged).unwrap().len(),
                row.bytes_done,
                "{rel}: staged bytes do not match the row's own claim"
            );
        }
    }

    // And a second run finishes every one of them, byte for byte. Not necessarily all
    // six by resuming: under enough contention a file can complete before the shared
    // cancel token reaches it in the first run at all, in which case this run's diff
    // finds it already correct and skips it rather than resuming it — still accounted
    // for, just by a different counter.
    let finished = fx.run_with(&resumable_opts()).unwrap();
    assert_eq!(finished.files_copied + finished.skipped, 6);
    for i in 0..6 {
        assert_eq!(
            fs::read(fx.mirror(&format!("f{i}.bin"))).unwrap(),
            body,
            "f{i}.bin did not resume to the same bytes"
        );
    }
}

#[test]
fn a_flow_that_already_shares_its_folder_refuses_to_run() {
    let fx = Fixture::new("legacy-overlap");
    fx.write("a.txt", b"a");
    let other = fx.root.join("other");
    fs::create_dir_all(&other).unwrap();
    locations::add(
        &fx.conn,
        &locations::AddRequest {
            path: other,
            name: Some("other".to_owned()),
            kind: nodh_core::LocationKind::Local,
            s3: None,
        },
    )
    .unwrap();
    // Written straight to the catalog, as a flow added before `flow add` checked for
    // overlap: it mirrors into the same folder as `nightly`.
    let src = nodh_index::store::locations::require_by_name(&fx.conn, "other").unwrap();
    let dst = nodh_index::store::locations::require_by_name(&fx.conn, "dst").unwrap();
    nodh_index::store::flows::insert(
        &fx.conn,
        &nodh_core::Flow {
            uuid: "legacy".to_owned(),
            name: "legacy".to_owned(),
            src_id: src.id,
            dst_id: dst.id,
            dest_prefix: PathBuf::from("nightly"),
            excludes: Vec::new(),
            created_at: "2026-01-01T00:00:00Z".to_owned(),
        },
    )
    .unwrap();

    let err = fx.run().unwrap_err().to_string();
    assert!(err.contains("overlaps flow 'legacy'"), "{err}");
    assert!(err.contains("Remove one of the two flows"), "{err}");
    assert!(!fx.mirror("a.txt").exists());
}
