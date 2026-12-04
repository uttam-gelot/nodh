//! One module per subcommand. Orchestration only — no SQL, no walking, no syscalls.
//!
//! Command functions take an already-parsed arg struct plus a `&Config`, call into
//! `nodh-engine`, and print the result. They never call `Cli::parse()`, never read the
//! environment, and never `println!` a diagnostic — that goes through
//! [`crate::logger`].

pub mod backup;
pub mod devices;
pub mod find;
pub mod flow;
pub mod location;
pub mod ls;
pub mod mcp;
pub mod note;
pub mod prune;
pub mod reindex;
pub mod restore;
pub mod schedule;
pub mod settings;
pub mod status;
pub mod tag;
pub mod verify;
