//! Local-filesystem implementations of the `Source` and `Sink` traits.
//!
//! This is the only `Source`/`Sink` pair in v1. An `S3Sink`, an `SftpSink`, or an
//! `EncryptedSink` decorator that wraps another sink would live alongside it and
//! require no change to the copy engine — which is the reason the traits exist a
//! milestone before a second implementation does.
//!
//! The OS calls it needs that `std` does not offer (flags, birthtimes, ACLs, clones,
//! durability) come from `nodh-os`, the only crate that contains OS-specific code or
//! `unsafe`.

#![forbid(unsafe_code)]

pub mod caps;
pub mod sink;
pub mod source;

pub use caps::probe;
pub use sink::{LocalSink, LocalStagedWrite};
pub use source::{LocalSource, kind_from_mode, read_meta, read_xattrs};
