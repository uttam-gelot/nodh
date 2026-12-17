//! `S3Sink`: maps `nodh-core`'s staged-write lifecycle onto S3 multipart uploads
//! (`s3_support_rnd.md` §5.2).
//!
//! Unlike `LocalSink`'s tmp-file-then-rename, a multipart upload's target key is fixed
//! from the moment it's created (`begin`) — there's no separate "staging path" to move
//! from. What plays the role of "not visible until published" is
//! `CompleteMultipartUpload`, which is why it lives in [`Sink::commit`] rather than
//! [`StagedWrite::finish`]: `finish`'s own doc says it "yields the token `commit` and
//! `abort` take," not that it publishes anything.
//!
//! `resume` always returns `Ok(None)` — a legitimate outcome per its own doc ("the
//! caller should copy from the beginning"), not a shortcut. The underlying `rust-s3`
//! crate has no `ListParts` operation, only `ListMultipartUploads` (listing in-progress
//! uploads, not one upload's parts), so there's no way to discover which parts of an
//! interrupted upload already landed. Restarting is correct, if less efficient than
//! local's real resume.

use crate::entry::{self, meta_from_object};
use crate::source::S3Reader;
use crate::store::ObjectStore;
use crate::{client, failure};
use nodh_core::slash_path::to_slash_lossy;
use nodh_core::traits::CommitOutcome;
use nodh_core::{
    Location, LocationCaps, Meta, MetaLoss, NodhError, ReadSeek, Result, SIDECAR_FILE,
    SidecarEntry, Sink, StagedHandle, StagedWrite, sidecar,
};
use s3::bucket::Bucket;
use s3::serde_types::Part;
use std::collections::{HashMap, HashSet};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Bytes buffered per multipart part. Safely above S3's 5 MiB per-part minimum (which
/// applies to every part except the last); matches [`crate::source`]'s `CHUNK_SIZE` for
/// symmetry, though the two are independent choices.
const PART_SIZE: usize = 8 * 1024 * 1024;

/// Parts a file of the size announced to `begin_sized` is split into at most. S3 stops at
/// 10,000; the rest is room for a file that grows while it is copied.
const PLANNED_PARTS: u64 = 9_000;

/// How much larger the parts after [`PLANNED_PARTS`] are.
const OVERRUN_FACTOR: usize = 8;

/// Part size that fits a file of `expected` bytes in [`PLANNED_PARTS`] parts. Parts are held
/// in memory, so they grow only for a file that needs it (above about 70 GiB).
fn part_size_for(expected: u64) -> usize {
    let needed = expected
        .div_ceil(PLANNED_PARTS)
        .next_multiple_of(1024 * 1024);
    usize::try_from(needed).unwrap_or(usize::MAX).max(PART_SIZE)
}

/// What `S3Sink` remembers about an in-progress multipart upload between `begin`/write
/// and `commit`/`abort`.
///
/// `StagedHandle` — the only thing `commit`/`abort` receive — carries just
/// `staged_name` (the upload id) and `bytes_written`. Without a `ListParts` call to
/// re-derive the key and accumulated `Part`s from S3 itself (see the module doc), that
/// information has to live somewhere `commit`/`abort` can reach it by upload id alone.
/// This is sound because `finish` and the `commit`/`abort` that follows it are always
/// same-process, same call chain — `resume` never trusts a stale upload id across a
/// restart, so there's no cross-process gap this state needs to survive.
struct PendingUpload {
    key: String,
    parts: Vec<Part>,
}

/// Writes to a bucket as a `nodh` `Sink`.
pub struct S3Sink {
    store: Arc<dyn ObjectStore>,
    dest_prefix: PathBuf,
    caps: LocationCaps,
    pending: Arc<Mutex<HashMap<String, PendingUpload>>>,
}

