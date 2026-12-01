//! One module per group of MCP tools.
//!
//! Each module adds a `#[tool_router]` block to [`crate::NodhServer`] and owns the
//! argument and result types of its tools. Those types are the public contract: their
//! JSON Schema is what the client sees, so a field rename is a breaking change.

pub mod annotate;
pub mod backup;
pub mod catalog;
pub mod destructive;
pub mod diff;
pub mod files;
pub mod problems;
pub mod prune;
pub mod restore;
pub mod status;
pub mod verify;
