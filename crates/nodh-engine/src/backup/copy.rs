//! Moving one entry's bytes from a source to a sink.
//!
//! Everything here works through `Box<dyn Source>` and `Box<dyn Sink>` and knows
//! nothing about local filesystems, which is what will let an `S3Sink` reuse it
//! unchanged.

use nodh_core::meta::{Entry, Meta};
use nodh_core::settings::Durability;
use nodh_core::traits::{Sink, Source, StagedHandle, StagedWrite, UnsyncedStage};
use nodh_core::{Cancel, NodhError, Result};
use std::io::Read;
use std::path::Path;

/// Read/write buffer size.
///
/// Large enough that per-call overhead disappears against the syscall, small enough
/// that a few hundred of them in flight is not a memory problem when M3 makes this
/// parallel. `std::fs::copy` would be the obvious alternative and is not usable: it
/// does not preserve timestamps, and it cannot hash the stream on the way past.
const BUFFER_BYTES: usize = 1024 * 1024;

/// How often a copy in progress is made durable and recorded.
///
/// This is the resume granularity and, because a file smaller than one interval never
/// reaches its first checkpoint, it is also the threshold. One number rather than two:
/// a separate size gate would only add a value a file could sit just below and behave
/// differently for no reason the operator could see.
///
/// The cost of each one is an `fsync` of the staging slot plus a committed index write.
/// Set against 64 MiB of copying, both disappear; set against a 40 GB file, they are what
/// makes an unplugged drive cost the last few seconds instead of the whole transfer.
pub const CHECKPOINT_BYTES: u64 = 64 * 1024 * 1024;

/// What a completed copy produced.
#[derive(Debug, Clone)]
pub struct Copied {
    /// Bytes published at the destination.
    pub bytes: u64,
    /// BLAKE3-256 of the content, computed during the copy rather than in a second pass.
    pub hash: [u8; 32],
    /// Whether the destination could not store some of the entry's metadata.
    pub meta_offloaded: bool,
    /// Whether this copy continued a partial one rather than starting over.
    pub resumed: bool,
    /// Whether the bytes were shared rather than written.
    pub cloned: bool,
}

/// A partial copy a previous run left staged, and how much of it is durable.
#[derive(Debug, Clone, Copy)]
pub struct Resume<'a> {
    /// The staging slot holding the bytes, as `files.staged_name` records it.
    pub staged_name: &'a str,
    /// How many bytes of the file are in that slot and confirmed on the device.
    pub bytes_done: u64,
}

/// Everything one file's copy needs.
///
/// A struct because the list is past the point where positional arguments can be read at
/// the call site, and because `resume` and `checkpoint_bytes` are both easy to pass in the
/// wrong order otherwise. The same shape `FileWrite` and `journal::Change` use.
#[derive(Clone, Copy)]
pub struct Job<'a> {
    /// Where the bytes come from.
    pub source: &'a dyn Source,
    /// Where they go.
    pub sink: &'a dyn Sink,
    /// The source root `entry.rel_path` is relative to.
    pub src_root: &'a Path,
    /// The entry being copied.
    pub entry: &'a Entry,
    /// The stop switch, checked between buffers.
    pub cancel: &'a Cancel,
    /// A partial copy to continue, when the index has one worth continuing.
    pub resume: Option<Resume<'a>>,
    /// How much to copy between checkpoints.
    pub checkpoint_bytes: u64,
    /// Whether [`publish`] waits for the drive before it renames the file.
    pub durability: Durability,
}

/// Copies one regular file, hashing it as it goes.
///
/// One read pass, not two: hashing after the copy would double the I/O on the slowest
/// part of the pipeline, and hashing the *destination* would measure what was written
/// rather than what was read.
///
/// Every [`Job::checkpoint_bytes`] the staging slot is `fsync`ed and `checkpoint` is
/// called with the slot's name and the offset now durable in it. The callback is what
/// writes that offset into the index, and the order is the guarantee: the bytes are on the
/// device before anything claims they are.
///
/// A failure before the first checkpoint aborts the staged write, so a half-copied file
/// leaves nothing behind. After one, the partial is *kept*: the index names it, and
/// discarding thirty-eight gigabytes because the last two could not be written is the
/// thing checkpointing exists to prevent. A second Ctrl-C splits the same way.
///
/// # Errors
///
/// Returns [`NodhError::Source`] if the file cannot be read,
/// [`NodhError::Destination`] if it cannot be written or published, or
/// [`NodhError::Interrupted`] if the operator asked twice to stop.
pub fn copy_file(
    job: &Job<'_>,
    checkpoint: &mut dyn FnMut(&str, u64) -> Result<()>,
) -> Result<Copied> {
    let staged = stage_file(job, checkpoint)?;
    publish(job, staged)
}

