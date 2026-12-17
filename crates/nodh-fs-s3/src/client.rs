//! Builds a ready-to-use S3 `Bucket` handle from a location's [`S3Config`].

use crate::credentials::{self, Keys};
use nodh_core::{NodhError, Result, S3Config};
use s3::Region;
use s3::bucket::Bucket;
use s3::creds::Credentials;

/// Builds the `Bucket` handle every S3 operation on this location goes through.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if credentials are missing or malformed, if neither
/// `endpoint` nor `region` is set, or if the underlying client rejects the bucket name
/// or region.
pub fn bucket(config: &S3Config) -> Result<Box<Bucket>> {
    let region = resolve_region(config)?;
    let credentials = credentials::resolve_from_env(&config.credential_env)?;
    open(config, region, credentials)
}

/// [`bucket`] with `keys` in place of the ones `config` points at, to try keys before they
/// are saved.
///
/// # Errors
///
/// As [`bucket`].
pub fn bucket_with(config: &S3Config, keys: &Keys) -> Result<Box<Bucket>> {
    open(config, resolve_region(config)?, keys.credentials()?)
}

fn open(config: &S3Config, region: Region, credentials: Credentials) -> Result<Box<Bucket>> {
    let bucket =
        Bucket::new(&config.bucket, region, credentials).map_err(|e| NodhError::Validation {
            message: format!("could not open S3 bucket {:?}: {e}", config.bucket),
        })?;

    Ok(if config.path_style {
        bucket.with_path_style()
    } else {
        bucket
    })
}

/// A custom `endpoint` always means a non-AWS provider (B2/R2/MinIO/etc.) and is used
/// as-is regardless of whether `region` looks AWS-shaped. Without an endpoint, `region`
/// must name a real AWS region.
///
/// `Region::from_str` never actually returns `Err` — an unrecognized string falls back
/// to `Region::Custom { region: x, endpoint: x }` rather than failing, so a typo'd
/// region with no endpoint set is not caught here. It surfaces instead as a
/// [`NodhError::Destination`] from [`crate::caps::probe`], when the bogus value is used as
/// a literal hostname and DNS resolution fails — a real failure, just later than a
/// config-time check would give.
fn resolve_region(config: &S3Config) -> Result<Region> {
    if let Some(endpoint) = &config.endpoint {
        return Ok(Region::Custom {
            region: config.region.clone().unwrap_or_default(),
            endpoint: endpoint.clone(),
        });
    }

    let Some(region) = &config.region else {
        return Err(NodhError::Validation {
            message: format!(
                "S3 location {:?} has neither endpoint nor region set",
                config.bucket
            ),
        });
    };

    region.parse::<Region>().map_err(|e| NodhError::Validation {
        message: format!("{region:?} is not a recognized AWS region: {e}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(endpoint: Option<&str>, region: Option<&str>) -> S3Config {
        S3Config {
            bucket: "my-bucket".to_owned(),
            endpoint: endpoint.map(str::to_owned),
            region: region.map(str::to_owned),
            path_style: false,
            credential_env: "NODH_S3_TEST".to_owned(),
        }
    }

    #[test]
    fn a_custom_endpoint_is_used_regardless_of_region_shape() {
        let region = resolve_region(&config(Some("https://s3.example.com"), None)).unwrap();
        assert_eq!(
            region,
            Region::Custom {
                region: String::new(),
                endpoint: "https://s3.example.com".to_owned(),
            }
        );
    }

    #[test]
    fn a_named_aws_region_parses_without_an_endpoint() {
        let region = resolve_region(&config(None, Some("us-east-1"))).unwrap();
        assert_eq!(region, Region::UsEast1);
    }

    #[test]
    fn neither_endpoint_nor_region_is_a_config_error() {
        let err = resolve_region(&config(None, None)).unwrap_err();
        assert_eq!(err.exit_code(), 2);
    }

    #[test]
    fn an_unrecognized_region_without_an_endpoint_becomes_a_custom_endpoint() {
        // rust-s3's Region::from_str never errors — an unrecognized string is treated
        // as a raw endpoint. A real typo surfaces later, as a probe-time DNS failure.
        let region = resolve_region(&config(None, Some("not-a-region"))).unwrap();
        assert_eq!(
            region,
            Region::Custom {
                region: "not-a-region".to_owned(),
                endpoint: "not-a-region".to_owned(),
            }
        );
    }
}
