//! S3 / S3-compatible object-store backend.
//!
//! [`S3Source`] and [`sink::S3Sink`] are `nodh_core`'s `Source`/`Sink` traits, backed by
//! S3 multipart uploads and range-request reads. `nodh-engine`'s `backend.rs` picks this
//! crate for every location of `LocationKind::S3`.

#![forbid(unsafe_code)]

pub mod caps;
pub mod client;
pub mod credentials;
mod entry;
mod failure;
pub mod key_file;
pub mod lock;
pub mod sink;
pub mod source;
mod store;

pub use caps::{check_writable, check_writable_with, probe, probe_with};
pub use credentials::Keys;
pub use lock::{LockOutcome, S3Lock};
pub use sink::S3Sink;
pub use source::S3Source;
