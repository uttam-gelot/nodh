//! Local-filesystem implementations of the `Source` and `Sink` traits.
//!
//! This is the only `Source`/`Sink` pair in v1. An `S3Sink`, an `SftpSink`, or an
//! `EncryptedSink` decorator that wraps another sink would live alongside it and
//! require no change to the copy engine — which is the reason the traits exist a
//! milestone before a second implementation does.
//!
//! It is also the only crate in the workspace that contains `unsafe`, confined to
//! [`sys`]. Everything else carries `#![forbid(unsafe_code)]`.

pub mod caps;
pub mod sink;
pub mod source;
pub mod sys;

pub use caps::probe;
pub use sink::{LocalSink, LocalStagedWrite};
pub use source::{LocalSource, kind_from_mode, read_meta, read_xattrs};
