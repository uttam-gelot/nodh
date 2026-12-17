//! Measures what an S3 bucket can actually store.

use crate::credentials::Keys;
use crate::store::ObjectStore;
use crate::{client, failure};
use nodh_core::{LocationCaps, NO_TIMESTAMPS, NodhError, Result, S3Config};
use s3::bucket::Bucket;
use s3::error::S3Error;
use std::path::PathBuf;

/// Where [`check_writable`] puts its short-lived object.
pub(crate) const CHECK_DIR: &str = ".nodh/check";

/// S3's documented max single-object size via multipart upload: 5 TiB.
const MAX_OBJECT_SIZE: u64 = 5 * 1024 * 1024 * 1024 * 1024;

/// S3 key length limit, in bytes.
const MAX_KEY_LEN: usize = 1024;

/// Confirms `config`'s bucket is reachable with its credentials, and reports what an
/// object store can hold.
///
/// Unlike `nodh-fs-local::caps::probe`, nothing here is measured per-call — an object
/// store's shape is fixed by the protocol, not by which bucket it is. The one thing
/// worth checking live is whether this bucket, with these credentials, actually answers;
/// everything else below is a documented constant.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if `config` is malformed (bad region, missing
/// credentials), or [`NodhError::Destination`] if the bucket does not respond — wrong
/// name, unreachable endpoint, or credentials rejected.
pub fn probe(config: &S3Config) -> Result<LocationCaps> {
    let bucket = client::bucket(config)?;
    measure(config, &bucket)
}

/// [`probe`] with keys that are not saved yet.
///
/// # Errors
///
/// As [`probe`].
pub fn probe_with(config: &S3Config, keys: &Keys) -> Result<LocationCaps> {
    let bucket = client::bucket_with(config, keys)?;
    measure(config, &bucket)
}

fn measure(config: &S3Config, bucket: &Bucket) -> Result<LocationCaps> {
    // A single one-key page is enough to prove the endpoint, bucket, and credentials
    // are all valid — `list()` would instead page through the entire bucket.
    bucket
        .list_page(String::new(), None, None, None, Some(1))
        .map_err(|e| failure::destination(bucket_path(config), &e))?;

    Ok(LocationCaps {
        xattrs: false,
        posix_mode: false,
        ownership: false,
        symlinks: false,
        hardlinks: false,
        case_sensitive: true,
        mtime_granularity_ns: NO_TIMESTAMPS,
        max_path_len: MAX_KEY_LEN,
        max_file_size: MAX_OBJECT_SIZE,
        // An object key may hold any character, so names are stored as they are.
        needs_name_mapping: false,
        fs_type: "s3".to_owned(),
    })
}

/// Confirms that `config`'s credentials can write to the bucket and delete from it, which a
/// backup needs and [`probe`]'s listing does not show.
///
/// Separate from [`probe`] because a bucket that is only a source is correctly set up with
/// read-only credentials.
///
/// # Errors
///
/// As [`probe`], with [`NodhError::Destination`] naming the refused operation.
pub fn check_writable(config: &S3Config) -> Result<()> {
    let bucket = client::bucket(config)?;
    write_and_delete(bucket.as_ref(), &bucket_path(config))
}

/// [`check_writable`] with keys that are not saved yet.
///
/// # Errors
///
/// As [`check_writable`].
pub fn check_writable_with(config: &S3Config, keys: &Keys) -> Result<()> {
    let bucket = client::bucket_with(config, keys)?;
    write_and_delete(bucket.as_ref(), &bucket_path(config))
}

fn write_and_delete(store: &dyn ObjectStore, bucket: &std::path::Path) -> Result<()> {
    let key = format!("{CHECK_DIR}/{}", crate::lock::unique_token());
    store
        .put_object(&key, b"nodh write check")
        .map_err(|e| refused(bucket, "write to", &e))?;
    store
        .delete_object(&key)
        .map_err(|e| refused(bucket, "delete from", &e))
}

fn refused(bucket: &std::path::Path, operation: &str, error: &S3Error) -> NodhError {
    let cause = failure::to_io(error);
    NodhError::destination_io(
        bucket,
        std::io::Error::new(
            cause.kind(),
            format!("these credentials cannot {operation} the bucket: {cause}"),
        ),
    )
}

fn bucket_path(config: &S3Config) -> PathBuf {
    PathBuf::from(format!("s3://{}", config.bucket))
}

#[cfg(test)]
mod tests {
    use super::*;
    use s3::serde_types::ListBucketResult;
    use std::path::Path;

    /// A bucket whose credentials allow only some operations.
    struct Keys {
        can_write: bool,
        can_delete: bool,
    }

    fn denied() -> S3Error {
        S3Error::HttpFailWithBody(403, "<Error><Code>AccessDenied</Code></Error>".to_owned())
    }

    impl ObjectStore for Keys {
        fn list_page(
            &self,
            _: &str,
            _: Option<&str>,
        ) -> std::result::Result<ListBucketResult, S3Error> {
            unreachable!("a write check lists nothing")
        }

        fn get_range(&self, _: &str, _: u64, _: u64) -> std::result::Result<Vec<u8>, S3Error> {
            unreachable!("a write check reads nothing")
        }

        fn put_object(&self, _: &str, _: &[u8]) -> std::result::Result<(), S3Error> {
            self.can_write.then_some(()).ok_or_else(denied)
        }

        fn delete_object(&self, _: &str) -> std::result::Result<(), S3Error> {
            self.can_delete.then_some(()).ok_or_else(denied)
        }
    }

    #[test]
    fn the_write_check_names_the_refused_operation() {
        let check = |can_write, can_delete| {
            write_and_delete(
                &Keys {
                    can_write,
                    can_delete,
                },
                Path::new("s3://b"),
            )
        };
        assert!(check(true, true).is_ok());
        let cause = |r: Result<()>| match r.unwrap_err() {
            NodhError::Destination { source, .. } => source.to_string(),
            other => panic!("{other}"),
        };
        assert!(cause(check(false, true)).contains("cannot write to"));
        assert!(cause(check(true, false)).contains("cannot delete from"));
    }

    #[test]
    fn a_config_error_short_circuits_before_any_network_call() {
        // No endpoint, no region, no credentials env vars set: this must fail on
        // config validation, not attempt (and hang on) a real connection.
        let config = S3Config {
            bucket: "does-not-matter".to_owned(),
            endpoint: None,
            region: None,
            path_style: false,
            credential_env: "NODH_S3_CAPS_TEST_UNSET".to_owned(),
        };
        let err = probe(&config).unwrap_err();
        assert_eq!(err.exit_code(), 2);
    }
}
