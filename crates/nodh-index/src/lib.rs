//! `SQLite` persistence for the `nodh` backup index.
//!
//! Every SQL string in the workspace lives in this crate. Other crates call the
//! functions in [`store`]; they never build a query.
//!
//! # One database per machine
//!
//! `~/Library/Application Support/nodh/nodh.sqlite` holds the catalog — which places are
//! registered as locations, and which pairs of them are flows — together with the
//! per-file state of every flow. Locations and flows are cross-referenced constantly
//! (`nodh location rm` has to know which flows use a location), and splitting them
//! across files would turn every such question into a two-database join done by hand.
//!
//! One consequence: the end-of-run snapshot written to the destination drive cannot be
//! a file copy of `nodh.sqlite`, because that would put every flow's file list on every
//! drive. It is a filtered export of the rows describing *that destination* — every flow
//! writing there, and both ends of each. Not of one flow's rows: there is one snapshot
//! per drive, so a per-flow export would have two flows sharing a drive overwrite each
//! other. See [`snapshot`].
//!
//! Likewise the run lock keys on `flow_id`, not on the database file, or backing up two
//! unrelated flows at once would deadlock on nothing. That is also why the crash
//! [`journal`] is one file per flow rather than one per drive: two flows on one
//! destination can be appending at the same moment.
//!
//! # Where the index lives
//!
//! On the *laptop*, not on the backup drive. `SQLite` does random writes, and random
//! writes on a spinning HDD are the slowest thing in the pipeline. Keeping it on the
//! SSD removes that bottleneck and lets `nodh status` work with the drive unplugged.
//! The drive gets an end-of-run snapshot plus an append-only journal, which is the one
//! access pattern spinning disks are good at.

#![forbid(unsafe_code)]

pub mod connection;
pub mod journal;
pub mod location_file;
pub mod migrations;
pub mod models;
pub mod snapshot;
pub mod store;

pub use connection::open;
pub use migrations::migrate;
pub use models::{FileRow, FlowRow, LocationRow, Run};
pub use rusqlite::Connection;
