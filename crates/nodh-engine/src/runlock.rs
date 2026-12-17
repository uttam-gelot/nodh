//! The per-flow run lock.
//!
//! Two `nodh backup nightly` in two terminals would walk the same source, publish into
//! the same tree and stage into the same directory, interleaving two runs' decisions
//! about the same files. The second one is refused instead.
//!
//! Keyed on the **flow**, not on the destination and not on the catalog database. Two
//! unrelated flows writing to one drive are a supported arrangement, and a lock on the
//! drive would make them queue behind each other for no reason.
//!
//! # Why there is no stale-lock handling
//!
//! The lock is `flock(2)` on a file, and the kernel drops it when the last descriptor
//! closes — on a clean exit, on `SIGKILL`, on a panic, and on the volume being
//! unplugged mid-run. There is therefore no such thing as a lock left behind by a dead
//! process, which is what every `--force-unlock` flag in every other tool exists to
//! clear up. The lock *file* persists; only the lock matters, and it does not.
//!
//! # One sharp edge: `fork` inherits the lock
//!
//! A `flock` lives on the open file description, and `fork(2)` duplicates every
//! descriptor. A child process therefore inherits this lock and keeps it alive until it
//! `exec`s — Rust opens files `O_CLOEXEC`, so `exec` releases it, but the window between
//! the two is real. Measured on macOS with four threads spawning `/usr/bin/true` in a
//! loop, a lock released by its holder was still reported as held a few times in two
//! thousand attempts.
//!
//! Two things follow. [`crate::host::name`] uses `gethostname(2)` rather than shelling
//! out to `hostname(1)`, removing the only spawn on the run path. And [`acquire`]
//! retries for a fraction of a second before believing the answer, because a lock that
//! disappears in ten milliseconds was never held by a live run — while a genuinely busy
//! flow stays busy for minutes and still reports promptly.
//!
//! # The seam this crosses
//!
//! `flock` comes from `nodh-fs-local`, so [`acquire_local`] reaches past the
//! [`nodh_core::Sink`] abstraction and assumes the destination is a local filesystem. An
//! S3 destination has no `flock` and uses [`nodh_fs_s3::lock`] instead — a conditional-PUT
//! claim with TTL-based reclaim rather than a kernel lock. [`acquire`] dispatches
//! between the two per [`nodh_core::LocationKind`].

use nodh_core::{Flow, Location, LocationKind, NodhError, Result};
use nodh_index::{Connection, location_file};
use nodh_os::{Current, Platform as _};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;

/// An exclusive claim on one flow, released when this is dropped.
///
/// The lock's lifetime is the file handle's, which is why this must be held for as long
/// as the run — binding it to `_` rather than a name would release it immediately.
#[derive(Debug)]
pub struct RunLock {
    /// Held only for its lifetime. Closing it is what releases the `flock`.
    _file: File,
}

/// What [`acquire`] returns — a lock held for as long as it lives, or a documented
/// reason none was taken.
pub enum LockGuard {
    /// A local `flock`, released on drop.
    Local(RunLock),
    /// An S3 conditional-PUT claim, released (best-effort) on drop.
    S3 {
        /// The claim in the bucket.
        claim: nodh_fs_s3::S3Lock,
        /// The kernel lock on this computer, held for as long as the claim. Declared after
        /// it so that the claim is deleted first.
        on_host: Option<RunLock>,
    },
    /// The S3 provider does not support the conditional-write semantics locking
    /// depends on (`nodh_fs_s3::LockOutcome::Unsupported`). Not an error — the run
    /// proceeds without a per-flow lock; callers with an [`nodh_core::Result`]-shaped
    /// observer should warn the user.
    Unsupported,
}

impl std::fmt::Debug for LockGuard {
    // `nodh_fs_s3::S3Lock` does not implement `Debug` (it holds a live `Arc<dyn
    // ObjectStore>`, not a useful debug surface), so this can't be `#[derive(Debug)]`.
    // Only the variant name is needed — call sites only print this on a failed
    // `unwrap`/`unwrap_err` in tests.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Local(_) => write!(f, "LockGuard::Local"),
            Self::S3 { .. } => write!(f, "LockGuard::S3"),
            Self::Unsupported => write!(f, "LockGuard::Unsupported"),
        }
    }
}

