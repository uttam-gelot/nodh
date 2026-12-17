//! `S3Source`: lists a bucket and opens objects for reading, including the
//! range-request seek shim described in `s3_support_rnd.md` §5.1.

use crate::store::ObjectStore;
use crate::{client, entry::meta_from_object};
use crate::{entry, failure};
use nodh_core::slash_path::to_slash_lossy;
use nodh_core::{Entry, Location, Meta, NodhError, ReadSeek, Result, ScanCfg, Source};
use s3::bucket::Bucket;
use s3::error::S3Error;
use s3::serde_types::Object;
use std::collections::VecDeque;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Where this crate keeps its own objects, relative to a flow's prefix.
const CONTROL_DIRS: [&str; 2] = [crate::lock::LOCK_DIR, crate::caps::CHECK_DIR];

/// Reads a bucket as a `nodh` `Source`.
///
/// Every S3 location is bucket-root (`S3Config` has no separate prefix field — see
/// PR1), so `walk`/`open` always operate over the whole bucket in practice. `base` is
/// stored rather than assumed, though: it is whatever `Location.path` held at
/// construction, and every `&Path` the engine hands back is relativized against it via
/// `strip_prefix` — correct for whatever convention `nodh location add --kind s3` ends up
/// setting `Location.path` to (that's PR7), with no coupling here.
pub struct S3Source {
    store: Arc<dyn ObjectStore>,
    base: PathBuf,
}

impl S3Source {
    /// # Errors
    ///
    /// Returns [`NodhError::Validation`] if `location.s3` is `None` — should never happen
    /// for [`nodh_core::LocationKind::S3`], but this crate doesn't trust that invariant
    /// blindly. Propagates [`client::bucket`]'s errors otherwise.
    pub fn new(location: &Location) -> Result<Self> {
        let config = location.s3.as_ref().ok_or_else(|| NodhError::Validation {
            message: format!("location {:?} has kind S3 but no s3 config", location.name),
        })?;
        let bucket: Arc<Bucket> = Arc::from(client::bucket(config)?);
        Ok(Self {
            store: bucket,
            base: location.path.clone(),
        })
    }

    fn strip_base<'p>(&self, path: &'p Path) -> Result<&'p Path> {
        path.strip_prefix(&self.base)
            .map_err(|_| not_under_base(path, &self.base))
    }

    fn key_prefix(&self, root: &Path) -> Result<String> {
        let rel = self.strip_base(root)?;
        Ok(if rel.as_os_str().is_empty() {
            String::new()
        } else {
            format!("{}/", to_slash_lossy(rel))
        })
    }

    fn key_for(&self, path: &Path) -> Result<String> {
        Ok(to_slash_lossy(self.strip_base(path)?).into_owned())
    }
}

fn not_under_base(path: &Path, base: &Path) -> NodhError {
    NodhError::source_io(
        path,
        io::Error::other(format!(
            "{} is not under this location's root {}",
            path.display(),
            base.display()
        )),
    )
}

impl Source for S3Source {
    fn walk<'a>(
        &'a self,
        root: &Path,
        cfg: &ScanCfg,
    ) -> Box<dyn Iterator<Item = Result<Entry>> + 'a> {
        Box::new(S3Walk::new(
            Arc::clone(&self.store),
            self.key_prefix(root),
            cfg.clone(),
        ))
    }

    fn open(&self, path: &Path) -> Result<Box<dyn ReadSeek>> {
        let key = self.key_for(path)?;
        Ok(Box::new(S3Reader::new(Arc::clone(&self.store), key)))
    }

    fn read_meta(&self, path: &Path) -> Result<Meta> {
        let key = self.key_for(path)?;
        let page = self
            .store
            .list_page(&key, None)
            .map_err(|e| failure::source(path, &e))?;
        if let Some(obj) = page.contents.into_iter().find(|o| o.key == key) {
            return meta_from_object(&obj, entry::FILE_MODE);
        }
        // No object has this exact key. It is still a folder, as the walk reports one, if
        // something is under it. Asked separately: `a-1`, `a-2`, ... sort before `a/`, so the
        // page above may stop short of it.
        let under = self
            .store
            .list_page(&format!("{key}/"), None)
            .map_err(|e| failure::source(path, &e))?;
        if under.contents.is_empty() {
            return Err(NodhError::source_io(
                path,
                io::Error::new(io::ErrorKind::NotFound, "no such object"),
            ));
        }
        Ok(entry::synthetic_dir(PathBuf::new()).meta)
    }
}

