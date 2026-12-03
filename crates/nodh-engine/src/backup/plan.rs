//! The diff: what to do about one walked entry.
//!
//! Pure — no filesystem, no database, no clock. It takes what the walk saw and what the
//! index remembers and returns a decision. That is deliberate: this is the code that
//! decides whether a file gets backed up, and every interesting failure mode of a
//! backup tool is a wrong answer here. It should be testable without a disk.
//!
//! # The cache key
//!
//! Change detection keys on **`ctime`**, not `mtime`. `ctime` is kernel-controlled and
//! cannot be set from userspace; `mtime` can be, by `touch -t`, unzip, installers and
//! rsync. A tool keyed on `mtime` silently skips files those touched, forever — the
//! failure mode where the backup completes, reports success, and does not contain the
//! file.

use super::copy::Resume;
use nodh_core::meta::{Entry, EntryKind, FileState, Meta};
use nodh_index::FileRow;

/// Which fields change detection compares.
///
/// Borg had to add this after the fact and so did every tool that started with one
/// hard-coded answer. Network mounts and some FUSE filesystems hand out a fresh inode
/// number on every mount, which makes the default report every file as changed on every
/// run; the narrower keys are the escape hatch, and `Disabled` is the "I do not trust
/// any of it, copy everything" setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CacheKey {
    /// `ctime`, inode and size. The default, and the only safe one.
    #[default]
    CtimeInodeSize,
    /// `mtime` and size. Faster to satisfy, and wrong whenever `mtime` was set by hand.
    MtimeSize,
    /// Size alone. Misses every edit that does not change the length.
    Size,
    /// Compare nothing; copy everything, every run.
    Disabled,
}

/// Knobs that change what counts as a change.
#[derive(Debug, Clone, Copy, Default)]
pub struct DiffOpts {
    /// Which fields to compare.
    pub cache_key: CacheKey,
    /// Ignore the inode number even when the cache key includes it.
    pub ignore_inode: bool,
}

/// What the run should do about one entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Nothing to do; the destination already matches.
    Skip,
    /// Not tracked yet.
    New,
    /// Tracked, and the content key says it changed.
    Changed,
    /// Tracked, but it is a different kind of thing than it was.
    Replace,
    /// Content matches; permissions, ownership, flags or attributes do not.
    MetaOnly,
    /// A previous run left this incomplete or failed.
    Retry,
}

impl Action {
    /// Whether this action has to read the source file's bytes.
    #[must_use]
    pub fn needs_bytes(self) -> bool {
        matches!(
            self,
            Self::New | Self::Changed | Self::Replace | Self::Retry
        )
    }

    /// Short label for `nodh diff` and for log lines.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Skip => "skip",
            Self::New => "new",
            Self::Changed => "changed",
            Self::Replace => "replace",
            Self::MetaOnly => "meta",
            Self::Retry => "retry",
        }
    }
}

