//! S3 / S3-compatible object-store backend.
//!
//! [`S3Source`] and [`sink::S3Sink`] are `nodh_core`'s `Source`/`Sink` traits, backed by
//! S3 multipart uploads and range-request reads. Nothing in the workspace calls into
//! this crate yet — `nodh-engine`'s `backend.rs` still returns `NotImplemented` for
//! `LocationKind::S3` until PR6 (`s3_support_rnd.md` §12) wires it up for real.

#![forbid(unsafe_code)]

pub mod caps;
pub mod client;
pub mod credentials;
mod entry;
pub mod lock;
pub mod sink;
pub mod source;
mod store;

pub use caps::probe;
pub use lock::{LockOutcome, S3Lock};
pub use sink::S3Sink;
pub use source::S3Source;