/// A file whose bytes are all staged, not yet durable or published. Holds the staged
/// file open: see [`UnsyncedStage`].
pub struct StagedCopy {
    unsynced: Box<dyn UnsyncedStage>,
    hash: [u8; 32],
    resumed: bool,
}

/// The first half of [`copy_file`]: copy and hash into staging, without the wait for
/// the drive. [`publish`] does that wait, maybe on another thread.
///
/// # Errors
///
/// As [`copy_file`].
pub fn stage_file(
    job: &Job<'_>,
    checkpoint: &mut dyn FnMut(&str, u64) -> Result<()>,
) -> Result<StagedCopy> {
    let abs = job.src_root.join(&job.entry.rel_path);
    let mut reader = job.source.open(&abs)?;
    let mut staged = open(job)?;

    // Bytes of this file the index has already been told about. Non-zero from the start
    // when a partial was reopened, and the switch that decides whether a failure keeps
    // the staged file or discards it.
    let mut durable = staged.bytes_written();
    let resumed = durable > 0;

    let mut hasher = blake3::Hasher::new();
    let streamed = stream(
        job,
        reader.as_mut(),
        staged.as_mut(),
        &abs,
        &mut durable,
        &mut hasher,
        checkpoint,
    );

    if let Err(e) = streamed {
        if durable == 0 {
            // Built before the writer is dropped, because the token is all `abort` needs
            // and holding the writer alive any longer would keep the file open.
            let handle = StagedHandle {
                staged_name: staged.staged_name().to_owned(),
                bytes_written: staged.bytes_written(),
            };
            drop(staged);
            job.sink.abort(handle).ok();
        }
        return Err(e);
    }

    let unsynced = staged.finish_deferred()?;
    Ok(StagedCopy {
        unsynced,
        hash: *hasher.finalize().as_bytes(),
        resumed,
    })
}

/// The second half of [`copy_file`]: make sure the staged bytes will be durable, then
/// rename the file into place.
///
/// In [`Durability::Safe`] mode it waits for the drive first, and the rename never
/// happens before the wait succeeds. In [`Durability::Fast`] mode it renames at once,
/// and the sink's next [`Sink::flush_durable`] writes the bytes before the index
/// commits the file. The caller must use `Fast` only where
/// [`Sink::can_skip_file_waits`] is `true`.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if the drive reports an error or the file cannot
/// be published. A failed wait leaves the staged file in place for the resume path to
/// reconcile, as a failed `finish` does.
pub fn publish(job: &Job<'_>, staged: StagedCopy) -> Result<Copied> {
    let handle = match job.durability {
        Durability::Safe => staged.unsynced.make_durable()?,
        Durability::Fast => staged.unsynced.skip_wait(),
    };
    let outcome = match job
        .sink
        .commit(handle.clone(), &job.entry.rel_path, &job.entry.meta)
    {
        Ok(outcome) => outcome,
        Err(e) => {
            job.sink.abort(handle).ok();
            return Err(e);
        }
    };

    Ok(Copied {
        bytes: outcome.bytes_written,
        hash: staged.hash,
        meta_offloaded: outcome.meta_offloaded(),
        resumed: staged.resumed,
        cloned: false,
    })
}

