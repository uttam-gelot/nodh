//! The MCP server: configuration, tool routing, the stdio transport, and error mapping.
//!
//! Tools live in [`crate::tools`], one module per group. Each group adds its own
//! `#[tool_router]` block to [`NodhServer`], and [`NodhServer::new`] joins them into the
//! one router the client sees.

// Aliased: the rmcp macros expand to a bare `Result<T, ErrorData>`, which a plain
// `Result` import would shadow.
use crate::plans::PlanStore;
use crate::runs::Runs;
use nodh_core::{NodhError, Result as NodhResult};
use nodh_index::Connection;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::{ServerHandler, ServiceExt, tool_handler};
use std::path::PathBuf;
use std::sync::Arc;
use validator::Validate;

/// Opens the catalog for one tool call.
///
/// The caller owns where the catalog lives and how it is migrated. The CLI passes
/// its own `Config::open_db`, so `nodh mcp` and `nodh status` read the same file.
pub type OpenDb = Arc<dyn Fn() -> NodhResult<Connection> + Send + Sync>;

/// How important a log line is. The caller maps it to its own logger levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    /// A normal event, such as a cancellation.
    Info,
    /// Something failed, but the tool call can continue.
    Warn,
}

/// Writes one log line.
///
/// The caller owns logging. The server never prints, because stdout carries the
/// protocol and one stray byte there breaks the session.
pub type Log = Arc<dyn Fn(LogLevel, &str) + Send + Sync>;

/// What the server needs from the process that starts it.
#[derive(Clone)]
pub struct ServerConfig {
    /// Opens the catalog. Called once per tool call.
    pub open_db: OpenDb,
    /// Writes the server's log lines.
    pub log: Log,
    /// A folder to scan for mounted volumes, for the `devices` tool, instead of asking the
    /// OS. `None` in production; set by tests.
    pub volumes_dir: Option<PathBuf>,
    /// Lists and accepts the tools that remove or overwrite files: `prune` and
    /// `restore`. Off unless the operator starts `nodh mcp --allow-destructive`.
    pub allow_destructive: bool,
}

/// The `nodh` MCP server.
///
/// Holds no connection. Each tool call opens the catalog on a blocking thread, because
/// the engine is synchronous and a `SQLite` connection cannot be shared across threads.
#[derive(Clone)]
pub struct NodhServer {
    pub(crate) config: ServerConfig,
    pub(crate) plans: PlanStore,
    pub(crate) runs: Runs,
    router: ToolRouter<Self>,
}

impl NodhServer {
    /// Creates a server with the tools that `config` allows.
    #[must_use]
    pub fn new(config: ServerConfig) -> Self {
        let mut router = Self::status_router()
            + Self::catalog_router()
            + Self::files_router()
            + Self::diff_router()
            + Self::prune_plan_router()
            + Self::annotate_router()
            + Self::backup_router()
            + Self::verify_router()
            + Self::restore_plan_router();
        if config.allow_destructive {
            router += Self::destructive_router();
        }
        Self {
            config,
            plans: PlanStore::default(),
            runs: Runs::default(),
            router,
        }
    }

    /// Runs `f` against a fresh catalog connection on the blocking pool.
    ///
    /// Every failure becomes a tool error, not a protocol error. The client shows a
    /// tool error to the model, which can then correct its call, for example by
    /// asking for a flow name that exists.
    pub(crate) async fn with_db<T, F>(&self, f: F) -> Result<T, CallToolResult>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> NodhResult<T> + Send + 'static,
    {
        let open_db = Arc::clone(&self.config.open_db);
        let joined = tokio::task::spawn_blocking(move || {
            let conn = open_db()?;
            f(&conn)
        })
        .await;
        match joined {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(err)) => Err(tool_error(&err)),
            Err(join) => Err(tool_error(&NodhError::protocol("tool_task", join))),
        }
    }
}

// The macro takes the instructions as a string literal only, not a constant. It also
// writes async trait methods that do not await. Clippy older than 1.100 does not know
// that lint, hence `unknown_lints`.
#[allow(unknown_lints, clippy::unused_async_trait_impl)]
#[tool_handler(
    router = self.router,
    name = "nodh",
    instructions = "nodh copies files from a source location to a destination location, \
such as a laptop folder to an external drive. A flow is one source and destination pair. \
Start with `status` or `list_flows` to get the flow names. Use `ls` and `find` to look at \
the files a flow tracks. Use `diff` to see what the next backup would copy. A backup or a \
verify can take a long time. The client can cancel it, and the next run continues from \
where it stopped. The prune and restore tools run only a plan_id from prune_plan or \
restore_plan. Show the plan to the user and get their approval before you run it."
)]
impl ServerHandler for NodhServer {}

/// Converts an engine error into the message the model reads.
///
/// Uses the same plain sentence the CLI prints. The developer chain is left out: it
/// can name internal paths and queries, and it does not help the model act.
pub(crate) fn tool_error(err: &NodhError) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(err.user_message())])
}

/// Checks tool arguments at the trust boundary, before any catalog or file work.
pub(crate) fn validated<T: Validate>(args: T) -> Result<T, CallToolResult> {
    match args.validate() {
        Ok(()) => Ok(args),
        Err(errors) => Err(tool_error(&NodhError::Validation {
            message: errors.to_string(),
        })),
    }
}

/// Serves MCP over stdin and stdout until the client disconnects.
///
/// Blocks the calling thread. The runtime is single-threaded because one client sends
/// one request at a time. Engine calls run on tokio's blocking pool, so a slow query
/// does not stop the server from reading the next message, such as a cancellation.
///
/// # Errors
///
/// Returns [`NodhError::Protocol`] if the runtime cannot start, if the client closes
/// the stream before the protocol starts, or if the server task stops with an error.
pub fn serve_stdio(config: ServerConfig) -> NodhResult<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| NodhError::protocol("runtime", e))?;

    runtime.block_on(async {
        let service = NodhServer::new(config)
            .serve(rmcp::transport::stdio())
            .await
            .map_err(|e| NodhError::protocol("start", e))?;
        service
            .waiting()
            .await
            .map_err(|e| NodhError::protocol("serve", e))?;
        Ok(())
    })
}
