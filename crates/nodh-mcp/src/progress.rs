//! Runs a long engine operation for a tool call, with progress and cancellation.
//!
//! The engine is synchronous and reports through an observer on its own thread. The
//! MCP side is async and must keep reading messages while the run goes on, because a
//! cancellation arrives as a message. This module connects the two:
//!
//! - The engine runs on tokio's blocking pool.
//! - Its observer sends [`Tick`]s through a channel. The async side forwards each one
//!   as an MCP progress notification, if the client asked for progress.
//! - A client cancellation sets the engine's [`Cancel`]. The engine then stops at
//!   the next safe point and returns a summary that says it was interrupted. The next
//!   run continues from where this one stopped.
//! - A new run first waits for a cancelled run to stop, so it does not find the
//!   flow still locked. See [`crate::runs`].

use crate::runs::STOP_WAIT;
use crate::server::{LogLevel, NodhServer, tool_error};
use nodh_core::{Cancel, NodhError, Result as NodhResult};
use nodh_index::Connection;
use rmcp::RoleServer;
use rmcp::model::{CallToolResult, ProgressNotificationParam};
use rmcp::service::RequestContext;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Shortest gap between two progress notifications. Faster updates only add
/// traffic: no client redraws more often than this.
const MIN_INTERVAL: Duration = Duration::from_millis(250);

/// One progress update.
#[derive(Debug)]
pub(crate) struct Tick {
    /// Work done so far, in the run's own unit.
    pub done: u64,
    /// Total work, when the run knows it.
    pub total: Option<u64>,
    /// A short line for the client to show.
    pub message: String,
}

/// Sends ticks from the engine thread, at most one per [`MIN_INTERVAL`].
pub(crate) struct Reporter {
    tx: mpsc::UnboundedSender<Tick>,
    last: Option<Instant>,
}

impl Reporter {
    /// Sends `tick` unless one was sent less than [`MIN_INTERVAL`] ago. `force`
    /// sends it anyway, for the last update of a run.
    pub fn report(&mut self, tick: Tick, force: bool) {
        let now = Instant::now();
        if !force && self.last.is_some_and(|last| now - last < MIN_INTERVAL) {
            return;
        }
        self.last = Some(now);
        // A send fails only when the receiving side is gone, which means the tool
        // call already ended. There is nobody left to tell.
        if self.tx.send(tick).is_err() {
            self.last = None;
        }
    }
}

impl NodhServer {
    /// Runs `f` on the blocking pool with a fresh catalog connection, forwarding its
    /// progress to the client and its cancellation to the engine.
    ///
    /// Failures become tool errors, as in [`NodhServer::with_db`].
    pub(crate) async fn run_long<T, F>(
        &self,
        ctx: &RequestContext<RoleServer>,
        f: F,
    ) -> Result<T, CallToolResult>
    where
        T: Send + 'static,
        F: FnOnce(&Connection, &Cancel, Reporter) -> NodhResult<T> + Send + 'static,
    {
        if !self.runs.wait_for_cancelled(STOP_WAIT).await {
            (self.config.log)(LogLevel::Warn, "event=mcp_cancelled_run_still_running");
        }
        let request_ct = ctx.ct.clone();
        // Dropped when this call returns, after the engine thread has joined.
        let _run = self
            .runs
            .register(Box::new(move || request_ct.is_cancelled()));

        let open_db = Arc::clone(&self.config.open_db);
        let cancel = Arc::new(Cancel::new());
        let (tx, mut rx) = mpsc::unbounded_channel();
        let reporter = Reporter { tx, last: None };

        let engine_cancel = Arc::clone(&cancel);
        let mut task = tokio::task::spawn_blocking(move || {
            let conn = open_db()?;
            f(&conn, &engine_cancel, reporter)
        });

        let token = ctx.meta.get_progress_token();
        let joined = loop {
            tokio::select! {
                joined = &mut task => break joined,
                Some(tick) = rx.recv() => {
                    let Some(token) = &token else { continue };
                    let mut param =
                        ProgressNotificationParam::new(token.clone(), to_f64(tick.done))
                            .with_message(tick.message);
                    if let Some(total) = tick.total {
                        param = param.with_total(to_f64(total));
                    }
                    if let Err(err) = ctx.peer.notify_progress(param).await {
                        (self.config.log)(LogLevel::Warn, &format!(
                            "event=mcp_progress_failed detail=\"{err}\""
                        ));
                    }
                }
                () = ctx.ct.cancelled(), if !cancel.is_requested() => {
                    (self.config.log)(LogLevel::Info, "event=mcp_cancel_requested");
                    cancel.request();
                }
            }
        };

        match joined {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(err)) => Err(tool_error(&err)),
            Err(join) => Err(tool_error(&NodhError::protocol("tool_task", join))),
        }
    }
}

/// Converts a counter for the wire. Precision past 2^53 does not matter for a
/// progress bar.
#[allow(clippy::cast_precision_loss)]
fn to_f64(value: u64) -> f64 {
    value as f64
}
