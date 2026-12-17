//! `nodh verify` — re-read the destination and confirm it still matches the index.
//!
//! A copy is trusted the moment it is written: `nodh status` calls a row `copied` on the
//! strength of the hash taken *while the bytes were being written*, never read back. This
//! is the pass that reads them back. It writes no journal entry and no destination
//! snapshot because it changes nothing about what is on the drive, but it does record
//! operation history so the desktop app can show when integrity was checked.

use crate::{backend, flows, host, runlock};
use nodh_core::meta::{EntryKind, FileState};
use nodh_core::{Cancel, NodhError, Result, Sink, time};
use nodh_index::Connection;
use nodh_index::store::files::FileWrite;
use nodh_index::store::{Batch, files, runs};
use std::io::Read;
use std::path::Path;

/// A read is made durable and hashed in chunks this large.
const BUFFER_BYTES: usize = 1024 * 1024;

/// How a verify pass should behave.
#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Re-check rows already `Verified`, not only ones freshly `Copied`.
    pub all: bool,
}

/// What a verify pass did.
#[derive(Debug, Clone, Default)]
pub struct Summary {
    /// The flow that was checked.
    pub flow: String,
    /// Rows whose destination bytes matched the recorded hash.
    pub files_verified: u64,
    /// Rows whose destination bytes no longer matched.
    pub mismatched: u64,
    /// Rows tracked in the index but missing at the destination.
    pub missing: u64,
    /// Bytes actually read and hashed.
    pub bytes_hashed: u64,
    /// Whether the pass was stopped before it reached every eligible row.
    pub interrupted: bool,
}

impl Summary {
    /// How many rows were considered at all.
    fn considered(&self) -> u64 {
        self.files_verified + self.mismatched + self.missing
    }

    /// The error a caller should report when some files failed verification.
    ///
    /// Reuses [`NodhError::PartialRun`] — the shape (some failed, some attempted) is
    /// exactly what a copy run already reports for the same reason.
    #[must_use]
    pub fn partial_failure(&self) -> Option<NodhError> {
        let failed = self.mismatched + self.missing;
        if failed == 0 {
            return None;
        }
        Some(NodhError::PartialRun {
            failed: usize::try_from(failed).unwrap_or(usize::MAX),
            total: usize::try_from(self.considered()).unwrap_or(usize::MAX),
        })
    }

    /// The error a caller should report when the pass stopped before it finished.
    ///
    /// Takes precedence over [`Summary::partial_failure`] the same way the copy run's
    /// does — a row that failed before the operator pressed Ctrl-C is in the summary
    /// either way, and what matters more is that they stopped it.
    #[must_use]
    pub fn interruption(&self) -> Option<NodhError> {
        if !self.interrupted {
            return None;
        }
        Some(NodhError::Interrupted {
            files_copied: self.files_verified,
            bytes_copied: self.bytes_hashed,
        })
    }
}

/// One thing worth telling a caller about, as a verify pass happens.
pub enum Event<'a> {
    /// The flow resolved and the pass is about to start.
    Started {
        /// The flow's name.
        flow: &'a str,
        /// Whether already-`Verified` rows are being re-checked too.
        all: bool,
    },
    /// A row's destination bytes matched its recorded hash.
    Verified {
        /// The path, relative to the flow's source root.
        rel_path: &'a Path,
    },
    /// A row's destination bytes no longer matched its recorded hash.
    Mismatched {
        /// The path, relative to the flow's source root.
        rel_path: &'a Path,
    },
    /// One row has been read and its outcome recorded.
    ///
    /// Unlike a backup's [`crate::backup::Event::Progress`], the eligible set is known in
    /// full before the first row is read, so `files_known`/`bytes_known` never grow after
    /// [`Event::Started`] — there is no scanning phase to report.
    Progress {
        /// Rows the pass has finished reading, whatever it decided about them.
        files_done: u64,
        /// Rows the pass will read in total.
        files_known: u64,
        /// Bytes read and hashed so far.
        bytes_done: u64,
        /// Bytes the eligible rows record having, in total.
        bytes_known: u64,
    },
    /// A tracked row has nothing at the destination to read.
    Missing {
        /// The path, relative to the flow's source root.
        rel_path: &'a Path,
    },
    /// Something worth saying that is not about a specific row.
    Warn(&'a str),
    /// The pass is over, however it ended.
    Ended {
        /// What the pass did.
        summary: &'a Summary,
    },
}

