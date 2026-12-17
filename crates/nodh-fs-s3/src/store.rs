//! The S3 operations `S3Source` and `S3Sink` need, narrowed from `Bucket`'s full
//! surface so tests can fake them without a real network call — mirrors how
//! `credentials::resolve` takes an injectable lookup for the same reason.

use crate::failure;
use http::HeaderMap;
use http::header::{IF_MATCH, IF_NONE_MATCH};
use s3::bucket::Bucket;
use s3::error::S3Error;
use s3::request::ResponseData;
use s3::serde_types::{ListBucketResult, Part};
use std::io;
use std::time::Duration;

/// Content-type sent with every object this crate writes. `nodh` does no MIME detection
/// anywhere else in the codebase (a local-filesystem destination has no content-type
/// concept at all), so a fixed generic value is the honest choice here too.
pub(crate) const CONTENT_TYPE: &str = "application/octet-stream";

/// Time every request gets before its body is counted.
const BASE_TIMEOUT: Duration = Duration::from_secs(60);

/// Slowest transfer, in bytes a second, that is still treated as progress. The HTTP
/// client's limit covers a whole request, so a fixed one fails an ordinary home upload
/// link shared by several parts at once.
const SLOWEST_RATE: u64 = 32 * 1024;

/// Time a provider gets to join the parts of a large object. AWS documents that this can
/// take minutes.
const COMPLETE_TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// Waits before a part is sent again. `rust-s3` already retries once after a second;
/// these cover a provider or a network that needs longer. A part is the one request worth
/// this: losing it throws away everything uploaded before it.
const PART_RETRY_WAITS: [Duration; 2] = [Duration::from_secs(4), Duration::from_secs(15)];

/// Waits before a download is asked for again. `rust-s3` retries a request that gets no
/// answer, but not one whose answer breaks off. Short, because a network that is down makes
/// every file of a run wait this long.
const READ_RETRY_WAITS: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(4)];

/// Runs `request`, and again after each of `waits` while it fails in a way that may pass.
fn with_retries<T>(
    waits: &[Duration],
    request: impl Fn() -> std::result::Result<T, S3Error>,
) -> std::result::Result<T, S3Error> {
    for wait in waits {
        match request() {
            Err(e) if failure::is_transient(&e) => std::thread::sleep(*wait),
            done => return done,
        }
    }
    request()
}

/// The body of `resp`, if all of it arrived.
///
/// The HTTP client reports a connection that closed early as the end of the body. Without
/// this check a file that was cut off in transit passes for a shorter file.
fn whole_body(resp: &ResponseData) -> std::result::Result<Vec<u8>, S3Error> {
    let announced = resp
        .headers()
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.parse::<usize>().ok());
    let body = resp.as_slice();
    match announced {
        Some(expected) if body.len() != expected => Err(S3Error::Io(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            format!(
                "the connection closed after {} of {expected} bytes",
                body.len()
            ),
        ))),
        _ => Ok(body.to_vec()),
    }
}

/// How long a request that carries `bytes` may take.
fn transfer_timeout(bytes: u64) -> Duration {
    BASE_TIMEOUT + Duration::from_secs(bytes / SLOWEST_RATE)
}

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
        let length = end.saturating_sub(start).saturating_add(1);
        let bucket = self.with_request_timeout(transfer_timeout(length))?;
        with_retries(&READ_RETRY_WAITS, || {
            whole_body(&bucket.get_object_range(key, start, Some(end))?)
        })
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
        let bucket = self.with_request_timeout(transfer_timeout(bytes.len() as u64))?;
        with_retries(&PART_RETRY_WAITS, || {
            bucket.put_multipart_chunk(&bytes, key, part_number, upload_id, CONTENT_TYPE)
        })
    }

    fn complete_multipart(
        &self,
        key: &str,
        upload_id: &str,
        parts: Vec<Part>,
    ) -> std::result::Result<(), S3Error> {
        let bucket = self.with_request_timeout(COMPLETE_TIMEOUT)?;
        let resp = bucket.complete_multipart_upload(key, upload_id, parts)?;
        match failure::error_in_success_body(&String::from_utf8_lossy(resp.as_slice())) {
            Some(e) => Err(e),
            None => Ok(()),
        }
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
        // An entity tag is a quoted string. `etag_of` removes the quotes, and a strict
        // provider refuses the header, or never matches it, without them.
        let value = http::HeaderValue::from_str(&format!("\"{etag}\""))
            .map_err(|e| S3Error::HttpFailWithBody(400, format!("invalid ETag {etag:?}: {e}")))?;
        headers.insert(IF_MATCH, value);
        let resp = Bucket::put_object_with_headers(self, key, bytes, Some(headers))?;
        Ok(etag_of(&resp))
    }

    fn get_object(&self, key: &str) -> std::result::Result<(Vec<u8>, Option<String>), S3Error> {
        let resp = Bucket::get_object(self, key)?;
        let etag = etag_of(&resp);
        Ok((
            whole_body(&resp)?,
            if etag.is_empty() { None } else { Some(etag) },
        ))
    }
}

/// Reads the `ETag` response header, tolerating whatever casing the provider sent it in
/// — AWS and most S3-compatible providers use `ETag`, but not every implementation is
/// consistent, and `HashMap` key lookup is case-sensitive.
fn etag_of(resp: &ResponseData) -> String {
    resp.headers()
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("etag"))
        .map(|(_, v)| v.trim_start_matches("W/").trim_matches('"').to_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_gets_longer_than_the_base_timeout_to_arrive() {
        let part = 8 * 1024 * 1024;
        assert!(transfer_timeout(part) > Duration::from_secs(300));
        assert_eq!(transfer_timeout(0), BASE_TIMEOUT);
    }

    #[test]
    fn only_a_failure_that_may_pass_is_tried_again() {
        let tries_until_settled = |status: u16| {
            let tries = std::cell::Cell::new(0);
            let outcome: std::result::Result<(), _> = with_retries(&[Duration::ZERO; 2], || {
                tries.set(tries.get() + 1);
                Err(S3Error::HttpFailWithBody(status, String::new()))
            });
            assert!(outcome.is_err());
            tries.get()
        };
        assert_eq!(tries_until_settled(503), 3);
        assert_eq!(tries_until_settled(403), 1);
    }
}