/// Publishes one regular file by sharing its blocks, if the destination can.
///
/// `Ok(None)` means the fast path does not apply and [`copy_file`] should run instead —
/// a different volume, a filesystem without copy-on-write, or a partial copy worth
/// finishing. It is the usual answer: a backup onto an external drive is cross-volume and
/// never clones.
///
/// The bytes are never read on the way to the destination, so the hash has to come from
/// somewhere, and it comes from a second pass over the **source**. That is not the
/// compromise it looks like. A clone shares extents: the source and the destination are
/// the same blocks until one of them is written to, so "what was read" and "what landed"
/// are not two things a clone could disagree about. The cost is one read where the
/// streaming path costs a read *and* a write, and the hash is what makes M4's `nodh verify`
/// and the `--delete-source` gate able to say anything at all about the file.
///
/// No checkpointing. A clone is instantaneous, so there is no partial worth recording; an
/// interrupted hash pass discards the staged clone and the next run clones again, which is
/// cheaper than the bookkeeping to avoid it.
///
/// # Errors
///
/// Returns [`NodhError::Source`] if the file cannot be read for hashing,
/// [`NodhError::Destination`] if the clone cannot be published, or
/// [`NodhError::Interrupted`] if the operator asked twice to stop.
pub fn clone_file(job: &Job<'_>) -> Result<Option<Copied>> {
    // A checkpointed partial is worth finishing, and cloning would throw away bytes that
    // are already on the drive and already recorded. `copy_file` resumes it instead.
    if job.resume.is_some() {
        return Ok(None);
    }

    let abs = job.src_root.join(&job.entry.rel_path);
    let Some(handle) = job.sink.clone_into_staging(&abs)? else {
        return Ok(None);
    };

    let hashed = match hash_source(job, &abs) {
        Ok(hashed) => hashed,
        Err(e) => {
            job.sink.abort(handle).ok();
            return Err(e);
        }
    };

    // The source grew or shrank between the clone and the read, so the hash describes a
    // file the destination does not hold. Not an error — the streaming path copies and
    // hashes in one pass and cannot disagree with itself, so hand it over.
    if hashed.0 != handle.bytes_written {
        job.sink.abort(handle).ok();
        return Ok(None);
    }

    let outcome = match job
        .sink
        .commit(handle.clone(), &job.entry.rel_path, &job.entry.meta)
    {
        Ok(outcome) => outcome,
        Err(e) => {
            job.sink.abort(handle).ok();
            return Err(e);
        }
    };

    Ok(Some(Copied {
        bytes: outcome.bytes_written,
        hash: hashed.1,
        meta_offloaded: outcome.meta_offloaded(),
        resumed: false,
        cloned: true,
    }))
}

/// Reads the source once and returns how many bytes it held and their hash.
///
/// Cancellation is checked between buffers, as in [`stream`]: a clone of a forty-gigabyte
/// file is instant but hashing it is not, and this is the only place in that path where
/// the operator's second Ctrl-C can be noticed.
fn hash_source(job: &Job<'_>, abs: &Path) -> Result<(u64, [u8; 32])> {
    let mut reader = job.source.open(abs)?;
    let mut hasher = blake3::Hasher::new();
    let mut buffer = vec![0u8; BUFFER_BYTES];
    let mut read_total = 0u64;

    loop {
        if job.cancel.is_urgent() {
            return Err(NodhError::Interrupted {
                files_copied: 0,
                bytes_copied: 0,
            });
        }

        let read = reader
            .read(&mut buffer)
            .map_err(|e| NodhError::source_io(abs, e))?;
        if read == 0 {
            return Ok((read_total, *hasher.finalize().as_bytes()));
        }
        hasher.update(&buffer[..read]);
        read_total += read as u64;
    }
}

/// Reopens the partial this job was given, or starts a fresh staging slot.
///
/// A partial the sink will not hand back — deleted, or shorter than the index claims — is
/// not an error. Copying from the beginning is the answer, and it is the answer this
/// function gives without involving the caller.
fn open(job: &Job<'_>) -> Result<Box<dyn StagedWrite>> {
    if let Some(resume) = job.resume
        && let Some(staged) = job.sink.resume(resume.staged_name, resume.bytes_done)?
    {
        return Ok(staged);
    }
    job.sink
        .begin_sized(&job.entry.rel_path, job.entry.meta.size)
}

