//! `nodh restore <flow> --to <dir>` — replays a flow's files, including metadata the
//! destination could not store natively, into an arbitrary directory.
//!
//! It writes no journal entry and no destination snapshot: this is read-the-catalog,
//! read-the-destination, write-to-`--to`, in that order. Actual restores still record
//! operation history in `nodh.sqlite` so users can see when recovery work happened.

use crate::meta_report::LostMeta;
use crate::{backend, flows, host, runlock};
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use nodh_core::{Cancel, EntryKind, FileState, Meta, MetaLoss, NodhError, Result, Sink, time};
use nodh_index::store::files;
use nodh_index::store::runs;
use nodh_index::{Connection, FileRow};
use std::cmp::Reverse;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// A read is made and hashed in chunks this large — matches [`crate::verify`]'s.
const BUFFER_BYTES: usize = 1024 * 1024;

/// How a restore should behave.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// `--path` globs; empty means "everything eligible".
    pub paths: Vec<String>,
    /// Report what would be restored without writing anything.
    pub dry_run: bool,
    /// What to do when a path already exists under `--to`.
    pub on_conflict: ConflictPolicy,
}

/// What restore should do when the target tree already contains a selected path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConflictPolicy {
    /// Leave existing target paths alone and report those entries as skipped.
    #[default]
    Skip,
    /// Replace existing target paths with the backed-up entry.
    Overwrite,
}

/// What a restore did.
#[derive(Debug, Clone, Default)]
pub struct Summary {
    /// The flow that was restored.
    pub flow: String,
    /// Where it was restored to.
    pub into: PathBuf,
    /// Directories, files and symlinks written.
    pub restored: u64,
    /// Bytes of file content written.
    pub bytes_restored: u64,
    /// Rows not in a restorable state.
    pub skipped: u64,
    /// Destination bytes that no longer matched the recorded hash.
    pub mismatched: u64,
    /// Entries that could not be restored for some other reason.
    pub failed: u64,
    /// Whether the pass was stopped before it reached every selected entry.
    pub interrupted: bool,
    /// Metadata the target could not keep, per kind.
    pub lost_meta: LostMeta,
}

impl Summary {
    /// How many entries were actually attempted.
    fn considered(&self) -> u64 {
        self.restored + self.mismatched + self.failed
    }

    /// The error a caller should report when some entries failed to restore.
    ///
    /// Reuses [`NodhError::PartialRun`], the same shape `nodh verify` and `nodh backup`
    /// already report for "some failed of some attempted".
    #[must_use]
    pub fn partial_failure(&self) -> Option<NodhError> {
        let failed = self.mismatched + self.failed;
        if failed == 0 {
            return None;
        }
        Some(NodhError::PartialRun {
            failed: usize::try_from(failed).unwrap_or(usize::MAX),
            total: usize::try_from(self.considered()).unwrap_or(usize::MAX),
        })
    }

    /// The error a caller should report when the pass stopped before it finished.
    #[must_use]
    pub fn interruption(&self) -> Option<NodhError> {
        if !self.interrupted {
            return None;
        }
        Some(NodhError::Interrupted {
            files_copied: self.restored,
            bytes_copied: self.bytes_restored,
        })
    }
}

/// One thing worth telling a caller about, as a restore happens.
pub enum Event<'a> {
    /// The flow and target resolved, selection is done, the pass is about to start.
    Started {
        /// The flow's name.
        flow: &'a str,
        /// Where files are being restored to.
        into: &'a Path,
        /// How many entries were selected.
        candidates: usize,
    },
    /// One entry was written.
    Restored {
        /// The path, relative to the flow's source root.
        rel_path: &'a Path,
        /// What kind of entry it was.
        kind: EntryKind,
        /// Bytes written, for a file.
        bytes: u64,
    },
    /// A tracked row was not in a restorable state.
    Skipped {
        /// The path, relative to the flow's source root.
        rel_path: &'a Path,
        /// Why it was skipped.
        reason: &'a str,
    },
    /// The destination's bytes no longer matched the recorded hash.
    Mismatched {
        /// The path, relative to the flow's source root.
        rel_path: &'a Path,
    },
    /// An entry could not be restored.
    Failed {
        /// The path, relative to the flow's source root.
        rel_path: &'a Path,
        /// Why it failed.
        reason: &'a str,
    },
    /// Something worth saying that is not about a specific entry.
    Warn(&'a str),
    /// The pass is over, however it ended.
    Ended {
        /// What the pass did.
        summary: &'a Summary,
    },
}