/// Takes the run lock for `flow` on `dst`, dispatching on [`Location::kind`].
///
/// A claim in a bucket outlives a run that dies or loses its connection. `conn` gives the
/// folder of the catalog, where a kernel lock shows whether another run on this computer is
/// alive, so that a claim left behind here does not block the next run until it expires.
///
/// # Errors
///
/// Returns [`NodhError::FlowBusy`] if another process is running this flow, or
/// [`NodhError::Destination`] if the lock cannot be taken — an unplugged drive or a
/// filesystem with no locking (local), or a real S3 error (remote). For S3, also
/// returns [`NodhError::Validation`] if `dst.s3` is `None`.
pub fn acquire(conn: &Connection, dst: &Location, flow: &Flow, host: &str) -> Result<LockGuard> {
    match dst.kind {
        LocationKind::Local => acquire_local(&dst.path, flow, host).map(LockGuard::Local),
        LocationKind::S3 => {
            let on_host = acquire_on_host(conn, flow, host)?;
            let claimant = nodh_fs_s3::lock::Claimant {
                host,
                alone_on_host: on_host.is_some() && host != crate::host::UNKNOWN,
            };
            match nodh_fs_s3::lock::acquire(dst, flow, claimant)? {
                nodh_fs_s3::LockOutcome::Acquired(claim) => Ok(LockGuard::S3 { claim, on_host }),
                nodh_fs_s3::LockOutcome::Unsupported => Ok(LockGuard::Unsupported),
            }
        }
    }
}

/// Takes the kernel lock that says a run of `flow` is alive on this computer.
///
/// `None` when the catalog has no folder (an in-memory one) or its filesystem has no
/// locking. The claim in the bucket still keeps two runs apart then; only the early
/// takeover of an abandoned claim is lost.
fn acquire_on_host(conn: &Connection, flow: &Flow, host: &str) -> Result<Option<RunLock>> {
    let Some(dir) = conn
        .path()
        .filter(|path| !path.is_empty())
        .and_then(|path| Path::new(path).parent())
    else {
        return Ok(None);
    };
    match lock_in(&dir.join("locks"), flow, host) {
        Ok(lock) => Ok(Some(lock)),
        Err(e @ NodhError::FlowBusy { .. }) => Err(e),
        Err(_) => Ok(None),
    }
}

/// Takes the local `flock`-based run lock for `flow` on `dst_root`.
///
/// # Errors
///
/// Returns [`NodhError::FlowBusy`] if another process is running this flow, or
/// [`NodhError::Destination`] if the lock file cannot be created — an unplugged drive, or
/// a filesystem with no locking.
fn acquire_local(dst_root: &Path, flow: &Flow, host: &str) -> Result<RunLock> {
    lock_in(&location_file::locks_path(dst_root), flow, host)
}

/// Takes the kernel lock for `flow` on a file in `dir`, which is created if absent.
fn lock_in(dir: &Path, flow: &Flow, host: &str) -> Result<RunLock> {
    std::fs::create_dir_all(dir).map_err(|e| NodhError::destination_io(dir, e))?;

    // Named by UUID rather than by the flow's name: a flow can be renamed, and a rename
    // that silently moved the lock would let a run started before it and one started
    // after it proceed at the same time.
    let path = dir.join(format!("{}.lock", flow.uuid));
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|e| NodhError::destination_io(&path, e))?;

    if !try_lock_briefly(&file, &path)? {
        return Err(NodhError::FlowBusy {
            flow: flow.name.clone(),
        });
    }

    // Written only after the lock is held, and never read back by the code that decides.
    // `flock` is the authority; this is for a person looking at the drive wondering what
    // has it. Treating a file body as authoritative is how tools end up with locks that
    // outlive their processes.
    write_holder(&mut file, host);

    Ok(RunLock { _file: file })
}

/// How many times to ask before believing the lock is held.
const ATTEMPTS: u32 = 5;
/// How long to wait between asks.
const RETRY_DELAY: std::time::Duration = std::time::Duration::from_millis(20);

/// Tries the lock a few times over about a tenth of a second.
///
/// Not a wait-for-the-other-run loop: 100 ms is nowhere near long enough to be one, and
/// a caller who has to queue behind a real backup should be told so immediately. It
/// exists for the `fork` window described in the module docs — a descriptor duplicated
/// into a child that has not reached `exec` yet holds a lock whose owner has already
/// let go. That resolves in microseconds; a real run does not.
fn try_lock_briefly(file: &File, path: &Path) -> Result<bool> {
    for attempt in 1..=ATTEMPTS {
        if Current::try_lock_exclusive(file, path)? {
            return Ok(true);
        }
        if attempt < ATTEMPTS {
            std::thread::sleep(RETRY_DELAY);
        }
    }
    Ok(false)
}