/// The read/hash/write loop, split out so the caller can decide what to do on failure.
///
/// `durable` comes in holding the offset already staged and recorded, and goes out holding
/// whatever the last checkpoint recorded — so the caller can read it after an error to
/// tell a partial worth keeping from one worth discarding.
fn stream(
    job: &Job<'_>,
    reader: &mut dyn Read,
    staged: &mut dyn StagedWrite,
    src_path: &Path,
    durable: &mut u64,
    hasher: &mut blake3::Hasher,
    checkpoint: &mut dyn FnMut(&str, u64) -> Result<()>,
) -> Result<()> {
    // Where writing begins. Everything before it is already staged, and is read again only
    // to rebuild the hash — BLAKE3 has no resumable mid-stream state, so the hash of the
    // prefix has to come from somewhere. It comes from the source, not from the staged
    // file: hashing the destination would describe what was written rather than what was
    // read, and it would read from the slow side of the copy.
    let skip_to = *durable;
    let mut consumed = 0u64;
    let mut buffer = vec![0u8; BUFFER_BYTES];

    loop {
        // Between buffers, not between files: this branch exists for the 40 GB video
        // that would otherwise take minutes to reach the next chance to stop. One
        // relaxed atomic load per megabyte is not measurable against the write.
        if job.cancel.is_urgent() {
            // Past a checkpoint the partial is being kept, so it is worth carrying as far
            // as it got: one more sync and one more row, and the next run picks up here
            // rather than at the last 64 MiB boundary.
            if *durable > 0 {
                take(staged, durable, checkpoint)?;
            }
            return Err(NodhError::Interrupted {
                files_copied: 0,
                bytes_copied: staged.bytes_written(),
            });
        }

        let read = reader
            .read(&mut buffer)
            .map_err(|e| NodhError::source_io(src_path, e))?;
        if read == 0 {
            return Ok(());
        }
        let chunk = &buffer[..read];
        hasher.update(chunk);

        // The buffer that straddles the resume point is written from the offset onward;
        // the ones before it are hashed and dropped.
        let write_from = usize::try_from(skip_to.saturating_sub(consumed)).unwrap_or(read);
        consumed += read as u64;
        if write_from >= read {
            continue;
        }

        std::io::Write::write_all(staged, &chunk[write_from..])
            .map_err(|e| NodhError::destination_io(Path::new(staged.staged_name()), e))?;

        if job.sink.can_resume() && staged.bytes_written() - *durable >= job.checkpoint_bytes {
            take(staged, durable, checkpoint)?;
        }
    }
}

/// Makes what has been written durable, then records it. Never the other way round.
fn take(
    staged: &mut dyn StagedWrite,
    durable: &mut u64,
    checkpoint: &mut dyn FnMut(&str, u64) -> Result<()>,
) -> Result<()> {
    staged.sync()?;
    let reached = staged.bytes_written();
    checkpoint(staged.staged_name(), reached)?;
    *durable = reached;
    Ok(())
}

/// Publishes a directory and reports whether its metadata had to be offloaded.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if the directory cannot be created.
pub fn copy_dir(sink: &dyn Sink, rel_path: &Path, meta: &Meta) -> Result<bool> {
    Ok(sink.create_dir(rel_path, meta)?.meta_offloaded())
}