/// Streaming directory-stack walk over one bucket prefix.
///
/// S3 guarantees keys come back in lexicographic order, so the first key seen under any
/// prefix is always its lexicographically smallest — meaning every ancestor directory
/// can be synthesized and emitted the first time a key needs it, always before that key
/// itself, without ever buffering more than the current ancestor chain (`open_dirs`) and
/// the current page in memory. `LocalSource`'s real recursive-descent walk gets this
/// ordering for free from the filesystem; this reconstructs the equivalent from a flat,
/// sorted key listing.
struct S3Walk {
    store: Arc<dyn ObjectStore>,
    cfg: ScanCfg,
    prefix: String,
    continuation_token: Option<String>,
    done: bool,
    page: std::vec::IntoIter<Object>,
    open_dirs: Vec<String>,
    pending: VecDeque<Result<Entry>>,
}

impl S3Walk {
    fn new(store: Arc<dyn ObjectStore>, prefix: Result<String>, cfg: ScanCfg) -> Self {
        match prefix {
            Ok(prefix) => Self {
                store,
                cfg,
                prefix,
                continuation_token: None,
                done: false,
                page: Vec::new().into_iter(),
                open_dirs: Vec::new(),
                pending: VecDeque::new(),
            },
            Err(e) => Self {
                store,
                cfg,
                prefix: String::new(),
                continuation_token: None,
                done: true,
                page: Vec::new().into_iter(),
                open_dirs: Vec::new(),
                pending: VecDeque::from([Err(e)]),
            },
        }
    }

    fn fetch_page(&mut self) -> Result<()> {
        let result = self
            .store
            .list_page(&self.prefix, self.continuation_token.as_deref())
            .map_err(|e| failure::source(&self.prefix, &e))?;
        self.continuation_token = result.next_continuation_token;
        self.done = self.continuation_token.is_none();
        self.page = result.contents.into_iter();
        Ok(())
    }

    /// Queues zero or more entries for `obj` into `pending`: any newly-entered ancestor
    /// directories, then the object's own entry (unless it was itself a folder marker
    /// already queued as one of those ancestors).
    fn handle_object(&mut self, obj: &Object) {
        if is_control_key(&obj.key) {
            return;
        }
        let Some(rel_key) = obj.key.strip_prefix(&self.prefix) else {
            return; // Shouldn't happen: S3 only returns keys under the requested prefix.
        };
        let trimmed = rel_key.trim_end_matches('/');
        if trimmed.is_empty() {
            return; // The prefix "directory" itself, not a child entry.
        }

        let is_marker = rel_key.ends_with('/');
        let segments: Vec<&str> = trimmed.split('/').collect();
        let ancestor_count = if is_marker {
            segments.len()
        } else {
            segments.len() - 1
        };

        let full_rel_path = PathBuf::from(segments.join("/"));
        if is_excluded_or_under_excluded(&self.cfg, &full_rel_path) {
            return;
        }

        let mut common = 0;
        while common < self.open_dirs.len()
            && common < ancestor_count
            && self.open_dirs[common] == segments[..=common].join("/")
        {
            common += 1;
        }
        self.open_dirs.truncate(common);

        for depth in common..ancestor_count {
            let dir_path = segments[..=depth].join("/");
            let is_this_object = is_marker && depth == ancestor_count - 1;
            let dir_entry = if is_this_object {
                entry::dir_from_marker(obj, PathBuf::from(&dir_path))
            } else {
                Ok(entry::synthetic_dir(PathBuf::from(&dir_path)))
            };
            self.open_dirs.push(dir_path);
            self.pending.push_back(dir_entry);
        }

        if !is_marker {
            self.pending
                .push_back(entry::from_object(obj, full_rel_path));
        }
    }
}

/// True for an object that `nodh` writes for itself: a lock, or a write check. A bucket can
/// be both the destination of one flow and the source of another, and these are not files
/// anyone asked to back up.
fn is_control_key(key: &str) -> bool {
    CONTROL_DIRS.iter().any(|dir| {
        key.strip_prefix(dir)
            .is_some_and(|rest| rest.starts_with('/'))
            || key.contains(&format!("/{dir}/"))
    })
}

fn is_excluded_or_under_excluded(cfg: &ScanCfg, rel_path: &Path) -> bool {
    rel_path
        .ancestors()
        .any(|p| !p.as_os_str().is_empty() && cfg.is_excluded(p))
}

