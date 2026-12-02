//! Model Context Protocol server for `nodh`.
//!
//! Lets an AI client (Claude Code, Claude Desktop, Cursor) ask about backups through
//! the same engine calls the CLI and the desktop app make. The crate holds no backup
//! logic: each tool opens the catalog, calls `nodh-engine`, and returns a typed result.
//!
//! The transport is stdio only. The client starts `nodh mcp` as a child process, so
//! the server has no port, no listener and no auth surface. Stdout carries JSON-RPC
//! and nothing else: one stray byte there breaks the session.

#![forbid(unsafe_code)]

mod plans;
mod progress;
mod runs;
mod server;
pub mod tools;

pub use server::{Log, LogLevel, NodhServer, OpenDb, ServerConfig, serve_stdio};
