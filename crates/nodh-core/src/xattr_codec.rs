//! One encoding for extended attributes, used everywhere they are persisted.
//!
//! Two places store xattrs: the `files.xattrs` BLOB column and the `.nodhmeta` sidecars
//! written onto a destination that cannot hold them natively. They share this module
//! so the two can never drift into formats that only one of them can read — which
//! would show up as a silently lossy restore, the worst way to find out.
//!
//! The wire form is a JSON object mapping the attribute name to its **base64** value.
//! Base64, not a JSON string, because an xattr payload is arbitrary bytes:
//! `com.apple.FinderInfo` is 32 raw bytes and `com.apple.ResourceFork` is a whole
//! resource fork. Names, unlike values, are ASCII by convention on macOS.
//!
//! Entries are sorted by name, so the encoding of a given set of attributes is stable
//! and two runs that changed nothing produce identical bytes.

use crate::error::{NodhError, Result};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use std::collections::BTreeMap;

/// Encodes an attribute set. An empty set encodes as `{}`.
#[must_use]
pub fn encode(xattrs: &[(String, Vec<u8>)]) -> Vec<u8> {
    let map: BTreeMap<&str, String> = xattrs
        .iter()
        .map(|(name, value)| (name.as_str(), BASE64.encode(value)))
        .collect();

    // A map of owned strings cannot fail to serialise; the fallback keeps this
    // infallible rather than introducing an error path no caller could act on.
    serde_json::to_vec(&map).unwrap_or_else(|_| b"{}".to_vec())
}

/// Decodes what [`encode`] produced, sorted by name.
///
/// Empty input is an empty set rather than an error: a `NULL` column and a file with
/// no attributes mean the same thing.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if the bytes are not the object this module writes,
/// or if a value is not valid base64.
pub fn decode(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>> {
    if bytes.is_empty() {
        return Ok(Vec::new());
    }

    let map: BTreeMap<String, String> =
        serde_json::from_slice(bytes).map_err(|e| NodhError::Validation {
            message: format!("stored extended attributes are not readable: {e}"),
        })?;

    map.into_iter()
        .map(|(name, value)| {
            let raw = BASE64.decode(&value).map_err(|e| NodhError::Validation {
                message: format!("extended attribute {name} is not valid base64: {e}"),
            })?;
            Ok((name, raw))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(xattrs: &[(String, Vec<u8>)]) -> Vec<(String, Vec<u8>)> {
        decode(&encode(xattrs)).unwrap()
    }

    #[test]
    fn an_empty_set_round_trips() {
        assert_eq!(encode(&[]), b"{}");
        assert_eq!(round_trip(&[]), Vec::new());
        assert_eq!(decode(&[]).unwrap(), Vec::new());
    }

    #[test]
    fn arbitrary_bytes_survive() {
        // FinderInfo is 32 raw bytes with embedded NULs and no text interpretation.
        // This is the case a JSON-string encoding silently corrupts.
        let finder_info = vec![0u8, 255, 0, 128, 7, 0, 0, 0];
        let xattrs = vec![
            ("com.apple.FinderInfo".to_owned(), finder_info.clone()),
            ("com.apple.quarantine".to_owned(), b"0081;deadbeef".to_vec()),
        ];
        assert_eq!(round_trip(&xattrs), xattrs);
    }

    #[test]
    fn encoding_is_stable_regardless_of_input_order() {
        // Two runs that changed nothing must produce identical bytes, or every file
        // looks metadata-changed on the run after `listxattr` reorders itself.
        let a = vec![
            ("b.attr".to_owned(), b"2".to_vec()),
            ("a.attr".to_owned(), b"1".to_vec()),
        ];
        let b = vec![
            ("a.attr".to_owned(), b"1".to_vec()),
            ("b.attr".to_owned(), b"2".to_vec()),
        ];
        assert_eq!(encode(&a), encode(&b));
    }

    #[test]
    fn garbage_is_an_error_not_a_silent_empty_set() {
        // Returning `Ok(vec![])` here would present a file as having no attributes
        // when in fact its attributes are unreadable — a lossy restore reported as
        // a clean one.
        assert!(decode(b"not json").is_err());
        assert_eq!(
            decode(br#"{"a":"!!!not base64!!!"}"#)
                .unwrap_err()
                .exit_code(),
            2
        );
    }
}