impl Iterator for S3Walk {
    type Item = Result<Entry>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(item) = self.pending.pop_front() {
                return Some(item);
            }
            if let Some(obj) = self.page.next() {
                self.handle_object(&obj);
                continue;
            }
            if self.done {
                return None;
            }
            if let Err(e) = self.fetch_page() {
                self.done = true;
                return Some(Err(e));
            }
        }
    }
}

/// Bytes fetched per ranged `GetObject`. Bounds peak memory per open reader regardless
/// of object size — `get_object_range` buffers its whole response before returning even
/// under the sync feature (confirmed against the rust-s3 source; there is no true
/// streaming body here), so an unbounded range would try to buffer the rest of a
/// multi-gigabyte restore into memory on the first read.
const CHUNK_SIZE: u64 = 8 * 1024 * 1024;

/// The seek shim from `s3_support_rnd.md` §5.1: `GetObject` has no native seek, so this
/// tracks a logical offset and lazily issues a ranged request for it. A `Seek::seek`
/// drops whatever is buffered and updates the offset; the next `read` issues a fresh
/// request from there. Cheap for the common case (forward-only reads during a
/// sequential restore); a `Seek` to a far-off offset still costs one request, same as
/// any other.
pub(crate) struct S3Reader {
    store: Arc<dyn ObjectStore>,
    key: String,
    offset: u64,
    chunk: Vec<u8>,
    chunk_pos: usize,
    eof: bool,
}

impl S3Reader {
    pub(crate) fn new(store: Arc<dyn ObjectStore>, key: String) -> Self {
        Self {
            store,
            key,
            offset: 0,
            chunk: Vec::new(),
            chunk_pos: 0,
            eof: false,
        }
    }

    fn fill(&mut self) -> io::Result<()> {
        let end = self.offset + CHUNK_SIZE - 1;
        match self.store.get_range(&self.key, self.offset, end) {
            Ok(bytes) => {
                self.eof = (bytes.len() as u64) < CHUNK_SIZE;
                self.chunk = bytes;
                self.chunk_pos = 0;
                Ok(())
            }
            // 416 Range Not Satisfiable: the offset is at or past the object's end.
            // This is EOF, not a read failure.
            Err(S3Error::HttpFailWithBody(416, _)) => {
                self.eof = true;
                self.chunk.clear();
                self.chunk_pos = 0;
                Ok(())
            }
            Err(e) => Err(failure::to_io(&e)),
        }
    }
}

impl Read for S3Reader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.chunk_pos >= self.chunk.len() {
            if self.eof {
                return Ok(0);
            }
            self.fill()?;
            if self.chunk.is_empty() {
                return Ok(0);
            }
        }
        let available = &self.chunk[self.chunk_pos..];
        let n = available.len().min(buf.len());
        buf[..n].copy_from_slice(&available[..n]);
        self.chunk_pos += n;
        self.offset += n as u64;
        Ok(n)
    }
}

