//! The MCP server: tool routing, the stdio transport, and error mapping.

use crate::status::{FlowStatus, StatusArgs, StatusReport};
// Aliased: the rmcp macros expand to a bare `Result<T, ErrorData>`, which a plain
// `Result` import would shadow.
use nodh_core::{NodhError, Result as NodhResult};
use nodh_engine::status;
use nodh_index::Connection;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::{ServerHandler, ServiceExt, tool, tool_handler, tool_router};
use std::sync::Arc;

/// Opens the catalog for one tool call.
///
/// The caller owns where the catalog lives and how it is migrated. The CLI passes
/// its own `Config::open_db`, so `nodh mcp` and `nodh status` read the same file.
pub type OpenDb = Arc<dyn Fn() -> NodhResult<Connection> + Send + Sync>;

/// The `nodh` MCP server.
///
/// Holds no connection. Each tool call opens the catalog on a blocking thread, because
/// the engine is synchronous and a `SQLite` connection cannot be shared across threads.
#[derive(Clone)]
pub struct NodhServer {
    open_db: OpenDb,
}

#[tool_router]
impl NodhServer {
    /// Creates a server that opens the catalog with `open_db`.
    #[must_use]
    pub fn new(open_db: OpenDb) -> Self {
        Self { open_db }
    }

    /// Reports each flow's last complete run, what is left to copy, and whether it
    /// is stale.
    #[tool(
        description = "Get the backup status of one flow or of every flow. For each \
flow, the result gives the last complete run, the number of files not yet copied, \
the number of failed files, and whether the backup is stale (no complete run in 7 \
days). This tool reads the local index only. It does not need the destination drive.",
        annotations(
            title = "Backup status",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn status(
        &self,
        Parameters(args): Parameters<StatusArgs>,
    ) -> Result<Json<StatusReport>, CallToolResult> {
        let report = self
            .with_db(move |conn| {
                let statuses = match &args.flow {
                    Some(name) => vec![status::of(conn, name)?],
                    None => status::all(conn)?,
                };
                Ok(StatusReport {
                    flows: statuses.iter().map(FlowStatus::from).collect(),
                })
            })
            .await?;
        Ok(Json(report))
    }

    /// Runs `f` against a fresh catalog connection on the blocking pool.
    ///
    /// Every failure becomes a tool error, not a protocol error. The client shows a
    /// tool error to the model, which can then correct its call, for example by
    /// asking for a flow name that exists.
    async fn with_db<T, F>(&self, f: F) -> Result<T, CallToolResult>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> NodhResult<T> + Send + 'static,
    {
        let open_db = Arc::clone(&self.open_db);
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

// The macro takes the instructions as a string literal only, not a constant.
#[tool_handler(
    name = "nodh",
    instructions = "nodh copies files from a source location to a destination location, \
such as a laptop folder to an external drive. A flow is one source and destination pair. \
Use `status` to see when each flow last completed and whether it is stale."
)]
impl ServerHandler for NodhServer {}

/// Converts an engine error into the message the model reads.
///
/// Uses the same plain sentence the CLI prints. The developer chain is left out: it
/// can name internal paths and queries, and it does not help the model act.
fn tool_error(err: &NodhError) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(err.user_message())])
}

/// Serves MCP over stdin and stdout until the client disconnects.
///
/// Blocks the calling thread. The runtime is single-threaded because one client sends
/// one request at a time. Engine calls run on tokio's blocking pool, so a slow query
/// does not stop the server from reading the next message.
///
/// # Errors
///
/// Returns [`NodhError::Protocol`] if the runtime cannot start, if the client closes
/// the stream before the protocol starts, or if the server task stops with an error.
pub fn serve_stdio(open_db: OpenDb) -> NodhResult<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| NodhError::protocol("runtime", e))?;

    runtime.block_on(async {
        let service = NodhServer::new(open_db)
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
