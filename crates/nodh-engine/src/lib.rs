//! What `nodh` actually does, independent of how it was asked to do it.
//!
//! This crate is the seam between the domain types in `nodh-core`, the SQL in
//! `nodh-index`, and the filesystem in `nodh-fs-local`. It exists because something has to
//! map a [`nodh_core::Location`] to a live [`nodh_core::Source`] or [`nodh_core::Sink`], and
//! neither of the other two can: `nodh-core` must not depend on a backend, and putting
//! it in `nodh-cli` would mean a future GUI re-implementing the registry rather than
//! linking it.
//!
//! Command handlers in `nodh-cli` are thin wrappers over the functions here. Nothing in
//! this crate reads arguments, prints, or logs — it takes plain values and returns
//! values or errors, so the same call works from a terminal, a menu bar item, or a
//! test.

#![forbid(unsafe_code)]

mod annotations;

pub mod backend;
pub mod backup;
pub mod delete_source;
pub mod devices;
pub mod find;
pub mod flows;
pub mod host;
pub mod locations;
pub mod ls;
pub mod meta_report;
pub mod notes;
pub mod presence;
pub mod prune;
pub mod reconcile;
pub mod reindex;
pub mod restore;
pub mod runlock;
pub mod s3_keys;
pub mod schedule;
pub mod snapshot;
pub mod stale_runs;
pub mod stats;
pub mod status;
pub mod tags;
pub mod verify;

pub use backend::{open_sink, open_sink_at, open_source, probe};
pub use backup::{Action, Observer, Options, Silent, Summary};