/// Records who holds the lock, for a human. Failure changes nothing and is ignored.
fn write_holder(file: &mut File, host: &str) {
    // Truncate rather than append: the file accumulates one run's worth of debug detail,
    // not a history. The history lives in the `runs` table.
    file.set_len(0).ok();
    writeln!(file, "host={host} pid={}", std::process::id()).ok();
    file.flush().ok();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "nodh-runlock-{tag}-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            std::fs::remove_dir_all(&path).ok();
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).ok();
        }
    }

    fn flow(name: &str, uuid: &str) -> Flow {
        Flow {
            uuid: uuid.to_owned(),
            name: name.to_owned(),
            src_id: 1,
            dst_id: 2,
            dest_prefix: PathBuf::from(name),
            excludes: Vec::new(),
            created_at: "2026-08-08T00:00:00Z".to_owned(),
        }
    }

    #[test]
    fn a_second_run_of_one_flow_is_refused() {
        let dir = TempDir::new("busy");
        let nightly = flow("nightly", "uuid-nightly");

        let held = acquire_local(&dir.0, &nightly, "laptop").unwrap();

        let err = acquire_local(&dir.0, &nightly, "laptop").unwrap_err();
        assert!(matches!(err, NodhError::FlowBusy { .. }), "{err:?}");
        assert_eq!(err.exit_code(), 2);
        assert!(err.to_string().contains("nightly"), "{err}");

        drop(held);
    }

    #[test]
    fn dropping_the_lock_lets_the_next_run_in() {
        // The property that replaces stale-lock detection: a lock ends when its holder
        // does, so nothing has to decide whether a previous run is still alive.
        let dir = TempDir::new("release");
        let nightly = flow("nightly", "uuid-nightly");

        let held = acquire_local(&dir.0, &nightly, "laptop").unwrap();
        drop(held);

        let again = acquire_local(&dir.0, &nightly, "laptop");
        assert!(again.is_ok(), "{:?}", again.err());
    }

    #[test]
    fn two_flows_into_one_destination_do_not_block_each_other() {
        // Why the lock is keyed on the flow and not on the drive. Backing up documents
        // and photos to the same HDD at once is a supported arrangement.
        let dir = TempDir::new("twoflows");
        let a = acquire_local(&dir.0, &flow("nightly", "uuid-nightly"), "laptop").unwrap();
        let b = acquire_local(&dir.0, &flow("weekly", "uuid-weekly"), "laptop");
        assert!(b.is_ok(), "{:?}", b.err());
        drop((a, b));
    }

    #[test]
    fn the_lock_is_keyed_on_the_uuid_not_the_name() {
        // A renamed flow is the same flow. Keying on the name would let a run started
        // before the rename and one started after it proceed at the same time.
        let dir = TempDir::new("rename");
        let before = acquire_local(&dir.0, &flow("nightly", "uuid-1"), "laptop").unwrap();
        let after = acquire_local(&dir.0, &flow("renamed", "uuid-1"), "laptop");
        assert!(
            matches!(after, Err(NodhError::FlowBusy { .. })),
            "{after:?}"
        );
        drop(before);
    }

    #[test]
    fn the_holder_is_recorded_for_a_person_reading_the_drive() {
        let dir = TempDir::new("holder");
        let held = acquire_local(&dir.0, &flow("nightly", "uuid-nightly"), "laptop").unwrap();

        let body =
            std::fs::read_to_string(location_file::locks_path(&dir.0).join("uuid-nightly.lock"))
                .unwrap();
        assert!(body.contains("host=laptop"), "{body}");
        assert!(
            body.contains(&format!("pid={}", std::process::id())),
            "{body}"
        );

        drop(held);
    }

    #[test]
    fn a_destination_that_cannot_be_written_is_a_destination_error() {
        // The unplugged-drive case: exit 4, not a confusing "flow is busy". A file stands
        // in for the drive root. A made-up absolute path is not safe: on Windows
        // `/definitely/not/mounted` names a folder on the current drive, which can be
        // created.
        let dir = TempDir::new("unwritable");
        let root = dir.0.join("not-a-folder");
        std::fs::write(&root, b"").unwrap();
        let err = acquire_local(&root, &flow("nightly", "uuid-nightly"), "laptop").unwrap_err();
        assert_eq!(err.exit_code(), 4, "{err}");
    }

    #[test]
    fn an_s3_destination_without_config_is_a_validation_error() {
        // Proves the dispatcher actually reaches nodh_fs_s3::lock::acquire's own check
        // rather than misrouting an S3 destination through the local flock path.
        let dst = Location {
            uuid: "uuid-s3".to_owned(),
            name: "cloud".to_owned(),
            kind: LocationKind::S3,
            path: PathBuf::from("prefix"),
            volume_id: None,
            caps: nodh_core::LocationCaps::default(),
            s3: None,
            probed_at: None,
            created_at: "2026-08-08T00:00:00Z".to_owned(),
        };

        let conn = Connection::open_in_memory().unwrap();
        let err = acquire(&conn, &dst, &flow("nightly", "uuid-nightly"), "laptop").unwrap_err();
        assert_eq!(err.exit_code(), 2, "{err}");
    }
}