/// Publishes a symlink, or reports that the destination cannot hold one.
///
/// Returns `None` when the destination has no symlinks. The entry is still indexed,
/// with its `link_target` recorded, so `nodh restore` can recreate it somewhere that can
/// — which is the difference between a lossy backup and a lost one.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if the link cannot be created.
pub fn copy_symlink(sink: &dyn Sink, entry: &Entry) -> Result<Option<bool>> {
    if !sink.caps().symlinks {
        return Ok(None);
    }

    let target = entry.link_target.as_deref().unwrap_or(Path::new(""));
    Ok(Some(
        sink.create_symlink(&entry.rel_path, target, &entry.meta)?
            .meta_offloaded(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(all(test, unix))]
    use nodh_core::meta::EntryKind;
    use nodh_core::traits::ScanCfg;
    use nodh_fs_local::{LocalSink, LocalSource};
    use std::path::PathBuf;

    struct Fixture {
        root: PathBuf,
    }

    impl Fixture {
        fn new(tag: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "nodh-copy-{tag}-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            std::fs::remove_dir_all(&root).ok();
            std::fs::create_dir_all(root.join("src")).unwrap();
            std::fs::create_dir_all(root.join("dst")).unwrap();
            Self { root }
        }

        fn src(&self) -> PathBuf {
            self.root.join("src")
        }

        fn sink(&self) -> LocalSink {
            let dst = self.root.join("dst");
            let caps = nodh_fs_local::probe(&dst).unwrap();
            LocalSink::new(dst, caps)
        }

        /// Walks the source and returns the entry for `rel`.
        fn entry(&self, rel: &str) -> Entry {
            LocalSource::new()
                .walk(&self.src(), &ScanCfg::default())
                .filter_map(std::result::Result::ok)
                .find(|e| e.rel_path == Path::new(rel))
                .expect("entry not walked")
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.root).ok();
        }
    }

    /// One copy, from the beginning, with nothing listening for checkpoints.
    fn copy_once(fx: &Fixture, sink: &LocalSink, entry: &Entry, cancel: &Cancel) -> Result<Copied> {
        let source = LocalSource::new();
        let src_root = fx.src();
        copy_file(
            &Job {
                source: &source,
                sink,
                src_root: &src_root,
                entry,
                cancel,
                resume: None,
                checkpoint_bytes: CHECKPOINT_BYTES,
                durability: Durability::Safe,
            },
            &mut |_, _| Ok(()),
        )
    }

    /// The files sitting in the staging directory, inside its subfolders or directly
    /// in it.
    fn staged(sink: &LocalSink) -> Vec<PathBuf> {
        files_under(&sink.tmp_dir())
    }

    fn files_under(dir: &Path) -> Vec<PathBuf> {
        std::fs::read_dir(dir)
            .map(|d| {
                d.flatten()
                    .flat_map(|e| {
                        if e.path().is_dir() {
                            files_under(&e.path())
                        } else {
                            vec![e.path()]
                        }
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn a_file_arrives_byte_for_byte_with_its_hash() {
        let fx = Fixture::new("bytes");
        // Larger than the buffer, so the loop actually loops.
        let body: Vec<u8> = (0..BUFFER_BYTES * 2 + 7)
            .map(|i| u8::try_from(i % 251).unwrap_or(0))
            .collect();
        std::fs::write(fx.src().join("big.bin"), &body).unwrap();

        let sink = fx.sink();
        let copied = copy_once(&fx, &sink, &fx.entry("big.bin"), &Cancel::new()).unwrap();

        assert_eq!(copied.bytes, u64::try_from(body.len()).unwrap());
        assert_eq!(
            std::fs::read(sink.data_path(Path::new("big.bin"))).unwrap(),
            body
        );
        assert_eq!(
            copied.hash,
            *blake3::hash(&body).as_bytes(),
            "the hash is of the source stream, not of whatever landed"
        );
    }

    /// Wraps a real [`UnsyncedStage`] to check, at the moment of the wait, that the file
    /// is not yet at its destination, and optionally to fail the wait.
    struct Probe {
        inner: Box<dyn UnsyncedStage>,
        dest: PathBuf,
        fail: bool,
        waited: std::sync::Arc<std::sync::atomic::AtomicBool>,
    }

    impl UnsyncedStage for Probe {
        fn handle(&self) -> &StagedHandle {
            self.inner.handle()
        }

        fn make_durable(self: Box<Self>) -> Result<StagedHandle> {
            assert!(!self.dest.exists(), "renamed before the wait");
            self.waited.store(true, std::sync::atomic::Ordering::SeqCst);
            if self.fail {
                return Err(NodhError::destination_io(
                    Path::new(&self.inner.handle().staged_name),
                    std::io::Error::other("injected write error"),
                ));
            }
            self.inner.make_durable()
        }

        fn skip_wait(self: Box<Self>) -> StagedHandle {
            self.inner.skip_wait()
        }
    }

    /// Stages `rel`, then publishes it through a [`Probe`].
    fn publish_through_probe(
        fx: &Fixture,
        sink: &LocalSink,
        rel: &str,
        fail: bool,
        durability: Durability,
    ) -> (Result<Copied>, bool) {
        let source = LocalSource::new();
        let src_root = fx.src();
        let entry = fx.entry(rel);
        let job = Job {
            source: &source,
            sink,
            src_root: &src_root,
            entry: &entry,
            cancel: &Cancel::new(),
            resume: None,
            checkpoint_bytes: CHECKPOINT_BYTES,
            durability,
        };
        let staged = stage_file(&job, &mut |_, _| Ok(())).unwrap();
        let waited = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let staged = StagedCopy {
            unsynced: Box::new(Probe {
                inner: staged.unsynced,
                dest: sink.data_path(Path::new(rel)),
                fail,
                waited: waited.clone(),
            }),
            ..staged
        };
        let outcome = publish(&job, staged);
        (outcome, waited.load(std::sync::atomic::Ordering::SeqCst))
    }

    #[test]
    fn publish_renames_only_after_the_wait_succeeds() {
        let fx = Fixture::new("order");
        std::fs::write(fx.src().join("a.txt"), b"hello").unwrap();
        let sink = fx.sink();

        let (outcome, waited) = publish_through_probe(&fx, &sink, "a.txt", false, Durability::Safe);

        outcome.unwrap();
        assert!(waited);
        assert_eq!(
            std::fs::read(sink.data_path(Path::new("a.txt"))).unwrap(),
            b"hello"
        );
        assert!(staged(&sink).is_empty());
    }

    #[test]
    fn a_failed_wait_publishes_nothing_and_names_the_file() {
        let fx = Fixture::new("failwait");
        std::fs::write(fx.src().join("a.txt"), b"hello").unwrap();
        let sink = fx.sink();

        let (outcome, waited) = publish_through_probe(&fx, &sink, "a.txt", true, Durability::Safe);

        assert!(waited);
        let err = outcome.unwrap_err();
        assert!(matches!(err, NodhError::Destination { .. }), "{err}");
        assert!(
            err.to_string().contains("tmp/"),
            "names the staged file: {err}"
        );
        assert!(!sink.data_path(Path::new("a.txt")).exists());
        // Left for the resume path to reconcile, as a failed `finish` leaves it.
        assert_eq!(staged(&sink).len(), 1);
    }

    #[test]
    fn fast_mode_publishes_without_the_wait_and_the_flush_still_succeeds() {
        let fx = Fixture::new("fast");
        std::fs::write(fx.src().join("a.txt"), b"hello").unwrap();
        let sink = fx.sink();

        let (outcome, waited) = publish_through_probe(&fx, &sink, "a.txt", true, Durability::Fast);

        // `fail` is set, but fast mode never calls the wait, so nothing fails.
        outcome.unwrap();
        assert!(!waited, "fast mode waited on the file");
        assert_eq!(
            std::fs::read(sink.data_path(Path::new("a.txt"))).unwrap(),
            b"hello"
        );
        assert!(staged(&sink).is_empty());
        // The batch flush that now has to cover the file. Only where the OS can flush a
        // whole volume: elsewhere the engine never picks fast mode.
        if sink.can_skip_file_waits() {
            sink.flush_durable().unwrap();
        }
    }

    #[test]
    fn an_empty_file_still_gets_the_hash_of_nothing() {
        let fx = Fixture::new("empty");
        std::fs::write(fx.src().join("empty.txt"), b"").unwrap();

        let sink = fx.sink();
        let copied = copy_once(&fx, &sink, &fx.entry("empty.txt"), &Cancel::new()).unwrap();

        assert_eq!(copied.bytes, 0);
        assert_eq!(copied.hash, *blake3::hash(b"").as_bytes());
        assert!(sink.data_path(Path::new("empty.txt")).exists());
    }

    #[test]
    fn an_unreadable_source_leaves_nothing_staged() {
        // The property that makes a failed file survivable: no orphan in .nodh/tmp
        // and nothing at the destination path.
        let fx = Fixture::new("unreadable");
        std::fs::write(fx.src().join("a.txt"), b"hello").unwrap();
        let entry = fx.entry("a.txt");
        std::fs::remove_file(fx.src().join("a.txt")).unwrap();

        let sink = fx.sink();
        let err = copy_once(&fx, &sink, &entry, &Cancel::new()).unwrap_err();
        assert_eq!(err.exit_code(), 3, "{err}");

        assert!(!sink.data_path(Path::new("a.txt")).exists());
        let staged = staged(&sink);
        assert!(staged.is_empty(), "left {staged:?} behind");
    }

    #[test]
    fn a_second_ctrl_c_abandons_the_file_and_leaves_no_staged_debris() {
        // The urgent path. Everything a failure would clean up has to be cleaned up
        // here too, or stopping a run twice is what fills the staging area.
        let fx = Fixture::new("urgent");
        let body = vec![7u8; BUFFER_BYTES * 2];
        std::fs::write(fx.src().join("big.bin"), &body).unwrap();

        let cancel = Cancel::new();
        cancel.request();
        cancel.request();

        let sink = fx.sink();
        let err = copy_once(&fx, &sink, &fx.entry("big.bin"), &cancel).unwrap_err();

        assert!(matches!(err, NodhError::Interrupted { .. }), "{err:?}");
        assert_eq!(err.exit_code(), 8);
        assert!(!sink.data_path(Path::new("big.bin")).exists());
        assert!(staged(&sink).is_empty(), "left debris behind");
    }

    #[test]
    fn a_copy_checkpoints_at_each_interval_and_not_between() {
        let fx = Fixture::new("checkpoints");
        // Three and a bit intervals, so the last one lands mid-interval and must not
        // produce a checkpoint of its own.
        let interval = BUFFER_BYTES as u64;
        let body = vec![3u8; BUFFER_BYTES * 3 + 512];
        std::fs::write(fx.src().join("big.bin"), &body).unwrap();

        let sink = fx.sink();
        let source = LocalSource::new();
        let src_root = fx.src();
        let entry = fx.entry("big.bin");
        let cancel = Cancel::new();

        let mut seen: Vec<u64> = Vec::new();
        copy_file(
            &Job {
                source: &source,
                sink: &sink,
                src_root: &src_root,
                entry: &entry,
                cancel: &cancel,
                resume: None,
                checkpoint_bytes: interval,
                durability: Durability::Safe,
            },
            &mut |_, bytes| {
                seen.push(bytes);
                Ok(())
            },
        )
        .unwrap();

        assert_eq!(seen, vec![interval, interval * 2, interval * 3]);
    }

    #[test]
    fn a_resumed_copy_is_byte_for_byte_and_hash_for_hash_an_uninterrupted_one() {
        // The property the whole feature turns on. A resumed file that differs from a
        // fresh copy by one byte is worse than no resume at all, because nothing would
        // ever tell you.
        let fx = Fixture::new("resumesame");
        let body: Vec<u8> = (0..BUFFER_BYTES * 3 + 91)
            .map(|i| u8::try_from(i % 251).unwrap_or(0))
            .collect();
        std::fs::write(fx.src().join("big.bin"), &body).unwrap();

        let sink = fx.sink();
        let source = LocalSource::new();
        let src_root = fx.src();
        let entry = fx.entry("big.bin");
        let cancel = Cancel::new();

        // Stage a prefix by hand, as a run that died at that offset would have left it.
        let offset = BUFFER_BYTES + 7;
        let mut partial = sink.begin(Path::new("big.bin")).unwrap();
        partial.write_all(&body[..offset]).unwrap();
        partial.sync().unwrap();
        let slot = partial.staged_name().to_owned();
        drop(partial);

        let copied = copy_file(
            &Job {
                source: &source,
                sink: &sink,
                src_root: &src_root,
                entry: &entry,
                cancel: &cancel,
                resume: Some(Resume {
                    staged_name: &slot,
                    bytes_done: offset as u64,
                }),
                checkpoint_bytes: CHECKPOINT_BYTES,
                durability: Durability::Safe,
            },
            &mut |_, _| Ok(()),
        )
        .unwrap();

        assert!(copied.resumed);
        assert_eq!(copied.bytes, u64::try_from(body.len()).unwrap());
        assert_eq!(
            std::fs::read(sink.data_path(Path::new("big.bin"))).unwrap(),
            body
        );
        assert_eq!(
            copied.hash,
            *blake3::hash(&body).as_bytes(),
            "the prefix was not rehashed, so the recorded hash describes nothing"
        );
    }

    #[test]
    fn a_partial_the_sink_will_not_reopen_is_copied_from_the_beginning() {
        let fx = Fixture::new("resumegone");
        let body = vec![9u8; 4096];
        std::fs::write(fx.src().join("big.bin"), &body).unwrap();

        let sink = fx.sink();
        let source = LocalSource::new();
        let src_root = fx.src();
        let entry = fx.entry("big.bin");
        let cancel = Cancel::new();

        let copied = copy_file(
            &Job {
                source: &source,
                sink: &sink,
                src_root: &src_root,
                entry: &entry,
                cancel: &cancel,
                resume: Some(Resume {
                    staged_name: "tmp/never-existed",
                    bytes_done: 2048,
                }),
                checkpoint_bytes: CHECKPOINT_BYTES,
                durability: Durability::Safe,
            },
            &mut |_, _| Ok(()),
        )
        .unwrap();

        assert!(!copied.resumed, "there was nothing to resume");
        assert_eq!(
            std::fs::read(sink.data_path(Path::new("big.bin"))).unwrap(),
            body
        );
    }

    #[test]
    fn a_second_ctrl_c_past_a_checkpoint_keeps_the_partial() {
        // The reason the discard rule is conditional. Below the first checkpoint there is
        // nothing worth keeping; above it, throwing the bytes away is throwing away the
        // whole point of having written them down.
        let fx = Fixture::new("urgentkeep");
        let body = vec![5u8; BUFFER_BYTES * 4];
        std::fs::write(fx.src().join("big.bin"), &body).unwrap();

        let sink = fx.sink();
        let source = LocalSource::new();
        let src_root = fx.src();
        let entry = fx.entry("big.bin");
        let cancel = Cancel::new();

        // Stop as soon as the first checkpoint has been recorded.
        let mut recorded: Vec<(String, u64)> = Vec::new();
        let err = copy_file(
            &Job {
                source: &source,
                sink: &sink,
                src_root: &src_root,
                entry: &entry,
                cancel: &cancel,
                resume: None,
                checkpoint_bytes: BUFFER_BYTES as u64,
                durability: Durability::Safe,
            },
            &mut |slot, bytes| {
                recorded.push((slot.to_owned(), bytes));
                cancel.request();
                cancel.request();
                Ok(())
            },
        )
        .unwrap_err();

        assert!(matches!(err, NodhError::Interrupted { .. }), "{err:?}");
        assert!(!sink.data_path(Path::new("big.bin")).exists());

        // Two records: the interval that fired, and the one taken on the way out so the
        // next run starts from as far as this one actually got.
        assert_eq!(recorded.len(), 2);
        assert_eq!(recorded[0].1, BUFFER_BYTES as u64);
        assert!(recorded[1].1 >= recorded[0].1);

        let left = staged(&sink);
        assert_eq!(left.len(), 1, "the partial was discarded: {left:?}");
        assert_eq!(
            std::fs::metadata(&left[0]).unwrap().len(),
            recorded[1].1,
            "the staged file and the recorded offset disagree"
        );
    }

    #[test]
    fn one_ctrl_c_does_not_abandon_the_file_being_copied() {
        // The difference between the two levels. A single press finishes this file and
        // stops at the next entry; only the second gives up mid-file.
        let fx = Fixture::new("polite");
        std::fs::write(fx.src().join("a.txt"), b"alpha").unwrap();

        let cancel = Cancel::new();
        cancel.request();

        let sink = fx.sink();
        let copied = copy_once(&fx, &sink, &fx.entry("a.txt"), &cancel).unwrap();
        assert_eq!(copied.bytes, 5);
        assert_eq!(
            std::fs::read(sink.data_path(Path::new("a.txt"))).unwrap(),
            b"alpha"
        );
    }

    #[cfg(all(test, unix))]
    #[test]
    fn a_symlink_is_recreated_where_the_destination_supports_them() {
        let fx = Fixture::new("symlink");
        std::fs::write(fx.src().join("target.txt"), b"t").unwrap();
        std::os::unix::fs::symlink("target.txt", fx.src().join("link")).unwrap();

        let sink = fx.sink();
        let entry = fx.entry("link");
        assert_eq!(entry.kind, EntryKind::Symlink);

        let offloaded = copy_symlink(&sink, &entry).unwrap();
        assert!(offloaded.is_some(), "APFS supports symlinks");
        assert_eq!(
            std::fs::read_link(sink.data_path(Path::new("link"))).unwrap(),
            Path::new("target.txt")
        );
    }

    #[cfg(all(test, unix))]
    #[test]
    fn a_directory_keeps_the_mode_it_had_at_the_source() {
        use std::os::unix::fs::MetadataExt;
        let fx = Fixture::new("dir");
        let private = fx.src().join("private");
        std::fs::create_dir_all(&private).unwrap();
        std::fs::set_permissions(
            &private,
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();

        let sink = fx.sink();
        copy_dir(&sink, Path::new("private"), &fx.entry("private").meta).unwrap();

        let mode = std::fs::symlink_metadata(sink.data_path(Path::new("private")))
            .unwrap()
            .mode();
        assert_eq!(mode & 0o777, 0o700, "got {:o}", mode & 0o777);
    }
}
