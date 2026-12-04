//! Engine types and traits for the `nodh` backup tool.
//!
//! This crate is deliberately I/O-free and dependency-light: it defines *what* a
//! backup source and sink are, what file metadata looks like, and how failures are
//! described. Concrete filesystem behaviour lives in `nodh-fs-local`, persistence in
//! `nodh-index`, wiring in `nodh-engine`, and user interaction in `nodh-cli`.
//!
//! The model is two nouns. A [`location::Location`] is a place `nodh` can read from or
//! write to; a [`flow::Flow`] pairs two of them, one as source and one as
//! destination. Everything else — the index, the commands, the resume state — is
//! addressed by one of those two.
//!
//! Nothing here logs. Errors are returned, not printed — the layer that *handles* a
//! failure is the layer that reports it, so a single failure never produces two lines.

#![forbid(unsafe_code)]

pub mod backup_schedule;
pub mod cancel;
pub mod caps;
pub mod error;
pub mod flow;
pub mod location;
pub mod location_manifest;
pub mod meta;
pub mod meta_loss;
pub mod name;
pub mod portable_name;
pub mod settings;
pub mod sidecar;
pub mod slash_path;
pub mod time;
pub mod traits;
pub mod xattr_codec;

pub use cancel::Cancel;
pub use caps::{LocationCaps, NO_TIMESTAMPS};
pub use error::{NodhError, Result};
pub use flow::Flow;
pub use location::{Location, LocationKind, S3Config};
pub use location_manifest::{FORMAT_VERSION, LocationManifest};
pub use meta::{Entry, EntryKind, FileState, Meta};
pub use meta_loss::MetaLoss;
pub use sidecar::{SIDECAR_FILE, Sidecar, SidecarEntry};
pub use traits::{ReadSeek, ScanCfg, Sink, Source, StagedHandle, StagedWrite, UnsyncedStage};