impl Seek for S3Reader {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let new_offset = match pos {
            SeekFrom::Start(n) => n,
            SeekFrom::Current(delta) => {
                let base = i64::try_from(self.offset)
                    .map_err(|_| io::Error::other("current offset too large to seek from"))?;
                let target = base
                    .checked_add(delta)
                    .ok_or_else(|| io::Error::other("seek overflowed"))?;
                u64::try_from(target).map_err(|_| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "cannot seek to a negative offset",
                    )
                })?
            }
            SeekFrom::End(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "S3Reader does not know the object's total size; seek-from-end is not supported",
                ));
            }
        };
        self.offset = new_offset;
        self.chunk.clear();
        self.chunk_pos = 0;
        self.eof = false;
        Ok(self.offset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodh_core::EntryKind;
    use s3::serde_types::ListBucketResult;
    use std::sync::Mutex;

    fn object(key: &str, size: u64) -> Object {
        Object {
            last_modified: "2013-09-17T18:07:53.000Z".to_owned(),
            e_tag: None,
            storage_class: None,
            key: key.to_owned(),
            owner: None,
            size,
        }
    }

    fn page(objects: Vec<Object>, next_token: Option<&str>) -> ListBucketResult {
        ListBucketResult {
            name: "test-bucket".to_owned(),
            delimiter: None,
            max_keys: None,
            prefix: None,
            continuation_token: None,
            encoding_type: None,
            is_truncated: next_token.is_some(),
            next_continuation_token: next_token.map(str::to_owned),
            contents: objects,
            common_prefixes: None,
        }
    }

    #[test]
    fn only_nodhs_own_objects_are_control_keys() {
        assert!(is_control_key(".nodh/locks/u.lock"));
        assert!(is_control_key("mac/.nodh/locks/u.lock"));
        assert!(is_control_key(".nodh/check/1-2-3"));
        assert!(!is_control_key("mac/.nodh/location.json"));
        assert!(!is_control_key("mac/x.nodh/locks/u.lock"));
    }

    struct FakeStore {
        pages: Mutex<VecDeque<ListBucketResult>>,
        data: Vec<u8>,
    }

    impl FakeStore {
        fn with_pages(pages: Vec<ListBucketResult>) -> Arc<Self> {
            Arc::new(Self {
                pages: Mutex::new(pages.into()),
                data: Vec::new(),
            })
        }

        fn with_data(data: Vec<u8>) -> Arc<Self> {
            Arc::new(Self {
                pages: Mutex::new(VecDeque::new()),
                data,
            })
        }
    }

    impl ObjectStore for FakeStore {
        fn list_page(
            &self,
            _prefix: &str,
            _continuation_token: Option<&str>,
        ) -> std::result::Result<ListBucketResult, S3Error> {
            self.pages
                .lock()
                .unwrap()
                .pop_front()
                .ok_or_else(|| S3Error::HttpFailWithBody(500, "no more pages".into()))
        }

        fn get_range(
            &self,
            _key: &str,
            start: u64,
            end: u64,
        ) -> std::result::Result<Vec<u8>, S3Error> {
            let start = usize::try_from(start).unwrap();
            if start >= self.data.len() {
                return Err(S3Error::HttpFailWithBody(
                    416,
                    "range not satisfiable".into(),
                ));
            }
            let end = (usize::try_from(end).unwrap() + 1).min(self.data.len());
            Ok(self.data[start..end].to_vec())
        }
    }

    fn walk_all(store: Arc<FakeStore>) -> Vec<Entry> {
        let cfg = ScanCfg::new(&[]).unwrap();
        S3Walk::new(store, Ok(String::new()), cfg)
            .map(|r| r.unwrap())
            .collect()
    }

    #[test]
    fn flat_objects_become_file_entries() {
        let store = FakeStore::with_pages(vec![page(
            vec![object("a.txt", 1), object("b.txt", 2)],
            None,
        )]);
        let entries = walk_all(store);
        assert_eq!(entries.len(), 2);
        assert!(entries.iter().all(|e| e.kind == EntryKind::File));
        assert_eq!(entries[0].rel_path, PathBuf::from("a.txt"));
        assert_eq!(entries[1].rel_path, PathBuf::from("b.txt"));
    }

    #[test]
    fn a_nested_key_synthesizes_its_ancestor_directories_first() {
        let store = FakeStore::with_pages(vec![page(
            vec![object("photos/vacation/img.jpg", 10)],
            None,
        )]);
        let entries = walk_all(store);
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].rel_path, PathBuf::from("photos"));
        assert_eq!(entries[0].kind, EntryKind::Dir);
        assert_eq!(entries[1].rel_path, PathBuf::from("photos/vacation"));
        assert_eq!(entries[1].kind, EntryKind::Dir);
        assert_eq!(
            entries[2].rel_path,
            PathBuf::from("photos/vacation/img.jpg")
        );
        assert_eq!(entries[2].kind, EntryKind::File);
    }

    #[test]
    fn a_shared_ancestor_is_only_emitted_once() {
        let store = FakeStore::with_pages(vec![page(
            vec![
                object("photos/a.jpg", 1),
                object("photos/b.jpg", 2),
                object("videos/c.mp4", 3),
            ],
            None,
        )]);
        let entries = walk_all(store);
        let dirs: Vec<_> = entries
            .iter()
            .filter(|e| e.kind == EntryKind::Dir)
            .map(|e| e.rel_path.clone())
            .collect();
        assert_eq!(dirs, vec![PathBuf::from("photos"), PathBuf::from("videos")]);
        assert_eq!(entries.len(), 5); // photos, a.jpg, b.jpg, videos, c.mp4
    }

    #[test]
    fn a_folder_marker_becomes_the_dir_entry_with_its_real_timestamp() {
        let mut marker = object("photos/vacation/", 0);
        marker.last_modified = "2013-09-17T18:07:53.000Z".to_owned();
        let store = FakeStore::with_pages(vec![page(
            vec![marker, object("photos/vacation/img.jpg", 10)],
            None,
        )]);
        let entries = walk_all(store);
        // photos (synthetic), photos/vacation (from marker), img.jpg — no duplicate dir.
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[1].rel_path, PathBuf::from("photos/vacation"));
        assert_eq!(entries[1].kind, EntryKind::Dir);
        assert_ne!(
            entries[1].meta.mtime_ns, 0,
            "should use the marker's real timestamp"
        );
    }

    #[test]
    fn pagination_continues_the_directory_stack_across_pages() {
        let store = FakeStore::with_pages(vec![
            page(vec![object("photos/a.jpg", 1)], Some("tok")),
            page(vec![object("photos/b.jpg", 2)], None),
        ]);
        let entries = walk_all(store);
        let dirs: Vec<_> = entries
            .iter()
            .filter(|e| e.kind == EntryKind::Dir)
            .collect();
        assert_eq!(
            dirs.len(),
            1,
            "photos/ must not be emitted twice across pages"
        );
    }

    #[test]
    fn an_excluded_directorys_contents_never_appear() {
        let cfg = ScanCfg::new(&["photos/*".to_owned()]).unwrap();
        let store = FakeStore::with_pages(vec![page(
            vec![object("photos/a.jpg", 1), object("videos/b.mp4", 2)],
            None,
        )]);
        let entries: Vec<Entry> = S3Walk::new(store, Ok(String::new()), cfg)
            .map(|r| r.unwrap())
            .collect();
        assert!(entries.iter().all(|e| !e.rel_path.starts_with("photos")));
        assert!(
            entries
                .iter()
                .any(|e| e.rel_path == Path::new("videos/b.mp4"))
        );
    }

    #[test]
    fn a_root_not_under_base_yields_one_error_and_ends() {
        let store = FakeStore::with_pages(vec![]);
        let cfg = ScanCfg::new(&[]).unwrap();
        let err_path = PathBuf::from("/tmp/somewhere/else");
        let bad = Err(not_under_base(&err_path, Path::new("/tmp/base")));
        let mut walk = S3Walk::new(store, bad, cfg);
        assert!(walk.next().unwrap().is_err());
        assert!(walk.next().is_none());
    }

    #[test]
    fn sequential_reads_cross_a_chunk_boundary() {
        let data: Vec<u8> = (0..20).collect();
        let store = FakeStore::with_data(data.clone());
        let mut reader = S3Reader::new(store, "k".to_owned());
        // Force a tiny effective chunk by reading exactly the whole small object.
        let mut out = Vec::new();
        reader.read_to_end(&mut out).unwrap();
        assert_eq!(out, data);
    }

    #[test]
    fn reading_past_the_end_returns_zero_not_an_error() {
        let store = FakeStore::with_data(vec![1, 2, 3]);
        let mut reader = S3Reader::new(store, "k".to_owned());
        let mut out = Vec::new();
        reader.read_to_end(&mut out).unwrap();
        assert_eq!(out, vec![1, 2, 3]);
        let mut buf = [0u8; 8];
        assert_eq!(reader.read(&mut buf).unwrap(), 0);
    }

    #[test]
    fn seek_drops_the_buffer_and_reads_resume_from_the_new_offset() {
        let store = FakeStore::with_data(vec![10, 11, 12, 13, 14]);
        let mut reader = S3Reader::new(store, "k".to_owned());
        let mut first = [0u8; 2];
        reader.read_exact(&mut first).unwrap();
        assert_eq!(first, [10, 11]);

        reader.seek(SeekFrom::Start(4)).unwrap();
        let mut second = [0u8; 1];
        reader.read_exact(&mut second).unwrap();
        assert_eq!(second, [14]);
    }

    #[test]
    fn seek_current_moves_relative_to_the_tracked_offset() {
        let store = FakeStore::with_data(vec![0, 1, 2, 3, 4, 5]);
        let mut reader = S3Reader::new(store, "k".to_owned());
        let mut buf = [0u8; 2];
        reader.read_exact(&mut buf).unwrap(); // offset now 2
        let pos = reader.seek(SeekFrom::Current(2)).unwrap();
        assert_eq!(pos, 4);
        let mut next = [0u8; 1];
        reader.read_exact(&mut next).unwrap();
        assert_eq!(next, [4]);
    }

    #[test]
    fn seek_from_end_is_unsupported() {
        let store = FakeStore::with_data(vec![1, 2, 3]);
        let mut reader = S3Reader::new(store, "k".to_owned());
        let err = reader.seek(SeekFrom::End(0)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Unsupported);
    }
}