/// Decides what to do about `entry`, given whatever the index holds for its path.
///
/// The order of the checks is the order of certainty: a kind change is unambiguous, a
/// content change is nearly so, and metadata is the fallback. Skipping is last, so
/// anything unaccounted for gets copied rather than ignored.
#[must_use]
pub fn decide(entry: &Entry, previous: Option<&FileRow>, opts: &DiffOpts) -> Action {
    let Some(previous) = previous else {
        return Action::New;
    };

    if previous.kind != entry.kind {
        return Action::Replace;
    }

    // `Copied` is the terminal success state for M1 through M3. `Verified` needs a
    // read-back of the destination and a hash comparison, which is M4's `nodh verify`, so
    // nothing before then ever sets it.
    //
    // PLAN.md's original rule was `state != verified -> resume`. Taken literally that
    // re-copies every file on every run forever, because the state it waits for is one
    // no code path produces. This is the corrected rule.
    if !matches!(previous.state, FileState::Copied | FileState::Verified) {
        return Action::Retry;
    }

    // A directory's size and mtime change whenever a child is written, so comparing
    // them would report every directory as changed on every run. Directories have no
    // content of their own; the metadata comparison below is the whole question, and
    // the end-of-run pass reapplies their timestamps regardless.
    let content = entry.kind != EntryKind::Dir;

    // Anything that describes the bytes directly. Unambiguous: if the size or the
    // modification time moved, the content moved.
    if content && bytes_changed(&entry.meta, &previous.meta, *opts) {
        return Action::Changed;
    }

    // Belt and braces. Repointing a symlink means unlinking and recreating it, which
    // changes the inode and the ctime, so the checks around this one already catch it —
    // unless the cache key was narrowed to something that looks at neither.
    if entry.kind == EntryKind::Symlink && entry.link_target != previous.link_target {
        return Action::Changed;
    }

    // The bytes look untouched but `ctime` may have moved. On macOS every `chmod`,
    // `chown` and `setxattr` bumps it, and so does the OS when it stamps
    // `com.apple.provenance` onto a file after the first backup. Checking the metadata
    // *before* falling back to `ctime` is what makes a `chmod -R` cost a metadata pass
    // rather than a full re-copy of the tree.
    //
    // The gap this leaves, stated plainly: a file whose contents changed, whose size
    // stayed identical, whose `mtime` was forged back, *and* whose permissions or
    // attributes also changed, is treated as metadata-only and its new bytes are
    // missed. Every part of that has to happen at once. The threat the `ctime` key
    // exists for — an editor or an unzip that restores `mtime` — does not touch
    // permissions, so it still lands in the branch below.
    if entry.meta.meta_differs_from(&previous.meta) {
        return Action::MetaOnly;
    }

    // `ctime` moved and nothing visible explains it. Copy: an unexplained change is
    // exactly the case that must not be skipped.
    if content && content_changed(&entry.meta, &previous.meta, *opts) {
        return Action::Changed;
    }

    Action::Skip
}

/// Whether the partial copy the index remembers can still be continued.
///
/// Appending today's bytes onto a prefix read yesterday is only sound if the file has not
/// moved in between, so the comparison is the strictest one available — not the run's
/// configured cache key. `--files-cache=size` exists so an operator can accept a *skip*
/// they are not certain about; accepting a *splice* on the same evidence would produce a
/// file that is half one version and half another, with a hash that matches neither and no
/// error anywhere. A wrong answer here is silent corruption, and the cost of being strict
/// is one re-copy.
///
/// [`decide`] needs no equivalent: a `Copying` row is already `Action::Retry`, which copies
/// the file either way. This only decides where that copy starts.
#[must_use]
pub fn resumable<'a>(entry: &Entry, previous: Option<&'a FileRow>) -> Option<Resume<'a>> {
    let previous = previous?;
    if previous.state != FileState::Copying || entry.kind != EntryKind::File {
        return None;
    }

    let staged_name = previous.staged_name.as_deref()?;
    // Nothing durable, nothing to resume — and a zero offset would make `bytes_done > 0`
    // the only thing standing between an empty staging slot and being appended to.
    if previous.bytes_done == 0 || previous.bytes_done > entry.meta.size {
        return None;
    }

    if entry.meta.differs_from(&previous.meta, false) {
        return None;
    }

    Some(Resume {
        staged_name,
        bytes_done: previous.bytes_done,
    })
}

/// Whether the fields that describe the bytes themselves moved.
///
/// The content key minus `ctime`. `ctime` also moves for reasons that have nothing to
/// do with the bytes, so it is checked separately, after the metadata comparison.
fn bytes_changed(current: &Meta, previous: &Meta, opts: DiffOpts) -> bool {
    match opts.cache_key {
        CacheKey::CtimeInodeSize => {
            current.size != previous.size
                || current.mtime_ns != previous.mtime_ns
                || (!opts.ignore_inode && current.ino != previous.ino)
        }
        CacheKey::MtimeSize => {
            current.size != previous.size || current.mtime_ns != previous.mtime_ns
        }
        CacheKey::Size => current.size != previous.size,
        CacheKey::Disabled => true,
    }
}

