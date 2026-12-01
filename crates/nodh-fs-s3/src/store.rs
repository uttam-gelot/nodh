//! The S3 operations `S3Source` and `S3Sink` need, narrowed from `Bucket`'s full
//! surface so tests can fake them without a real network call — mirrors how
//! `credentials::resolve` takes an injectable lookup for the same reason.

use http::HeaderMap;
use http::header::{IF_MATCH, IF_NONE_MATCH};
use s3::bucket::Bucket;
use s3::error::S3Error;
use s3::serde_types::{ListBucketResult, Part};

/// Content-type sent with every object this crate writes. `nodh` does no MIME detection
/// anywhere else in the codebase (a local-filesystem destination has no content-type
/// concept at all), so a fixed generic value is the honest choice here too.
pub(crate) const CONTENT_TYPE: &str = "application/octet-stream";

/// Every method below the read-path pair (`list_page`/`get_range`) has a default body
/// returning [`unsupported`] — `S3Source`'s tests only ever fake the read path, and
/// requiring every test double to stub out the whole write path just to compile would
/// be pure boilerplate. `Bucket`'s impl below overrides all of them; `S3Sink`'s tests
/// override the write-path ones they actually exercise.
pub(crate) trait ObjectStore: Send + Sync {
    fn list_page(
        &self,
        prefix: &str,
        continuation_token: Option<&str>,
    ) -> std::result::Result<ListBucketResult, S3Error>;

    fn get_range(&self, key: &str, start: u64, end: u64) -> std::result::Result<Vec<u8>, S3Error>;

    fn put_object(&self, _key: &str, _bytes: &[u8]) -> std::result::Result<(), S3Error> {
        Err(unsupported("put_object"))
    }

    fn delete_object(&self, _key: &str) -> std::result::Result<(), S3Error> {
        Err(unsupported("delete_object"))
    }

    /// Starts a multipart upload targeting `key`, returning its upload id.
    fn initiate_multipart(&self, _key: &str) -> std::result::Result<String, S3Error> {
        Err(unsupported("initiate_multipart"))
    }

    /// Uploads one part of an in-progress multipart upload.
    fn put_part(
        &self,
        _key: &str,
        _upload_id: &str,
        _part_number: u32,
        _bytes: Vec<u8>,
    ) -> std::result::Result<Part, S3Error> {
        Err(unsupported("put_part"))
    }

    /// Finalizes a multipart upload, making the object visible at `key`.
    fn complete_multipart(
        &self,
        _key: &str,
        _upload_id: &str,
        _parts: Vec<Part>,
    ) -> std::result::Result<(), S3Error> {
        Err(unsupported("complete_multipart"))
    }

    /// Discards an in-progress multipart upload without publishing anything.
    fn abort_multipart(&self, _key: &str, _upload_id: &str) -> std::result::Result<(), S3Error> {
        Err(unsupported("abort_multipart"))
    }

    /// Lists every in-progress multipart upload under `prefix`, as (key, upload id)
    /// pairs — used by [`crate::sink::S3Sink::prune_staging`] to find and abort what a
    /// crashed run left behind.
    fn list_multipart_uploads(
        &self,
        _prefix: &str,
    ) -> std::result::Result<Vec<(String, String)>, S3Error> {
        Err(unsupported("list_multipart_uploads"))
    }

    /// Writes `key` only if it doesn't already exist (`If-None-Match: *`), returning
    /// its `ETag`. Used by [`crate::lock`] to atomically claim a lock object — the write
    /// fails with a `412` if someone else already holds it.
    fn put_if_absent(&self, _key: &str, _bytes: &[u8]) -> std::result::Result<String, S3Error> {
        Err(unsupported("put_if_absent"))
    }

    /// Writes `key` only if its current `ETag` matches `etag` (`If-Match`) — an atomic
    /// compare-and-swap, used to reclaim a lock object that's provably the same stale
    /// claim this caller just inspected, not whatever might be there by the time the
    /// write lands.
    fn put_if_match(
        &self,
        _key: &str,
        _etag: &str,
        _bytes: &[u8],
    ) -> std::result::Result<String, S3Error> {
        Err(unsupported("put_if_match"))
    }

    /// Reads `key`'s full body and current `ETag`, if it exists.
    fn get_object(&self, _key: &str) -> std::result::Result<(Vec<u8>, Option<String>), S3Error> {
        Err(unsupported("get_object"))
    }
}

