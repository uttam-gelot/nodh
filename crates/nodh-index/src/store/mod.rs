//! Query modules — one per table, plus `stats` for totals across tables.
//!
//! Callers outside this crate use these functions. They do not see `rusqlite` types
//! and they never hold a SQL string.
//!
//! Every statement here binds its parameters. No value is ever formatted into SQL,
//! and every `SELECT` lists its columns explicitly so a schema change cannot silently
//! shift a positional `row.get(i)`.

pub mod batch;
pub mod files;
pub mod flows;
pub mod locations;
pub mod meta;
pub mod notes;
pub mod runs;
pub mod settings;
pub mod stats;
pub mod tags;

pub use batch::Batch;