/// Told what a verify pass is doing, as it happens.
pub trait Observer {
    /// Handles one event. Must not block for long: this is called on the hashing path.
    fn on(&mut self, event: &Event<'_>);
}

/// Re-reads and re-hashes every eligible row of `flow_name`, recording the outcome.
///
/// Eligible rows are those in [`FileState::Copied`], plus [`FileState::Verified`] ones
/// too when `opts.all` is set. Every other state has nothing at the destination worth
/// reading yet, or nothing that should still be there.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if the flow is unknown, [`NodhError::FlowBusy`] if a
/// backup of it is already running, [`NodhError::Destination`] if the destination itself
/// cannot be read (not to be confused with one missing file, which is a normal outcome
/// recorded in the summary), or [`NodhError::Catalog`] if the index cannot be written.
pub fn run(
    conn: &Connection,
    flow_name: &str,
    opts: Options,
    cancel: &Cancel,
    observer: &mut dyn Observer,
) -> Result<Summary> {
    let detail = flows::get(conn, flow_name)?;
    let sink = backend::open_sink_at(&detail.dst, &detail.flow.dest_prefix, &detail.flow.uuid)?;

    // Same per-flow lock a backup run takes, so the two cannot race over the same rows
    // or the same destination tree.
    let lock = runlock::acquire(conn, &detail.dst, &detail.flow, &host::name())?;
    if matches!(lock, runlock::LockGuard::Unsupported) {
        observer.on(&Event::Warn(
            "S3 provider does not support conditional writes needed for locking; proceeding without a per-flow lock",
        ));
    }

    // Under the lock, so any row still `running` belongs to a process that died.
    crate::stale_runs::reclaim(conn, detail.id)?;

    let mut summary = Summary {
        flow: detail.flow.name.clone(),
        ..Summary::default()
    };

    let run_id = runs::start_kind(
        conn,
        detail.id,
        runs::KIND_VERIFY,
        &host::name(),
        &time::now_rfc3339(),
    )?;
    let result = execute_verify(
        VerifyCtx {
            conn,
            flow_id: detail.id,
            flow_name: &detail.flow.name,
            sink: sink.as_ref(),
            cancel,
        },
        opts,
        observer,
        &mut summary,
    );
    let summary_json = verify_summary_json(&summary, opts.all);
    runs::finish_with_summary(
        conn,
        run_id,
        operation_status(&summary, &result),
        &time::now_rfc3339(),
        i64::try_from(summary.files_verified).unwrap_or(i64::MAX),
        i64::try_from(summary.bytes_hashed).unwrap_or(i64::MAX),
        Some(&summary_json),
    )?;

    result?;
    observer.on(&Event::Ended { summary: &summary });
    Ok(summary)
}

#[derive(Clone, Copy)]
struct VerifyCtx<'a> {
    conn: &'a Connection,
    flow_id: i64,
    flow_name: &'a str,
    sink: &'a dyn Sink,
    cancel: &'a Cancel,
}

