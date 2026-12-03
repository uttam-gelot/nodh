//! `.nodhmeta` — the metadata a destination filesystem could not hold.
//!
//! On an APFS destination this module is never used: every field of [`crate::Meta`] is
//! stored natively on the file itself. On exFAT almost none of it is, and without a
//! sidecar the modes, ownership, extended attributes and ACLs would exist *only* in
//! `nodh.sqlite` on the laptop.
//!
//! That is the case this exists for. A backup that can only be restored with the help
//! of the machine being backed up is not a backup — the drive has to carry enough to
//! reconstruct what was on the source, on its own. One `.nodhmeta` per directory, listing
//! only the entries in that directory whose metadata was offloaded, keeps the sidecar
//! next to the files it describes and keeps a rewrite proportional to one directory
//! rather than to the whole tree.
//!
//! `name` is the entry's filename as raw bytes, base64-encoded, for the same reason
//! `files.rel_path` is a `BLOB`: a filename is a byte sequence, and a JSON string
//! cannot hold one that is not valid UTF-8.
//!
//! The format is versioned from its first commit because `nodh reindex` reads it back on
//! a machine that may be running a different build than the one that wrote it.

use crate::error::{NodhError, Result};
use crate::meta::Meta;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::{Deserialize, Serialize};
use std::ffi::OsStr;

/// Filename of the per-directory sidecar.
pub const SIDECAR_FILE: &str = ".nodhmeta";

/// Format version written into every sidecar.
pub const SIDECAR_VERSION: u32 = 1;

/// The offloaded metadata for one entry in a directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SidecarEntry {
    /// Filename within the directory, base64 of the raw bytes.
    pub name: String,
    /// `st_mode`, including the file-type bits.
    pub mode: u32,
    /// Owning user id.
    pub uid: u32,
    /// Owning group id.
    pub gid: u32,
    /// `st_flags` — the BSD flags.
    pub flags: u32,
    /// Last modification, nanoseconds since the epoch, as a string.
    ///
    /// A string because these are `i128` nanoseconds and JSON numbers are `f64` — a
    /// timestamp past 2001 does not survive that round trip intact.
    pub mtime_ns: String,
    /// Creation time, where the source filesystem recorded one.
    pub btime_ns: Option<String>,
    /// Extended attributes, name to base64 value.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub xattrs: Vec<(String, String)>,
    /// Textual ACL, if the entry had one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acl: Option<String>,
    /// Windows attributes, if the source was Windows. Left out of the JSON otherwise, so
    /// a sidecar written on macOS or Linux is unchanged, and a reader that predates the
    /// field ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub win_attrs: Option<u32>,
}

impl SidecarEntry {
    /// Builds an entry from a filename and the source metadata being offloaded.
    #[must_use]
    pub fn new(name: &OsStr, meta: &Meta) -> Self {
        Self {
            name: BASE64.encode(name.as_encoded_bytes()),
            mode: meta.mode,
            uid: meta.uid,
            gid: meta.gid,
            flags: meta.flags,
            mtime_ns: meta.mtime_ns.to_string(),
            btime_ns: meta.btime_ns.map(|ns| ns.to_string()),
            xattrs: meta
                .xattrs
                .iter()
                .map(|(k, v)| (k.clone(), BASE64.encode(v)))
                .collect(),
            acl: meta.acl.clone(),
            win_attrs: meta.win_attrs,
        }
    }

    /// The filename this entry describes, back as the raw bytes it was written from.
    ///
    /// Bytes, not an `OsString`: turning arbitrary bytes into a name is an OS call that
    /// lives in `nodh-os`, and the one reader of this, reindex, only compares names.
    ///
    /// # Errors
    ///
    /// Returns [`NodhError::Validation`] if the stored name is not valid base64.
    pub fn name_bytes(&self) -> Result<Vec<u8>> {
        BASE64
            .decode(&self.name)
            .map_err(|e| NodhError::Validation {
                message: format!("sidecar entry name is not valid base64: {e}"),
            })
    }

    /// Whether this entry describes `name`.
    ///
    /// # Errors
    ///
    /// Returns [`NodhError::Validation`] if the stored name is not valid base64.
    pub fn names(&self, name: &OsStr) -> Result<bool> {
        Ok(self.name_bytes()? == name.as_encoded_bytes())
    }

    /// The extended attributes this entry carries, decoded.
    ///
    /// # Errors
    ///
    /// Returns [`NodhError::Validation`] if a value is not valid base64.
    pub fn decoded_xattrs(&self) -> Result<Vec<(String, Vec<u8>)>> {
        self.xattrs
            .iter()
            .map(|(name, value)| {
                let raw = BASE64.decode(value).map_err(|e| NodhError::Validation {
                    message: format!("sidecar attribute {name} is not valid base64: {e}"),
                })?;
                Ok((name.clone(), raw))
            })
            .collect()
    }
}

/// One directory's worth of offloaded metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sidecar {
    /// Format version — [`SIDECAR_VERSION`] at the time of writing.
    pub version: u32,
    /// The entries, sorted by name.
    pub entries: Vec<SidecarEntry>,
}