/// Whether the full content key, `ctime` included, says the bytes are not what they were.
fn content_changed(current: &Meta, previous: &Meta, opts: DiffOpts) -> bool {
    match opts.cache_key {
        CacheKey::CtimeInodeSize => current.differs_from(previous, opts.ignore_inode),
        // The narrower keys do not look at `ctime` at all, so they have nothing to add
        // beyond what `bytes_changed` already decided.
        _ => bytes_changed(current, previous, opts),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodh_core::meta::Meta;
    use std::path::{Path, PathBuf};

    fn meta() -> Meta {
        Meta {
            size: 100,
            mtime_ns: 1_000_000_000,
            ctime_ns: 2_000_000_000,
            btime_ns: Some(500),
            atime_ns: 3_000_000_000,
            mode: 0o100_644,
            uid: 501,
            gid: 20,
            flags: 0,
            dev: 1,
            ino: 42,
            nlink: 1,
            xattrs: Vec::new(),
            acl: None,
            win_attrs: None,
        }
    }

    fn entry(kind: EntryKind, meta: Meta) -> Entry {
        Entry {
            rel_path: PathBuf::from("a.txt"),
            kind,
            meta,
            link_target: None,
        }
    }

    fn row(kind: EntryKind, meta: Meta, state: FileState) -> FileRow {
        FileRow {
            id: 1,
            flow_id: 1,
            rel_path: PathBuf::from("a.txt"),
            kind,
            meta,
            link_target: None,
            hardlink_of: None,
            meta_offloaded: false,
            content_hash: None,
            state,
            bytes_done: 0,
            staged_name: None,
            last_run_id: Some(1),
            error: None,
            state_changed_at: None,
        }
    }

    fn decide_default(entry: &Entry, previous: Option<&FileRow>) -> Action {
        decide(entry, previous, &DiffOpts::default())
    }

    #[test]
    fn an_untracked_path_is_new() {
        assert_eq!(
            decide_default(&entry(EntryKind::File, meta()), None),
            Action::New
        );
    }

    #[test]
    fn an_unchanged_copied_file_is_skipped() {
        // The test this whole module exists for. PLAN.md's rule was
        // `state != verified -> resume`, and nothing in M1 through M3 ever sets
        // `verified` - so taken literally, every file re-copies on every run, forever.
        // A backup that copies the whole disk every night is not incremental.
        let previous = row(EntryKind::File, meta(), FileState::Copied);
        assert_eq!(
            decide_default(&entry(EntryKind::File, meta()), Some(&previous)),
            Action::Skip
        );
    }

    #[test]
    fn an_mtime_lie_is_still_detected() {
        // The scenario the ctime key exists for: contents change, then `touch -t`
        // restores the original mtime. An mtime-keyed tool skips this file forever and
        // reports the backup as complete.
        let previous = row(EntryKind::File, meta(), FileState::Copied);
        let mut lying = meta();
        lying.ctime_ns += 1; // the kernel bumped it; mtime and size are unchanged

        assert_eq!(
            decide_default(&entry(EntryKind::File, lying), Some(&previous)),
            Action::Changed
        );
    }

    #[test]
    fn a_narrower_cache_key_misses_the_mtime_lie_as_documented() {
        // Not a bug - the point of the flag. Recorded so the trade is visible: asking
        // for `mtime,size` is asking to miss exactly this.
        let previous = row(EntryKind::File, meta(), FileState::Copied);
        let mut lying = meta();
        lying.ctime_ns += 1;

        let opts = DiffOpts {
            cache_key: CacheKey::MtimeSize,
            ignore_inode: false,
        };
        assert_eq!(
            decide(&entry(EntryKind::File, lying), Some(&previous), &opts),
            Action::Skip
        );
    }

    #[test]
    fn a_size_change_is_caught_by_every_cache_key() {
        let previous = row(EntryKind::File, meta(), FileState::Copied);
        let mut bigger = meta();
        bigger.size += 1;

        for cache_key in [
            CacheKey::CtimeInodeSize,
            CacheKey::MtimeSize,
            CacheKey::Size,
        ] {
            let opts = DiffOpts {
                cache_key,
                ignore_inode: false,
            };
            assert_eq!(
                decide(
                    &entry(EntryKind::File, bigger.clone()),
                    Some(&previous),
                    &opts
                ),
                Action::Changed,
                "{cache_key:?} missed a size change"
            );
        }
    }

    #[test]
    fn ignore_inode_suppresses_only_the_inode_check() {
        // Network mounts and some FUSE filesystems hand out a fresh inode on every
        // mount, which otherwise reports every file as changed on every run.
        let previous = row(EntryKind::File, meta(), FileState::Copied);
        let mut remounted = meta();
        remounted.ino = 999;

        assert_eq!(
            decide_default(&entry(EntryKind::File, remounted.clone()), Some(&previous)),
            Action::Changed
        );

        let opts = DiffOpts {
            cache_key: CacheKey::CtimeInodeSize,
            ignore_inode: true,
        };
        assert_eq!(
            decide(&entry(EntryKind::File, remounted), Some(&previous), &opts),
            Action::Skip
        );
    }

    #[test]
    fn a_disabled_cache_copies_everything() {
        let previous = row(EntryKind::File, meta(), FileState::Copied);
        let opts = DiffOpts {
            cache_key: CacheKey::Disabled,
            ignore_inode: false,
        };
        assert_eq!(
            decide(&entry(EntryKind::File, meta()), Some(&previous), &opts),
            Action::Changed
        );
    }

    #[test]
    fn a_permission_change_reapplies_metadata_without_re_reading_the_bytes() {
        // A real chmod bumps ctime as well as the mode, which is exactly why the
        // metadata comparison has to come before the ctime fallback. Without that
        // order, `chmod -R` on a home directory re-copies every byte of it.
        let previous = row(EntryKind::File, meta(), FileState::Copied);
        let mut chmodded = meta();
        chmodded.mode = 0o100_600;
        chmodded.ctime_ns += 1;

        assert_eq!(
            decide_default(&entry(EntryKind::File, chmodded), Some(&previous)),
            Action::MetaOnly
        );
    }

    #[test]
    fn an_os_written_xattr_does_not_trigger_a_full_re_copy() {
        // macOS stamps com.apple.provenance onto files after the fact, which bumps
        // ctime and changes the attributes while leaving the bytes alone. Under a
        // ctime-first rule the whole tree re-copies on the run after the first one.
        let previous = row(EntryKind::File, meta(), FileState::Copied);
        let mut tagged = meta();
        tagged
            .xattrs
            .push(("com.apple.provenance".to_owned(), b"\x01\x02".to_vec()));
        tagged.ctime_ns += 1;

        assert_eq!(
            decide_default(&entry(EntryKind::File, tagged), Some(&previous)),
            Action::MetaOnly
        );
    }

    #[test]
    fn an_unexplained_ctime_bump_is_copied_rather_than_skipped() {
        // ctime moved and nothing else did. Something happened to this inode that the
        // stat fields cannot account for, and an unexplained change is precisely the
        // case that must not be skipped. This is the mtime-lie test's sibling.
        let previous = row(EntryKind::File, meta(), FileState::Copied);
        let mut nudged = meta();
        nudged.ctime_ns += 1;

        assert_eq!(
            decide_default(&entry(EntryKind::File, nudged), Some(&previous)),
            Action::Changed
        );
    }

    #[test]
    fn a_size_change_wins_over_a_metadata_change() {
        // Both moved. The bytes are the thing that matters; treating this as
        // metadata-only would skip real content.
        let previous = row(EntryKind::File, meta(), FileState::Copied);
        let mut both = meta();
        both.size += 1;
        both.mode = 0o100_600;
        both.ctime_ns += 1;

        assert_eq!(
            decide_default(&entry(EntryKind::File, both), Some(&previous)),
            Action::Changed
        );
    }

    #[test]
    fn a_path_that_changed_kind_is_replaced() {
        // `notes` was a file yesterday and is a directory today. Copying bytes over a
        // directory, or leaving the old file in place, are both wrong.
        let previous = row(EntryKind::File, meta(), FileState::Copied);
        assert_eq!(
            decide_default(&entry(EntryKind::Dir, meta()), Some(&previous)),
            Action::Replace
        );
    }

    #[test]
    fn a_failed_or_partial_entry_is_retried() {
        for state in [
            FileState::Pending,
            FileState::Copying,
            FileState::Failed,
            FileState::DeletedFromSource,
        ] {
            let previous = row(EntryKind::File, meta(), state);
            assert_eq!(
                decide_default(&entry(EntryKind::File, meta()), Some(&previous)),
                Action::Retry,
                "{state:?} was not retried"
            );
        }
    }

    /// A row mid-copy: `bytes` of it staged in a slot, with the metadata it was read from.
    fn partial(meta: Meta, bytes: u64) -> FileRow {
        FileRow {
            bytes_done: bytes,
            staged_name: Some("tmp/uuid-1-0".to_owned()),
            ..row(EntryKind::File, meta, FileState::Copying)
        }
    }

    #[test]
    fn a_partial_of_an_unchanged_file_resumes_where_it_stopped() {
        let previous = partial(meta(), 64);
        let found = resumable(&entry(EntryKind::File, meta()), Some(&previous))
            .expect("an untouched source should resume");
        assert_eq!(found.staged_name, "tmp/uuid-1-0");
        assert_eq!(found.bytes_done, 64);
    }

    #[test]
    fn a_source_that_moved_at_all_is_copied_from_the_beginning() {
        // Every one of these means the prefix in staging came from a different file than
        // the one being read now. Appending to it would splice two versions together and
        // stamp a hash on the result that matches neither.
        let mut bigger = meta();
        bigger.size += 1;
        let mut touched = meta();
        touched.mtime_ns += 1;
        let mut replaced = meta();
        replaced.ino += 1;
        let mut chmodded = meta();
        chmodded.ctime_ns += 1;

        for (name, moved) in [
            ("size", bigger),
            ("mtime", touched),
            ("inode", replaced),
            ("ctime", chmodded),
        ] {
            let previous = partial(meta(), 64);
            assert!(
                resumable(&entry(EntryKind::File, moved), Some(&previous)).is_none(),
                "a changed {name} was resumed anyway"
            );
        }
    }

    #[test]
    fn a_narrowed_cache_key_does_not_loosen_what_may_be_resumed() {
        // `--files-cache=size` lets an operator accept a skip they are not certain about.
        // A splice on the same evidence is not the same bargain: a wrong skip leaves an
        // old file on the drive, a wrong splice writes a file that never existed.
        let mut forged = meta();
        forged.mtime_ns -= 86_400_000_000_000;
        let previous = partial(meta(), 64);

        assert_eq!(
            decide(
                &entry(EntryKind::File, forged.clone()),
                Some(&previous),
                &DiffOpts {
                    cache_key: CacheKey::Size,
                    ignore_inode: true,
                },
            ),
            Action::Retry
        );
        assert!(resumable(&entry(EntryKind::File, forged), Some(&previous)).is_none());
    }

    #[test]
    fn there_is_nothing_to_resume_without_a_slot_and_an_offset() {
        let no_slot = FileRow {
            staged_name: None,
            ..partial(meta(), 64)
        };
        assert!(resumable(&entry(EntryKind::File, meta()), Some(&no_slot)).is_none());

        // A slot with nothing durable in it. Resuming from zero would be a fresh copy
        // into a reused file, which is the same thing with more ways to be wrong.
        let empty = partial(meta(), 0);
        assert!(resumable(&entry(EntryKind::File, meta()), Some(&empty)).is_none());

        // A finished row still holding a slot name should never happen — `upsert` clears
        // both together — but if it did, the file is published and there is nothing to add.
        let done = FileRow {
            state: FileState::Copied,
            ..partial(meta(), 64)
        };
        assert!(resumable(&entry(EntryKind::File, meta()), Some(&done)).is_none());

        assert!(resumable(&entry(EntryKind::File, meta()), None).is_none());
    }

    #[test]
    fn an_offset_past_the_end_of_the_source_is_refused() {
        // Only reachable through a corrupt or hand-edited row, and the answer has to be
        // "copy it again" rather than an append that runs off the end of the file.
        let previous = partial(meta(), meta().size + 1);
        assert!(resumable(&entry(EntryKind::File, meta()), Some(&previous)).is_none());
    }

    #[test]
    fn a_file_that_came_back_after_being_deleted_is_copied_again() {
        // The row says DeletedFromSource and the walk just found it. Treating that as
        // "already have it" would leave the destination holding whatever was there
        // before, which may be nothing.
        let previous = row(EntryKind::File, meta(), FileState::DeletedFromSource);
        assert!(decide_default(&entry(EntryKind::File, meta()), Some(&previous)).needs_bytes());
    }

    #[test]
    fn a_directory_is_never_reported_as_content_changed() {
        // A directory's size and mtime change whenever a child is written. Comparing
        // them would report every directory as changed on every run.
        let previous = row(EntryKind::Dir, meta(), FileState::Copied);
        let mut busy = meta();
        busy.size += 4096;
        busy.mtime_ns += 1_000_000_000;
        busy.ctime_ns += 1_000_000_000;

        assert_eq!(
            decide_default(&entry(EntryKind::Dir, busy), Some(&previous)),
            Action::Skip
        );
    }

    #[test]
    fn a_directory_whose_permissions_changed_is_metadata_only() {
        let previous = row(EntryKind::Dir, meta(), FileState::Copied);
        let mut locked = meta();
        locked.mode = 0o040_700;

        assert_eq!(
            decide_default(&entry(EntryKind::Dir, locked), Some(&previous)),
            Action::MetaOnly
        );
    }

    #[test]
    fn a_repointed_symlink_is_copied_even_under_a_narrow_cache_key() {
        let mut previous = row(EntryKind::Symlink, meta(), FileState::Copied);
        previous.link_target = Some(PathBuf::from("old-target"));

        let mut moved = entry(EntryKind::Symlink, meta());
        moved.link_target = Some(PathBuf::from("new-target"));

        let opts = DiffOpts {
            cache_key: CacheKey::Size,
            ignore_inode: false,
        };
        assert_eq!(decide(&moved, Some(&previous), &opts), Action::Changed);
    }

    #[test]
    fn only_the_byte_copying_actions_report_needing_bytes() {
        assert!(Action::New.needs_bytes());
        assert!(Action::Changed.needs_bytes());
        assert!(Action::Replace.needs_bytes());
        assert!(Action::Retry.needs_bytes());
        assert!(!Action::Skip.needs_bytes());
        assert!(!Action::MetaOnly.needs_bytes());
    }

    #[test]
    fn labels_are_stable_because_scripts_grep_for_them() {
        assert_eq!(Action::New.label(), "new");
        assert_eq!(Action::MetaOnly.label(), "meta");
        assert_eq!(
            decide_default(&entry(EntryKind::File, meta()), None).label(),
            "new"
        );
        let _ = Path::new("");
    }
}