/// Told what a restore is doing, as it happens.
pub trait Observer {
    /// Handles one event. Must not block for long: this is called on the copy path.
    fn on(&mut self, event: &Event<'_>);
}

/// Restores `flow_name`'s eligible files into `into`.
///
/// Eligible rows are [`FileState::Copied`], [`FileState::Verified`], and
/// [`FileState::DeletedFromSource`] — the last of these on purpose: `--delete-source`
/// never removes the destination copy, only the source, so a row in that state is the
/// only surviving copy of a file and restoring it is exactly what the state exists to
/// make possible later.
///
/// `opts.paths` selects a subtree; ancestor directories and a selected hardlink row's
/// primary are pulled in automatically so the result is always a coherent tree, never
/// a file with no parent or a link with nothing to point at.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if the flow is unknown, [`NodhError::FlowBusy`] if a
/// run of it holds the lock, or [`NodhError::Destination`]/[`NodhError::Catalog`] if the
/// destination or the index cannot be read.
pub fn run(
    conn: &Connection,
    flow_name: &str,
    into: &Path,
    opts: &Options,
    cancel: &Cancel,
    observer: &mut dyn Observer,
) -> Result<Summary> {
    let detail = flows::get(conn, flow_name)?;
    let dest = backend::open_sink_at(&detail.dst, &detail.flow.dest_prefix, &detail.flow.uuid)?;

    // Same per-flow lock a backup/verify/delete-source run takes, so restore cannot
    // read the destination tree while a concurrent run is rewriting it.
    let lock = runlock::acquire(conn, &detail.dst, &detail.flow, &host::name())?;
    if matches!(lock, runlock::LockGuard::Unsupported) {
        observer.on(&Event::Warn(
            "S3 provider does not support conditional writes needed for locking; proceeding without a per-flow lock",
        ));
    }

    let mut summary = Summary {
        flow: detail.flow.name.clone(),
        into: into.to_path_buf(),
        ..Summary::default()
    };

    let selector = Selector::new(&opts.paths)?;

    if opts.dry_run {
        let selected = select_rows(conn, detail.id, &selector, observer, &mut summary)?;
        report_dry_run(&selected, observer, &mut summary);
        return Ok(summary);
    }

    // Under the lock, so any row still `running` belongs to a process that died. After
    // the dry-run return, which writes nothing.
    crate::stale_runs::reclaim(conn, detail.id)?;
    let run_id = runs::start_kind(
        conn,
        detail.id,
        runs::KIND_RESTORE,
        &host::name(),
        &time::now_rfc3339(),
    )?;
    let result = (|| -> Result<()> {
        let selected = select_rows(conn, detail.id, &selector, observer, &mut summary)?;
        std::fs::create_dir_all(into).map_err(|e| NodhError::destination_io(into, e))?;
        let caps = nodh_fs_local::probe(into)?;
        let out = nodh_fs_local::LocalSink::for_restore(into, caps);

        observer.on(&Event::Started {
            flow: &detail.flow.name,
            into,
            candidates: selected.len(),
        });

        restore_selected(
            dest.as_ref(),
            &out,
            selected,
            opts.on_conflict,
            cancel,
            observer,
            &mut summary,
        );
        if let Some(warning) = summary.lost_meta.warning() {
            observer.on(&Event::Warn(&warning));
        }

        // A clean tree at `--to` is the contract; `.nodh/` is this module's own
        // implementation detail and restore has no resume path that would need it kept.
        if summary.failed == 0 && summary.mismatched == 0 && !summary.interrupted {
            std::fs::remove_dir_all(out.root().join(".nodh")).ok();
        }
        Ok(())
    })();

    let summary_json = restore_summary_json(&summary);
    runs::finish_with_summary(
        conn,
        run_id,
        restore_status(&summary, &result),
        &time::now_rfc3339(),
        i64::try_from(summary.restored).unwrap_or(i64::MAX),
        i64::try_from(summary.bytes_restored).unwrap_or(i64::MAX),
        Some(&summary_json),
    )?;

    result?;
    observer.on(&Event::Ended { summary: &summary });
    Ok(summary)
}

fn restore_status(summary: &Summary, result: &Result<()>) -> &'static str {
    match result {
        Err(NodhError::Interrupted { .. }) => runs::STATUS_INTERRUPTED,
        Err(_) => runs::STATUS_FAILED,
        Ok(()) if summary.interrupted => runs::STATUS_INTERRUPTED,
        Ok(()) if summary.mismatched > 0 || summary.failed > 0 => runs::STATUS_FAILED,
        Ok(()) => runs::STATUS_COMPLETE,
    }
}

fn restore_summary_json(summary: &Summary) -> String {
    serde_json::json!({
        "target_path": summary.into.display().to_string(),
        "restored": summary.restored,
        "bytes_restored": summary.bytes_restored,
        "skipped": summary.skipped,
        "mismatched": summary.mismatched,
        "failed": summary.failed,
        "interrupted": summary.interrupted,
    })
    .to_string()
}

/// Reads every eligible row, keeps the ones `--path` selected, and closes the
/// selection over ancestor directories and hardlink primaries. Ineligible rows are
/// tallied and reported as they are found.
fn select_rows(
    conn: &Connection,
    flow_id: i64,
    selector: &Selector,
    observer: &mut dyn Observer,
    summary: &mut Summary,
) -> Result<HashMap<PathBuf, FileRow>> {
    // Eligible rows, keyed by rel_path, plus a reverse id index for the hardlink
    // pull-in below.
    let mut rows: HashMap<PathBuf, FileRow> = HashMap::new();
    let mut by_id: HashMap<i64, PathBuf> = HashMap::new();
    files::for_each(conn, flow_id, &mut |row| {
        let eligible = matches!(
            row.state,
            FileState::Copied | FileState::Verified | FileState::DeletedFromSource
        );
        if eligible {
            by_id.insert(row.id, row.rel_path.clone());
            rows.insert(row.rel_path.clone(), row);
        } else {
            summary.skipped += 1;
            observer.on(&Event::Skipped {
                rel_path: &row.rel_path,
                reason: skip_reason(row.state),
            });
        }
    })?;

    let mut selected: HashMap<PathBuf, FileRow> = rows
        .iter()
        .filter(|(rel_path, _)| selector.selects(rel_path))
        .map(|(rel_path, row)| (rel_path.clone(), row.clone()))
        .collect();

    close_selection(conn, flow_id, &rows, &by_id, &mut selected, observer);
    Ok(selected)
}

/// Reports what a dry run would restore, without writing anything.
fn report_dry_run(
    selected: &HashMap<PathBuf, FileRow>,
    observer: &mut dyn Observer,
    summary: &mut Summary,
) {
    for (rel_path, row) in selected {
        let bytes = if row.kind == EntryKind::File {
            row.meta.size
        } else {
            0
        };
        observer.on(&Event::Restored {
            rel_path,
            kind: row.kind,
            bytes,
        });
        summary.restored += 1;
        summary.bytes_restored += bytes;
    }
    observer.on(&Event::Ended { summary });
}