impl S3Sink {
    /// # Errors
    ///
    /// Returns [`NodhError::Validation`] if `location.s3` is `None` — should never happen
    /// for [`nodh_core::LocationKind::S3`], but this crate doesn't trust that invariant
    /// blindly. Propagates [`client::bucket`]'s errors otherwise.
    pub fn new(location: &Location, dest_prefix: &Path, _stage_tag: &str) -> Result<Self> {
        // `_stage_tag` disambiguates flows sharing one destination for `LocalSink`,
        // which needs it to prefix staged file names in a directory every flow shares.
        // S3 doesn't need the equivalent: `list_multipart_uploads` is scoped by key
        // prefix, and `dest_prefix` already gives each flow a distinct key namespace —
        // accepted only for signature parity with `LocalSink::with_prefix`.
        let config = location.s3.as_ref().ok_or_else(|| NodhError::Validation {
            message: format!("location {:?} has kind S3 but no s3 config", location.name),
        })?;
        let bucket: Arc<Bucket> = Arc::from(client::bucket(config)?);
        Ok(Self {
            store: bucket,
            dest_prefix: dest_prefix.to_path_buf(),
            caps: location.caps.clone(),
            pending: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    fn key_for(&self, rel_path: &Path) -> String {
        let rel = to_slash_lossy(rel_path);
        if self.dest_prefix.as_os_str().is_empty() {
            rel.into_owned()
        } else {
            format!("{}/{rel}", to_slash_lossy(&self.dest_prefix))
        }
    }

    fn start(&self, rel_path: &Path, part_size: usize) -> Result<Box<dyn StagedWrite>> {
        let key = self.key_for(rel_path);
        let upload_id = self
            .store
            .initiate_multipart(&key)
            .map_err(|e| failure::destination(rel_path, &e))?;
        self.pending
            .lock()
            .map_err(|_| lock_poisoned(&upload_id))?
            .insert(
                upload_id.clone(),
                PendingUpload {
                    key: key.clone(),
                    parts: Vec::new(),
                },
            );
        Ok(Box::new(S3StagedWrite::new(
            Arc::clone(&self.store),
            Arc::clone(&self.pending),
            key,
            upload_id,
            part_size,
        )))
    }

    fn take_pending(&self, upload_id: &str) -> Result<Option<PendingUpload>> {
        Ok(self
            .pending
            .lock()
            .map_err(|_| lock_poisoned(upload_id))?
            .remove(upload_id))
    }
}

fn lock_poisoned(context: &str) -> NodhError {
    NodhError::destination_io(
        PathBuf::from(context),
        io::Error::other("internal S3Sink state lock poisoned"),
    )
}

fn unsupported(rel_path: &Path, what: &str) -> NodhError {
    NodhError::destination_io(
        rel_path,
        io::Error::other(format!("S3 destinations do not support {what}")),
    )
}

impl Sink for S3Sink {
    fn caps(&self) -> &LocationCaps {
        &self.caps
    }

    fn begin(&self, rel_path: &Path) -> Result<Box<dyn StagedWrite>> {
        self.start(rel_path, PART_SIZE)
    }

    fn begin_sized(&self, rel_path: &Path, expected: u64) -> Result<Box<dyn StagedWrite>> {
        self.start(rel_path, part_size_for(expected))
    }

    fn can_resume(&self) -> bool {
        false
    }

    fn resume(&self, _staged_name: &str, _offset: u64) -> Result<Option<Box<dyn StagedWrite>>> {
        Ok(None)
    }

    fn commit(&self, staged: StagedHandle, rel_path: &Path, _meta: &Meta) -> Result<CommitOutcome> {
        let upload_id = staged.staged_name;
        // The entry stays until the object is published: after a failed completion the
        // caller aborts, and `abort` finds the upload to discard through it.
        let parts = self
            .pending
            .lock()
            .map_err(|_| lock_poisoned(&upload_id))?
            .get(&upload_id)
            .map(|upload| (upload.key.clone(), upload.parts.clone()));
        let (key, parts) = parts.ok_or_else(|| {
            NodhError::destination_io(
                rel_path,
                io::Error::other(format!("no pending multipart upload for {upload_id}")),
            )
        })?;
        self.store
            .complete_multipart(&key, &upload_id, parts)
            .map_err(|e| failure::destination(rel_path, &e))?;
        self.take_pending(&upload_id)?;
        Ok(CommitOutcome {
            bytes_written: staged.bytes_written,
            // S3 can hold none of `Meta`'s fields natively — everything is offloaded,
            // same as `probe()`'s `LocationCaps` already reporting `posix_mode`,
            // `ownership`, `xattrs`-equivalent, etc. as unsupported.
            meta_lost: MetaLoss::ALL,
        })
    }

    fn abort(&self, staged: StagedHandle) -> Result<()> {
        let upload_id = staged.staged_name;
        let Some(pending) = self.take_pending(&upload_id)? else {
            return Ok(()); // Already gone: idempotent, per the trait's contract.
        };
        match self.store.abort_multipart(&pending.key, &upload_id) {
            Err(e) if !failure::is_missing_object(&e) => {
                Err(failure::destination(&pending.key, &e))
            }
            _ => Ok(()),
        }
    }

    fn create_dir(&self, _rel_path: &Path, _meta: &Meta) -> Result<CommitOutcome> {
        // S3 has no directory objects — a key's "directory" is implicit in its name.
        Ok(CommitOutcome {
            bytes_written: 0,
            meta_lost: MetaLoss::ALL,
        })
    }

    fn create_symlink(
        &self,
        rel_path: &Path,
        _target: &Path,
        _meta: &Meta,
    ) -> Result<CommitOutcome> {
        Err(unsupported(rel_path, "symlinks"))
    }

    fn create_hardlink(&self, rel_path: &Path, _existing: &Path) -> Result<()> {
        Err(unsupported(rel_path, "hardlinks"))
    }

    fn apply_meta(&self, rel_path: &Path, _meta: &Meta) -> Result<CommitOutcome> {
        if self.stat(rel_path)?.is_none() {
            return Err(NodhError::destination_io(
                rel_path,
                io::Error::new(io::ErrorKind::NotFound, "no such object"),
            ));
        }
        Ok(CommitOutcome {
            bytes_written: 0,
            meta_lost: MetaLoss::ALL,
        })
    }

    fn write_sidecar(&self, dir_rel: &Path, entries: &[SidecarEntry]) -> Result<()> {
        let key = self.key_for(&dir_rel.join(SIDECAR_FILE));
        if entries.is_empty() {
            return self
                .store
                .delete_object(&key)
                .map_err(|e| failure::destination(&key, &e));
        }
        let bytes = sidecar::encode(entries);
        self.store
            .put_object(&key, &bytes)
            .map_err(|e| failure::destination(&key, &e))
    }

    fn remove(&self, rel_path: &Path) -> Result<()> {
        let key = self.key_for(rel_path);
        self.store
            .delete_object(&key)
            .map_err(|e| failure::destination(rel_path, &e))
    }

    fn prune_staging(&self, keep: &HashSet<String>) -> Result<u64> {
        // With no prefix every upload in the bucket would match, and an upload does not say
        // who started it. Another program's work in progress must not be discarded.
        if self.dest_prefix.as_os_str().is_empty() {
            return Ok(0);
        }
        // The trailing slash keeps "photos" from also matching "photos-2024".
        let prefix = format!("{}/", to_slash_lossy(&self.dest_prefix));
        let uploads = self
            .store
            .list_multipart_uploads(&prefix)
            .map_err(|e| failure::destination(&self.dest_prefix, &e))?;

        let mut removed = 0u64;
        for (key, upload_id) in uploads {
            if keep.contains(&upload_id) {
                continue;
            }
            // One upload that can't be aborted must not stop a backup, same as a
            // locked orphan on a local destination.
            if self.store.abort_multipart(&key, &upload_id).is_ok() {
                removed += 1;
            }
        }
        Ok(removed)
    }

    fn stat(&self, rel_path: &Path) -> Result<Option<Meta>> {
        let key = self.key_for(rel_path);
        let page = self
            .store
            .list_page(&key, None)
            .map_err(|e| failure::destination(rel_path, &e))?;
        let Some(obj) = page.contents.into_iter().find(|o| o.key == key) else {
            return Ok(None);
        };
        meta_from_object(&obj, entry::FILE_MODE).map(Some)
    }

    fn open_for_read(&self, rel_path: &Path) -> Result<Box<dyn ReadSeek>> {
        let key = self.key_for(rel_path);
        Ok(Box::new(S3Reader::new(Arc::clone(&self.store), key)))
    }
}

/// A multipart upload in progress: bytes are buffered until a full part accumulates,
/// then uploaded immediately (not deferred to `sync`/`finish`) so memory use stays
/// bounded regardless of file size.
///
/// An upload that is dropped before [`StagedWrite::finish`] succeeds is aborted: nothing can
/// continue it, and the provider charges for its parts until somebody removes them.
struct S3StagedWrite {
    store: Arc<dyn ObjectStore>,
    pending: Arc<Mutex<HashMap<String, PendingUpload>>>,
    key: String,
    upload_id: String,
    part_size: usize,
    buf: Vec<u8>,
    next_part_number: u32,
    bytes_written: u64,
    finished: bool,
}

impl Drop for S3StagedWrite {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        let still_pending = self
            .pending
            .lock()
            .is_ok_and(|mut pending| pending.remove(&self.upload_id).is_some());
        if still_pending {
            // Best effort: what this misses, `prune_staging` removes on the next run.
            let _ = self.store.abort_multipart(&self.key, &self.upload_id);
        }
    }
}

impl S3StagedWrite {
    fn new(
        store: Arc<dyn ObjectStore>,
        pending: Arc<Mutex<HashMap<String, PendingUpload>>>,
        key: String,
        upload_id: String,
        part_size: usize,
    ) -> Self {
        Self {
            store,
            pending,
            key,
            upload_id,
            part_size,
            buf: Vec::new(),
            next_part_number: 1,
            bytes_written: 0,
            finished: false,
        }
    }

    /// Size of the next part. Past the planned number of parts the file is larger than it
    /// was announced to be, and larger parts keep it under S3's limit.
    fn next_part_size(&self) -> usize {
        if u64::from(self.next_part_number) > PLANNED_PARTS {
            self.part_size.saturating_mul(OVERRUN_FACTOR)
        } else {
            self.part_size
        }
    }

    /// Uploads every complete `part_size` chunk currently buffered. Anything smaller
    /// than a full part is left buffered — S3 rejects a non-last part under 5 MiB, and
    /// this can't know whether more writes are coming, so it can only make complete
    /// parts durable. A sub-part-size tail is only ever finalized by [`Self::finish`],
    /// which is allowed to send an undersized *last* part.
    fn flush_full_parts(&mut self) -> io::Result<()> {
        while self.buf.len() >= self.next_part_size() {
            let size = self.next_part_size();
            let chunk: Vec<u8> = self.buf.drain(..size).collect();
            self.upload_part(chunk)?;
        }
        Ok(())
    }

    fn flush_remainder(&mut self) -> io::Result<()> {
        // A completely empty file still needs one (zero-byte) part — S3 rejects
        // completing a multipart upload with no parts at all.
        if !self.buf.is_empty() || self.next_part_number == 1 {
            let chunk = std::mem::take(&mut self.buf);
            self.upload_part(chunk)?;
        }
        Ok(())
    }

    fn upload_part(&mut self, chunk: Vec<u8>) -> io::Result<()> {
        let part_number = self.next_part_number;
        let part = self
            .store
            .put_part(&self.key, &self.upload_id, part_number, chunk)
            .map_err(|e| {
                let cause = failure::to_io(&e);
                io::Error::new(
                    cause.kind(),
                    format!("upload of part {part_number}: {cause}"),
                )
            })?;
        self.next_part_number += 1;

        let mut guard = self
            .pending
            .lock()
            .map_err(|_| io::Error::other("internal S3Sink state lock poisoned"))?;
        if let Some(entry) = guard.get_mut(&self.upload_id) {
            entry.parts.push(part);
        }
        Ok(())
    }
}

impl Write for S3StagedWrite {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.buf.extend_from_slice(buf);
        self.bytes_written += buf.len() as u64;
        self.flush_full_parts()?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl StagedWrite for S3StagedWrite {
    fn staged_name(&self) -> &str {
        &self.upload_id
    }

    fn bytes_written(&self) -> u64 {
        self.bytes_written
    }

    fn sync(&mut self) -> Result<()> {
        self.flush_full_parts()
            .map_err(|e| NodhError::destination_io(PathBuf::from(&self.key), e))
    }

    fn finish(mut self: Box<Self>) -> Result<StagedHandle> {
        self.flush_remainder()
            .map_err(|e| NodhError::destination_io(PathBuf::from(&self.key), e))?;
        self.finished = true;
        Ok(StagedHandle {
            staged_name: self.upload_id.clone(),
            bytes_written: self.bytes_written,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use s3::error::S3Error;
    use s3::serde_types::{ListBucketResult, Object};
    use std::sync::Mutex as StdMutex;

    #[derive(Default)]
    struct FakeState {
        objects: HashMap<String, Vec<u8>>,
        uploads: HashMap<String, (String, Vec<Part>)>, // upload_id -> (key, parts)
        next_upload_id: u32,
        aborted: Vec<String>,
        fail_parts: bool,
        fail_completion: bool,
    }

    struct FakeStore(StdMutex<FakeState>);

    impl FakeStore {
        fn new() -> Arc<Self> {
            Arc::new(Self(StdMutex::new(FakeState::default())))
        }

        fn parts_for(&self, upload_id: &str) -> Vec<Part> {
            self.0
                .lock()
                .unwrap()
                .uploads
                .get(upload_id)
                .map(|(_, parts)| parts.clone())
                .unwrap_or_default()
        }

        fn upload_exists(&self, upload_id: &str) -> bool {
            self.0.lock().unwrap().uploads.contains_key(upload_id)
        }

        fn was_aborted(&self, upload_id: &str) -> bool {
            self.0
                .lock()
                .unwrap()
                .aborted
                .contains(&upload_id.to_owned())
        }

        fn object(&self, key: &str) -> Option<Vec<u8>> {
            self.0.lock().unwrap().objects.get(key).cloned()
        }
    }

    impl ObjectStore for FakeStore {
        fn list_page(
            &self,
            prefix: &str,
            _continuation_token: Option<&str>,
        ) -> std::result::Result<ListBucketResult, S3Error> {
            let state = self.0.lock().unwrap();
            let contents = state
                .objects
                .iter()
                .filter(|(k, _)| k.starts_with(prefix))
                .map(|(k, v)| Object {
                    last_modified: "2013-09-17T18:07:53.000Z".to_owned(),
                    e_tag: None,
                    storage_class: None,
                    key: k.clone(),
                    owner: None,
                    size: v.len() as u64,
                })
                .collect();
            Ok(ListBucketResult {
                name: "test".to_owned(),
                delimiter: None,
                max_keys: None,
                prefix: None,
                continuation_token: None,
                encoding_type: None,
                is_truncated: false,
                next_continuation_token: None,
                contents,
                common_prefixes: None,
            })
        }

        fn get_range(
            &self,
            _key: &str,
            _start: u64,
            _end: u64,
        ) -> std::result::Result<Vec<u8>, S3Error> {
            Err(S3Error::HttpFailWithBody(501, "not exercised".into()))
        }

        fn put_object(&self, key: &str, bytes: &[u8]) -> std::result::Result<(), S3Error> {
            self.0
                .lock()
                .unwrap()
                .objects
                .insert(key.to_owned(), bytes.to_vec());
            Ok(())
        }

        fn delete_object(&self, key: &str) -> std::result::Result<(), S3Error> {
            self.0.lock().unwrap().objects.remove(key);
            Ok(())
        }

        fn initiate_multipart(&self, key: &str) -> std::result::Result<String, S3Error> {
            let mut state = self.0.lock().unwrap();
            state.next_upload_id += 1;
            let id = format!("upload-{}", state.next_upload_id);
            state
                .uploads
                .insert(id.clone(), (key.to_owned(), Vec::new()));
            Ok(id)
        }

        fn put_part(
            &self,
            _key: &str,
            upload_id: &str,
            part_number: u32,
            bytes: Vec<u8>,
        ) -> std::result::Result<Part, S3Error> {
            let mut state = self.0.lock().unwrap();
            if state.fail_parts {
                return Err(S3Error::HttpFailWithBody(503, String::new()));
            }
            let etag = format!("etag-{part_number}-{}", bytes.len());
            if let Some((_, parts)) = state.uploads.get_mut(upload_id) {
                parts.push(Part {
                    part_number,
                    etag: etag.clone(),
                });
            }
            Ok(Part { part_number, etag })
        }

        fn complete_multipart(
            &self,
            key: &str,
            upload_id: &str,
            parts: Vec<Part>,
        ) -> std::result::Result<(), S3Error> {
            let mut state = self.0.lock().unwrap();
            if state.fail_completion {
                return Err(S3Error::HttpFailWithBody(500, String::new()));
            }
            state.uploads.remove(upload_id);
            // Content doesn't matter for these tests; recording that completion
            // happened (and with how many parts) is what assertions check.
            state.objects.insert(key.to_owned(), vec![0u8; parts.len()]);
            Ok(())
        }

        fn abort_multipart(&self, _key: &str, upload_id: &str) -> std::result::Result<(), S3Error> {
            let mut state = self.0.lock().unwrap();
            state.uploads.remove(upload_id);
            state.aborted.push(upload_id.to_owned());
            Ok(())
        }

        fn list_multipart_uploads(
            &self,
            prefix: &str,
        ) -> std::result::Result<Vec<(String, String)>, S3Error> {
            let state = self.0.lock().unwrap();
            Ok(state
                .uploads
                .iter()
                .filter(|(_, (key, _))| key.starts_with(prefix))
                .map(|(id, (key, _))| (key.clone(), id.clone()))
                .collect())
        }
    }

    fn sink(store: Arc<FakeStore>) -> S3Sink {
        S3Sink {
            store,
            dest_prefix: PathBuf::from("flow-a"),
            caps: LocationCaps::default(),
            pending: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn meta() -> Meta {
        Meta {
            size: 0,
            mtime_ns: 0,
            ctime_ns: 0,
            atime_ns: 0,
            btime_ns: None,
            mode: 0,
            uid: 0,
            gid: 0,
            flags: 0,
            dev: 0,
            ino: 0,
            nlink: 1,
            xattrs: Vec::new(),
            acl: None,
            win_attrs: None,
        }
    }

    #[test]
    fn a_write_spanning_multiple_parts_uploads_them_as_it_goes() {
        // Bypasses S3Sink::begin (which always uses the real 8 MiB PART_SIZE) so the
        // test doesn't need megabytes of fixture data to exercise multiple parts.
        let store = FakeStore::new();
        let s3 = sink(Arc::clone(&store));
        let key = "flow-a/big.bin".to_owned();
        let upload_id = store.initiate_multipart(&key).unwrap();
        s3.pending.lock().unwrap().insert(
            upload_id.clone(),
            PendingUpload {
                key: key.clone(),
                parts: Vec::new(),
            },
        );

        let mut small = S3StagedWrite::new(
            Arc::clone(&store) as Arc<dyn ObjectStore>,
            Arc::clone(&s3.pending),
            key.clone(),
            upload_id.clone(),
            4,
        );
        small.write_all(b"abcdefgh").unwrap(); // two 4-byte parts, flushed eagerly
        small.write_all(b"xy").unwrap(); // 2-byte remainder, stays buffered
        assert_eq!(
            store.parts_for(&upload_id).len(),
            2,
            "the two full parts should already be uploaded"
        );

        let handle = Box::new(small).finish().unwrap();
        assert_eq!(handle.bytes_written, 10);
        assert_eq!(
            store.parts_for(&upload_id).len(),
            3,
            "finish must flush the remainder as the last part"
        );

        let outcome = s3.commit(handle, Path::new("big.bin"), &meta()).unwrap();
        assert_eq!(outcome.bytes_written, 10);
        assert!(outcome.meta_offloaded());
        assert!(store.object(&key).is_some());
        assert!(
            !store.upload_exists(&upload_id),
            "commit must consume the pending upload"
        );
    }

    #[test]
    fn an_empty_file_still_completes_with_one_zero_byte_part() {
        let store = FakeStore::new();
        let s3 = sink(Arc::clone(&store));
        let staged = s3.begin(Path::new("empty.txt")).unwrap();
        let handle = staged.finish().unwrap();
        assert_eq!(handle.bytes_written, 0);

        let outcome = s3.commit(handle, Path::new("empty.txt"), &meta()).unwrap();
        assert_eq!(outcome.bytes_written, 0);
    }

    #[test]
    fn abort_discards_the_upload_and_uploads_nothing() {
        let store = FakeStore::new();
        let s3 = sink(Arc::clone(&store));
        let mut staged = s3.begin(Path::new("scratch.bin")).unwrap();
        staged.write_all(b"partial").unwrap();
        let handle = staged.finish().unwrap();
        let upload_id = handle.staged_name.clone();

        s3.abort(handle).unwrap();
        assert!(store.was_aborted(&upload_id));
        assert!(store.object("flow-a/scratch.bin").is_none());
    }

    #[test]
    fn a_failed_completion_can_still_be_aborted() {
        let store = FakeStore::new();
        let s3 = sink(Arc::clone(&store));
        let handle = s3.begin(Path::new("a.bin")).unwrap().finish().unwrap();
        let upload_id = handle.staged_name.clone();

        store.0.lock().unwrap().fail_completion = true;
        assert!(s3.commit(handle, Path::new("a.bin"), &meta()).is_err());
        s3.abort(StagedHandle {
            staged_name: upload_id.clone(),
            bytes_written: 0,
        })
        .unwrap();
        assert!(store.was_aborted(&upload_id));
    }

    #[test]
    fn an_upload_that_never_finishes_is_aborted() {
        let store = FakeStore::new();
        let s3 = sink(Arc::clone(&store));
        let given_up = s3.begin(Path::new("a.bin")).unwrap();
        let given_up_id = given_up.staged_name().to_owned();
        drop(given_up);
        assert!(store.was_aborted(&given_up_id));

        let failing = s3.begin(Path::new("b.bin")).unwrap();
        let failing_id = failing.staged_name().to_owned();
        store.0.lock().unwrap().fail_parts = true;
        assert!(failing.finish().is_err());
        assert!(store.was_aborted(&failing_id));
    }

    #[test]
    fn every_file_s3_can_hold_fits_in_its_part_limit() {
        const MIB: u64 = 1024 * 1024;
        assert_eq!(part_size_for(0), PART_SIZE);
        assert_eq!(part_size_for(70 * 1024 * MIB), PART_SIZE);
        for size in [80 * 1024 * MIB, 1024 * 1024 * MIB, 5 * 1024 * 1024 * MIB] {
            assert!(size.div_ceil(part_size_for(size) as u64) <= PLANNED_PARTS);
        }
    }

    #[test]
    fn parts_grow_when_a_file_outgrows_its_plan() {
        let store = FakeStore::new();
        let s3 = sink(Arc::clone(&store));
        let mut staged = S3StagedWrite::new(
            Arc::clone(&store) as Arc<dyn ObjectStore>,
            Arc::clone(&s3.pending),
            "flow-a/log".to_owned(),
            "upload-1".to_owned(),
            4,
        );
        assert_eq!(staged.next_part_size(), 4);
        staged.next_part_number = u32::try_from(PLANNED_PARTS).unwrap() + 1;
        assert_eq!(staged.next_part_size(), 4 * OVERRUN_FACTOR);
    }

    #[test]
    fn aborting_an_already_gone_upload_is_not_an_error() {
        let store = FakeStore::new();
        let s3 = sink(store);
        let handle = StagedHandle {
            staged_name: "never-existed".to_owned(),
            bytes_written: 0,
        };
        s3.abort(handle).unwrap();
    }

    #[test]
    fn resume_always_returns_none() {
        let s3 = sink(FakeStore::new());
        assert!(s3.resume("anything", 0).unwrap().is_none());
    }

    #[test]
    fn prune_staging_aborts_everything_not_in_keep() {
        let store = FakeStore::new();
        let s3 = sink(Arc::clone(&store));
        let keep_handle = s3.begin(Path::new("keep.bin")).unwrap().finish().unwrap();
        let drop_handle = s3.begin(Path::new("drop.bin")).unwrap().finish().unwrap();

        let mut keep = HashSet::new();
        keep.insert(keep_handle.staged_name.clone());

        let removed = s3.prune_staging(&keep).unwrap();
        assert_eq!(removed, 1);
        assert!(store.upload_exists(&keep_handle.staged_name));
        assert!(!store.upload_exists(&drop_handle.staged_name));
    }

    #[test]
    fn prune_staging_is_scoped_to_this_flows_prefix() {
        let store = FakeStore::new();
        let mine = sink(Arc::clone(&store));
        let other = S3Sink {
            store: Arc::clone(&store) as Arc<dyn ObjectStore>,
            // Starts with this flow's whole prefix: only the slash tells them apart.
            dest_prefix: PathBuf::from("flow-a-2024"),
            caps: LocationCaps::default(),
            pending: Arc::new(Mutex::new(HashMap::new())),
        };

        let mine_handle = mine.begin(Path::new("a.bin")).unwrap().finish().unwrap();
        let _other_handle = other.begin(Path::new("b.bin")).unwrap().finish().unwrap();

        let removed = mine.prune_staging(&HashSet::new()).unwrap();
        assert_eq!(
            removed, 1,
            "must not touch the other flow's in-progress upload"
        );
        assert!(!store.upload_exists(&mine_handle.staged_name));
    }

    #[test]
    fn prune_staging_leaves_a_bucket_alone_when_the_flow_has_no_prefix() {
        let store = FakeStore::new();
        let root = S3Sink {
            dest_prefix: PathBuf::new(),
            ..sink(Arc::clone(&store))
        };
        let other_tool = store.initiate_multipart("theirs/video.mov").unwrap();
        assert_eq!(root.prune_staging(&HashSet::new()).unwrap(), 0);
        assert!(store.upload_exists(&other_tool));
    }

    #[test]
    fn write_sidecar_with_no_entries_deletes_it() {
        let store = FakeStore::new();
        let s3 = sink(Arc::clone(&store));
        store.put_object("flow-a/dir/.nodhmeta", b"stale").unwrap();

        s3.write_sidecar(Path::new("dir"), &[]).unwrap();
        assert!(store.object("flow-a/dir/.nodhmeta").is_none());
    }

    #[test]
    fn write_sidecar_with_entries_writes_encoded_bytes() {
        let store = FakeStore::new();
        let s3 = sink(Arc::clone(&store));
        let entry = SidecarEntry::new(std::ffi::OsStr::new("a.txt"), &meta());

        s3.write_sidecar(Path::new("dir"), std::slice::from_ref(&entry))
            .unwrap();
        let bytes = store.object("flow-a/dir/.nodhmeta").unwrap();
        assert_eq!(bytes, sidecar::encode(std::slice::from_ref(&entry)));
    }

    #[test]
    fn stat_finds_a_committed_object_and_none_for_a_missing_one() {
        let store = FakeStore::new();
        let s3 = sink(Arc::clone(&store));
        store.put_object("flow-a/present.txt", b"hi").unwrap();

        assert!(s3.stat(Path::new("present.txt")).unwrap().is_some());
        assert!(s3.stat(Path::new("absent.txt")).unwrap().is_none());
    }

    #[test]
    fn apply_meta_errors_on_a_missing_object() {
        let s3 = sink(FakeStore::new());
        let err = s3.apply_meta(Path::new("ghost.txt"), &meta()).unwrap_err();
        assert_eq!(err.exit_code(), 4);
    }

    #[test]
    fn create_dir_is_a_pure_no_op() {
        let store = FakeStore::new();
        let s3 = sink(Arc::clone(&store));
        let outcome = s3.create_dir(Path::new("a/b"), &meta()).unwrap();
        assert_eq!(outcome.bytes_written, 0);
        assert!(outcome.meta_offloaded());
    }

    #[test]
    fn symlinks_and_hardlinks_error_rather_than_panic() {
        let s3 = sink(FakeStore::new());
        assert!(
            s3.create_symlink(Path::new("l"), Path::new("t"), &meta())
                .is_err()
        );
        assert!(s3.create_hardlink(Path::new("l"), Path::new("t")).is_err());
    }

    #[test]
    fn remove_is_idempotent() {
        let store = FakeStore::new();
        let s3 = sink(Arc::clone(&store));
        store.put_object("flow-a/gone.txt", b"x").unwrap();
        s3.remove(Path::new("gone.txt")).unwrap();
        assert!(store.object("flow-a/gone.txt").is_none());
        s3.remove(Path::new("gone.txt")).unwrap(); // already absent: still Ok
    }
}