fn execute_verify(
    ctx: VerifyCtx<'_>,
    opts: Options,
    observer: &mut dyn Observer,
    summary: &mut Summary,
) -> Result<()> {
    let mut rows = Vec::new();
    files::for_each(ctx.conn, ctx.flow_id, &mut |row| {
        // Only regular files have bytes to re-read. A directory, a symlink and the
        // other kinds are recorded `Copied` too, but nothing about them is hashed —
        // hashing them here would mean opening a directory as a file.
        let hashable = row.kind == EntryKind::File;
        let eligible = hashable
            && (row.state == FileState::Copied || (opts.all && row.state == FileState::Verified));
        if eligible {
            rows.push(row);
        }
    })?;

    observer.on(&Event::Started {
        flow: ctx.flow_name,
        all: opts.all,
    });

    let files_known = rows.len() as u64;
    let bytes_known: u64 = rows.iter().map(|row| row.meta.size).sum();

    let mut batch = Batch::new(ctx.conn);
    for (index, row) in rows.iter().enumerate() {
        if ctx.cancel.is_urgent() {
            summary.interrupted = true;
            break;
        }

        let (state, error) = match check_destination(ctx.sink, row, ctx.cancel)? {
            DestCheck::Matches(bytes_read) => {
                summary.files_verified += 1;
                summary.bytes_hashed += bytes_read;
                observer.on(&Event::Verified {
                    rel_path: &row.rel_path,
                });
                (FileState::Verified, None)
            }
            DestCheck::Mismatched(bytes_read) => {
                summary.mismatched += 1;
                summary.bytes_hashed += bytes_read;
                observer.on(&Event::Mismatched {
                    rel_path: &row.rel_path,
                });
                (FileState::Failed, Some("verify: content hash mismatch"))
            }
            DestCheck::Missing => {
                summary.missing += 1;
                observer.on(&Event::Missing {
                    rel_path: &row.rel_path,
                });
                (FileState::Failed, Some("verify: missing at destination"))
            }
        };

        observer.on(&Event::Progress {
            files_done: index as u64 + 1,
            files_known,
            bytes_done: summary.bytes_hashed,
            bytes_known,
        });

        files::upsert(
            batch.begin()?,
            &FileWrite {
                flow_id: ctx.flow_id,
                rel_path: &row.rel_path,
                kind: row.kind,
                meta: &row.meta,
                state,
                // Preserves the run that actually copied this row. `None` here would
                // clear `last_run_id`, and the next real backup's end-of-run sweep
                // (`files::mark_missing`) treats a NULL `last_run_id` as "not touched
                // by the run that just finished" — it would mark every verified row
                // `DeletedFromSource` on the very next backup.
                run_id: row.last_run_id,
                link_target: row.link_target.as_deref(),
                hardlink_of: row.hardlink_of,
                meta_offloaded: row.meta_offloaded,
                content_hash: None,
                error,
                bytes_done: 0,
                staged_name: None,
            },
        )?;
        batch.done()?;
    }
    batch.flush()
}

fn operation_status(summary: &Summary, result: &Result<()>) -> &'static str {
    match result {
        Err(NodhError::Interrupted { .. }) => runs::STATUS_INTERRUPTED,
        Err(_) => runs::STATUS_FAILED,
        Ok(()) if summary.interrupted => runs::STATUS_INTERRUPTED,
        Ok(()) if summary.mismatched > 0 || summary.missing > 0 => runs::STATUS_FAILED,
        Ok(()) => runs::STATUS_COMPLETE,
    }
}

/// `all` is recorded so [`full_verify_due`] can tell a full pass from one that only
/// checked freshly copied rows.
fn verify_summary_json(summary: &Summary, all: bool) -> String {
    serde_json::json!({
        "all": all,
        "files_verified": summary.files_verified,
        "mismatched": summary.mismatched,
        "missing": summary.missing,
        "bytes_hashed": summary.bytes_hashed,
        "interrupted": summary.interrupted,
    })
    .to_string()
}

/// What reading a destination file for verification turned up.
/// What the destination holds for one index row, compared with the hash the index
/// recorded when the row was copied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DestCheck {
    /// The bytes were read and match `content_hash`; this is how many.
    Matches(u64),
    /// The bytes were read and do not match (or the row has no hash); this is how many.
    Mismatched(u64),
    /// There was nothing at the destination to read.
    Missing,
}