/// Writes every selected entry: directories, then files, then symlinks, then
/// hardlinks, then a deepest-first reapply of every directory's metadata.
fn restore_selected(
    dest: &dyn Sink,
    out: &nodh_fs_local::LocalSink,
    mut selected: HashMap<PathBuf, FileRow>,
    on_conflict: ConflictPolicy,
    cancel: &Cancel,
    observer: &mut dyn Observer,
    summary: &mut Summary,
) {
    filter_conflicts(out, &mut selected, on_conflict, observer, summary);

    let mut dirs: Vec<(PathBuf, Meta)> = Vec::new();
    let mut plain_files: Vec<(PathBuf, FileRow)> = Vec::new();
    let mut hardlinks: Vec<(PathBuf, FileRow)> = Vec::new();
    let mut symlinks: Vec<(PathBuf, FileRow)> = Vec::new();
    for (rel_path, row) in selected {
        match row.kind {
            EntryKind::Dir => dirs.push((rel_path, row.meta)),
            EntryKind::File if row.hardlink_of.is_some() => hardlinks.push((rel_path, row)),
            EntryKind::File => plain_files.push((rel_path, row)),
            EntryKind::Symlink => symlinks.push((rel_path, row)),
            // Never reach a row: backup never records one for these kinds.
            EntryKind::Fifo | EntryKind::Socket | EntryKind::Device => {}
        }
    }
    dirs.sort_by_key(|(rel_path, _)| rel_path.components().count());
    write_dirs(out, &dirs, observer, summary);

    let id_to_path = write_files(dest, out, &plain_files, cancel, observer, summary);

    if !summary.interrupted {
        write_symlinks(out, &symlinks, cancel, observer, summary);
    }
    if !summary.interrupted {
        write_hardlinks(out, &hardlinks, &id_to_path, cancel, observer, summary);
    }

    // Deepest-first: writing a child dirtied its parent's mtime, so a shallow-first
    // reapply would immediately be undone by the children written after it.
    dirs.sort_by_key(|(rel_path, _)| Reverse(rel_path.components().count()));
    for (rel_path, meta) in &dirs {
        match out.apply_meta(rel_path, meta) {
            Ok(outcome) => summary.lost_meta.record(outcome.meta_lost),
            Err(e) => {
                summary.failed += 1;
                let reason = e.to_string();
                observer.on(&Event::Failed {
                    rel_path,
                    reason: &reason,
                });
            }
        }
    }
}

