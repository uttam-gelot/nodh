//! Measures what an S3 bucket can actually store.

use crate::client;
use nodh_core::{LocationCaps, NO_TIMESTAMPS, NodhError, Result, S3Config};
use std::path::PathBuf;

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

    // A single one-key page is enough to prove the endpoint, bucket, and credentials
    // are all valid — `list()` would instead page through the entire bucket.
    bucket
        .list_page(String::new(), None, None, None, Some(1))
        .map_err(|e| {
            NodhError::destination_io(bucket_path(config), std::io::Error::other(e.to_string()))
        })?;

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

fn bucket_path(config: &S3Config) -> PathBuf {
    PathBuf::from(format!("s3://{}", config.bucket))
}

#[cfg(test)]
mod tests {
    use super::*;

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