/// Re-reads `row`'s destination copy now and compares it with the recorded hash.
///
/// Shared by `nodh verify` and `--delete-source`: a `Verified` state only says that a
/// past pass matched. Anything that removes the other copy must ask the drive again.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] for a read failure other than "not found", or
/// [`NodhError::Interrupted`] on an urgent cancel.
pub(crate) fn check_destination(
    sink: &dyn Sink,
    row: &nodh_index::FileRow,
    cancel: &Cancel,
) -> Result<DestCheck> {
    let reader = match sink.open_for_read(&row.rel_path) {
        Ok(reader) => reader,
        // A row this flow tracks with nothing at the destination to read is a
        // normal outcome, not a destination failure — the same split
        // `Sink::resume`'s `Ok(None)` already draws for a partial that is gone.
        Err(NodhError::Destination { source, .. })
            if source.kind() == std::io::ErrorKind::NotFound =>
        {
            return Ok(DestCheck::Missing);
        }
        Err(e) => return Err(e),
    };
    let (bytes_read, digest) = match hash(reader, &row.rel_path, cancel) {
        Ok(read) => read,
        // A bucket reports a missing object at the first read, not when it is opened.
        Err(NodhError::Destination { source, .. })
            if source.kind() == std::io::ErrorKind::NotFound =>
        {
            return Ok(DestCheck::Missing);
        }
        Err(e) => return Err(e),
    };
    if Some(digest.as_slice()) == row.content_hash.as_deref() {
        Ok(DestCheck::Matches(bytes_read))
    } else {
        Ok(DestCheck::Mismatched(bytes_read))
    }
}

/// The `verify_all_days` interval for `flow_name` when a full verify is due now.
///
/// Reads the setting at flow scope, then the destination location, then the global
/// default, then [`nodh_core::settings::DEFAULT_VERIFY_ALL_DAYS`]. Returns `None` when
/// the setting is `off` or the interval has not passed (see [`full_verify_due`]).
/// Every caller that runs a backup asks this, so a scheduled check runs the same way
/// from the CLI, the desktop app, and MCP.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] for an unknown flow, [`NodhError::Catalog`] if the
/// index cannot be read, or [`NodhError::Validation`] for a bad stored value.
pub fn scheduled_full_verify(
    conn: &Connection,
    flow_name: &str,
    now_secs: u64,
) -> Result<Option<u32>> {
    let detail = flows::get(conn, flow_name)?;
    let every_days = match nodh_index::store::settings::resolve(
        conn,
        nodh_core::settings::KEY_VERIFY_ALL_DAYS,
        Some(detail.id),
        Some(detail.flow.dst_id),
    )? {
        Some(raw) => nodh_core::settings::parse_verify_all_days(&raw)?,
        None => Some(nodh_core::settings::DEFAULT_VERIFY_ALL_DAYS),
    };
    let Some(every_days) = every_days else {
        return Ok(None);
    };
    Ok(full_verify_due(conn, flow_name, every_days, now_secs)?.then_some(every_days))
}

/// Whether `flow_name` is due a full verify (`--all`) under a `every_days` interval.
///
/// Due when the last clean full verify finished `every_days` or more ago. With no full
/// verify yet, the interval counts from the first clean backup, so a new flow is not
/// verified straight after its first copy. A flow that never finished a backup is never
/// due: there is nothing at the destination to check.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] for an unknown flow, or [`NodhError::Catalog`] if the
/// index cannot be read.
pub fn full_verify_due(
    conn: &Connection,
    flow_name: &str,
    every_days: u32,
    now_secs: u64,
) -> Result<bool> {
    let detail = flows::get(conn, flow_name)?;
    let since = match runs::last_full_verify_at(conn, detail.id)? {
        Some(at) => Some(at),
        None => runs::first_backup_at(conn, detail.id)?,
    };
    let Some(since) = since.as_deref().and_then(time::parse_rfc3339) else {
        return Ok(false);
    };
    Ok(now_secs.saturating_sub(since) >= u64::from(every_days) * 86_400)
}