/// Removes entries that would overwrite an existing restore target.
fn filter_conflicts(
    out: &nodh_fs_local::LocalSink,
    selected: &mut HashMap<PathBuf, FileRow>,
    on_conflict: ConflictPolicy,
    observer: &mut dyn Observer,
    summary: &mut Summary,
) {
    if on_conflict == ConflictPolicy::Overwrite {
        return;
    }

    let mut paths: Vec<PathBuf> = selected.keys().cloned().collect();
    paths.sort_by_key(|path| path.components().count());
    let mut blocked_dirs: Vec<PathBuf> = Vec::new();
    let mut skipped: Vec<(PathBuf, &'static str)> = Vec::new();

    for rel_path in paths {
        let Some(row) = selected.get(&rel_path) else {
            continue;
        };

        if blocked_dirs.iter().any(|dir| rel_path.starts_with(dir)) {
            skipped.push((rel_path, "parent target exists with a different kind"));
            continue;
        }

        let target = out.data_path(&rel_path);
        let existing = match target.symlink_metadata() {
            Ok(existing) => Some(existing),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => {
                summary.failed += 1;
                let reason = e.to_string();
                observer.on(&Event::Failed {
                    rel_path: &rel_path,
                    reason: &reason,
                });
                selected.remove(&rel_path);
                continue;
            }
        };

        let Some(existing) = existing else {
            continue;
        };

        match row.kind {
            EntryKind::Dir if existing.is_dir() => {}
            EntryKind::Dir => {
                skipped.push((rel_path.clone(), "target exists with a different kind"));
                blocked_dirs.push(rel_path);
            }
            EntryKind::File | EntryKind::Symlink => {
                skipped.push((rel_path, "target already exists"));
            }
            EntryKind::Fifo | EntryKind::Socket | EntryKind::Device => {}
        }
    }

    for (rel_path, reason) in skipped {
        if selected.remove(&rel_path).is_some() {
            summary.skipped += 1;
            observer.on(&Event::Skipped {
                rel_path: &rel_path,
                reason,
            });
        }
    }
}

/// Creates every selected directory, shallow-to-deep.
fn write_dirs(
    out: &dyn Sink,
    dirs: &[(PathBuf, Meta)],
    observer: &mut dyn Observer,
    summary: &mut Summary,
) {
    for (rel_path, meta) in dirs {
        match out.create_dir(rel_path, meta) {
            Ok(_) => {
                summary.restored += 1;
                observer.on(&Event::Restored {
                    rel_path,
                    kind: EntryKind::Dir,
                    bytes: 0,
                });
            }
            Err(e) => {
                summary.failed += 1;
                let reason = e.to_string();
                observer.on(&Event::Failed {
                    rel_path,
                    reason: &reason,
                });
            }
        }
    }
}

/// Restores every non-hardlinked file, returning a `files.id -> rel_path` map for
/// [`write_hardlinks`] to resolve each hardlink's primary against.
fn write_files(
    dest: &dyn Sink,
    out: &dyn Sink,
    plain_files: &[(PathBuf, FileRow)],
    cancel: &Cancel,
    observer: &mut dyn Observer,
    summary: &mut Summary,
) -> HashMap<i64, PathBuf> {
    let mut id_to_path: HashMap<i64, PathBuf> = HashMap::new();
    for (rel_path, row) in plain_files {
        if cancel.is_urgent() {
            summary.interrupted = true;
            break;
        }
        match restore_file(dest, out, rel_path, row, cancel) {
            Ok(FileOutcome::Restored(bytes, lost)) => {
                id_to_path.insert(row.id, rel_path.clone());
                summary.restored += 1;
                summary.lost_meta.record(lost);
                summary.bytes_restored += bytes;
                observer.on(&Event::Restored {
                    rel_path,
                    kind: EntryKind::File,
                    bytes,
                });
            }
            Ok(FileOutcome::Mismatched) => {
                summary.mismatched += 1;
                observer.on(&Event::Mismatched { rel_path });
            }
            Err(NodhError::Interrupted { .. }) => {
                summary.interrupted = true;
                break;
            }
            Err(e) => {
                summary.failed += 1;
                let reason = e.to_string();
                observer.on(&Event::Failed {
                    rel_path,
                    reason: &reason,
                });
            }
        }
    }
    id_to_path
}

/// Creates every selected symlink.
fn write_symlinks(
    out: &dyn Sink,
    symlinks: &[(PathBuf, FileRow)],
    cancel: &Cancel,
    observer: &mut dyn Observer,
    summary: &mut Summary,
) {
    for (rel_path, row) in symlinks {
        if cancel.is_urgent() {
            summary.interrupted = true;
            break;
        }
        let target = row.link_target.as_deref().unwrap_or_else(|| Path::new(""));
        match out.create_symlink(rel_path, target, &row.meta) {
            Ok(outcome) => {
                summary.restored += 1;
                summary.lost_meta.record(outcome.meta_lost);
                observer.on(&Event::Restored {
                    rel_path,
                    kind: EntryKind::Symlink,
                    bytes: 0,
                });
            }
            Err(e) => {
                summary.failed += 1;
                let reason = e.to_string();
                observer.on(&Event::Failed {
                    rel_path,
                    reason: &reason,
                });
            }
        }
    }
}

/// Creates every selected hardlink, against the primary [`write_files`] already
/// restored.
fn write_hardlinks(
    out: &dyn Sink,
    hardlinks: &[(PathBuf, FileRow)],
    id_to_path: &HashMap<i64, PathBuf>,
    cancel: &Cancel,
    observer: &mut dyn Observer,
    summary: &mut Summary,
) {
    for (rel_path, row) in hardlinks {
        if cancel.is_urgent() {
            summary.interrupted = true;
            break;
        }
        let Some(primary_id) = row.hardlink_of else {
            continue;
        };
        let Some(target_path) = id_to_path.get(&primary_id) else {
            summary.failed += 1;
            observer.on(&Event::Failed {
                rel_path,
                reason: "the file this hardlink shares an inode with was not restored",
            });
            continue;
        };
        match out.create_hardlink(rel_path, target_path) {
            Ok(()) => {
                summary.restored += 1;
                observer.on(&Event::Restored {
                    rel_path,
                    kind: EntryKind::File,
                    bytes: 0,
                });
            }
            Err(e) => {
                summary.failed += 1;
                let reason = e.to_string();
                observer.on(&Event::Failed {
                    rel_path,
                    reason: &reason,
                });
            }
        }
    }
}

/// What restoring one file's bytes turned up.
enum FileOutcome {
    /// The bytes matched the recorded hash and were published: this many bytes, and
    /// the metadata the target could not keep.
    Restored(u64, MetaLoss),
    /// The destination's bytes no longer matched the recorded hash.
    Mismatched,
}

/// Streams `rel_path`'s bytes from `dest` to `out`, hashing as it goes, and compares
/// the result against `row.content_hash` before publishing.
///
/// This is the free integrity check restore gets for the cost of a read it was doing
/// anyway: a destination file corrupted since it was last verified is caught here
/// rather than silently restored.
fn restore_file(
    dest: &dyn Sink,
    out: &dyn Sink,
    rel_path: &Path,
    row: &FileRow,
    cancel: &Cancel,
) -> Result<FileOutcome> {
    let mut reader = dest.open_for_read(rel_path)?;
    let staged = out.begin(rel_path)?;
    let mut staged = staged;

    let mut hasher = blake3::Hasher::new();
    let mut buffer = vec![0u8; BUFFER_BYTES];
    let mut total = 0u64;
    loop {
        if cancel.is_urgent() {
            return Err(NodhError::Interrupted {
                files_copied: 0,
                bytes_copied: 0,
            });
        }
        let read = reader
            .read(&mut buffer)
            .map_err(|e| NodhError::destination_io(rel_path, e))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        staged
            .write_all(&buffer[..read])
            .map_err(|e| NodhError::destination_io(rel_path, e))?;
        total += read as u64;
    }

    let hash = *hasher.finalize().as_bytes();
    let handle = staged.finish()?;

    if Some(hash.as_slice()) == row.content_hash.as_deref() {
        let outcome = out.commit(handle, rel_path, &row.meta)?;
        Ok(FileOutcome::Restored(total, outcome.meta_lost))
    } else {
        out.abort(handle)?;
        Ok(FileOutcome::Mismatched)
    }
}

/// The reason an ineligible row was skipped.
fn skip_reason(state: FileState) -> &'static str {
    match state {
        FileState::Pending => "pending",
        FileState::Copying => "copy in progress",
        FileState::Failed => "failed copy",
        FileState::Copied | FileState::Verified | FileState::DeletedFromSource => {
            unreachable!("eligible states never reach this")
        }
    }
}