fn unsupported(op: &str) -> S3Error {
    S3Error::HttpFailWithBody(501, format!("{op} not supported by this ObjectStore"))
}

impl ObjectStore for Bucket {
    fn list_page(
        &self,
        prefix: &str,
        continuation_token: Option<&str>,
    ) -> std::result::Result<ListBucketResult, S3Error> {
        let (result, _status) = Bucket::list_page(
            self,
            prefix.to_owned(),
            None,
            continuation_token.map(str::to_owned),
            None,
            None,
        )?;
        Ok(result)
    }

    fn get_range(&self, key: &str, start: u64, end: u64) -> std::result::Result<Vec<u8>, S3Error> {
        let resp = Bucket::get_object_range(self, key, start, Some(end))?;
        Ok(resp.as_slice().to_vec())
    }

    fn put_object(&self, key: &str, bytes: &[u8]) -> std::result::Result<(), S3Error> {
        Bucket::put_object(self, key, bytes)?;
        Ok(())
    }

    fn delete_object(&self, key: &str) -> std::result::Result<(), S3Error> {
        Bucket::delete_object(self, key)?;
        Ok(())
    }

    fn initiate_multipart(&self, key: &str) -> std::result::Result<String, S3Error> {
        let resp = Bucket::initiate_multipart_upload(self, key, CONTENT_TYPE)?;
        Ok(resp.upload_id)
    }

    fn put_part(
        &self,
        key: &str,
        upload_id: &str,
        part_number: u32,
        bytes: Vec<u8>,
    ) -> std::result::Result<Part, S3Error> {
        Bucket::put_multipart_chunk(self, &bytes, key, part_number, upload_id, CONTENT_TYPE)
    }

    fn complete_multipart(
        &self,
        key: &str,
        upload_id: &str,
        parts: Vec<Part>,
    ) -> std::result::Result<(), S3Error> {
        Bucket::complete_multipart_upload(self, key, upload_id, parts)?;
        Ok(())
    }

    fn abort_multipart(&self, key: &str, upload_id: &str) -> std::result::Result<(), S3Error> {
        Bucket::abort_upload(self, key, upload_id)
    }

    fn list_multipart_uploads(
        &self,
        prefix: &str,
    ) -> std::result::Result<Vec<(String, String)>, S3Error> {
        let pages = Bucket::list_multiparts_uploads(self, Some(prefix), None)?;
        Ok(pages
            .into_iter()
            .flat_map(|page| page.uploads)
            .map(|upload| (upload.key, upload.id))
            .collect())
    }

    fn put_if_absent(&self, key: &str, bytes: &[u8]) -> std::result::Result<String, S3Error> {
        let mut headers = HeaderMap::new();
        headers.insert(IF_NONE_MATCH, http::HeaderValue::from_static("*"));
        let resp = Bucket::put_object_with_headers(self, key, bytes, Some(headers))?;
        Ok(etag_of(&resp))
    }

    fn put_if_match(
        &self,
        key: &str,
        etag: &str,
        bytes: &[u8],
    ) -> std::result::Result<String, S3Error> {
        let mut headers = HeaderMap::new();
        let value = http::HeaderValue::from_str(etag)
            .map_err(|e| S3Error::HttpFailWithBody(400, format!("invalid ETag {etag:?}: {e}")))?;
        headers.insert(IF_MATCH, value);
        let resp = Bucket::put_object_with_headers(self, key, bytes, Some(headers))?;
        Ok(etag_of(&resp))
    }

    fn get_object(&self, key: &str) -> std::result::Result<(Vec<u8>, Option<String>), S3Error> {
        let resp = Bucket::get_object(self, key)?;
        let etag = etag_of(&resp);
        Ok((
            resp.to_vec(),
            if etag.is_empty() { None } else { Some(etag) },
        ))
    }
}

/// Reads the `ETag` response header, tolerating whatever casing the provider sent it in
/// — AWS and most S3-compatible providers use `ETag`, but not every implementation is
/// consistent, and `HashMap` key lookup is case-sensitive.
fn etag_of(resp: &s3::request::ResponseData) -> String {
    resp.headers()
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("etag"))
        .map(|(_, v)| v.trim_matches('"').to_owned())
        .unwrap_or_default()
}