/// Reads `reader` to the end, hashing as it goes.
///
/// Checked against `cancel.is_urgent()` between buffers, the same cadence
/// `copy::hash_source` uses — a multi-gigabyte file's hash is the only place in this
/// pass where a second Ctrl-C would otherwise go unnoticed for a while.
fn hash(
    mut reader: Box<dyn nodh_core::traits::ReadSeek>,
    rel_path: &Path,
    cancel: &Cancel,
) -> Result<(u64, [u8; 32])> {
    let mut hasher = blake3::Hasher::new();
    let mut buffer = vec![0u8; BUFFER_BYTES];
    let mut read_total = 0u64;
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
            return Ok((read_total, *hasher.finalize().as_bytes()));
        }
        hasher.update(&buffer[..read]);
        read_total += read as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flows::{self, AddRequest, FlowDetail};
    use crate::locations::tests::{TempDir, db, request};
    use nodh_core::meta::Meta;

    struct NullObserver;
    impl Observer for NullObserver {
        fn on(&mut self, _event: &Event<'_>) {}
    }

    fn meta(size: u64) -> Meta {
        Meta {
            size,
            mtime_ns: 1_600_000_000_000_000_000,
            ctime_ns: 1_600_000_000_000_000_000,
            btime_ns: None,
            atime_ns: 1_600_000_000_000_000_000,
            mode: 0o100_644,
            uid: 501,
            gid: 20,
            flags: 0,
            dev: 1,
            ino: 2,
            nlink: 1,
            xattrs: Vec::new(),
            acl: None,
            win_attrs: None,
        }
    }

    struct Fixture {
        _dir: TempDir,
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

            Self {
                _dir: dir,
                conn,
                detail,
            }
        }

        /// Writes `body` at the destination and records a `Copied` row for it.
        fn seed_copied(&self, rel: &str, body: &[u8]) {
            let path = self.detail.dest_root().join(rel);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(&path, body).unwrap();
            let hash = blake3::hash(body);
            files::upsert(
                &self.conn,
                &FileWrite {
                    flow_id: self.detail.id,
                    rel_path: Path::new(rel),
                    kind: EntryKind::File,
                    meta: &meta(body.len() as u64),
                    state: FileState::Copied,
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
            .unwrap();
        }

        fn dest_file(&self, rel: &str) -> std::path::PathBuf {
            self.detail.dest_root().join(rel)
        }

        fn row(&self, rel: &str) -> nodh_index::FileRow {
            files::get_by_rel_path(&self.conn, self.detail.id, Path::new(rel))
                .unwrap()
                .unwrap()
        }

        fn run(&self, opts: Options) -> Summary {
            let cancel = Cancel::new();
            run(
                &self.conn,
                &self.detail.flow.name,
                opts,
                &cancel,
                &mut NullObserver,
            )
            .unwrap()
        }
    }

    #[test]
    fn matching_bytes_become_verified() {
        let fx = Fixture::new("match");
        fx.seed_copied("a.txt", b"hello");

        let summary = fx.run(Options::default());
        assert_eq!(summary.files_verified, 1);
        assert_eq!(summary.mismatched, 0);
        assert_eq!(fx.row("a.txt").state, FileState::Verified);
    }

    #[test]
    fn verify_records_operation_history() {
        let fx = Fixture::new("verify-history");
        fx.seed_copied("a.txt", b"hello");

        fx.run(Options::default());

        let run = runs::latest(&fx.conn, fx.detail.id).unwrap().unwrap();
        assert_eq!(run.kind, runs::KIND_VERIFY);
        assert_eq!(run.status, runs::STATUS_COMPLETE);
        assert_eq!(run.files_copied, 1);
        assert_eq!(run.bytes_copied, 5);
        let summary: serde_json::Value = serde_json::from_str(&run.summary_json.unwrap()).unwrap();
        assert_eq!(summary["files_verified"], 1);
        assert_eq!(summary["mismatched"], 0);
    }

    #[test]
    fn altered_destination_bytes_are_marked_failed() {
        let fx = Fixture::new("mismatch");
        fx.seed_copied("a.txt", b"hello");
        std::fs::write(fx.dest_file("a.txt"), b"tampered").unwrap();

        let summary = fx.run(Options::default());
        assert_eq!(summary.mismatched, 1);
        let row = fx.row("a.txt");
        assert_eq!(row.state, FileState::Failed);
        assert_eq!(row.error.as_deref(), Some("verify: content hash mismatch"));
    }

    #[test]
    fn a_missing_destination_file_is_marked_failed() {
        let fx = Fixture::new("missing");
        fx.seed_copied("a.txt", b"hello");
        std::fs::remove_file(fx.dest_file("a.txt")).unwrap();

        let summary = fx.run(Options::default());
        assert_eq!(summary.missing, 1);
        let row = fx.row("a.txt");
        assert_eq!(row.state, FileState::Failed);
        assert_eq!(row.error.as_deref(), Some("verify: missing at destination"));
    }

    #[test]
    fn a_verified_row_is_skipped_unless_all_is_set() {
        let fx = Fixture::new("skip-verified");
        fx.seed_copied("a.txt", b"hello");
        fx.run(Options::default());
        assert_eq!(fx.row("a.txt").state, FileState::Verified);

        // Tamper with the already-verified file. A plain run must not touch it again.
        std::fs::write(fx.dest_file("a.txt"), b"tampered").unwrap();
        let summary = fx.run(Options::default());
        assert_eq!(summary.considered(), 0);
        assert_eq!(fx.row("a.txt").state, FileState::Verified);

        // `--all` re-checks it and catches the tamper.
        let summary = fx.run(Options { all: true });
        assert_eq!(summary.mismatched, 1);
        assert_eq!(fx.row("a.txt").state, FileState::Failed);
    }

    #[test]
    fn a_pending_row_is_never_touched() {
        let fx = Fixture::new("pending");
        files::upsert(
            &fx.conn,
            &FileWrite {
                flow_id: fx.detail.id,
                rel_path: Path::new("never-copied.txt"),
                kind: EntryKind::File,
                meta: &meta(5),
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

        let summary = fx.run(Options { all: true });
        assert_eq!(summary.considered(), 0);
        assert_eq!(fx.row("never-copied.txt").state, FileState::Pending);
    }

    #[test]
    fn a_copied_directory_row_is_never_opened_as_a_file() {
        // Regression guard: directories are recorded `Copied` too, and `for_each` does
        // not filter by kind. Sweeping one into the eligible set means calling
        // `open_for_read` on a directory path, which fails loudly rather than quietly.
        let fx = Fixture::new("dir-row");
        files::upsert(
            &fx.conn,
            &FileWrite {
                flow_id: fx.detail.id,
                rel_path: Path::new("sub"),
                kind: EntryKind::Dir,
                meta: &meta(0),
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
        .unwrap();
        std::fs::create_dir_all(fx.dest_file("sub")).unwrap();

        let summary = fx.run(Options::default());
        assert_eq!(summary.considered(), 0);
        assert_eq!(fx.row("sub").state, FileState::Copied);
    }

    #[test]
    fn verifying_preserves_the_copying_runs_last_run_id() {
        // Regression guard: if verify cleared `last_run_id`, the next real backup's
        // end-of-run sweep would mark every verified row `DeletedFromSource`.
        let fx = Fixture::new("preserve-run-id");
        fx.seed_copied("a.txt", b"hello");
        assert_eq!(fx.row("a.txt").last_run_id, Some(1));

        fx.run(Options::default());
        assert_eq!(fx.row("a.txt").last_run_id, Some(1));
    }

    #[test]
    fn cancelling_mid_pass_stops_before_the_next_file() {
        let fx = Fixture::new("cancel");
        fx.seed_copied("a.txt", b"hello");
        fx.seed_copied("b.txt", b"world");

        let cancel = Cancel::new();
        cancel.request();
        cancel.request(); // running -> requested -> urgent

        let summary = run(
            &fx.conn,
            &fx.detail.flow.name,
            Options::default(),
            &cancel,
            &mut NullObserver,
        )
        .unwrap();
        assert!(summary.interrupted);
        assert_eq!(summary.considered(), 0);
    }

    #[test]
    fn progress_reports_the_full_known_total_from_the_first_event() {
        struct Collector(Vec<(u64, u64, u64, u64)>);
        impl Observer for Collector {
            fn on(&mut self, event: &Event<'_>) {
                if let Event::Progress {
                    files_done,
                    files_known,
                    bytes_done,
                    bytes_known,
                } = *event
                {
                    self.0
                        .push((files_done, files_known, bytes_done, bytes_known));
                }
            }
        }

        let fx = Fixture::new("progress");
        fx.seed_copied("a.txt", b"hello");
        fx.seed_copied("b.txt", b"world!");

        let mut collector = Collector(Vec::new());
        run(
            &fx.conn,
            &fx.detail.flow.name,
            Options::default(),
            &Cancel::new(),
            &mut collector,
        )
        .unwrap();

        assert_eq!(collector.0.len(), 2, "one Progress event per row");
        // files_known/bytes_known must not grow between events: the whole eligible set
        // was already in hand before the first row was read.
        for &(_, files_known, _, bytes_known) in &collector.0 {
            assert_eq!(files_known, 2);
            assert_eq!(bytes_known, 11);
        }
        assert_eq!(collector.0[0].0, 1);
        assert_eq!(collector.0[1].0, 2);
        let (_, _, bytes_done, _) = collector.0[1];
        assert_eq!(bytes_done, 11, "the last event reports every byte hashed");
    }

    const DAY: u64 = 86_400;
    const NOW: u64 = 1_800_000_000;

    fn record(fx: &Fixture, kind: &str, days_ago: u64, summary: Option<&str>) {
        let at = time::format_rfc3339(NOW - days_ago * DAY);
        let id = runs::start_kind(&fx.conn, fx.detail.id, kind, "host", &at).unwrap();
        runs::finish_with_summary(&fx.conn, id, runs::STATUS_COMPLETE, &at, 0, 0, summary).unwrap();
    }

    fn due(fx: &Fixture, every_days: u32) -> bool {
        full_verify_due(&fx.conn, &fx.detail.flow.name, every_days, NOW).unwrap()
    }

    #[test]
    fn a_flow_with_no_finished_backup_is_never_due() {
        let fx = Fixture::new("due-none");
        assert!(!due(&fx, 1));
    }

    #[test]
    fn with_no_full_verify_the_interval_counts_from_the_first_backup() {
        let fx = Fixture::new("due-first");
        record(&fx, runs::KIND_BACKUP, 10, None);
        assert!(!due(&fx, 30), "a 10-day-old flow is not due under 30 days");
        assert!(due(&fx, 7));
    }

    #[test]
    fn a_recent_full_verify_resets_the_interval_and_a_partial_one_does_not() {
        let fx = Fixture::new("due-reset");
        record(&fx, runs::KIND_BACKUP, 60, None);
        record(&fx, runs::KIND_VERIFY, 1, Some(r#"{"all":false}"#));
        assert!(
            due(&fx, 30),
            "a verify of new copies only is not a full verify"
        );
        record(&fx, runs::KIND_VERIFY, 5, Some(r#"{"all":true}"#));
        assert!(!due(&fx, 30));
        assert!(due(&fx, 5));
    }
}