/// Grows `selected` to a coherent set: every ancestor directory of a selected entry,
/// and the primary of a selected hardlink row.
///
/// A worklist rather than two separate passes, since pulling in an ancestor can itself
/// need its own ancestors pulled in, and a selected hardlink row is not restorable
/// without its primary regardless of which pass would have found it first.
fn close_selection(
    conn: &Connection,
    flow_id: i64,
    rows: &HashMap<PathBuf, FileRow>,
    by_id: &HashMap<i64, PathBuf>,
    selected: &mut HashMap<PathBuf, FileRow>,
    observer: &mut dyn Observer,
) {
    let mut queue: Vec<PathBuf> = selected.keys().cloned().collect();
    let mut i = 0;
    while i < queue.len() {
        let rel_path = queue[i].clone();
        i += 1;
        let row = selected[&rel_path].clone();

        for ancestor in ancestors_of(&rel_path) {
            if selected.contains_key(&ancestor) {
                continue;
            }
            let dir_row = rows.get(&ancestor).cloned().or_else(|| {
                files::get_by_rel_path(conn, flow_id, &ancestor)
                    .ok()
                    .flatten()
            });
            let dir_row = dir_row.unwrap_or_else(|| {
                observer.on(&Event::Warn(&format!(
                    "no recorded directory for {}: restoring it with default \
                     permissions",
                    ancestor.display()
                )));
                synthetic_dir(flow_id, &ancestor)
            });
            selected.insert(ancestor.clone(), dir_row);
            queue.push(ancestor);
        }

        if row.kind == EntryKind::File
            && let Some(primary_id) = row.hardlink_of
            && let Some(primary_path) = by_id.get(&primary_id)
            && !selected.contains_key(primary_path)
            && let Some(primary_row) = rows.get(primary_path).cloned()
        {
            selected.insert(primary_path.clone(), primary_row);
            queue.push(primary_path.clone());
        }
    }
}

/// Every proper, non-root ancestor of `rel_path`, nearest first.
fn ancestors_of(rel_path: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    rel_path
        .ancestors()
        .skip(1)
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
}

/// A directory row to stand in for one the catalog does not have.
///
/// Should not happen — backup always records a directory row for every path it
/// descends into — but a missing ancestor must not make restore refuse to write a file
/// whose parent it can otherwise place correctly.
fn synthetic_dir(flow_id: i64, rel_path: &Path) -> FileRow {
    FileRow {
        id: -1,
        flow_id,
        rel_path: rel_path.to_path_buf(),
        kind: EntryKind::Dir,
        meta: Meta {
            size: 0,
            mtime_ns: 0,
            ctime_ns: 0,
            btime_ns: None,
            atime_ns: 0,
            mode: 0o040_755,
            uid: 0,
            gid: 0,
            flags: 0,
            dev: 0,
            ino: 0,
            nlink: 1,
            xattrs: Vec::new(),
            acl: None,
            win_attrs: None,
        },
        link_target: None,
        hardlink_of: None,
        meta_offloaded: false,
        content_hash: None,
        state: FileState::Copied,
        bytes_done: 0,
        staged_name: None,
        last_run_id: None,
        error: None,
        state_changed_at: None,
    }
}

/// Selects `rel_path`s against `--path` globs — inclusive, unlike [`nodh_core::ScanCfg`]'s
/// exclude matcher, and matched against the whole relative path rather than split into
/// path-vs-basename patterns, since `--path` is always a specific subtree the operator
/// named, not a `.gitignore`-shaped exclude list.
struct Selector {
    globs: Option<GlobSet>,
}

impl Selector {
    fn new(patterns: &[String]) -> Result<Self> {
        if patterns.is_empty() {
            return Ok(Self { globs: None });
        }
        let mut builder = GlobSetBuilder::new();
        for pattern in patterns {
            let glob = GlobBuilder::new(pattern)
                .literal_separator(true)
                .build()
                .map_err(|e| NodhError::Validation {
                    message: format!("{pattern:?} is not a valid --path pattern: {e}"),
                })?;
            builder.add(glob);
        }
        let globs = builder.build().map_err(|e| NodhError::Validation {
            message: format!("--path patterns could not be compiled: {e}"),
        })?;
        Ok(Self { globs: Some(globs) })
    }