/// Serialises a directory's entries, sorted so the bytes are stable across runs.
#[must_use]
pub fn encode(entries: &[SidecarEntry]) -> Vec<u8> {
    let mut sorted = entries.to_vec();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));

    let sidecar = Sidecar {
        version: SIDECAR_VERSION,
        entries: sorted,
    };

    // Pretty-printed on purpose. This file is part of the destination a human is
    // expected to be able to read without `nodh` installed, which is the whole argument
    // for a mirror tree over a pile of hashed blobs.
    serde_json::to_vec_pretty(&sidecar).unwrap_or_else(|_| b"{}".to_vec())
}

/// Reads a sidecar back.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if the bytes are not a sidecar, or if the version is
/// newer than this build understands — guessing at an unknown layout would mean
/// restoring metadata that is subtly wrong, which is worse than refusing.
pub fn decode(bytes: &[u8]) -> Result<Sidecar> {
    let sidecar: Sidecar = serde_json::from_slice(bytes).map_err(|e| NodhError::Validation {
        message: format!("{SIDECAR_FILE} is not readable: {e}"),
    })?;

    if sidecar.version > SIDECAR_VERSION {
        return Err(NodhError::Validation {
            message: format!(
                "{SIDECAR_FILE} was written by a newer nodh (format {}, this build understands {SIDECAR_VERSION})",
                sidecar.version
            ),
        });
    }
    Ok(sidecar)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta() -> Meta {
        Meta {
            size: 5,
            mtime_ns: 1_786_106_096_123_456_789,
            ctime_ns: 1_786_106_096_123_456_789,
            btime_ns: Some(1_600_000_000_987_654_321),
            atime_ns: 1_786_106_096_000_000_000,
            mode: 0o104_755,
            uid: 501,
            gid: 20,
            flags: 0x0000_8000,
            dev: 1,
            ino: 2,
            nlink: 1,
            xattrs: vec![("com.apple.FinderInfo".to_owned(), vec![0, 255, 7])],
            acl: Some("!#acl 1\ngroup:everyone:deny:write".to_owned()),
            win_attrs: None,
        }
    }

    #[test]
    fn an_entry_round_trips_every_offloaded_field() {
        let name = OsStr::new("report.pdf");
        let sidecar = decode(&encode(&[SidecarEntry::new(name, &meta())])).unwrap();

        assert_eq!(sidecar.version, SIDECAR_VERSION);
        let entry = &sidecar.entries[0];
        assert!(entry.names(name).unwrap());
        assert_eq!(entry.mode, 0o104_755, "the setuid bit must survive");
        assert_eq!(entry.uid, 501);
        assert_eq!(entry.gid, 20);
        assert_eq!(entry.flags, 0x0000_8000);
        assert_eq!(entry.acl, meta().acl);
        assert_eq!(entry.decoded_xattrs().unwrap(), meta().xattrs);
    }

    #[test]
    fn a_nanosecond_timestamp_survives_json() {
        // The reason mtime_ns is a string. JSON numbers are f64, which has 53 bits of
        // mantissa; a nanosecond timestamp needs 61 and would come back off by
        // hundreds of nanoseconds — enough to make every file look changed next run.
        let entry = SidecarEntry::new(OsStr::new("a"), &meta());
        let back = decode(&encode(&[entry])).unwrap();
        assert_eq!(back.entries[0].mtime_ns, "1786106096123456789");
        assert_eq!(
            back.entries[0].btime_ns.as_deref(),
            Some("1600000000987654321")
        );
    }

    #[test]
    #[cfg(all(test, unix))]
    fn a_non_utf8_filename_survives() {
        // The same reason files.rel_path is a BLOB. A JSON string cannot hold this.
        use std::os::unix::ffi::OsStrExt as _;
        let name = OsStr::from_bytes(b"photos/\xff\xfe.jpg");
        let back = decode(&encode(&[SidecarEntry::new(name, &meta())])).unwrap();
        assert!(back.entries[0].names(name).unwrap());
        assert_eq!(back.entries[0].name_bytes().unwrap(), name.as_bytes());
    }

    #[test]
    fn entries_are_sorted_so_a_rewrite_is_byte_identical() {
        let a = SidecarEntry::new(OsStr::new("a.txt"), &meta());
        let b = SidecarEntry::new(OsStr::new("b.txt"), &meta());
        assert_eq!(
            encode(&[a.clone(), b.clone()]),
            encode(&[b, a]),
            "an unsorted sidecar rewrites the file on every run"
        );
    }

    #[test]
    fn a_sidecar_from_a_newer_nodh_is_refused_not_guessed_at() {
        let text = br#"{"version":99,"entries":[]}"#;
        let err = decode(text).unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert!(format!("{err}").contains("newer nodh"), "{err}");
    }

    #[test]
    fn garbage_is_an_error() {
        assert!(decode(b"not json at all").is_err());
    }

    #[test]
    fn an_empty_directory_encodes_to_a_valid_empty_sidecar() {
        let back = decode(&encode(&[])).unwrap();
        assert!(back.entries.is_empty());
        assert_eq!(back.version, SIDECAR_VERSION);
    }

    #[test]
    fn windows_attributes_are_written_only_when_present() {
        let plain = encode(&[SidecarEntry::new(OsStr::new("a"), &meta())]);
        assert!(
            !String::from_utf8_lossy(&plain).contains("win_attrs"),
            "a sidecar from macOS or Linux must not change"
        );

        let windows = Meta {
            win_attrs: Some(0x22),
            ..meta()
        };
        let back = decode(&encode(&[SidecarEntry::new(OsStr::new("a"), &windows)])).unwrap();
        assert_eq!(back.entries[0].win_attrs, Some(0x22));
    }
}
