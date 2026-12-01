//! `nodh mcp` — serve the Model Context Protocol to an AI client over stdio.
//!
//! The client owns this process: it starts `nodh mcp`, writes JSON-RPC to stdin, and
//! reads replies from stdout. Logs go to stderr, which clients keep apart from the
//! protocol stream. Nothing in this module may print to stdout.

use crate::cli::McpArgs;
use crate::config::Config;
use crate::logger;
use nodh_core::Result;
use nodh_mcp::{LogLevel, ServerConfig};
use std::sync::Arc;

/// Serves MCP until the client disconnects.
///
/// # Errors
///
/// Returns [`nodh_core::NodhError::Catalog`] if the catalog cannot be opened at
/// startup, or [`nodh_core::NodhError::Protocol`] if the MCP connection fails.
pub fn run(args: &McpArgs, config: &Config) -> Result<()> {
    // Opened once before the server starts, so a broken catalog fails the launch with
    // a clear log line. Otherwise the client sees a server that starts and then
    // fails every tool call.
    drop(config.open_db()?);

    let volumes_dir = config.volumes_dir.clone();
    let db_config = config.clone();
    logger::info(&format!(
        "event=mcp_start transport=stdio allow_destructive={}",
        args.allow_destructive
    ));
    nodh_mcp::serve_stdio(ServerConfig {
        open_db: Arc::new(move || db_config.open_db()),
        log: Arc::new(|level, line| match level {
            LogLevel::Info => logger::info(line),
            LogLevel::Warn => logger::warn(line),
        }),
        volumes_dir,
        allow_destructive: args.allow_destructive,
    })?;
    logger::info("event=mcp_stop");
    Ok(())
}