    fn selects(&self, rel_path: &Path) -> bool {
        match &self.globs {
            None => true,
            Some(globs) => globs.is_match(rel_path),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flows::{self, AddRequest, FlowDetail};
    use crate::locations::tests::{TempDir, db, request};
    use nodh_index::store::files::FileWrite;
    #[cfg(all(test, unix))]
    use std::os::unix::fs::MetadataExt;

    struct NullObserver;
    impl Observer for NullObserver {
        fn on(&mut self, _event: &Event<'_>) {}
    }

    struct Fixture {
        dir: TempDir,
        conn: Connection,
        detail: FlowDetail,
    }

    impl Fixture {
        fn new(tag: &str) -> Self {
            let dir = TempDir::new(tag);
            let conn = db();
            let src = dir.sub("src");
            let dst = dir.sub("dst");
            crate::locations::add(&conn, &request(&src, Some(&format!("{tag}-src")))).unwrap();
            crate::locations::add(&conn, &request(&dst, Some(&format!("{tag}-dst")))).unwrap();

            let detail = flows::add(
                &conn,
                &AddRequest {
                    from: format!("{tag}-src"),
                    to: format!("{tag}-dst"),
                    name: Some(format!("{tag}-flow")),
                    prefix: None,
                    excludes: Vec::new(),
                },
            )
            .unwrap();

            Self { dir, conn, detail }
        }

        /// `Meta` owned by this process, so a `chown` to it always succeeds without
        /// privilege — real fidelity without needing root to run the test.
        fn meta(&self, size: u64) -> Meta {
            use nodh_os::Platform as _;
            let md = std::fs::metadata(&self.dir.0).unwrap();
            let owned = nodh_os::Current::entry_stat(&self.dir.0, &md).unwrap();
            Meta {
                size,
                mtime_ns: 1_650_000_000_123_456_789,
                ctime_ns: 1_650_000_000_123_456_789,
                btime_ns: None,
                atime_ns: 1_650_000_000_000_000_000,
                mode: 0o100_640,
                uid: owned.uid,
                gid: owned.gid,
                flags: 0,
                dev: 1,
                ino: 2,
                nlink: 1,
                xattrs: vec![("user.nodh.test".to_owned(), b"hello".to_vec())],
                acl: None,
                win_attrs: None,
            }
        }

        fn dest_sink(&self) -> Box<dyn Sink> {
            backend::open_sink_at(
                &self.detail.dst,
                &self.detail.flow.dest_prefix,
                &self.detail.flow.uuid,
            )
            .unwrap()
        }

        /// Writes `body` through the real sink (so real metadata lands at the
        /// destination) and records a row for it in `state`.
        fn seed_file(&self, rel: &str, body: &[u8], state: FileState, meta: &Meta) -> i64 {
            let sink = self.dest_sink();
            let mut staged = sink.begin(Path::new(rel)).unwrap();
            staged.write_all(body).unwrap();
            let handle = staged.finish().unwrap();
            sink.commit(handle, Path::new(rel), meta).unwrap();

            let hash = blake3::hash(body);
            files::upsert(
                &self.conn,
                &FileWrite {
                    flow_id: self.detail.id,
                    rel_path: Path::new(rel),
                    kind: EntryKind::File,
                    meta,
                    state,
                    run_id: Some(1),
                    link_target: None,
                    hardlink_of: None,
                    meta_offloaded: false,
                    content_hash: Some(hash.as_bytes()),
                    error: None,
                    bytes_done: 0,
                    staged_name: None,
                },
            )
            .unwrap()
        }

        /// `Meta` for a directory — real permission bits, not a file's, or nothing can
        /// be written inside it once restored.
        fn dir_meta(&self) -> Meta {
            let mut meta = self.meta(0);
            meta.mode = 0o040_755;
            meta
        }

        fn seed_dir(&self, rel: &str) -> i64 {
            let meta = self.dir_meta();
            let sink = self.dest_sink();
            sink.create_dir(Path::new(rel), &meta).unwrap();
            files::upsert(
                &self.conn,
                &FileWrite {
                    flow_id: self.detail.id,
                    rel_path: Path::new(rel),
                    kind: EntryKind::Dir,
                    meta: &meta,
                    state: FileState::Copied,
                    run_id: Some(1),
                    link_target: None,
                    hardlink_of: None,
                    meta_offloaded: false,
                    content_hash: None,
                    error: None,
                    bytes_done: 0,
                    staged_name: None,
                },
            )
            .unwrap()
        }

        fn seed_symlink(&self, rel: &str, target: &str) -> i64 {
            let meta = self.meta(0);
            let sink = self.dest_sink();
            sink.create_symlink(Path::new(rel), Path::new(target), &meta)
                .unwrap();
            files::upsert(
                &self.conn,
                &FileWrite {
                    flow_id: self.detail.id,
                    rel_path: Path::new(rel),
                    kind: EntryKind::Symlink,
                    meta: &meta,
                    state: FileState::Copied,
                    run_id: Some(1),
                    link_target: Some(Path::new(target)),
                    hardlink_of: None,
                    meta_offloaded: false,
                    content_hash: None,
                    error: None,
                    bytes_done: 0,
                    staged_name: None,
                },
            )
            .unwrap()
        }

        fn seed_hardlink(&self, rel: &str, primary_rel: &str, primary_id: i64, body: &[u8]) {
            let meta = self.meta(body.len() as u64);
            let sink = self.dest_sink();
            sink.create_hardlink(Path::new(rel), Path::new(primary_rel))
                .unwrap();
            let hash = blake3::hash(body);
            files::upsert(
                &self.conn,
                &FileWrite {
                    flow_id: self.detail.id,
                    rel_path: Path::new(rel),
                    kind: EntryKind::File,
                    meta: &meta,
                    state: FileState::Copied,
                    run_id: Some(1),
                    link_target: None,
                    hardlink_of: Some(primary_id),
                    meta_offloaded: false,
                    content_hash: Some(hash.as_bytes()),
                    error: None,
                    bytes_done: 0,
                    staged_name: None,
                },
            )
            .unwrap();
        }

        fn dest_file(&self, rel: &str) -> PathBuf {
            self.detail.dest_root().join(rel)
        }

        fn restore(&self, into: &Path, opts: &Options) -> Summary {
            run(
                &self.conn,
                &self.detail.flow.name,
                into,
                opts,
                &Cancel::new(),
                &mut NullObserver,
            )
            .unwrap()
        }
    }

    fn out_dir(tag: &str) -> TempDir {
        TempDir::new(tag)
    }

    #[cfg(all(test, unix))]
    #[test]
    fn meta_round_trips_through_restore() {
        let fx = Fixture::new("roundtrip");
        let meta = fx.meta(5);
        fx.seed_file("a.txt", b"hello", FileState::Verified, &meta);

        let out = out_dir("roundtrip-out");
        let summary = fx.restore(&out.0, &Options::default());
        assert_eq!(summary.restored, 1);
        assert_eq!(summary.bytes_restored, 5);

        let restored = out.0.join("a.txt");
        assert_eq!(std::fs::read(&restored).unwrap(), b"hello");
        let st = std::fs::metadata(&restored).unwrap();
        assert_eq!(st.mode() & 0o777, 0o640);
        assert_eq!(
            i128::from(st.mtime()) * 1_000_000_000 + i128::from(st.mtime_nsec()),
            meta.mtime_ns
        );
        assert_eq!(
            xattr::get(&restored, "user.nodh.test").unwrap().as_deref(),
            Some(b"hello".as_slice())
        );
    }

    #[cfg(all(test, unix))]
    #[test]
    fn windows_attributes_restored_on_unix_are_counted_and_reported() {
        let fx = Fixture::new("winattrs");
        let mut meta = fx.meta(5);
        meta.win_attrs = Some(0x2);
        fx.seed_file("a.txt", b"hello", FileState::Verified, &meta);

        let out = out_dir("winattrs-out");
        let summary = fx.restore(&out.0, &Options::default());
        assert_eq!(summary.restored, 1);
        assert_eq!(summary.lost_meta.count(MetaLoss::WIN_ATTRS), 1);
        let warning = summary.lost_meta.warning().unwrap();
        assert!(warning.contains("Windows attributes (1)"), "{warning}");
    }

    #[test]
    fn restore_records_operation_history() {
        let fx = Fixture::new("restore-history");
        let meta = fx.meta(5);
        fx.seed_file("a.txt", b"hello", FileState::Verified, &meta);

        let out = out_dir("restore-history-out");
        fx.restore(&out.0, &Options::default());

        let run = runs::latest(&fx.conn, fx.detail.id).unwrap().unwrap();
        assert_eq!(run.kind, runs::KIND_RESTORE);
        assert_eq!(run.status, runs::STATUS_COMPLETE);
        assert_eq!(run.files_copied, 1);
        assert_eq!(run.bytes_copied, 5);
        let summary: serde_json::Value = serde_json::from_str(&run.summary_json.unwrap()).unwrap();
        assert_eq!(summary["restored"], 1);
        assert_eq!(summary["target_path"], out.0.display().to_string());
    }

    #[test]
    fn restore_dry_run_does_not_record_history() {
        let fx = Fixture::new("restore-dry-run-history");
        let meta = fx.meta(5);
        fx.seed_file("a.txt", b"hello", FileState::Verified, &meta);

        let out = out_dir("restore-dry-run-history-out");
        fx.restore(
            &out.0,
            &Options {
                dry_run: true,
                ..Options::default()
            },
        );

        assert!(runs::latest(&fx.conn, fx.detail.id).unwrap().is_none());
    }

    #[test]
    fn a_deleted_from_source_row_is_still_restorable() {
        // `--delete-source` never touches the destination copy — this state means the
        // destination is the only surviving copy, which is exactly the case restore
        // exists for.
        let fx = Fixture::new("deleted-from-source");
        let meta = fx.meta(5);
        fx.seed_file("a.txt", b"hello", FileState::DeletedFromSource, &meta);

        let out = out_dir("deleted-out");
        let summary = fx.restore(&out.0, &Options::default());
        assert_eq!(summary.restored, 1);
        assert!(out.0.join("a.txt").exists());
    }

    #[test]
    fn a_pending_row_is_skipped_not_restored() {
        let fx = Fixture::new("pending");
        files::upsert(
            &fx.conn,
            &FileWrite {
                flow_id: fx.detail.id,
                rel_path: Path::new("never-copied.txt"),
                kind: EntryKind::File,
                meta: &fx.meta(5),
                state: FileState::Pending,
                run_id: Some(1),
                link_target: None,
                hardlink_of: None,
                meta_offloaded: false,
                content_hash: None,
                error: None,
                bytes_done: 0,
                staged_name: None,
            },
        )
        .unwrap();

        let out = out_dir("pending-out");
        let summary = fx.restore(&out.0, &Options::default());
        assert_eq!(summary.restored, 0);
        assert_eq!(summary.skipped, 1);
        assert!(!out.0.join("never-copied.txt").exists());
    }

    #[test]
    fn a_path_filter_pulls_in_its_ancestor_directories() {
        let fx = Fixture::new("path-filter");
        fx.seed_dir("keep");
        fx.seed_dir("skip");
        let meta = fx.meta(5);
        fx.seed_file("keep/a.txt", b"hello", FileState::Copied, &meta);
        fx.seed_file("skip/b.txt", b"world", FileState::Copied, &meta);

        let out = out_dir("path-filter-out");
        let summary = fx.restore(
            &out.0,
            &Options {
                paths: vec!["keep/**".to_owned()],
                ..Options::default()
            },
        );
        assert_eq!(summary.restored, 2, "the file and its pulled-in directory");
        assert!(out.0.join("keep").is_dir());
        assert!(out.0.join("keep/a.txt").exists());
        assert!(!out.0.join("skip").exists());
    }

    #[cfg(all(test, unix))]
    #[test]
    fn a_hardlink_cluster_is_restored_as_real_hardlinks_sharing_one_inode() {
        let fx = Fixture::new("hardlink");
        let meta = fx.meta(5);
        let primary_id = fx.seed_file("a.txt", b"hello", FileState::Copied, &meta);
        fx.seed_hardlink("b.txt", "a.txt", primary_id, b"hello");

        let out = out_dir("hardlink-out");
        let summary = fx.restore(&out.0, &Options::default());
        assert_eq!(summary.restored, 2);

        let a = std::fs::metadata(out.0.join("a.txt")).unwrap();
        let b = std::fs::metadata(out.0.join("b.txt")).unwrap();
        assert_eq!(a.ino(), b.ino(), "restored files must share one inode");
    }

    #[test]
    fn selecting_only_a_hardlink_row_still_pulls_in_its_primary() {
        let fx = Fixture::new("hardlink-select");
        let meta = fx.meta(5);
        let primary_id = fx.seed_file("a.txt", b"hello", FileState::Copied, &meta);
        fx.seed_hardlink("b.txt", "a.txt", primary_id, b"hello");

        let out = out_dir("hardlink-select-out");
        let summary = fx.restore(
            &out.0,
            &Options {
                paths: vec!["b.txt".to_owned()],
                ..Options::default()
            },
        );
        assert_eq!(
            summary.restored, 2,
            "b.txt's primary must come along with it"
        );
        assert!(out.0.join("a.txt").exists());
        assert!(out.0.join("b.txt").exists());
    }

    #[test]
    fn a_symlinks_raw_target_survives_unresolved() {
        let fx = Fixture::new("symlink");
        fx.seed_symlink("link", "../elsewhere/target.txt");

        let out = out_dir("symlink-out");
        fx.restore(&out.0, &Options::default());
        let target = std::fs::read_link(out.0.join("link")).unwrap();
        assert_eq!(target, Path::new("../elsewhere/target.txt"));
    }

    #[test]
    fn a_tampered_destination_file_is_reported_mismatched_not_silently_restored() {
        let fx = Fixture::new("tampered");
        let meta = fx.meta(5);
        fx.seed_file("a.txt", b"hello", FileState::Verified, &meta);
        std::fs::write(fx.dest_file("a.txt"), b"tampered").unwrap();

        let out = out_dir("tampered-out");
        let summary = fx.restore(&out.0, &Options::default());
        assert_eq!(summary.mismatched, 1);
        assert_eq!(summary.restored, 0);
        assert!(!out.0.join("a.txt").exists());
    }

    #[cfg(all(test, unix))]
    #[test]
    fn directory_timestamps_are_correct_after_children_are_written() {
        let fx = Fixture::new("dir-times");
        fx.seed_dir("d");
        let meta = fx.meta(5);
        fx.seed_file("d/a.txt", b"hello", FileState::Copied, &meta);

        let out = out_dir("dir-times-out");
        fx.restore(&out.0, &Options::default());

        let dir_meta = fx.dir_meta();
        let st = std::fs::metadata(out.0.join("d")).unwrap();
        assert_eq!(
            i128::from(st.mtime()) * 1_000_000_000 + i128::from(st.mtime_nsec()),
            dir_meta.mtime_ns,
            "writing the child must not leave the directory's own mtime behind"
        );
    }

    #[test]
    fn restore_leaves_no_nodh_dir_directory_behind_on_success() {
        let fx = Fixture::new("no-nodh_dir");
        let meta = fx.meta(5);
        fx.seed_file("a.txt", b"hello", FileState::Copied, &meta);

        let out = out_dir("no-nodh_dir-out");
        fx.restore(&out.0, &Options::default());
        assert!(!out.0.join(".nodh").exists());
    }

    #[test]
    fn existing_targets_are_skipped_by_default() {
        let fx = Fixture::new("skip-existing");
        let meta = fx.meta(5);
        fx.seed_file("a.txt", b"hello", FileState::Copied, &meta);

        let out = out_dir("skip-existing-out");
        std::fs::create_dir_all(&out.0).unwrap();
        std::fs::write(out.0.join("a.txt"), b"keep me").unwrap();

        let summary = fx.restore(&out.0, &Options::default());
        assert_eq!(summary.restored, 0);
        assert_eq!(summary.skipped, 1);
        assert_eq!(std::fs::read(out.0.join("a.txt")).unwrap(), b"keep me");
    }

    #[test]
    fn overwrite_conflict_policy_replaces_existing_targets() {
        let fx = Fixture::new("overwrite-existing");
        let meta = fx.meta(5);
        fx.seed_file("a.txt", b"hello", FileState::Copied, &meta);

        let out = out_dir("overwrite-existing-out");
        std::fs::create_dir_all(&out.0).unwrap();
        std::fs::write(out.0.join("a.txt"), b"old").unwrap();

        let summary = fx.restore(
            &out.0,
            &Options {
                on_conflict: ConflictPolicy::Overwrite,
                ..Options::default()
            },
        );
        assert_eq!(summary.restored, 1);
        assert_eq!(summary.skipped, 0);
        assert_eq!(std::fs::read(out.0.join("a.txt")).unwrap(), b"hello");
    }

    #[test]
    fn a_file_blocking_a_directory_skips_the_directory_and_children() {
        let fx = Fixture::new("dir-conflict");
        fx.seed_dir("d");
        let meta = fx.meta(5);
        fx.seed_file("d/a.txt", b"hello", FileState::Copied, &meta);

        let out = out_dir("dir-conflict-out");
        std::fs::write(out.0.join("d"), b"not a directory").unwrap();

        let summary = fx.restore(&out.0, &Options::default());
        assert_eq!(summary.restored, 0);
        assert_eq!(summary.skipped, 2);
        assert_eq!(std::fs::read(out.0.join("d")).unwrap(), b"not a directory");
    }

    #[test]
    fn cancelling_mid_pass_stops_before_the_next_file() {
        let fx = Fixture::new("cancel");
        let meta = fx.meta(5);
        fx.seed_file("a.txt", b"hello", FileState::Copied, &meta);
        fx.seed_file("b.txt", b"world", FileState::Copied, &meta);

        let out = out_dir("cancel-out");
        let cancel = Cancel::new();
        cancel.request();
        cancel.request(); // running -> requested -> urgent

        let summary = run(
            &fx.conn,
            &fx.detail.flow.name,
            &out.0,
            &Options::default(),
            &cancel,
            &mut NullObserver,
        )
        .unwrap();
        assert!(summary.interrupted);
        assert_eq!(summary.restored, 0);
    }
}
